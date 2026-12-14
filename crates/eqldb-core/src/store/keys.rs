//! How a name becomes a key, and the SQL that has to agree with it.
//!
//! One module because these are one idea, and because the drift between
//! them has been this project's most expensive recurring bug. Four
//! times in a week a rule was written twice and the copies disagreed:
//!
//!   * `key` learned to fold the backtick and `sql_key` did not, so
//!     `Kerran Sha`rr` keyed one way in Rust and another in SQLite and
//!     its page stopped answering to every link that pointed at it.
//!   * `creature_key` strips the article and `CREATURE_FOLD` strips it
//!     again, and only the SQL side knew.
//!   * `ITEM_NAME` was a block of COALESCE arms copied inside one query
//!     with a comment warning that any new source in `ITEM_KEYS` needs
//!     an arm — which only helped whoever read that copy.
//!
//! Each pair now has a test that runs both against SQLite rather than
//! reading them and agreeing they look alike. Putting them in one file
//! is the other half: a rule and its twin should be impossible to edit
//! without seeing the other.

use super::*;

/// A zone name with its leading article off, in SQL.
///
/// "The Feerrott" and "Feerrott" are one place, and the client is not
/// consistent about which it writes. SQL-only: there is no Rust twin to
/// drift from, unlike `key`/`sql_key` and `creature_key`/`CREATURE_FOLD`.
pub(super) const ZONE_FOLD: &str = "CASE WHEN {k} LIKE 'the %' THEN substr({k}, 5) ELSE {k} END";

/// Every zone the site has a page for: the game's roster, plus anywhere
/// somebody has been that the roster does not name.
///
/// The same lesson as `ITEM_KEYS`. Adding the roster gave the list 150 rows
/// while the census still counted the 36 with data, so the front page
/// contradicted the page it linked to within an hour of the roster landing —
/// `tools/check-counts.py` caught it, which is what it is for.
///
/// The two are not the same question and both are worth asking, so the *page*
/// says "150 zones · 36 with anything on file" while the count stays one
/// number.
pub(super) fn zone_keys_count() -> String {
    format!(
        "SELECT COUNT(*) FROM (SELECT DISTINCT {f} AS k FROM ({keys}))",
        f = zone_fold("zone_key"),
        keys = zone_keys(),
    )
}

/// The sources behind [`zone_keys_count`], without the fold or the count.
///
/// Split out so `any_of` has the union to work on. The fold and the
/// `DISTINCT` are what make it a *count*; neither can turn a set with rows in
/// it into one without, so an existence question does not need either.
pub(super) fn zone_keys() -> String {
    format!(
        "SELECT zone_key FROM creatures
          UNION SELECT zone_key FROM drop_places
          UNION SELECT zone_key FROM zone_roster WHERE {shown}",
        shown = shown_groups("continent")
    )
}

/// The same set of keys, asked only whether it holds anything.
///
/// # Why this is a rewrite and not a fourth list
///
/// The expensive part of `ITEM_KEYS`, `npc_keys` and `zone_keys` is the
/// `UNION`, which deduplicates and so has to read every arm to the end. A
/// question that stops at the first row does not need that --- a set is
/// non-empty exactly when its multiset is --- so this turns each `UNION` into
/// a `UNION ALL` and wraps the result in `EXISTS`, which both engines answer
/// by stopping at the first row of the first arm that has one.
///
/// Measured on eqldb-dev: items 27.9ms to 1.8ms, zones 22.3ms to 0.8ms,
/// creatures 17.6ms to 0.8ms. Those three run on every page of the site.
///
/// Written as a rewrite of the constant rather than as a second list of
/// sources on purpose. This module exists because a rule written twice
/// drifts, and the last four times it happened here it was somebody adding
/// an arm to one copy. There is no copy to add an arm to.
///
/// And the rewrite can only fail toward correctness. It matches `UNION
/// SELECT` on one line; an arm written with a newline after `UNION` keeps its
/// `UNION`, which still answers the same question and merely costs what it
/// costs today.
pub(super) fn any_of(keys: &str) -> String {
    format!(
        "SELECT EXISTS (SELECT 1 FROM ({}) any_of_q)",
        keys.replace("UNION SELECT", "UNION ALL SELECT")
    )
}

/// How many recipe rows the tradeskill pages draw.
///
/// Every stated recipe, plus every observed product no stated recipe covers.
/// Neither a sum of the two sources nor a count of distinct products: a
/// product with alternates is several rows, and a product with one stated
/// recipe and an observation is one.
/// What each skill has on file, as `(skill_key, skill, n)`.
///
/// Written once because it was written twice, and the two disagreed by twelve
/// on the front page of a site whose front page is a set of counts. The tile
/// said 46 and the list it led to totalled 34:
///
///   * `COUNT(*) FROM recipes` counts rows, and a row is one contributor's
///     statement of a recipe. Kilva's Skin of Flame is stated by four people
///     and was four recipes. `COUNT(DISTINCT id)` is the identity -- the same
///     mistake `ac8a0b0` fixed on the tradeskill tiles and not here.
///   * nine observed products carry no skill at all, because the log never
///     said which skill made them. They have no tradeskill page to sit on, so
///     the list drops them and a tile leading to that list must not count
///     them.
///
/// `gate` is the release condition, empty on a server that shows everything.
/// It has to be threaded here rather than applied by the caller: these counts
/// are what the tiles and the front page print, and a tile that counts held-
/// back recipes leads to a list that does not show them. That is the same
/// defect the twelve-row disagreement above was, arriving by a new route.
///
/// The stated arm keeps only the ids the page draws, by the page's own
/// [`recipe_is_drawn`]. Without it Alchemy's tile said 25 over a page of 24:
/// Kilva's Skin of Flame has a written-out recipe and a bare id with no
/// components, and the page folds the bare one away.
pub(super) fn tradeskill_rows(gate: &RecipeGate) -> String {
    format!(
        "
    SELECT skill_key, MIN(skill) AS skill, CAST(SUM(n) AS BIGINT) AS n FROM (
        SELECT skill_key, MIN(skill) AS skill, COUNT(DISTINCT id) AS n
          FROM recipes r WHERE {drawn}{stated} GROUP BY skill_key
        UNION ALL
        SELECT o.skill_key, MIN(o.skill), COUNT(DISTINCT o.product_key)
          FROM observed_recipes o
         WHERE o.skill_key <> ''{observed}
           AND NOT EXISTS (SELECT 1 FROM recipes b
                            WHERE b.product_key = o.product_key
                              AND b.skill_key = o.skill_key)
         GROUP BY o.skill_key
    ) GROUP BY skill_key",
        drawn = recipe_is_drawn("r"),
        stated = gate.on("r"),
        observed = gate.on("o")
    )
}

/// Whether a stated recipe gets a card of its own, as SQL over `{alias}`.
///
/// An id with no components is the *absence* of a recipe, drawn, so it is
/// dropped where the same product and skill has an id that does have them.
/// Where it is all there is it stays: "this is made by Alchemy and nobody has
/// written down how" is worth a line. Decided per id, not per row, because
/// `has_components` can differ between two contributors' rows of one id.
pub(super) fn recipe_is_drawn(alias: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM recipes s
                   WHERE s.id = {alias}.id AND s.has_components = 1)
          OR NOT EXISTS (SELECT 1 FROM recipes f
                          WHERE f.product_base_key = {alias}.product_base_key
                            AND f.skill_key = {alias}.skill_key
                            AND f.has_components = 1))"
    )
}

/// The same rows, added up: what the front page's tile says.
///
/// A function rather than a second const so the SQL above is the only place
/// it is stated. `concat!` cannot take a const, and writing the query out
/// again is what this whole comment is about.
pub(super) fn recipe_rows(gate: &RecipeGate) -> String {
    format!(
        "SELECT COALESCE(CAST(SUM(n) AS BIGINT), 0) FROM ({})",
        tradeskill_rows(gate)
    )
}

/// Whether a recipe is released, as a SQL fragment for any table that carries
/// `product_key` and `skill_key`.
///
/// # What a recipe is marked as
///
/// A recipe on this site is `(product, skill)` -- the pair the tradeskill
/// pages fold a stated recipe and its observed combines into one row on. So
/// that pair is what a mark hangs on, and not the recipe's `id`.
///
/// `id` is the finer identity and was the obvious choice: `Small Brick of
/// High Quality Ore` has three Blacksmithing recipes and they are three rows.
/// But `recipe_id` hashes the components and the trivial, so correcting a
/// quantity in the recipe builder mints a *new* id -- and a mark keyed on the
/// old one would silently detach, dropping the recipe off the site the moment
/// somebody improved it. An approval that fights the editing it exists to
/// approve is worse than a coarse one.
///
/// The cost is stated rather than hidden: a product with alternates is marked
/// as a unit, so one of the three cannot be held back while the others show.
/// One product on the whole site has alternates.
pub(super) struct RecipeGate {
    show_everything: bool,
}

impl RecipeGate {
    pub(super) fn new(show_everything: bool) -> Self {
        Self { show_everything }
    }

    /// The `AND ...` to append, for rows aliased `alias`.
    ///
    /// Both marks, the same conjunction quests use and for the same reason:
    /// publication says a recipe is worth showing and verification says its
    /// ingredient list is the recipe rather than whatever a log watched come
    /// out of a depot. A combine announces what it drew; it cannot say what
    /// the recipe *takes*, so "seen once" must not read as "established".
    pub(super) fn on(&self, alias: &str) -> String {
        if self.show_everything {
            return String::new();
        }
        format!(
            " AND EXISTS (SELECT 1 FROM published p
                           WHERE p.kind = 'recipe'
                             AND p.key = {alias}.product_key || '/' || {alias}.skill_key)
              AND EXISTS (SELECT 1 FROM published v
                           WHERE v.kind = 'recipe-verified'
                             AND v.key = {alias}.product_key || '/' || {alias}.skill_key)"
        )
    }
}

/// The skills a recipe can belong to.
///
/// Stated, not derived from what is already on file. The builder's skill list
/// used to be `tradeskills()` -- the skills that already have recipes -- which
/// meant the one page whose job is filling an empty section could only add to
/// the parts already filled. Tailoring, Pottery and Fletching are skills the
/// client names and characters here have practised, and none of them could be
/// picked, so the first recipe for a skill was unstateable through the form.
///
/// Taken from the client's own skill numbers, in `spells.rs`: 56 make poison,
/// 57 tinkering, 58 research, 59 alchemy, 60 baking, 61 tailoring, 63
/// blacksmithing, 64 fletching, 65 brewing, 68 jewelry making, 69 pottery.
///
/// Fishing (55) sits in the same band and is left out: it yields items and
/// has no recipe, so offering it would invite a combine nobody can run.
pub const RECIPE_SKILLS: &[&str] = &[
    "Alchemy",
    "Baking",
    "Blacksmithing",
    "Brewing",
    "Fletching",
    "Jewelry Making",
    "Make Poison",
    "Pottery",
    "Research",
    "Tailoring",
    "Tinkering",
];

/// The key a recipe's marks hang on. See [`RecipeGate`].
pub fn recipe_mark_key(product: &str, skill: &str) -> String {
    format!("{}/{}", key(product), key(skill))
}

/// Every item the site has a page for, as a SELECT of base keys.
///
/// Written once because it had drifted into three. The census counted drops,
/// vendors and recipes and said 1,586; the list added tooltip readings and
/// said 1,653; the search added inventory ids and said 1,656. The front page
/// therefore linked to a list whose own heading contradicted the number on
/// the tile.
///
/// The widest of the three is the right one: `/item/{name}` answers for
/// anything in any of these five, so an item known only from an inventory
/// dump has a page and belongs in the count.
/// `ITEM_KEYS` with the recipe arm gated by publication.
///
/// A stated recipe used to give its product a page whether or not the recipe
/// was published, which never showed while every stated recipe was also a
/// published one. Taking in 153 crawled Alchemy recipes as drafts made it
/// show at once: 150 potions nobody has observed got a public page each, on
/// the strength of a wiki page, which is the exact thing this site is built
/// not to do.
///
/// The other six arms are evidence of a kind the gate has nothing to say
/// about -- a drop, a vendor listing, a tooltip, an inventory id, a
/// successful combine, a hand-in. Only the recipe arm is a *statement*, and a
/// statement that has not been published is a draft.
pub(super) fn item_keys(gate: &RecipeGate) -> String {
    ITEM_KEYS
        .replace(
            "UNION SELECT product_base_key FROM recipes",
            &format!(
                "UNION SELECT product_base_key FROM recipes r WHERE 1=1{}",
                gate.on("r")
            ),
        )
        .replace(
            "UNION SELECT base_key FROM recipe_components",
            &format!(
                "UNION SELECT c.base_key FROM recipe_components c
                   JOIN recipes r ON r.id = c.recipe_id WHERE 1=1{}",
                gate.on("r")
            ),
        )
}

pub(super) const ITEM_KEYS: &str = "SELECT base_key FROM drops
                         UNION SELECT base_key FROM vendors
                         UNION SELECT product_base_key FROM recipes
                         UNION SELECT base_key FROM item_facts
                         UNION SELECT base_key FROM item_ids
                         -- Something somebody has actually made. A combine
                         -- that succeeded is as good a proof an item exists
                         -- as a drop or a vendor listing, and this set was
                         -- missing it: Tumpy Tonic has been brewed 820 times
                         -- and had no page, so the quest that asks for it and
                         -- the hand-in that takes it both printed it as plain
                         -- text. Failures alone prove nothing -- a combine can
                         -- fail against a recipe that does not exist -- so the
                         -- successes are what count.
                         UNION SELECT base_key FROM observed_recipes
                                WHERE successes > 0
                         -- And something somebody has handed over. Same
                         -- argument as the combine above, and the same
                         -- symptom: 18 items have been given to an NPC for
                         -- faction and had no page, so the faction page that
                         -- records the hand-in printed the item as plain
                         -- text -- `crate of defective arrows`, `erud's
                         -- tonic`, `book of scale`.
                         --
                         -- `handins > 0` rather than every row, mirroring the
                         -- combine's `successes > 0`: an offer that was
                         -- refused proves an item was carried, which is the
                         -- same thing, but the column exists to be believed
                         -- and a row with no hand-in on it is not evidence of
                         -- one. Every row on file has one today.
                         UNION SELECT base_key FROM turnins WHERE handins > 0
                         -- And what a recipe is made of.
                         --
                         -- The display-name lookup in `items.rs` has read
                         -- this all along and this list did not, which is
                         -- exactly the mismatch the comment there warns
                         -- about: 68 herbs had a page reachable by URL and
                         -- appeared in no count, no list and no search. A
                         -- page nothing links to and nothing counts is not a
                         -- page, it is a hole with a name.
                         --
                         -- Gated with the product for the same reason. A
                         -- component of a recipe nobody has published is a
                         -- claim about the game resting on the same evidence
                         -- the recipe does, and it stands or falls with it.
                         UNION SELECT base_key FROM recipe_components
                         -- And a book somebody has read a page of.
                         --
                         -- Same class of evidence as a tooltip reading: to
                         -- transcribe a page you had the book open, which is
                         -- to say you had the book. Without this arm a book
                         -- whose only evidence was the pages had nowhere to
                         -- put them, so `/books` listed it and linked to a
                         -- 404 -- transcribed, on file, and unreachable.
                         --
                         -- Read through `books` rather than straight off
                         -- `book_pages` so that this arm and the search's
                         -- draw on the same two tables. `ITEM_SEARCH` needs
                         -- the title and `book_pages` does not carry one,
                         -- and a source one list knows and the other does
                         -- not is the drift this module exists to stop.
                         UNION SELECT book_key FROM books
                                WHERE EXISTS (SELECT 1 FROM book_pages p
                                               WHERE p.book_key = books.book_key)";

/// An item's display name, given its base key as `k`.
///
/// Every source in `ITEM_KEYS` needs an arm here: widening that list without
/// widening this one puts a key in a list with no name against it, and the
/// page 500s rather than rendering short. It is one const rather than a
/// block copied into each query for exactly that reason — the warning used
/// to sit in a comment beside the only copy, which is no help to the second.
///
/// The order is best-name-first, not most-authoritative-first: they all name
/// the same item, and the point is to find any name at all. The last two
/// arms matter most — an item known only from an inventory dump, or only
/// from having been made, has no other source for its name.
pub(super) const ITEM_NAME: &str = "COALESCE(
    (SELECT MIN(item) FROM drops d WHERE d.base_key = k),
    (SELECT MIN(product) FROM recipes r WHERE r.product_base_key = k),
    (SELECT MIN(item) FROM vendors v WHERE v.base_key = k),
    (SELECT MIN(item) FROM item_facts f WHERE f.base_key = k),
    (SELECT MIN(item) FROM item_ids i WHERE i.base_key = k),
    (SELECT MIN(product) FROM observed_recipes o
      WHERE o.base_key = k AND o.successes > 0),
    (SELECT MIN(item) FROM turnins t WHERE t.base_key = k AND t.handins > 0),
    -- Last, so any other source's spelling wins over an ingredient list's.
    --
    -- Added when `recipe_components` went into ITEM_KEYS. Without it 68 herbs
    -- were keys with no name, and `/items?page=15` returned 500 -- which is
    -- the exact failure the header of this module warns about, arriving
    -- within the hour of the warning being ignored.
    (SELECT MIN(item) FROM recipe_components c WHERE c.base_key = k),
    -- Last with the ingredient list, and for the same reason: a book's title
    -- is typed by a person, because nothing in the book window says which
    -- book it is, so any source that read a name off the game wins over it.
    (SELECT MIN(title) FROM books b WHERE b.book_key = k)
)";

/// An item's title, given its base key as `$1`: the spelling the page is
/// headed with, and the query that decides whether `/item/{name}` answers at
/// all.
///
/// The third of the three lists this module exists to keep together, and it
/// used to be a `format!` buried in `items.rs` with a comment saying it had
/// to stay in step with `ITEM_KEYS`. A comment beside one copy is no help to
/// whoever edits the other, which is the lesson at the top of this file, so
/// it lives here and `item_sources_agree` compares all three.
///
/// `ORDER BY tier` picks the ungraded spelling, so a title does not inherit
/// a `+2` that belongs to one sighting.
pub(super) const ITEM_DISPLAY: &str = "SELECT name FROM (
                    SELECT item AS name, tier FROM drops WHERE base_key=$1
                    UNION ALL SELECT item, tier FROM vendors WHERE base_key=$1
                    UNION ALL SELECT r.product, r.product_tier FROM recipes r
                       WHERE r.product_base_key=$1 {rgate_product}
                    UNION ALL SELECT c.item, c.tier FROM recipe_components c
                       JOIN recipes r ON r.id = c.recipe_id
                       WHERE c.base_key=$1 {rgate_component}
                    -- An item nobody has looted or crafted still has a page
                    -- when somebody has photographed its tooltip.
                    UNION ALL SELECT item, tier FROM item_facts
                       WHERE base_key=$1
                    -- Or when a character was simply carrying it. An
                    -- inventory dump is an observation like any other: the
                    -- item was in somebody's bags, which is as good a reason
                    -- for a page as having watched it drop.
                    UNION ALL SELECT item, 0 FROM item_ids
                       WHERE base_key=$1
                    -- Or when somebody has made one. This list and
                    -- ITEM_KEYS must be kept in step: that one decides
                    -- whether an item has a page at all, this one only picks
                    -- the spelling to title it with, and an item in either
                    -- and not the other is a page with no name or a name
                    -- with no page.
                    UNION ALL SELECT product, 0 FROM observed_recipes
                       WHERE base_key=$1 AND successes > 0
                    -- Or when somebody has handed one over. The faction
                    -- pages record 381 hand-ins and 18 of the items in them
                    -- had no page, so the page that says an item was given
                    -- to an NPC printed the item as plain text.
                    UNION ALL SELECT item, 0 FROM turnins
                       WHERE base_key=$1 AND handins > 0
                    -- Or when somebody has read one. A book's pages are on
                    -- the item's page, so without this arm the book had a
                    -- key, a row in the list at `/books`, a link, and no
                    -- page behind the link.
                    --
                    -- Tier 1 rather than 0: the title is typed by a person,
                    -- because nothing in the book window says which book it
                    -- is, so any spelling the game itself wrote should win
                    -- over it. `books` is read through `book_pages` for the
                    -- same reason it is in `ITEM_KEYS` -- a title with no
                    -- pages under it names nothing to show.
                    UNION ALL SELECT b.title, 1 FROM books b
                       WHERE b.book_key=$1
                         AND EXISTS (SELECT 1 FROM book_pages p
                                      WHERE p.book_key = b.book_key)
                 ) ORDER BY tier ASC LIMIT 1";

/// `ITEM_DISPLAY` with the recipe arms gated, the way [`item_keys`] gates
/// its own. The gate has to reach here too: this query is what decides
/// whether an item has a page, so leaving it open gave an unpublished
/// recipe's product a page while every list and count denied it existed.
pub(super) fn item_display(gate: &RecipeGate) -> String {
    ITEM_DISPLAY
        .replace("{rgate_product}", &gate.on("r"))
        .replace("{rgate_component}", &gate.on("r"))
}

/// What `/api/item?name=` looks through, and so what every hover card can
/// find. Its arms are `ITEM_KEYS` with a display name and a weight attached —
/// see `item_names_matching`, and `item_sources_agree`,
/// which is what keeps the two lists the same.
pub(super) const ITEM_SEARCH: &str = "SELECT MIN(item) AS name,
        CAST(SUM(n) AS BIGINT) AS weight FROM (
        SELECT base_key, MIN(item) AS item,
        CAST(SUM(looted) AS BIGINT) AS n FROM drops GROUP BY base_key
        UNION ALL
        SELECT base_key, MIN(item), CAST(SUM(bought) AS BIGINT) FROM vendors GROUP BY base_key
        UNION ALL
        SELECT base_key, MIN(item), 0 FROM item_facts GROUP BY base_key
        UNION ALL
        SELECT product_base_key, MIN(product), 0 FROM recipes GROUP BY product_base_key
        UNION ALL
        SELECT base_key, MIN(item), 0 FROM item_ids GROUP BY base_key
        UNION ALL
        SELECT base_key, MIN(product), 0 FROM observed_recipes
               WHERE successes > 0 GROUP BY base_key
        UNION ALL
        -- Weighted by hand-ins, the way a drop is weighted by loots: an item
        -- given over three thousand times is a more likely thing to be
        -- searching for than one given once.
        SELECT base_key, MIN(item), CAST(SUM(handins) AS BIGINT) FROM turnins
               WHERE handins > 0 GROUP BY base_key
        UNION ALL
        -- What recipes are made of. Weight zero: being an ingredient says an
        -- item exists, not that anybody wants to find it, and weighting it by
        -- how many recipes call for it would put Water Flask above every
        -- item it goes into.
        SELECT base_key, MIN(item), 0 FROM recipe_components GROUP BY base_key
        UNION ALL
        -- A book somebody has transcribed. Weight zero for the same reason
        -- the ingredient list carries none: having been read says the item
        -- exists, and the number of pages is a fact about the book rather
        -- than about how likely anybody is to be looking for it.
        SELECT book_key, MIN(title), 0 FROM books
               WHERE EXISTS (SELECT 1 FROM book_pages p
                              WHERE p.book_key = books.book_key)
               GROUP BY book_key
    ) WHERE base_key LIKE $1
    GROUP BY base_key ORDER BY weight DESC, name ASC, base_key LIMIT $2";

/// What `/api/npc?name=` looks through, and so what every creature hover card
/// can find. `NPC_KEYS` with a display name and a weight attached, plus the
/// `Hunter of %` arm that lives outside it — see `npc_page_keys`.
///
/// Kept in step with `NPC_KEYS` by `npc_names_matching_covers_every_page`.
/// This is the item bug again: the search knew two sources and the page knew
/// six, so Animist Kratho had a page, a link from every quest that names him,
/// and no tooltip.
/// Pick the spelling that carries the client's article, where any does.
///
/// A creature is stored once per contributor, and the client writes the
/// article on some lines and not others -- so one contributor's rows say
/// "a ghoul" and another's say "ghoul", for the same creature. `MIN(name)`
/// then decides by alphabet, which is not a judgement about anything: it
/// picks "abhorrent" over "an abhorrent" because `b` sorts below `n`.
///
/// The article is evidence. Seeing it proves the game uses one; not seeing it
/// only proves the line that named this creature happened to omit it. So a
/// spelling that has one wins, which is the same rule the parser's merge
/// applies across two logs.
///
/// Longer than the key is the test, not "different from" it: `Ice boned
/// skeleton` differs from `ice boned skeleton` by a capital, which is
/// sentence position rather than a name, and must not beat a real article.
pub(super) fn spoken(name: &str, key: &str) -> String {
    format!("COALESCE(MIN(CASE WHEN length({name}) > length({key}) THEN {name} END), MIN({name}))")
}

/// Every creature a search can reach, with the name it should be shown
/// under. A function rather than a `const` because the article rule is a
/// `format!`, and the rows it wraps stay separate so the test that walks
/// every creature source can still read them.
pub(super) fn npc_search() -> String {
    format!(
        // The newline after the bracket is load-bearing for a test, which
        // reads table names out of this SQL by looking at the word after
        // `FROM`: on one line it reads `(SELECT` and reports a table called
        // `select`.
        "SELECT {spoken} AS name, CAST(SUM(n) AS BIGINT) AS weight FROM (
         {body})
         WHERE name_key LIKE $1
         GROUP BY name_key ORDER BY weight DESC, name ASC, name_key LIMIT $2",
        spoken = spoken("name", "name_key"),
        body = npc_search_rows(),
    )
}

/// Every source that can name a creature, one row per key each.
///
/// The name each row carries goes through the article rule as well, not only
/// the outer aggregate. A bare column beside a `GROUP BY` is whichever row
/// SQLite reached last, so an inner query that picked `ghoul` left the outer
/// one nothing better to choose — the search listed creatures under a
/// spelling the rest of the site had stopped using.
fn npc_search_rows() -> String {
    format!(
        "SELECT name_key, {c} AS name,
         CAST(SUM(kills) AS BIGINT) AS n FROM creatures GROUP BY name_key
         UNION ALL
         SELECT npc_key, {k}, CAST(SUM(kills) AS BIGINT) FROM kills GROUP BY npc_key
         UNION ALL
         SELECT npc_key, {d}, 0 FROM drops GROUP BY npc_key
         UNION ALL
         SELECT npc_key, {t}, 0 FROM turnins GROUP BY npc_key
         UNION ALL
         SELECT name_key, {m}, 0 FROM markers WHERE {thing} GROUP BY name_key",
        c = spoken("name", "name_key"),
        k = spoken("npc", "npc_key"),
        d = spoken("npc", "npc_key"),
        t = spoken("npc", "npc_key"),
        m = spoken("name", "name_key"),
        thing = marker_names_a_thing(""),
    )
}

/// Every key `zone()` will answer to. The same UNION that function opens
/// with, asked the other way round.
pub(super) const ZONE_KEYS: &str = "SELECT zone_key AS k FROM creatures
                         UNION SELECT zone_key FROM drop_places
                         UNION SELECT lower(zone) FROM vendors
                         UNION SELECT zone_key FROM zone_roster";

/// Which markers name something that could have a creature page.
///
/// Two of the labels a marker can carry are not things standing anywhere.
/// `Zone Line: sro` is a place on a map, and a quest location is the
/// objective's own text — `Find a scroll that details who cursed the
/// forest.` Both belong on the zone's map; neither belongs in the bestiary,
/// and filing them there produces a creature page named after a sentence.
///
/// One function rather than the literal in six queries, which have to agree:
/// the moment one lists a marker the others do not, the site offers a name it
/// cannot open, or draws a link to a page it will not serve. `alias` is the
/// table qualifier the caller needs, `""` where there is none.
pub(super) fn marker_names_a_thing(alias: &str) -> String {
    format!("{alias}kind NOT IN ('zone', 'quest')")
}

/// Whether this marker row is one to draw, or one an editor has replaced.
///
/// A `/loc` is typed by somebody standing next to the thing, so a marker is a
/// body's width out by construction and a few are further — the reading is
/// taken after the hail and the hail happens while you are still walking. An
/// editor may place the creature properly, and where they have, the
/// observations for that creature in that zone are not also drawn: a pin a
/// few feet from the one it corrects is a duplicate, not a correction.
///
/// Per creature per zone rather than per pin. That means a spawn point
/// photographed *after* somebody placed the creature is hidden too, which is
/// the honest cost of the simpler rule — and it is not silent: the editor's
/// page lists every observation the note is standing in front of.
///
/// `alias` is the table qualifier the caller needs, `""` where there is none.
/// The subquery names the table itself, so it works either way.
pub(super) fn marker_is_not_superseded(alias: &str) -> String {
    format!(
        "({alias}contributor = '{who}' OR NOT EXISTS (
             SELECT 1 FROM markers placed
              WHERE placed.contributor = '{who}'
                AND placed.name_key = {alias}name_key
                AND placed.zone_short = {alias}zone_short))",
        who = crate::store::items::OVERLAY_CONTRIBUTOR,
    )
}

/// Every key `creature()` will answer to, less the `Hunter of %` arm, which
/// is a folded expression rather than a column — `npc_page_keys` adds it.
pub(super) fn npc_keys() -> String {
    format!(
        "SELECT npc_key AS k FROM kills
                        UNION SELECT npc_key FROM drops
                        UNION SELECT name_key FROM creatures
                        UNION SELECT npc_key FROM turnins
                        UNION SELECT name_key FROM markers WHERE {thing}",
        thing = marker_names_a_thing(""),
    )
}

/// The item a quest entry names, without the count or the source hint.
///
/// Shared with the page, which has to make the same cut to link the thing —
/// see `views::quest_item`. Two different readings of one string is how a
/// quest ends up wanting an item whose page it cannot reach.
pub fn trim_quest_item(entry: &str) -> &str {
    let t = entry.trim().trim_end_matches(',');
    // A count is a separator with a space before it and digits after.
    let t = match t.rfind(['×', 'x']) {
        Some(at)
            if t[..at].ends_with(' ') && {
                let after = t[at + t[at..].chars().next().map_or(1, char::len_utf8)..].trim();
                !after.is_empty() && after.chars().all(|c| c.is_ascii_digit() || c == ',')
            } =>
        {
            t[..at].trim()
        }
        _ => t,
    };
    // "(rune)", "(7-SotS)" — the Sky chain's note about where a thing is,
    // never part of the name.
    match t.rfind(" (") {
        Some(at) if t.ends_with(')') => t[..at].trim(),
        _ => t,
    }
}

/// [`ZONE_FOLD`] with a column name in it.
pub(super) fn zone_fold(col: &str) -> String {
    ZONE_FOLD.replace("{k}", col)
}

/// Roster groups the site does not show, and the Explorer that names each.
///
/// Guild halls, player housing and the wedding chapels are places the game
/// has and nobody researches. 18 of the roster's 98 zones, every one of them
/// with nothing on file and nothing ever likely to be: they hold no
/// creatures, drop nothing, and a reader looking for Befallen has to scroll
/// past nine interior decorating options to reach it.
///
/// Both halves are named here so the zone list and the achievement list
/// cannot drift apart. The left is the continent as `import-zone-roster.py`
/// files it; the right is the game's own Explorer, which is also the spelling
/// its achievements use.
///
/// This hides roster entries, not evidence. A zone here that somebody
/// actually gathered something in still appears, because it arrives through
/// `creatures` and `drop_places` rather than through the roster — the point is
/// to drop the empty placeholders, not to make real data unreachable.
pub(super) const HIDDEN_ZONE_GROUPS: &[(&str, &str)] = &[
    ("Guild halls", "Guild Locals"),
    ("Housing", "Housing"),
    ("Special events", "Special Events"),
];

/// `continent NOT IN (...)`, for the roster reads that honour the above.
pub(super) fn shown_groups(col: &str) -> String {
    let list = HIDDEN_ZONE_GROUPS
        .iter()
        .map(|(c, _)| format!("'{}'", c.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{col} NOT IN ({list})")
}

/// A Hunter requirement folded to the key the bestiary would file it under.
///
/// The two halves of the game spell the same creature differently and say so
/// plainly: an achievement asks for "a froglok priest" and the bestiary
/// records "froglok priest". Only a leading article is removed, which is the
/// same restraint `ZONE_FOLD` shows — it is a rule the game follows, not a
/// resemblance somebody scored.
///
/// It has to be applied before a requirement is treated as evidence a
/// creature exists. Taking the text as written gives Priest Amiaz one page
/// and "a froglok priest" a second page beside the "froglok priest" that is
/// already there: 32 of the 75 article-form requirements name a creature the
/// site already has, so the naive reading would have split them in two.
/// [`key`] as SQL, for the places a key is computed inside a query.
///
/// There are two implementations of one rule and they have to agree. They
/// drifted the moment `key` learned to fold the backtick and this did not:
/// the Rust side keyed "Kerran Sha`rr" as "kerran sha'rr" while a query
/// folding the same name in SQL still produced "kerran sha`rr", so the
/// creature's own page stopped answering to the address every link to it
/// used. `a_key_is_the_same_rule_in_both_languages` is what holds them
/// together now.
///
/// The doubled quotes are one apostrophe: SQL escapes it by repeating it.
pub(super) fn sql_key(col: &str) -> String {
    format!("replace(lower(trim({col})), '`', '''')")
}

/// A creature name with its leading article off, in SQL.
///
/// The Rust twin is [`creature_key`], and the two disagreeing is a real
/// bug rather than a hypothetical: see
/// `a_creature_key_is_the_same_rule_in_both_languages`, which runs both
/// against SQLite rather than reading them and agreeing they look alike.
pub(super) const CREATURE_FOLD: &str = "CASE \
     WHEN {k} LIKE 'a %'   THEN substr({k}, 3) \
     WHEN {k} LIKE 'an %'  THEN substr({k}, 4) \
     WHEN {k} LIKE 'the %' THEN substr({k}, 5) \
     ELSE {k} END";

/// [`CREATURE_FOLD`] as Rust: a creature's key, with the article off the front.
///
/// The client writes "An undead knight" and the bestiary holds "undead
/// knight" — the parser strips the article when it records one, and
/// `CREATURE_FOLD` strips it again on the way out of an achievement's
/// requirement list. Its own comment says the folded form is "both the name
/// that resolves and the one `/npc/` is keyed on", which was true of every
/// stored key and not of the name a caller hands in.
///
/// So `/npc/An%20undead%20knight` answered 404 while `/npc/undead_knight`
/// answered, and the Darkforge quest — whose giver is written the way the
/// client says it — could not link to the page about its own giver.
pub fn creature_key(name: &str) -> String {
    let k = key(name);
    for article in ["a ", "an ", "the "] {
        if let Some(rest) = k.strip_prefix(article) {
            return rest.to_string();
        }
    }
    k
}

/// The key the loot from an instance's reward chest is filed under
/// (EQLDB-251).
///
/// A chest is looted with an ordinary loot line --- `--You have looted a
/// Rune Etched Bracer +4 from Reward Chest.--` --- so the parser files it as
/// a creature. It is not one: nothing kills it, there is no denominator, and
/// it belongs to finishing a zone at a difficulty, which `drop_places`
/// already records. So the rows stay where they are and the site reads this
/// key as a source of another kind.
///
/// Matched exactly. `a haunted chest` is a real creature in the Plane of
/// Hate with drops of its own, and anything that matched on "chest" would
/// take it too.
pub const REWARD_CHEST_KEY: &str = "reward chest";

/// Whether a drop source is an instance's reward chest rather than a creature.
pub fn is_reward_chest(npc: &str) -> bool {
    creature_key(npc) == REWARD_CHEST_KEY
}

/// [`CREATURE_FOLD`] with a column name in it.
pub(super) fn creature_fold(col: &str) -> String {
    CREATURE_FOLD.replace("{k}", col)
}

/// Compare two names the way a reader reads them, digits as numbers.
///
/// The game numbers its tiers inside the name and nowhere else: `Baking (50)`
/// through `Baking (300)`, `Level 5` through `Level 50`. Sorted as text those
/// come out `(100), (150), (200), (250), (300), (50)` and `Level 10 ... Level
/// 5, Level 50`, because "5" is above "1" at the first character and the
/// length never gets a say.
///
/// Comparing each run of digits as a number puts them in the order the game
/// awards them. Runs of non-digits still compare as text, so this only ever
/// differs from a plain comparison where a number is involved.
///
/// Leading zeros: "05" and "5" are the same number and tie, and the text
/// comparison that follows settles it, so the order stays total and stable.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while it.peek().is_some_and(|c| c.is_ascii_digit()) {
                        n.push(it.next().unwrap());
                    }
                    // A tier is small; anything that overflows a u128 is not
                    // a number the game is counting with, and falls back to
                    // its text so the comparison stays defined.
                    n.trim_start_matches('0').parse::<u128>().ok()
                };
                match (take(&mut x), take(&mut y)) {
                    (Some(m), Some(n)) if m != n => return m.cmp(&n),
                    (Some(_), Some(_)) => {}
                    (m, n) => return m.is_some().cmp(&n.is_some()),
                }
            }
            (Some(c), Some(d)) => {
                let (lc, ld) = (c.to_ascii_lowercase(), d.to_ascii_lowercase());
                if lc != ld {
                    return lc.cmp(&ld);
                }
                x.next();
                y.next();
            }
        }
    }
}

/// The `AND ruleset = ...` a query needs, or nothing at all.
///
/// Existence is global; evidence is not. Whether an item exists, what it is
/// called and which spell it casts are facts about the game, and asking them
/// per server would hide an item from anyone who picked the wrong one. How
/// often it drops, and from what, is a fact about a ruleset — on Mischief the
/// loot tables are shuffled, so a sighting there is evidence about that
/// ruleset and not about a standard server, and must not be summed with one.
///
/// Only the evidence queries take this. The split is deliberate and is the
/// reason this is not applied blanket-fashion to all 29 places `drops` is
/// read.
pub(super) fn ruleset_filter(alias: &str, ruleset: Option<&str>) -> String {
    match ruleset {
        Some(r) if !r.is_empty() => format!(" AND {alias}ruleset = '{}'", r.replace('\'', "")),
        _ => String::new(),
    }
}

/// Drop a wiki title's disambiguator.
///
/// MediaWiki cannot hold two pages of one name, so where a spell shares its
/// name with a zone or an item the spell's page becomes `Boneshear (Spell)`.
/// The parenthesis is the wiki's filing system and not part of what the
/// client calls the spell.
pub(super) fn strip_disambiguator(title: &str) -> &str {
    let t = title.trim();
    let Some(open) = t.rfind(" (") else { return t };
    if !t.ends_with(')') {
        return t;
    }
    let inside = t[open + 2..t.len() - 1].to_lowercase();
    if matches!(inside.as_str(), "spell" | "song" | "disc" | "discipline") {
        t[..open].trim_end()
    } else {
        t
    }
}

/// Case-folded lookup key. Stored beside the display text rather than
/// computed in a query, so an index can be used and every reader agrees on
/// what "the same item" means.
pub fn key(s: &str) -> String {
    // The backtick folds into the ordinary apostrophe.
    //
    // The game writes both and is not consistent between items: one inventory
    // dump holds `Barbarian Spiritist`s Hammer +1` and `Brell's Girdle +5`
    // side by side. Those are the client's own spellings and the *display*
    // name keeps whichever one it wrote — see the export, which settles that
    // from the log for exactly this reason.
    //
    // But a key is for folding, and a transcriber reading a screenshot
    // reasonably types the ordinary apostrophe for both. Without this, that
    // reading gets its own key and one item becomes two: a page with stats
    // and no source, beside a page with a source and no stats. 41 item names
    // carry a backtick, and none of them has an apostrophe twin, so nothing
    // merges here that was not already one item.
    s.trim().to_lowercase().replace('`', "'")
}

/// `$start, $start+1, ...` — an `IN (...)` list of `n` placeholders.
///
/// A list whose length is not known until the call cannot be written into
/// the SQL, so the holes are built and the arguments bound after whatever
/// the query already binds. `start` is therefore how many parameters come
/// before it, plus one.
///
/// It was `"?"` repeated, which SQLite numbers for itself and PostgreSQL
/// does not accept at all. Numbering them here is what lets the same string
/// go to either database — and it is checked rather than assumed, because a
/// query that binds `$1` and `$2` and then starts its holes at `$1` is
/// accepted by SQLite as a *reuse* of them: no error, and every row filtered
/// on the wrong value.
pub(super) fn holes(start: usize, n: usize) -> String {
    debug_assert!(start >= 1, "parameters are numbered from 1");
    (start..start + n)
        .map(|i| format!("${i}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The highest grade EverQuest Legends puts on an item.
pub const MAX_VARIANT_TIER: u8 = 10;

/// Whether this site's game grades its items at all.
///
/// Legends does: an item runs from base through +1 to +10, and the whole
/// base-name model exists to keep those eleven copies on one page. Classic
/// EverQuest has no such thing, so anything that projects a grade — the
/// slider most of all — would be applying Legends' rule to a game without it
/// and putting a confident set of invented numbers under an EverQuest weapon.
///
/// It took a game and now takes nothing, because the site holds one. Kept as
/// a function rather than inlined as `true`: it is the one place that states
/// *why* the slider is allowed to exist, and a reader who finds a bare `true`
/// at every call site has to reconstruct that from nothing.
pub fn has_grades() -> bool {
    matches!(
        crate::bundle::SITE_GAME,
        eqlparser_core::game::Game::EverQuestLegends
    )
}

/// Split an EverQuest Legends item name into its base item and its grade.
///
/// Legends grades gear from base up through `+1` to `+10`. A *Fine Steel
/// Dagger +2* is not a different item from a *Fine Steel Dagger*; it is the
/// same item with better numbers, and filing the eleven grades as eleven
/// unrelated items scatters one item's drop record across eleven pages that
/// each look thinly attested.
///
/// The parse is deliberately narrow — a trailing space, a plus, and one or two
/// digits in range — because the alternative is mangling an item whose name
/// simply ends in a number. Anything that does not match is a base item with
/// grade zero, which is also the right answer for every classic EverQuest
/// item, none of which are graded.
pub fn split_variant(name: &str) -> (String, u8) {
    let t = name.trim();
    if let Some(idx) = t.rfind(" +") {
        let (head, tail) = t.split_at(idx);
        let digits = &tail[2..];
        let head = head.trim_end();
        if !head.is_empty()
            && !digits.is_empty()
            && digits.len() <= 2
            && digits.chars().all(|c| c.is_ascii_digit())
        {
            if let Ok(n) = digits.parse::<u8>() {
                if (1..=MAX_VARIANT_TIER).contains(&n) {
                    return (head.to_string(), n);
                }
            }
        }
    }
    (t.to_string(), 0)
}

/// The lookup key an item and all its grades share.
pub fn base_key(name: &str) -> String {
    key(&split_variant(name).0)
}

/// Fold faction hits onto the *place* they happened in.
///
/// The log writes a zone string that carries three facts at once, and the
/// importer records it verbatim so a row can be traced back to the line that
/// produced it. But "Befallen", "Befallen 1 (Awakened)" and "Befallen 4
/// (Refined)" are one dungeon at three difficulties, and a faction table is a
/// property of the dungeon: splitting them files one creature's kills under
/// three headings, each with a fraction of the count, and invents a
/// distinction the game does not make. Solo and group instances of a place
/// fold in for the same reason.
///
/// What must *not* fold is two places that share a creature name. An orc
/// centurion in Clan Crushbone moves four Faydwer factions; one in West
/// Commonlands moves five Freeport factions, and the two tables have nothing
/// in common. That is the distinction the zone key exists to keep, and
/// [`Zone::parse`](eqlparser_core::zone::Zone::parse) — the one implementation
/// of the rule, shared with every other zone-aware page — is what tells the
/// two cases apart.
///
/// Merging happens here rather than in the SQL because the primary key would
/// otherwise resolve the collision by `REPLACE`: three tiers would land on one
/// row and the last one written would silently discard the other two's kills.
pub(super) fn merge_faction(
    hits: &[crate::bundle::FactionHit],
) -> BTreeMap<FactionKey, FactionHit> {
    let mut out: BTreeMap<FactionKey, FactionHit> = BTreeMap::new();
    for h in hits {
        // An empty zone means the burst was attributed before any zone line
        // was seen. It stays empty rather than being guessed at, and groups
        // with the other unplaced kills.
        let place = if h.zone.trim().is_empty() {
            String::new()
        } else {
            eqlparser_core::zone::Zone::parse(&h.zone).name
        };
        let k = (key(&h.creature), key(&place), key(&h.faction));
        let e = out.entry(k).or_insert_with(|| FactionHit {
            zone: place,
            adjustments: Vec::new(),
            kills: 0,
            ..h.clone()
        });
        e.kills += h.kills;
        // Amounts stay distinct, and their counts add. A creature awarding 5
        // in one tier and 8 in another awards both; averaging would report a
        // number nobody was ever given.
        for a in &h.adjustments {
            match e.adjustments.iter_mut().find(|x| x.amount == a.amount) {
                Some(x) => x.times += a.times,
                None => e.adjustments.push(a.clone()),
            }
        }
        e.adjustments.sort_by_key(|a| a.amount);
    }
    out
}

/// contributor-independent identity of a merged faction row.
pub(super) type FactionKey = (String, String, String);

/// The item an exaltation was made from.
///
/// "Golem Metal Wand (Exaltation)" is the augment form of Golem Metal Wand,
/// and the effect it grants is that wand's. Dropping the suffix is what lets
/// a socket link to the item the effect actually belongs to.
pub fn exaltation_source_key(name: &str) -> String {
    let n = name.trim();
    let stem = n.strip_suffix("(Exaltation)").unwrap_or(n).trim();
    base_key(stem)
}

/// eqldb's own id for an item, derived from its name.
///
/// # Why not the game's id
///
/// The game has one, and `item_ids` holds 380 of them — learned from
/// inventory dumps, which is the only place the client ever writes one down.
/// There are 817 items with a drop on file, so keying the API on the game's
/// id would leave more than half of them unaddressable, and the half is not
/// fixed: it grows only when somebody happens to be holding the item while
/// dumping their inventory. An endpoint that can serve an item today and not
/// tomorrow depending on who logged in is not an endpoint anybody can pin to.
///
/// # Why not a row number
///
/// Because the site is rebuilt from bundles. Ingest deletes a contributor's
/// rows and writes them again, and a database can be thrown away and
/// reassembled from the bundles on file — that is a property this project
/// deliberately keeps. A surrogate key would be a different number after
/// every rebuild, and every link anybody had saved would point somewhere else
/// or nowhere.
///
/// # So: the name, hashed
///
/// Derived from the *base* key, so every grade of an item shares one id, the
/// same way they share one page. It is stable across rebuilds, identical on
/// two machines holding the same item, and needs nothing stored. The same
/// reasoning [`recipe_id`] already follows.
///
/// The cost, stated plainly: **an item renamed by a patch gets a new id.**
/// That is the trade for needing no state, and it is the better half of it —
/// a rename is rare, visible, and leaves the old id resolving to nothing
/// rather than silently to the wrong item.
pub fn item_id(name: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"eqldb-item-v1\0");
    h.update(base_key(name).as_bytes());
    crate::hex(&h.finalize())[..16].to_string()
}

/// The same, for a creature.
///
/// Creatures have no game id at all — nothing in a log carries one — so there
/// was never a choice to make here. Derived from the canonical name, which is
/// what every other creature lookup already keys on.
pub fn npc_id(name: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"eqldb-npc-v1\0");
    h.update(key(eqlparser_core::drops::canonical_npc(name)).as_bytes());
    crate::hex(&h.finalize())[..16].to_string()
}

/// A recipe's identity is its content.
///
/// Recipes arrive without ids — the recipe book is a list, and two
/// contributors who both know how to make a bandage should land on the same
/// row rather than two. Hashing the fields that make a recipe what it is
/// gives that for free, and means an edited recipe becomes a new row instead
/// of silently rewriting history under the old one.
pub fn recipe_id(r: &Recipe) -> String {
    let mut h = Sha256::new();
    h.update(r.game.slug().as_bytes());
    h.update([0]);
    h.update(key(&r.skill).as_bytes());
    h.update([0]);
    h.update(key(&r.product).as_bytes());
    h.update([0]);
    h.update(format!("{:?}|{:?}", r.yields, r.trivial).as_bytes());
    h.update([0]);
    let mut containers: Vec<String> = r.containers.iter().map(|c| key(c)).collect();
    containers.sort();
    h.update(containers.join(",").as_bytes());
    h.update([0]);
    match &r.components {
        // An absent component list is not an empty one: it means the inputs
        // were never recorded. The two must not hash alike, or a recipe we
        // know nothing about would merge with one we know takes nothing.
        None => h.update(b"components:unknown"),
        Some(cs) => {
            let mut cs: Vec<String> = cs
                .iter()
                .map(|c| format!("{}x{}", key(&c.item), c.qty))
                .collect();
            cs.sort();
            h.update(format!("components:{}", cs.join(",")).as_bytes());
        }
    }
    crate::hex(&h.finalize())[..16].to_string()
}

/// Two items the game gives one name, told apart by what drops them.
///
/// The site files an item under its name, because 1,368 of 2,849 items have
/// no game id on record and keying on one would leave them homeless. That is
/// right almost everywhere and wrong where the game reuses a name.
///
/// `Bixie Stinger` is two items — ids 14029 and 20994 — and one page showed
/// both their drop tables together. What *is* knowable is which creature
/// dropped which: `Bazzt Zzzt` is in The Plane of Sky and the bixies are in
/// East Commonlands and Misty Thicket. So the drops can be split even though
/// the items cannot be identified.
///
/// # What this does not do
///
/// It renames a **drop**, and only a drop.
///
/// This used to say a tooltip reading could not be placed either — that a
/// screenshot does not record where the item was found, so assigning one to a
/// half would invent the fact the split exists because we lack. **That was
/// wrong, and SCREEN_SHOT_PROCESSOR disproved it.** The screenshot's own
/// capture time joins it to the log:
///
/// ```text
/// 15:25:10  --You have looted a Bixie Stinger +1 from Bazzt Zzzt's corpse.--
/// 16:20:43  You have entered The Plane of Sky.
/// 16:25:46  EQ001484 captured
/// 16:27:02  You offered 1 Bixie Stinger +1 to Thalik Silenthand.
/// ```
///
/// Five minutes after zoning in, handed in two minutes later — which is also
/// why it exists on file at +1 and nowhere else. The plain one is placed the
/// same way and not by elimination: EQ000182 was captured fifteen seconds
/// after `You have slain a bixie!`, with a Stone Hive Bixies faction hit.
///
/// The join is real, it is just not automated here — it needs the archive's
/// capture-time index against the log. A reading states its half in
/// [`crate::bundle::ItemFacts::split_as`], which is the transcriber passing
/// on what that comparison told them.
///
/// **The two game ids are still unplaced.** 14029 holds grade 0 and 20994
/// holds grade 1, and this weapon is on file at +1 only, which pairs them —
/// but that rests on the grades lining up rather than on anything recording
/// which creature dropped which, so it is a caveated inference living in
/// SCREENSHOT_PROCESSING's `disambiguate.json` and not asserted here. A dump
/// taken while holding one, in a session whose log shows the loot, would
/// settle it outright.
///
/// # The second one, and why it was worse than the first
///
/// `Illegible Scroll` is ids 12719 and 13225, and unlike the bixies it was
/// actively producing a **fabricated item**. `item_facts` is keyed on
/// `(contributor, base_key, tier)` and both scrolls are tier 0, so the two
/// readings did not sit side by side — they merged, and the surviving row
/// took `TINY` from one and "absolutely nothing" from the other. It described
/// neither scroll. That only began when the second reading arrived; with one
/// reading on file the row was simply the Mistmoore scroll and correct.
///
/// The evidence here is stronger than the bixies', because the item names its
/// own creature:
///
/// ```text
/// dark librarian, dark ass`t librarian   The Castle of Mistmoore   11 loots
///     TINY   · no Value line       · lore "Scroll of Vok Na Zov V" · id 12719 · icon 860
/// orc oracle                             East Commonlands          17 loots
///     SMALL  · "absolutely nothing" · lore "Oracle Scroll"         · id 13225 · icon 863
/// ```
///
/// An `orc oracle` drops the one whose lore tab reads `Oracle Scroll`. That
/// is a creature deciding which item it is, which is exactly what a split
/// resolves — and both ids are placed here rather than left caveated, because
/// the loot filter states an icon per id and the two icons differ.
///
/// **That last part is the sharp edge.** The bixies share sprite 1123, so
/// keying an icon on the bare name still landed on the right picture. These
/// do not: 860 against 863. Before this split the merged item wore 860, so
/// the Oracle scroll was not iconless — it was showing the Mistmoore scroll's
/// picture. An icon row carries a name and nothing else, so the Oracle half
/// reaches an icon only from a row named with `into` spelled exactly.
///
/// Two names in 1,481 need this. A tenth would be an asset.
pub const ITEM_SPLITS: &[Split] = &[
    Split {
        name: "Bixie Stinger",
        into: "Bixie Stinger (Sky)",
        creatures: &["Bazzt Zzzt"],
        quests: &["Rogue Test of Deception"],
    },
    Split {
        name: "Illegible Scroll",
        into: "Illegible Scroll (Oracle)",
        creatures: &["orc oracle"],
        quests: &[],
    },
];

/// Spell scrolls the game sells under one name as several items (EQLDB-74).
///
/// Every `Spell:` name the id registry holds with more than one item id.
/// Their windows tell the copies apart by the `Level Needed` line, which
/// belongs to the scroll and not to the viewer: a merchant's Spell: Bounce
/// printed `WIZ(44)` to a viewer holding the `ENC(43)` scroll, and Spell:
/// Gravity Flux has one reading for `WIZ(43) ENC(36)` and another for
/// `WIZ(43)` alone.
///
/// Before this the second reading shared the first one's key and replaced
/// it, so the page showed one class's scroll as the whole item.
pub const SCROLL_SPLITS: &[&str] = &[
    "Spell: Animate Dead",
    "Spell: Bind Affinity",
    "Spell: Bounce",
    "Spell: Breath of the Dead",
    "Spell: Cancel Magic",
    "Spell: Gate",
    "Spell: Gravity Flux",
    "Spell: Grim Aura",
    "Spell: Immobilize",
    "Spell: Instill",
    "Spell: Invoke Fear",
    "Spell: Leering Corpse",
    "Spell: Nullify Magic",
    "Spell: Reclaim Energy",
    "Spell: Restless Bones",
    "Spell: Shadow Sight",
    "Spell: Siphon Strength",
    "Spell: Summon Dead",
    "Spell: Wave of Enfeeblement",
    "Spell: Word of Souls",
];

/// The page a scroll reading belongs on, when it is one class's copy of a
/// scroll in [`SCROLL_SPLITS`]: `Spell: Bounce (WIZ)` for a window reading
/// `WIZ(44)`.
///
/// Only a single class splits. A window listing several classes is the
/// shared scroll and stays on the plain name, which is also where the log's
/// drops and merchants are, since a log line does not say which copy it was.
pub fn scroll_class_name(item: &str, level_needed: &str) -> Option<String> {
    let name = SCROLL_SPLITS
        .iter()
        .find(|s| s.eq_ignore_ascii_case(item.trim()))?;
    let mut tokens = level_needed.split_whitespace();
    let only = tokens.next()?;
    if tokens.next().is_some() {
        return None;
    }
    let (class, rest) = only.split_once('(')?;
    let level = rest.strip_suffix(')')?;
    if class.len() != 3
        || !class.chars().all(|c| c.is_ascii_uppercase())
        || level.is_empty()
        || !level.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!("{name} ({class})"))
}

/// The class copies of a split scroll that have pages, and the plain name
/// when given one of them, so each page can link the others.
pub fn scroll_base_name(name: &str) -> Option<&'static str> {
    let (head, tail) = name.trim().rsplit_once(" (")?;
    let class = tail.strip_suffix(')')?;
    if class.len() != 3 || !class.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    SCROLL_SPLITS
        .iter()
        .find(|s| s.eq_ignore_ascii_case(head))
        .copied()
}

/// The key an item's icon is filed under.
///
/// Its own base key, except for a class copy of a split scroll, which wears
/// its scroll's: an icon row names the item and nothing else, so no icon
/// row can name a copy, and every one of the 446 spell scrolls on file on
/// 18 Nov 2026 wore the same sprite, 504.
pub fn icon_key(name: &str) -> String {
    let base = split_variant(name).0;
    match scroll_base_name(&base) {
        Some(scroll) => base_key(scroll),
        None => base_key(&base),
    }
}

/// [`icon_key`] as SQL, over a column already holding a base key.
pub fn icon_key_sql(col: &str) -> String {
    let scrolls: Vec<String> = SCROLL_SPLITS
        .iter()
        .map(|s| format!("'{}'", base_key(s)))
        .collect();
    format!(
        "(CASE WHEN {col} LIKE '% (___)' AND split_part({col}, ' (', 1) IN ({})
               THEN split_part({col}, ' (', 1) ELSE {col} END)",
        scrolls.join(", ")
    )
}

/// The name and key a tooltip reading is filed under.
///
/// A reading naming a known split in `split_as` keeps the client's spelling
/// and moves only its key; a one-class copy of a split scroll is renamed to
/// [`scroll_class_name`]'s name, since nothing else ever writes that name and
/// the page takes its title from the reading. Shared by the write and by
/// [`crate::store::Store::retract_item_reading`], so a retraction finds the
/// row the write laid down.
pub fn filed_reading(
    f: &crate::bundle::ItemFacts,
) -> (std::borrow::Cow<'_, crate::bundle::ItemFacts>, String) {
    if split_twin(&f.split_as).is_some() {
        return (std::borrow::Cow::Borrowed(f), base_key(&f.split_as));
    }
    match scroll_class_name(&f.item, &f.level_needed) {
        Some(item) => {
            let bk = base_key(&item);
            (
                std::borrow::Cow::Owned(crate::bundle::ItemFacts { item, ..f.clone() }),
                bk,
            )
        }
        None => (std::borrow::Cow::Borrowed(f), base_key(&f.item)),
    }
}

/// One name the game gives two items, and the evidence that tells them apart.
pub struct Split {
    pub name: &'static str,
    pub into: &'static str,
    /// Creatures that drop the second one. A drop from any of these is it.
    pub creatures: &'static [&'static str],
    /// Quests that want the second one.
    ///
    /// The same question a creature answers, asked of a hand-in rather than a
    /// kill. `Rogue Test of Deception` is given by Thalik Silenthand in The
    /// Plane of Sky, and the log has the Sky one going to him by name:
    /// `You offered 1 Bixie Stinger +1 to Thalik Silenthand`. A quest in Sky
    /// wanting a Bixie Stinger wants the one that drops in Sky.
    pub quests: &'static [&'static str],
}

/// The name a drop should carry, given what dropped it.
pub fn split_name(item: &str, npc: &str) -> String {
    for s in ITEM_SPLITS {
        if item.eq_ignore_ascii_case(s.name)
            && s.creatures.iter().any(|c| c.eq_ignore_ascii_case(npc))
        {
            return s.into.to_string();
        }
    }
    item.to_string()
}

/// The name a quest's item should carry, given which quest wants it.
pub fn split_quest_item(item: &str, quest: &str) -> String {
    for s in ITEM_SPLITS {
        if item.eq_ignore_ascii_case(s.name)
            && s.quests.iter().any(|q| q.eq_ignore_ascii_case(quest))
        {
            return s.into.to_string();
        }
    }
    item.to_string()
}

/// The other half of a split pair, if this name is one of them.
///
/// Answers in both directions: given `Bixie Stinger` it names the Sky one,
/// and given `Bixie Stinger (Sky)` it names the original. The item page uses
/// it to link the two, because a reader who lands on one has no way of
/// knowing the other exists.
pub fn split_twin(name: &str) -> Option<&'static str> {
    for s in ITEM_SPLITS {
        if name.eq_ignore_ascii_case(s.name) {
            return Some(s.into);
        }
        if name.eq_ignore_ascii_case(s.into) {
            return Some(s.name);
        }
    }
    None
}
