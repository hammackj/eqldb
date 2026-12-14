//! Items: the list, the page, and what an item is at all.
//!
//! "What is an item" is `ITEM_KEYS` in `super::keys` and nothing
//! narrower. Six tables can each be the only evidence one exists — a
//! drop, a vendor listing, a recipe, a tooltip somebody photographed,
//! an inventory id, a successful combine — and every count of items on
//! the site has to ask the same one, or the front page links to a list
//! whose own heading contradicts it.
//!
//! Grades are not separate items. `base_key` folds the `+4` before
//! anything here sees it, so Fangol and Fangol +10 are one page and
//! one row in every list.

use super::*;
mod wanted;
pub use wanted::*;
mod class_armor;
pub use class_armor::*;
mod tags;
pub use tags::*;
mod raids;
pub use raids::*;
mod focus_items;
pub use focus_items::*;
mod overlay;
pub use overlay::*;
mod recipes;
pub use recipes::*;
mod best_in_slot;
pub use best_in_slot::*;

/// The tooltip numbers that live in their own `item_facts` column rather than
/// as a row in `item_facts_stats`, and so were invisible to a filter that only
/// knew how to look in that table.
///
/// The label is what a reader picks and the column is what the query uses.
/// Both halves are literals here, which is the point: a caller's word is only
/// ever *matched* against a label, never spliced, so the column reaching the
/// SQL cannot be anything but one of these four.
///
/// Ratio and Weight are fractional — a ratio runs 0.05 to 1.66 — so the figure
/// a filter carries is a float. Damage and Delay happen to be whole numbers
/// and are compared as floats anyway rather than having two code paths for
/// one question.
/// What a filter may name: classes, stat and tooltip-number labels, slots,
/// and weapon skills, in that order.
///
/// A named tuple rather than four bare `Vec<String>`s at every call site —
/// four lists of the same type in a row is a signature nobody can read twice
/// the same way.
pub type FilterVocabulary = (Vec<String>, Vec<String>, Vec<String>, Vec<String>);

pub const NUMERIC_FIELDS: &[(&str, &str)] = &[
    ("Damage", "base_dmg"),
    ("Delay", "delay"),
    // Base damage over delay. The one weapon figure with no observer in it —
    // see the damage-bonus work — which is what makes it the right thing to
    // sort a weapon search by.
    ("Ratio", "ratio"),
    ("Weight", "weight"),
];

/// How a list is ordered, and which figure that needs fetched.
///
/// One thing rather than two arguments, because they are one decision: the
/// `ORDER BY` mentions the `figure` column only when a figure was asked for,
/// and fetching a figure nothing orders by would put an unexplained number on
/// the page.
pub(super) struct Ordering<'a> {
    pub sql: &'static str,
    pub figure: Option<&'a str>,
    /// The figures to fetch for display, in the order the table shows them.
    ///
    /// Separate from `figure`, which is what the rows are *ordered* by. The
    /// two are usually different: a weapon search shows Damage, Delay and
    /// Ratio whatever it happens to be sorted on, and sorting by Strength
    /// does not make Strength one of a weapon's columns.
    pub columns: &'a [String],
}

/// One numeric filter: a field, which way to compare, and the figure.
///
/// `at_most` rather than a minimum everywhere, because half of these read the
/// wrong way round otherwise. Nobody wants a delay of *at least* 40 or a
/// weight of *at least* 10 — the good weapon is the fast one and the good bag
/// is the light one — and a filter that can only say "at least" cannot ask
/// either question.
#[derive(Debug, Clone, PartialEq)]
pub struct StatFilter {
    pub name: String,
    pub at_most: bool,
    pub value: f64,
}

impl Store {
    /// Take back the `item_facts` row a reading laid down, if it still is
    /// that reading's (EQLDB-269).
    ///
    /// For a published reading corrected to another item's name: its facts
    /// were filed under the old name and would stay on that page. Only the
    /// row this reading wrote is removed -- same contributor, same item
    /// spelling, same evidence -- so a row a bundle or a later reading has
    /// since written over is left alone. Returns how many rows went.
    pub fn retract_item_reading(
        &mut self,
        f: &crate::bundle::ItemFacts,
        who: &str,
    ) -> Result<usize> {
        let (f, bk) = crate::store::filed_reading(f);
        Ok(self.conn.execute(
            "DELETE FROM item_facts
              WHERE base_key = $1 AND tier = $2 AND contributor = $3
                AND item = $4 AND evidence = $5",
            &params![bk, f.tier, who.trim(), f.item.clone(), f.evidence.clone()],
        )?)
    }

    /// Everything the site knows about one item.
    ///
    /// Returns `None` only when no table mentions it at all — an item that is
    /// solely a recipe component still has a page, because "what is this for"
    /// is a real question.
    /// Everything known about one item, all of its grades together.
    ///
    /// The lookup key is the *base* name, so `Fine Steel Dagger +2` and
    /// `Fine Steel Dagger` reach the same page — they are the same item, and
    /// splitting them would leave eleven thinly-attested pages where there is
    /// one well-attested item. Which grade a given sighting was stays on the
    /// row, since that is real information and the page shows it.
    pub fn item(&self, name: &str, ruleset: Option<&str>) -> Result<Option<ItemPage>> {
        let rs = ruleset_filter("d.", ruleset);
        let k = base_key(name);

        // Display name: the base spelling as the data actually wrote it,
        // preferring a row that is itself ungraded so the title does not
        // inherit a "+2" that belongs to one sighting.
        // Gated on the recipe arms, and only those. See `keys::ITEM_DISPLAY`,
        // which is where this query lives -- beside `ITEM_KEYS` and
        // `ITEM_SEARCH`, which it has to name the same sources as, and which
        // `item_sources_agree` checks it does.
        let rgate = self.recipe_gate();
        let display: Option<String> = self
            .conn
            .query_row(
                &crate::store::keys::item_display(&rgate),
                &params![k],
                |r| r.get(0),
            )
            .optional()?;
        let Some(display) = display else {
            return Ok(None);
        };
        // Whatever spelling won, the page is titled with the base item.
        let display = split_variant(&display).0;

        // Grouped by creature *and* grade: one creature commonly drops several
        // grades, and collapsing them would hide which.
        let mut stmt = self.conn.prepare(
            // MIN for the same reason the search arms take one: the group
            // is a creature key and a tier, and which of the key's spellings
            // is shown was the engine's choice.
            &format!(
                "SELECT MIN(d.npc),
                    string_agg(d.zones, '|'),
                    CAST(SUM(d.looted) AS BIGINT),
                    CAST(SUM(d.quantity) AS BIGINT),
                    MIN(d.first_seen),
                    MAX(d.last_seen),
                    COUNT(DISTINCT d.contributor),
                    (SELECT COALESCE(CAST(SUM(k.kills) AS BIGINT), 0) FROM kills k
                      WHERE k.npc_key = d.npc_key),
                    d.tier
             FROM drops d
             WHERE d.base_key = $1{rs}
             GROUP BY d.npc_key, d.tier
             ORDER BY d.tier ASC, SUM(d.looted) DESC, d.npc_key"
            ),
        )?;
        let sources = stmt
            .query_map(&params![k], |r| {
                let zones: Option<String> = r.get(1)?;
                Ok(DropSource {
                    npc: r.get(0)?,
                    zones: split_zones(zones.as_deref().unwrap_or_default()),
                    looted: r.get::<_, i64>(2)? as u64,
                    quantity: r.get::<_, i64>(3)? as u64,
                    first_seen: r.get(4)?,
                    last_seen: r.get(5)?,
                    contributors: r.get::<_, i64>(6)? as u64,
                    kills: r.get::<_, i64>(7)? as u64,
                    tier: r.get(8)?,
                    places: Vec::new(),
                    unplaced: 0,
                    unplaced_zones: Vec::new(),
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Where each of those loots happened, with the kills for the same
        // place beside it. Asked per source rather than joined into the query
        // above: that groups by creature and grade, and a place breakdown is
        // one row per place, so joining would multiply the loot counts by
        // their places and need summing back out.
        //
        // The kills come from `creatures`, which is keyed on zone, mode and
        // difficulty — the same reading `Zone::parse` gives the drop side, so
        // the two halves of a rate are grouped alike. That agreement is the
        // reason the split is worth anything.
        let mut sources = sources;
        let mut by_place = self.conn.prepare(
            "SELECT MIN(p.zone), p.mode, p.difficulty, CAST(SUM(p.looted) AS BIGINT),
                    CAST(SUM(p.quantity) AS BIGINT),
                    -- `$1` rather than `p.npc_key`: the WHERE below pins
                    -- the creature to one key, so the two are the same value
                    -- -- but `npc_key` is not in the GROUP BY, and a database
                    -- that checks this cannot know the WHERE made it
                    -- constant. Naming the parameter says it outright.
                    (SELECT COALESCE(CAST(SUM(c.kills) AS BIGINT), 0) FROM creatures c
                      WHERE c.name_key = $1 AND c.zone_key = p.zone_key
                        AND c.mode = p.mode AND c.difficulty = p.difficulty)
               FROM drop_places p
              WHERE p.base_key = $2 AND p.npc_key = $1
              GROUP BY p.zone_key, p.mode, p.difficulty
              ORDER BY SUM(p.looted) DESC, MIN(p.zone), p.zone_key, p.mode, p.difficulty",
        )?;
        // What the places do not cover, and where it is known to have been
        // anyway. A row written before drops carried a place still names its
        // zone; only the instance is missing, and the two are different
        // absences.
        // The rows, added up here rather than by the database.
        //
        // It was `SUM(...)` beside `group_concat(d.zones, '|')`, and
        // group_concat is SQLite's -- PostgreSQL spells it `string_agg`. The
        // join was undone by `split_zones` on the next line anyway, so the
        // string was built only to be taken apart: asking for the rows skips
        // both halves of that and needs no aggregate at all.
        let mut leftover = self.conn.prepare(
            "SELECT d.looted, d.zones
               FROM drops d
              WHERE d.base_key = $1 AND d.npc_key = $2 AND d.tier = $3
                AND NOT EXISTS (SELECT 1 FROM drop_places p
                                 WHERE p.contributor = d.contributor
                                   AND p.item_key = d.item_key
                                   AND p.npc_key = d.npc_key)",
        )?;
        for src in &mut sources {
            let rows = leftover
                .query_map(&params![k, key(&src.npc), src.tier], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            src.unplaced = rows.iter().map(|(n, _)| (*n).max(0) as u64).sum();
            src.unplaced_zones = split_zones(
                &rows
                    .iter()
                    .map(|(_, z)| z.as_str())
                    .collect::<Vec<_>>()
                    .join("|"),
            );
            src.places = by_place
                .query_map(&params![key(&src.npc), k], |r| {
                    Ok(DropPlaceView {
                        zone: r.get(0)?,
                        mode: r.get(1)?,
                        difficulty: r.get(2)?,
                        looted: r.get::<_, i64>(3)?.max(0) as u64,
                        quantity: r.get::<_, i64>(4)?.max(0) as u64,
                        kills: r.get::<_, i64>(5)?.max(0) as u64,
                    })
                })?
                .collect::<db::Result<Vec<_>>>()?;
        }

        let mut stmt = self.conn.prepare(
            // Grouped by the zone as well as the merchant, and the price
            // taken as a MIN rather than left bare.
            //
            // Both for the same reason. A merchant's rows differ in two ways
            // that are not the merchant's: the client writes the instance
            // into the zone -- `East Freeport 1 (Awakened)` beside `East
            // Freeport` -- and the price a vendor quotes moves with the
            // buyer's charisma and faction. Grouping by merchant alone left
            // both columns unattached to any one row, so the page could show
            // one instance's name beside another's price: a row nobody ever
            // saw. Grouping by zone keeps every row a real observation, and
            // MIN then means the best price anybody has been quoted there,
            // which is a statement rather than an accident of storage.
            //
            // `merchant_key` is `key()` and keeps any article, so a merchant
            // has one spelling per key and MIN over it is exact -- unlike
            // `npc_key`, which folds articles and needs `spoken`.
            "SELECT MIN(merchant), zone, MIN(unit_copper), CAST(SUM(bought) AS BIGINT),
                    MAX(last_bought), tier, COALESCE(CAST(SUM(quoted) AS BIGINT), 0)
             FROM vendors WHERE base_key = $1
             GROUP BY merchant_key, tier, zone
             ORDER BY tier ASC, MIN(unit_copper) ASC, MIN(merchant) ASC, zone ASC, merchant_key",
        )?;
        let vendors = stmt
            .query_map(&params![k], |r| {
                Ok(VendorPrice {
                    merchant: r.get(0)?,
                    zone: r.get(1)?,
                    unit_copper: r.get::<_, i64>(2)? as u64,
                    bought: r.get::<_, i64>(3)? as u64,
                    last_bought: r.get(4)?,
                    tier: r.get(5)?,
                    quoted: r.get::<_, i64>(6)? as u64,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Every grade this item is known at, from any source. Drops and
        // vendors are not the whole story now that tooltips are read: an item
        // can be looted at +1 and photographed at +3, and a list built from
        // sightings alone contradicts the stat blocks printed beside it.
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT tier FROM item_facts WHERE base_key = $1")?;
        let photographed = stmt
            .query_map(&params![&*k], |r| r.get(0))?
            .collect::<db::Result<Vec<u8>>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT item_id, MIN(grades_held) FROM item_ids
             WHERE base_key = $1 GROUP BY item_id ORDER BY item_id",
        )?;
        let ids: Vec<(u32, Vec<u8>)> = stmt
            .query_map(&params![&*k], |r| {
                Ok((
                    r.get(0)?,
                    serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        let held: Vec<u8> = ids.iter().flat_map(|(_, g)| g.clone()).collect();
        let item_ids: Vec<u32> = ids.iter().map(|(id, _)| *id).collect();
        let mut tiers: Vec<u8> = sources
            .iter()
            .map(|s| s.tier)
            .chain(vendors.iter().map(|v| v.tier))
            .chain(photographed)
            .chain(held)
            .collect();
        tiers.sort_unstable();
        tiers.dedup();

        let wanted_by = self.quests_for_item(&display)?;
        let rewarded_by = self.quests_rewarding(&display)?;
        let turnins = self.turnins_for_item(&display)?;
        let spells = self.item_spells(&display)?;
        // A scroll's whole claim is its name, so this costs one lookup and
        // is skipped entirely for the other four thousand items.
        let facts = self.item_facts(&display)?;
        let teaches = match crate::spells::scroll_of(&display) {
            Some(spell) => {
                // The name first, and the window's Level Needed line where
                // the name matches more than one spell. `resolve_spell`
                // refuses an ambiguous match by design, so without the line
                // seventeen scrolls point at nothing.
                let by_name = self.resolve_spell(spell)?;
                let hit = match by_name {
                    Some(h) => Some(h),
                    None => {
                        let line = facts
                            .iter()
                            .map(|f| f.level_needed.trim())
                            .find(|l| !l.is_empty())
                            .unwrap_or_default()
                            .to_string();
                        self.spell_by_level_line(spell, &line)?.map(|id| (id, None))
                    }
                };
                Some((
                    spell.to_string(),
                    hit.map(|(id, _)| id),
                    hit.and_then(|(_, r)| r),
                ))
            }
            None => None,
        };
        let seen_made_by = self.observed_making(&display)?;
        let seen_used_in = self.observed_using(&display)?;

        const MAKES: &str = "r.product_base_key = $1";
        const USES: &str = "r.id IN (SELECT recipe_id FROM recipe_components WHERE base_key = $1)";

        // There used to be a second pair of these, run against every *other*
        // game and rendered under a heading that said which game they
        // described. It was there because recipes came from EQTraders, which
        // documents classic EverQuest, so nearly the whole book was tagged
        // `everquest` while everything read out of a Legends log was tagged
        // `everquest-legends`, and keyed strictly the two halves of the site
        // would never once have referred to each other.
        //
        // The split took the book to eqdb and this database now holds one
        // game, so "what does the other game say" is a question with no rows
        // behind it rather than a question with a careful answer. Removed
        // rather than left to return empty: a heading that can never appear is
        // not a feature, and the eight Legends items it used to explain are
        // better served by eqdb saying so on its own pages.
        let made_by = self.recipes_where(MAKES, &k)?;
        let used_in = self.recipes_where(USES, &k)?;

        let is_tool: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM recipe_tools WHERE item_key = $1",
            &params![key(&display)],
            |r| r.get(0),
        )?;

        // The icon, looked up on its own rather than taken off a tooltip
        // reading. It used to ride on `item_facts`, which is a photograph of
        // the window somebody took — so an item whose icon the client's own
        // loot filter states, but which nobody has photographed, had a
        // perfectly good icon in the database and no place on the page to
        // put it. 293 items were in that state, Steamfont Spring Water
        // among them. An icon is a fact about the item, not about a reading
        // of it.
        let icon: Option<i64> = self
            .conn
            .query_row(
                &format!(
                    "SELECT icon FROM item_icons WHERE base_key = $1 AND icon > 0 \
                  {ICON_PICK_FIRST} LIMIT 1"
                ),
                &params![crate::store::icon_key(name)],
                |r| r.get(0),
            )
            .optional()?;

        // The expansion this item was first seen in, as stamped at ingest.
        let expansion: String = self
            .conn
            .query_row(
                "SELECT expansion FROM item_expansion WHERE base_key = $1",
                &params![k],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();

        // The other half of the pair, where the site has a page for it.
        //
        // Keyed on the name rather than on the shared item id, because the id
        // identifies a family and would also match every grade of the same
        // item. The suffix is what distinguishes an augment from its host.
        let twin_key = match k.strip_suffix(" (exaltation)") {
            Some(host) => host.to_string(),
            None => format!("{k} (exaltation)"),
        };
        let twin: Option<String> = self
            .conn
            .query_row(
                // Ordered by tier, as the page's own title is: a link that
                // read "Fangol +10" would name one sighting's grade rather
                // than the item, and the page it opens is titled "Fangol".
                "SELECT name FROM (
                    SELECT item AS name, tier FROM item_facts WHERE base_key=$1
                    -- `item_ids` has no tier: an id is grade independent,
                    -- which is the whole point of it. Nothing to order by, so
                    -- it sorts as ungraded.
                    UNION ALL SELECT item, 0 FROM item_ids WHERE base_key=$1
                    UNION ALL SELECT item, tier FROM drops WHERE base_key=$1
                    UNION ALL SELECT item, tier FROM vendors WHERE base_key=$1
                 ) ORDER BY tier LIMIT 1",
                &params![twin_key],
                |r| r.get(0),
            )
            .optional()?;

        let scroll_copies = self.scroll_copies(&display)?;

        Ok(Some(ItemPage {
            icon,
            expansion,
            twin,
            scroll_copies,
            id: item_id(&display),
            name: display,
            sources,
            vendors,
            made_by,
            used_in,
            wanted_by,
            rewarded_by,
            turnins,
            spells,
            teaches,
            item_ids,
            facts,
            seen_made_by,
            seen_used_in,
            tiers,
            is_tool: is_tool > 0,
        }))
    }
    /// The other pages of a split scroll, plain name first, then each class
    /// copy a reading has filed. Empty for anything not in `SCROLL_SPLITS`.
    fn scroll_copies(&self, name: &str) -> Result<Vec<String>> {
        let base = match crate::store::scroll_base_name(name) {
            Some(b) => b,
            None => match crate::store::SCROLL_SPLITS
                .iter()
                .find(|s| s.eq_ignore_ascii_case(name))
            {
                Some(b) => *b,
                None => return Ok(Vec::new()),
            },
        };
        // The names in SCROLL_SPLITS hold no `%` or `_`, so the pattern
        // matches exactly the class copies and nothing else.
        let mut copies: Vec<String> = self
            .conn
            .prepare(
                "SELECT MIN(item) FROM item_facts WHERE base_key LIKE $1
                  GROUP BY base_key ORDER BY base_key",
            )?
            .query_map(&params![format!("{} (%)", base_key(base))], |r| r.get(0))?
            .collect::<db::Result<Vec<String>>>()?;
        copies.insert(0, base.to_string());
        copies.retain(|c| !c.eq_ignore_ascii_case(name));
        Ok(copies)
    }
    /// The item browser: every item in a game, with what is known about each.
    ///
    /// "Every item" means every base name any source mentions — looted,
    /// bought, crafted, or photographed — so an item known only from a
    /// tooltip is listed beside one known only from a drop. The columns say
    /// which of those it is, because a name with a drop behind it and a name
    /// with only a screenshot behind it are very different kinds of entry.
    ///
    /// Paged rather than complete: EverQuest alone has 3,556 of them.
    /// The flags a filter may name, read from the data like every other
    /// vocabulary here.
    ///
    /// Its own function rather than a fifth element on
    /// [`Store::item_filter_vocabulary`], which already returns four lists of
    /// the same type — a fifth would be one more thing to miscount at a call
    /// site.
    pub fn item_flag_vocabulary(&self) -> Result<Vec<String>> {
        let mut out: std::collections::BTreeSet<String> = Default::default();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT flags FROM item_facts WHERE flags <> ''")?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            for f in row?.split('|') {
                let f = f.trim();
                if !f.is_empty() {
                    out.insert(f.to_string());
                }
            }
        }
        Ok(out.into_iter().collect())
    }

    /// Whether a filter name is one of the tooltip's own columns, and which.
    ///
    /// Matched case-insensitively against the label, and the *column* returned
    /// is a literal from [`NUMERIC_FIELDS`] — never anything a caller typed —
    /// which is what makes it safe to splice into the query.
    fn numeric_field(name: &str) -> Option<&'static str> {
        NUMERIC_FIELDS
            .iter()
            .find(|(label, _)| label.eq_ignore_ascii_case(name))
            .map(|(_, column)| *column)
    }

    /// The class abbreviations, stat names, slots and weapon skills a filter
    /// may name.
    ///
    /// Read from the data rather than written down, and used to decide what a
    /// query is allowed to say. The filter predicates are built into the SQL
    /// string — a stat name cannot be bound, since it is compared against a
    /// column value that has to be spliced for the `EXISTS` to read well — so
    /// nothing reaches that string without appearing here first. A token the
    /// data does not contain is dropped, not escaped: there is no request it
    /// could be part of that this should answer.
    ///
    /// The stat list is two kinds of thing joined into one, because to a
    /// reader they are one kind: the rows of `item_facts_stats` — Strength,
    /// AC, the saves — and the four numbers the tooltip keeps in their own
    /// columns instead. Damage, Delay and Ratio are the whole of what makes
    /// one weapon better than another and none of them was searchable;
    /// Weight is the only number every kind of item has. Which table a name
    /// comes from is [`numeric_field`]'s business, not the caller's.
    pub fn item_filter_vocabulary(&self) -> Result<FilterVocabulary> {
        let mut classes: std::collections::BTreeSet<String> = Default::default();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT classes FROM item_facts WHERE classes <> ''")?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            for c in row?.split('|') {
                let c = c.trim();
                // "None" is the client saying no class may use it, which is a
                // fact about the item and not a class anybody can pick.
                if !c.is_empty() && !c.eq_ignore_ascii_case("none") {
                    classes.insert(c.to_string());
                }
            }
        }
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT name FROM item_facts_stats ORDER BY name")?;
        let stats = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        // Slots, split the way the tooltip writes them. "Primary Secondary"
        // is one string meaning an item goes in either, so a reader asking
        // for Primary wants it -- but the *filter* has to offer Primary and
        // Secondary rather than the pair, or the list of choices is 25 long
        // and most of them are compounds nobody would think to pick.
        //
        // Splitting on the space is safe here and only here: these are the
        // client's own slot words, all single tokens. The stored string is
        // never split, because "Back Wrist" means both and neither half alone
        // is the whole truth about the item.
        let mut slots: std::collections::BTreeSet<String> = Default::default();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT slot FROM item_facts WHERE slot <> ''")?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            for one in row?.split_whitespace() {
                if !one.is_empty() {
                    slots.insert(one.to_string());
                }
            }
        }
        // The tooltip's own columns, offered beside the stat rows and only
        // where something actually carries one. A dropdown entry that matches
        // nothing is a question the site cannot answer, and an empty result
        // reads as "no such item" rather than "no such data".
        let mut stats = stats;
        for (label, column) in NUMERIC_FIELDS {
            let any: i64 = self.conn.query_row(
                &format!("SELECT COUNT(*) FROM item_facts WHERE {column} IS NOT NULL"),
                &[],
                |r| r.get(0),
            )?;
            if any > 0 {
                stats.push((*label).to_string());
            }
        }
        // Case-insensitively, or the ASCII order puts every capital ahead of
        // every lower-case letter and the list reads `HP, HP Regen, Haste`.
        // Nobody looking for Haste looks after HP.
        stats.sort_by_key(|s| s.to_lowercase());

        // The weapon skills, an any-of like classes and slots. Eight values,
        // and the one axis a person searching for a weapon starts from:
        // asking for 1H Slashing is a different question from asking for a
        // Primary-slot item, since a bow and a dagger share neither.
        let mut skills: std::collections::BTreeSet<String> = Default::default();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT skill FROM item_facts WHERE skill <> ''")?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            skills.insert(row?);
        }

        Ok((
            classes.into_iter().collect(),
            stats,
            slots.into_iter().collect(),
            skills.into_iter().collect(),
        ))
    }
    /// Items, narrowed by name, by what is known about them, by who can use
    /// them and by what their numbers are.
    ///
    /// `classes` is an any-of: an item matches when one of the named classes
    /// can use it, which is the question a person asks. `ALL` items match
    /// every class filter, because that is what the client means by it.
    ///
    /// `stats` is an all-of, and the other way round for the same reason:
    /// somebody asking for 10 Strength and 20 AC wants both on one item, not
    /// a list of things that have either.
    /// How a list may be ordered, as a closed set.
    ///
    /// The column goes into the SQL string rather than being bound, so the
    /// caller's word for it is mapped here and anything unrecognised falls
    /// back to the default. Nothing a request says reaches the query.
    ///
    /// The default is what it always was: most looted first, which is the
    /// order somebody browsing rather than searching wants.
    ///
    /// # Why the alphabet is `k` and not `name`
    ///
    /// Every column here is a correlated subquery over the whole corpus, and
    /// PostgreSQL pays for exactly the ones this string names. It defers the
    /// rest past the sort --- the plan puts a `Result` node above the top-N
    /// heapsort, so `vendors`, `recipes`, `stats` and `ids` are computed a
    /// hundred times rather than 3,313. Dropping the `ORDER BY` altogether
    /// takes the query from 120ms to 7ms, which is the same fact from the
    /// other end.
    ///
    /// So a sort key is expensive in proportion to what the expression costs,
    /// and `name` is the most expensive expression in the query: nine
    /// correlated subqueries in a `COALESCE`, run for every key. It was the
    /// tiebreak on nine of the fourteen orderings.
    ///
    /// `k` is the base key, which `keys` already has in hand for nothing, and
    /// it is a *total* order over the same rows where a display name need not
    /// be --- so pagination is stable by construction rather than by luck.
    /// Measured on eqldb-dev: the default 122ms to 78ms, `?sort=name` 74ms to
    /// 7ms, `?sort=stats` 96ms to 54ms. The default page's hundred rows come
    /// out byte-identical.
    ///
    /// It also reads better. `k` is `base_key`, which is lower-cased, and
    /// `name` is not: under either engine's collation `Belt Pattern` and
    /// `Belt Pouch` sorted ahead of `Belt of the Four Winds`, because `P`
    /// sorts before `o`. Roughly one row in thirty moves, and it moves to
    /// where somebody reading an alphabetical list would look for it.
    pub fn item_order(sort: &str, desc: bool) -> &'static str {
        let dir = if desc { "DESC" } else { "ASC" };
        match (sort, dir) {
            ("name", "ASC") => "k ASC",
            ("name", _) => "k DESC",
            ("looted", "ASC") => "looted ASC, k ASC",
            ("creatures", "ASC") => "creatures ASC, k ASC",
            ("creatures", _) => "creatures DESC, k ASC",
            ("vendors", "ASC") => "vendors ASC, k ASC",
            ("vendors", _) => "vendors DESC, k ASC",
            ("recipes", "ASC") => "recipes ASC, k ASC",
            ("recipes", _) => "recipes DESC, k ASC",
            // The two worklist columns sort by what is *missing*, since that
            // is what the column says: ascending puts the gaps first.
            ("stats", "ASC") => "stats ASC, looted DESC, k ASC",
            ("stats", _) => "stats DESC, looted DESC, k ASC",
            ("ids", "ASC") => "ids ASC, looted DESC, k ASC",
            ("ids", _) => "ids DESC, looted DESC, k ASC",
            // Ordering by one of the item's own numbers. The column is built
            // by `items_inner` and holds NULL for an item with no reading for
            // it, which must sort last in *both* directions: ascending by AC
            // means "the lowest AC on file", not "the 1,600 items nobody has
            // photographed, then the answer".
            (_, dir) if Self::is_figure(sort) => {
                if dir == "ASC" {
                    "figure IS NULL, figure ASC, k ASC"
                } else {
                    "figure IS NULL, figure DESC, k ASC"
                }
            }
            _ => "looted DESC, creatures DESC, k ASC",
        }
    }

    /// Whether a sort name is one of the item's own numbers rather than one
    /// of the list's counts.
    ///
    /// Answered against the same vocabulary the filters use, so the two
    /// cannot offer different sets — a figure you can filter on and cannot
    /// sort by would be an odd thing to explain.
    pub fn is_figure(sort: &str) -> bool {
        !sort.is_empty()
            && !matches!(
                sort,
                "name" | "looted" | "creatures" | "vendors" | "recipes" | "stats" | "ids"
            )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn items_where(
        &self,
        q: &str,
        having: &str,
        classes: &[String],
        slots: &[String],
        kinds: &[String],
        flags: &[String],
        stats: &[StatFilter],
        columns: &[String],
        sort: &str,
        desc: bool,
        limit: i64,
        offset: i64,
    ) -> Result<ItemList> {
        let (known_classes, known_stats, known_slots, _known_skills) =
            self.item_filter_vocabulary()?;
        let known_flags = self.item_flag_vocabulary()?;
        let mut extra = String::new();
        // A stat filter's name and value are bound, numbered from $3 because
        // the body already takes $1 and $2. Spliced, every distinct threshold
        // was a new statement text, and each pooled connection kept all of
        // them prepared for its lifetime (EQLDB-298).
        let mut binds: Vec<db::Val> = Vec::new();
        // Any of the classes, plus ALL, which every class can use.
        //
        // What goes into the SQL is the *vocabulary's* spelling, not the
        // caller's. Both were safe -- an injection payload does not
        // case-insensitively equal "WAR", so it never got past the filter --
        // but that argument runs through what happens to be in the data, and
        // the data grows. Taking the matched value means nothing a caller
        // typed reaches the string at all, which is an argument that does not
        // depend on the class list staying free of apostrophes.
        //
        // Zones already proved the point: three of them have one, and that
        // filter escapes for exactly this reason.
        let picked: Vec<&String> = classes
            .iter()
            .filter_map(|c| known_classes.iter().find(|k| k.eq_ignore_ascii_case(c)))
            .collect();
        if !picked.is_empty() {
            let ors = picked
                .iter()
                .map(|c| {
                    let c = c.replace('\'', "''");
                    format!(
                        "f.classes = '{c}' OR f.classes LIKE '{c}|%' \
                         OR f.classes LIKE '%|{c}|%' OR f.classes LIKE '%|{c}'"
                    )
                })
                .collect::<Vec<_>>()
                .join(" OR ");
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM item_facts f
                               WHERE f.base_key = k AND (f.classes = 'ALL' OR {ors}))"
            ));
        }
        // Slots, an any-of like classes: somebody asking for Head and Neck
        // wants either, not an item that is both.
        //
        // Matched against the whole stored string with word boundaries, so
        // "Primary" finds "Primary Secondary" and "Range Primary" -- an item
        // that goes in the primary hand, however else it can also be worn.
        // A plain LIKE '%Primary%' would be wrong in one direction only, and
        // it is a direction that matters: nothing here contains another slot
        // as a substring today, but "Ear" inside a future "Earring" would
        // silently widen the filter rather than break it.
        let picked_slots: Vec<&String> = slots
            .iter()
            .filter_map(|c| known_slots.iter().find(|k| k.eq_ignore_ascii_case(c)))
            .collect();
        if !picked_slots.is_empty() {
            let ors = picked_slots
                .iter()
                .map(|c| {
                    let c = c.replace('\'', "''");
                    format!(
                        "f.slot = '{c}' OR f.slot LIKE '{c} %' \
                         OR f.slot LIKE '% {c} %' OR f.slot LIKE '% {c}'"
                    )
                })
                .collect::<Vec<_>>()
                .join(" OR ");
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM item_facts f
                               WHERE f.base_key = k AND ({ors}))"
            ));
        }
        // What kind of thing it is. Any-of, like the rest: somebody asking for
        // Weapon and Augmentation wants either.
        let picked_kinds: Vec<&'static str> =
            kinds.iter().filter_map(|k| kind_predicate(k)).collect();
        if !picked_kinds.is_empty() {
            let ors = picked_kinds
                .iter()
                .map(|p| format!("({p})"))
                .collect::<Vec<_>>()
                .join(" OR ");
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM item_facts f
                               WHERE f.base_key = k AND ({ors}))"
            ));
        }
        // The client's own flags — No Trade, Quest, Lore Equipped, Attunable.
        // All-of rather than any-of, and the difference is what a reader
        // means: ticking No Trade and Quest asks for the items that are both,
        // because each tick is a thing they want to be true of the item. The
        // class and slot filters are any-of because a character has several
        // classes and an item has several slots; an item simply has all its
        // flags.
        for flag in flags {
            let Some(known) = known_flags.iter().find(|k| k.eq_ignore_ascii_case(flag)) else {
                continue;
            };
            let safe = known.replace('\'', "''");
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM item_facts f
                               WHERE f.base_key = k
                                 AND (',' || replace(f.flags, '|', ',') || ',')
                                       LIKE '%,{safe},%')"
            ));
        }
        for s in stats {
            if !known_stats.iter().any(|k| k == &s.name) {
                continue;
            }
            // Clamped, and finite: a NaN formats as "NaN" and would be a word
            // in the SQL rather than a number. Nothing here is legitimately
            // outside this range — the biggest figure on file is a delay of
            // 100 — so a request beyond it is not a search anybody meant.
            let v = if s.value.is_finite() {
                s.value.clamp(-9999.0, 9999.0)
            } else {
                0.0
            };
            let op = if s.at_most { "<=" } else { ">=" };
            binds.push(db::Val::Real(v));
            let at = binds.len() + 2;
            match Self::numeric_field(&s.name) {
                // A column on the tooltip itself. `IS NOT NULL` is redundant
                // in SQLite — a comparison against NULL is never true — but
                // it says the thing that matters out loud: an item nobody has
                // recorded a delay for does not answer "delay at most 30".
                // Absent is not fast.
                Some(column) => extra.push_str(&format!(
                    " AND EXISTS (SELECT 1 FROM item_facts f
                                   WHERE f.base_key = k
                                     AND f.{column} IS NOT NULL
                                     AND f.{column} {op} CAST(${at} AS DOUBLE PRECISION))"
                )),
                None => {
                    binds.push(db::Val::Text(s.name.clone()));
                    let name_at = at + 1;
                    extra.push_str(&format!(
                        " AND EXISTS (SELECT 1 FROM item_facts_stats s
                                       WHERE s.base_key = k AND s.name = CAST(${name_at} AS TEXT)
                                         AND s.value {op} CAST(${at} AS DOUBLE PRECISION))"
                    ));
                }
            }
        }
        // Sorting is offered over exactly the vocabulary the filters offer, so
        // nothing a request names reaches the query without appearing in the
        // data first.
        let figure = Self::is_figure(sort)
            .then(|| known_stats.iter().find(|k| k.eq_ignore_ascii_case(sort)))
            .flatten()
            .map(|s| s.as_str());
        // A sort name the data does not contain falls back to the default
        // order rather than ordering by a column that is NULL on every row —
        // which would look like an ordering and be an alphabetical list.
        let order = if Self::is_figure(sort) && figure.is_none() {
            Self::item_order("", desc)
        } else {
            Self::item_order(sort, desc)
        };
        self.items_inner(
            q,
            having,
            (&extra, &binds),
            Ordering {
                sql: order,
                figure,
                columns,
            },
            limit,
            offset,
        )
    }
    pub fn items(&self, q: &str, having: &str, limit: i64, offset: i64) -> Result<ItemList> {
        self.items_inner(
            q,
            having,
            ("", &[]),
            Ordering {
                sql: Self::item_order("", true),
                figure: None,
                columns: &[],
            },
            limit,
            offset,
        )
    }
    pub(super) fn items_inner(
        &self,
        q: &str,
        having: &str,
        // More predicates for the body, and what they bind as $3 onwards.
        (extra, extra_binds): (&str, &[db::Val]),
        // The order, and the figure it needs fetched — see [`Ordering`]. The
        // figure is fetched as its own column so the page can show what it
        // sorted on: a list ordered by AC that does not print the AC is
        // asking to be taken on trust.
        by: Ordering,
        limit: i64,
        offset: i64,
    ) -> Result<ItemList> {
        // The predicate is built here rather than bound, from a closed set of
        // names, so there is nothing a caller could smuggle into it.
        let filter = match having {
            "stats" => "AND stats > 0",
            "drops" => "AND creatures > 0",
            "vendors" => "AND vendors > 0",
            "recipes" => "AND recipes > 0",
            _ => "",
        };
        let like = format!("%{}%", base_key(q));

        // "Name or ID". A search that is only digits is tried as the game's
        // own item id as well as as a name — a reader pasting 32601 out of a
        // loot filter or a link means the item, not a name with 32601 in it.
        //
        // Both, not either: `1` is a plausible fragment of a name and a
        // plausible id, and answering only one of those would be a guess
        // about which they meant.
        //
        // Bound, not spliced, and only after parsing — so what reaches the
        // query is an integer this code produced.
        // Always in the query, never conditional. A statement that sometimes
        // mentions `$4` and sometimes does not needs its parameters bound two
        // different ways, and the count and the rows use different subsets of
        // them — four ways to get right for one feature. Bound to -1 when
        // this is not an id search, which matches nothing.
        let by_id: i64 = q
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(-1);
        let id_arm = "OR k IN (SELECT base_key FROM item_ids WHERE item_id = $2)";

        // Only ever a name this store published, and the column it maps to is
        // a literal — the same rule the stat filter follows. An unrecognised
        // figure sorts by nothing rather than being escaped into the query.
        let figure_sql = match by.figure {
            Some(name) => match Self::numeric_field(name) {
                Some(column) => format!(
                    "(SELECT MAX({column}) FROM item_facts f
                       WHERE f.base_key = k AND f.tier = 0)"
                ),
                None => format!(
                    "(SELECT MAX(value) FROM item_facts_stats s
                       WHERE s.base_key = k AND s.tier = 0 AND s.name = '{}')",
                    name.replace('\'', "''")
                ),
            },
            // Typed, because it is a column somebody reads as a number. An
            // untyped NULL is `text` to PostgreSQL, and the reader asking for
            // an f64 gets told so rather than getting a figure.
            None => "CAST(NULL AS DOUBLE PRECISION)".to_string(),
        };

        // One subselect per column the table will draw. Four at most, and the
        // same rule as the sort: only a name this store published, and the
        // column it maps to is a literal.
        let mut column_sql = String::new();
        let mut shown: Vec<&str> = Vec::new();
        for name in by.columns {
            let sql = match Self::numeric_field(name) {
                Some(column) => format!(
                    "(SELECT MAX({column}) FROM item_facts f
                       WHERE f.base_key = k AND f.tier = 0)"
                ),
                None => format!(
                    "(SELECT MAX(value) FROM item_facts_stats s
                       WHERE s.base_key = k AND s.tier = 0 AND s.name = '{}')",
                    name.replace('\'', "''")
                ),
            };
            column_sql.push_str(&format!(", {sql} AS c{}", shown.len()));
            shown.push(name);
        }
        let column_count = shown.len();

        let item_keys = crate::store::keys::item_keys(&self.recipe_gate());
        // Recipes as the tradeskill pages draw them: a bare id beside one
        // with components is not a second recipe. Kilva's Skin of Flame read 2.
        let drawn = crate::store::keys::recipe_is_drawn("r");
        let body = &format!(
            "
            WITH keys(k) AS (
                {item_keys}
            ),
            scored AS (
                SELECT k,
                    {ITEM_NAME} AS name,
                    COALESCE((SELECT CAST(SUM(looted) AS BIGINT) FROM drops d
                               WHERE d.base_key = k), 0) AS looted,
                    (SELECT COUNT(DISTINCT npc_key) FROM drops d
                      WHERE d.base_key = k) AS creatures,
                    (SELECT COUNT(DISTINCT merchant_key) FROM vendors v
                      WHERE v.base_key = k) AS vendors,
                    (SELECT COUNT(DISTINCT id) FROM recipes r
                      WHERE r.product_base_key = k AND {drawn}) AS recipes,
                    (SELECT COUNT(*) FROM item_facts f
                      WHERE f.base_key = k) AS stats,
                    -- Whether the game's own number for it is on file. The
                    -- two are independent: a tooltip is photographed and an
                    -- id comes from an inventory dump or the loot filter, so
                    -- an item can have either, both or neither.
                    (SELECT COUNT(*) FROM item_ids i
                      WHERE i.base_key = k) AS ids,
                    {figure_sql} AS figure
                    {column_sql}
                FROM keys WHERE (k LIKE $1 {id_arm}) {extra}
            )"
        );

        // The body binds $1 and $2, then whatever `extra` binds, and the row
        // query appends the limit and offset after those, so neither
        // statement skips a number.
        //
        // It used to be the other way round -- the body mentioned `$4` and
        // the count bound two zeroes for the limit and offset it has no use
        // for -- which SQLite accepts, because `?4` is the fourth parameter
        // whether or not `?2` and `?3` appear. PostgreSQL accepts the gap
        // too, but cannot infer a type for a parameter that no expression
        // mentions, and a driver that lets the server infer gets `could not
        // determine data type of parameter $2`. Numbering them in the order
        // they are bound costs nothing and asks neither database for a
        // favour.
        let mut bound: Vec<db::Val> = vec![db::Val::from(like.as_str()), db::Val::Int(by_id)];
        bound.extend(extra_binds.iter().cloned());
        let total: i64 = self.conn.query_row(
            &format!("{body} SELECT COUNT(*) FROM scored WHERE 1=1 {filter}"),
            &bound,
            |r| r.get(0),
        )?;
        let (limit_at, offset_at) = (bound.len() + 1, bound.len() + 2);
        bound.push(db::Val::Int(limit));
        bound.push(db::Val::Int(offset));

        let mut stmt = self.conn.prepare(&format!(
            "{body}
             SELECT name, looted, creatures, vendors, recipes, stats, ids, figure{}
             FROM scored WHERE 1=1 {filter}
             ORDER BY {order}
             LIMIT ${limit_at} OFFSET ${offset_at}",
            (0..column_count)
                .map(|i| format!(", c{i}"))
                .collect::<String>(),
            order = by.sql,
        ))?;
        let rows = stmt
            .query_map(&bound, |r| {
                Ok(ItemListRow {
                    // The stored spelling may carry a grade; the row is about
                    // the item, and its page is titled the same way.
                    name: split_variant(&r.get::<_, String>(0)?).0,
                    looted: r.get::<_, i64>(1)?.max(0) as u64,
                    creatures: r.get(2)?,
                    vendors: r.get(3)?,
                    recipes: r.get(4)?,
                    has_stats: r.get::<_, i64>(5)? > 0,
                    has_item_id: r.get::<_, i64>(6)? > 0,
                    figure: r.get::<_, Option<f64>>(7)?,
                    figures: (0..column_count)
                        .map(|i| r.get::<_, Option<f64>>(8 + i))
                        .collect::<db::Result<Vec<_>>>()?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(ItemList { rows, total })
    }
    /// Tooltip readings for an item, one per grade, lowest grade first.
    pub fn item_facts(&self, item: &str) -> Result<Vec<ItemFactsView>> {
        let k = base_key(item);
        let mut stmt = self.conn.prepare(
            "SELECT item, tier, source, evidence, flags, classes, races, slot, size,
                    weight, skill, base_dmg, delay, dmg_bon, ratio, effects, note,
                    lore, value_copper, contributor, unmodified, server, ruleset,
                    level_needed, description,
                    (SELECT i.icon FROM item_icons i
                      WHERE i.base_key = $2 AND i.icon > 0
                      ORDER BY CASE WHEN i.contributor = 'site-pick' THEN 0 ELSE 1 END
                      LIMIT 1),
                    augment_slots, converts_to,
                    value_text, type_line, upgradeable, tier_progress, tier_observed,
                    tier_note, capacity, size_capacity, weight_reduction,
                    backstab_dmg, fire_dmg, cold_dmg, range_to, deities,
                    socket_note, granted_effects, container, has_lore_tab
             FROM item_facts WHERE base_key = $1
             ORDER BY tier, server",
        )?;
        let mut out = stmt
            .query_map(&params![k, crate::store::icon_key(item)], |r| {
                Ok(ItemFactsView {
                    item: r.get(0)?,
                    augment_slots: serde_json::from_str::<Vec<String>>(&r.get::<_, String>(26)?)
                        .unwrap_or_default(),
                    converts_to: r.get(27)?,
                    icon: r.get(25)?,
                    level_needed: r.get(23)?,
                    description: r.get(24)?,
                    tier: r.get(1)?,
                    source: r.get(2)?,
                    evidence: r.get(3)?,
                    server: r.get(21)?,
                    ruleset: r.get(22)?,
                    flags: split_zones(&r.get::<_, String>(4)?),
                    classes: split_zones(&r.get::<_, String>(5)?),
                    races: split_zones(&r.get::<_, String>(6)?),
                    slot: r.get(7)?,
                    size: r.get(8)?,
                    weight: r.get(9)?,
                    skill: r.get(10)?,
                    base_dmg: r.get(11)?,
                    delay: r.get(12)?,
                    dmg_bon: r.get(13)?,
                    ratio: r.get(14)?,
                    effects: serde_json::from_str::<Vec<String>>(&r.get::<_, String>(15)?)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|text| EffectLine { text, from: None })
                        .collect(),
                    augments: Vec::new(),
                    note: r.get(16)?,
                    lore: r.get(17)?,
                    value_copper: r.get::<_, Option<i64>>(18)?.map(|v| v.max(0) as u64),
                    contributor: r.get(19)?,
                    unmodified: r.get(20)?,
                    value_text: r.get(28)?,
                    type_line: r.get(29)?,
                    upgradeable: r.get(30)?,
                    tier_progress: r.get(31)?,
                    tier_observed: r.get(32)?,
                    tier_note: r.get(33)?,
                    capacity: r.get(34)?,
                    size_capacity: r.get(35)?,
                    weight_reduction: r.get(36)?,
                    backstab_dmg: r.get(37)?,
                    fire_dmg: r.get(38)?,
                    cold_dmg: r.get(39)?,
                    range: r.get(40)?,
                    deities: split_zones(&r.get::<_, String>(41)?),
                    socket_note: r.get(42)?,
                    granted_effects: serde_json::from_str(&r.get::<_, String>(43)?)
                        .unwrap_or_default(),
                    container: r.get(44)?,
                    has_lore_tab: r.get(45)?,
                    stats: Vec::new(),
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        for f in &mut out {
            let mut stmt = self.conn.prepare(
                "SELECT name, value, heroic FROM item_facts_stats
                 WHERE base_key = $1 AND tier = $2 ORDER BY name",
            )?;
            f.stats = stmt
                .query_map(&params![&*k, f.tier], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<db::Result<Vec<(String, i64, Option<i64>)>>>()?;

            let mut stmt = self.conn.prepare(
                "SELECT slot, MIN(item), MIN(source_key) FROM item_augments
                 WHERE base_key = $1 AND tier = $2
                 GROUP BY slot ORDER BY slot",
            )?;
            let slots = stmt
                .query_map(&params![&*k, f.tier], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<db::Result<Vec<_>>>()?;

            // An effect is attributed to a socket when the augment's own page
            // lists the same effect. Without that page nothing is claimed:
            // the effect stays the item's until something says otherwise.
            for (slot, item, source_key) in slots {
                let their: Vec<String> = self
                    .conn
                    .query_row(
                        "SELECT effects FROM item_facts
                         WHERE (base_key = $1 OR base_key = $2) LIMIT 1",
                        &params![&source_key, key(&item)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();

                for line in &mut f.effects {
                    if line.from.is_none() && their.iter().any(|t| t == &line.text) {
                        line.from = Some(item.clone());
                    }
                }

                let known: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM item_facts
                     WHERE (base_key = $1 OR base_key = $2)",
                    &params![&source_key, key(&item)],
                    |r| r.get(0),
                )?;
                f.augments.push(AugmentView {
                    slot,
                    item,
                    known: known > 0,
                });
            }
        }
        Ok(out)
    }
    /// Everything on file that gives somebody this spell.
    ///
    /// Two routes, and they are different kinds of claim. A scroll is
    /// inferred from its name and nothing else — `Song: Cassindra's Chorus of
    /// Clarity` teaches the spell it is named after, which nothing in a log
    /// or a tooltip actually states. An item effect is read off a tooltip
    /// somebody transcribed. The page keeps them apart and says which is
    /// which.
    pub fn spell_items(&self, spell: &str) -> Result<SpellItems> {
        let k = key(spell);
        let mut stmt = self.conn.prepare(
            "SELECT MIN(item), MIN(kind), MIN(detail) FROM item_effects
             WHERE spell_key = $1
             GROUP BY base_key ORDER BY 1, base_key",
        )?;
        let effects = stmt
            .query_map(&params![&k], |r| {
                Ok(SpellItem {
                    item: r.get(0)?,
                    kind: r.get(1)?,
                    detail: r.get(2)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // A scroll's name is the spell's with a word in front, so the search
        // runs the other way: build the candidate names and look those up.
        // Cheaper than scanning every item, and it cannot half-match.
        let mut scrolls = Vec::new();
        for prefix in ["Spell", "Song", "Tome", "Scroll"] {
            let candidate = format!("{prefix}: {spell}");
            let bk = base_key(&candidate);
            let found: Option<String> = self
                .conn
                .query_row(
                    "SELECT item FROM (
                        SELECT item FROM drops WHERE base_key = $1
                        UNION SELECT item FROM vendors WHERE base_key = $1
                     ) LIMIT 1",
                    &params![bk],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(item) = found {
                scrolls.push(item);
            }
        }
        Ok(SpellItems { scrolls, effects })
    }
    /// The spells an item's tooltip says it casts, resolved where possible.
    ///
    /// `spell` is always the tooltip's own wording. `spell_id` is filled only
    /// where that wording names a spell the database holds; where it does
    /// not, the effect is still shown, as text. A tooltip transcribed from a
    /// screenshot can misread a name, and an unlinked effect is the visible
    /// symptom of that rather than a silent omission.
    pub fn item_spells(&self, item: &str) -> Result<Vec<ItemSpell>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(kind), MIN(spell), MIN(detail) FROM item_effects
             WHERE base_key = $1
             GROUP BY kind, spell_key ORDER BY MIN(spell), kind, spell_key",
        )?;
        let rows = stmt
            .query_map(&params![base_key(item)], |r| {
                Ok(ItemSpell {
                    kind: r.get(0)?,
                    spell: r.get(1)?,
                    detail: r.get(2)?,
                    spell_id: None,
                    rank: None,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|mut e| {
                if let Some((id, rank)) = self.resolve_spell(&e.spell)? {
                    e.spell_id = Some(id);
                    e.rank = rank;
                }
                Ok(e)
            })
            .collect()
    }
    /// Names of items eqldb has met, for the same purpose. Only met ones: an
    /// item page that would 404 is not worth linking to, and the catalogue's
    /// 144,000 names are not the site's to advertise.
    /// The item an id belongs to, by name.
    ///
    /// The id is a hash and hashes do not invert, so this hashes the names it
    /// holds and looks for the one that matches. That is a scan, and it is
    /// the right shape here: there are 817 items with anything on file and
    /// hashing all of them costs less than the query that fetched them. It
    /// would be the wrong shape for spells, which is why they keep the
    /// client's own id instead.
    ///
    /// Returns the display name, which is what every other lookup takes.
    pub fn item_named_by_id(&self, id: &str) -> Result<Option<String>> {
        let want = id.trim().to_lowercase();
        let mut stmt = self.conn.prepare(
            "SELECT base_key, MIN(item) FROM (
                 SELECT base_key, item FROM drops
                 UNION ALL SELECT base_key, item FROM vendors
                 UNION ALL SELECT base_key, item FROM item_facts
                 UNION ALL SELECT base_key, item FROM item_ids
                 UNION ALL SELECT product_base_key, product FROM recipes
             ) GROUP BY base_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        for (base, display) in rows {
            if item_id(&base) == want {
                return Ok(Some(display));
            }
        }
        Ok(None)
    }
    /// Items whose name contains this, most attested first.
    ///
    /// The search half of the item API, shaped like the spell one: a caller
    /// who has a name rather than an id asks here and gets back everything it
    /// could mean, rather than a guess.
    /// Items whose name contains this, most looted first.
    ///
    /// The arms are `ITEM_KEYS`, with a display name and a weight attached.
    /// They have to be: this is what `/api/item?name=` searches, which is
    /// where every hover card comes from, and an item reachable by one set
    /// and not the other has a page and a link and no tooltip. That is what
    /// Ervaj's Flute of Flight was — known from `item_ids` alone, so the
    /// quest that gives it linked it and hovering it drew nothing at all.
    /// Twenty-two items were in that state.
    ///
    /// `ITEM_KEYS` cannot simply be pasted in because it yields keys and this
    /// needs a name to show and a count to rank by, so the two are kept in
    /// step by `item_sources_agree` instead.
    pub fn item_names_matching(&self, needle: &str, limit: i64) -> Result<Vec<String>> {
        let like = format!("%{}%", base_key(needle));
        let mut stmt = self.conn.prepare(ITEM_SEARCH)?;
        let v = stmt
            .query_map(&params![like, limit], |r| r.get(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Every item key the site has a page for.
    ///
    /// `ITEM_KEYS` and nothing narrower. `met_item_names` reads `item_ids`
    /// alone, which is the items somebody has held — an item known only from
    /// a drop or a recipe has a page and is not in it, so testing against
    /// that set would unlink items that resolve perfectly well.
    /// The icon recorded for an item, by name.
    ///
    /// The same lookup the item page makes on its way to a whole `ItemPage`,
    /// pulled out on its own because the picture a link preview carries needs
    /// this and nothing else — building the page, its drops, its recipes and
    /// its vendors to read one integer would be a page's worth of queries per
    /// thumbnail, on a request from a crawler.
    ///
    /// Keyed on the base, so every grade of an item shares the one icon,
    /// which is what `item_icons` records.
    pub fn item_icon(&self, name: &str) -> Result<Option<i64>> {
        let icon = self
            .conn
            .query_row(
                &format!(
                    "SELECT icon FROM item_icons WHERE base_key = $1 AND icon > 0 \
                  {ICON_PICK_FIRST} LIMIT 1"
                ),
                &params![crate::store::icon_key(name)],
                |r| r.get(0),
            )
            .optional()?;
        Ok(icon)
    }

    pub fn item_page_keys(&self) -> Result<std::collections::BTreeSet<String>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT base_key FROM ({})",
            crate::store::keys::item_keys(&self.recipe_gate())
        ))?;
        let v = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<std::collections::BTreeSet<_>>>()?;
        Ok(v)
    }

    /// The same set, narrowed to the keys the caller is going to ask about.
    ///
    /// A page renders a bounded amount of prose and asks "does this name have
    /// a page" a few hundred times; [`Self::item_page_keys`] answers that by
    /// building all 3,313 keys, which means running the whole union.
    ///
    /// The filter is written outside the union and not into its arms, because
    /// PostgreSQL pushes it in itself -- the plan shows `Index Cond:
    /// (base_key = ANY (...))` on `drops` and on `vendors`, and a `Filter` on
    /// `recipes`. Measured on eqldb-dev: 10.6ms for the whole set, 2.8ms for
    /// 300 names. Writing it into the arms would mean a second copy of
    /// `ITEM_KEYS` with a `WHERE` threaded through fourteen places, which is
    /// exactly what this module exists to prevent.
    ///
    /// Empty in means empty out, without asking: a page with no names on it
    /// is a page with no links, and `IN ()` is a syntax error on both
    /// engines.
    pub fn item_pages_among(
        &self,
        wanted: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeSet<String>> {
        if wanted.is_empty() {
            return Ok(Default::default());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT base_key FROM ({}) q WHERE base_key IN ({})",
            crate::store::keys::item_keys(&self.recipe_gate()),
            crate::store::keys::holes(1, wanted.len()),
        ))?;
        let args: Vec<db::Val> = wanted.iter().map(|k| db::Val::from(k.as_str())).collect();
        let v = stmt
            .query_map(&args, |r| r.get::<_, String>(0))?
            .collect::<db::Result<std::collections::BTreeSet<_>>>()?;
        Ok(v)
    }
    pub fn met_item_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT item FROM item_ids WHERE item <> ''")?;
        let v = stmt
            .query_map(&[], |r| r.get(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Replace one game's item catalogue.
    pub fn load_item_catalogue(&mut self, file: &ItemCatalogueFile) -> Result<usize> {
        check_catalogue_game(&file.game)?;
        anyhow::ensure!(
            !file.source.trim().is_empty(),
            "an item catalogue must say where it came from; nothing from it \
             is shown without a source beside it"
        );
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM item_catalogue", &[])?;
        tx.execute("DELETE FROM item_catalogue_effects", &[])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO item_catalogue
                 (id, name, name_key, base_key, lore, icon, itemtype, slots, size, weight, req_level, rec_level, classes, races, stack_size, no_drop, no_drop_fv, no_rent, magic, attunable, prestige, heirloom, tradeskills, stats, effects, augslots, submitter, verified, verified_by, collected, source)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31)
                 ON CONFLICT (id) DO UPDATE SET
                        name = excluded.name,
                        name_key = excluded.name_key,
                        base_key = excluded.base_key,
                        lore = excluded.lore,
                        icon = excluded.icon,
                        itemtype = excluded.itemtype,
                        slots = excluded.slots,
                        size = excluded.size,
                        weight = excluded.weight,
                        req_level = excluded.req_level,
                        rec_level = excluded.rec_level,
                        classes = excluded.classes,
                        races = excluded.races,
                        stack_size = excluded.stack_size,
                        no_drop = excluded.no_drop,
                        no_drop_fv = excluded.no_drop_fv,
                        no_rent = excluded.no_rent,
                        magic = excluded.magic,
                        attunable = excluded.attunable,
                        prestige = excluded.prestige,
                        heirloom = excluded.heirloom,
                        tradeskills = excluded.tradeskills,
                        stats = excluded.stats,
                        effects = excluded.effects,
                        augslots = excluded.augslots,
                        submitter = excluded.submitter,
                        verified = excluded.verified,
                        verified_by = excluded.verified_by,
                        collected = excluded.collected,
                        source = excluded.source",
            )?;
            for i in &file.items {
                stmt.execute(&params![
                    i.id,
                    i.name,
                    key(&i.name),
                    base_key(&i.name),
                    i.lore,
                    i.icon,
                    i.itemtype,
                    i.slots,
                    i.size,
                    i.weight,
                    i.req_level,
                    i.rec_level,
                    i.classes,
                    i.races,
                    i.stack_size,
                    i.no_drop as i64,
                    i.no_drop_fv as i64,
                    i.no_rent as i64,
                    i.magic as i64,
                    i.attunable as i64,
                    i.prestige as i64,
                    i.heirloom as i64,
                    i.tradeskills as i64,
                    serde_json::to_string(&i.stats)?,
                    serde_json::to_string(&i.effects)?,
                    serde_json::to_string(&i.augslots)?,
                    i.submitter,
                    i.verified,
                    i.verified_by,
                    i.collected,
                    file.source,
                ])?;
            }

            // The same effects, one row each, so a spell can be asked about
            // from the other end. Rebuilt here and nowhere else.
            let mut fx = tx.prepare(
                "INSERT INTO item_catalogue_effects
                 (spell_id, base_key, name, kind)
                 VALUES ($1,$2,$3,$4)",
            )?;
            for i in &file.items {
                for (kind, spell_id) in &i.effects {
                    if *spell_id > 0 {
                        fx.execute(&params![spell_id, base_key(&i.name), i.name, kind])?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(file.items.len())
    }
    /// The catalogue's entry for an item, but only for one eqldb has met.
    ///
    /// This is the whole gate, and it is one function so there is one place
    /// to read and one place to change. An item is met when something eqldb
    /// collected itself mentions it: an inventory dump gave its id, a tooltip
    /// was transcribed, a log saw it drop, a merchant sold it, or a recipe
    /// makes it. The catalogue is then allowed to say what it is.
    ///
    /// Without a match it returns nothing, and the 144,000 rows behind it
    /// stay where they are — a reference eqldb can consult, not a claim it
    /// publishes.
    pub fn catalogue_entry(&self, name: &str) -> Result<Option<CatalogueEntry>> {
        let k = base_key(name);
        let known: i64 =
            self.conn
                .query_row(&format!("SELECT {}", met("$1")), &params![k], |r| r.get(0))?;
        if known == 0 {
            return Ok(None);
        }

        let row: Option<CatalogueEntry> = self
            .conn
            .query_row(
                "SELECT id, name, lore, icon, weight, req_level, rec_level,
                        stack_size, no_drop, no_drop_fv, no_rent, magic,
                        attunable, prestige, heirloom, tradeskills,
                        stats, effects, augslots, submitter, verified,
                        verified_by, source
                 FROM item_catalogue WHERE base_key = $1
                 ORDER BY id LIMIT 1",
                &params![k],
                |r| {
                    let effects: std::collections::BTreeMap<String, i64> =
                        serde_json::from_str(&r.get::<_, String>(17)?).unwrap_or_default();
                    Ok(CatalogueEntry {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        lore: r.get(2)?,
                        icon: r.get(3)?,
                        weight: r.get(4)?,
                        req_level: r.get(5)?,
                        rec_level: r.get(6)?,
                        stack_size: r.get(7)?,
                        no_drop: r.get::<_, i64>(8)? != 0,
                        no_drop_fv: r.get::<_, i64>(9)? != 0,
                        no_rent: r.get::<_, i64>(10)? != 0,
                        magic: r.get::<_, i64>(11)? != 0,
                        attunable: r.get::<_, i64>(12)? != 0,
                        prestige: r.get::<_, i64>(13)? != 0,
                        heirloom: r.get::<_, i64>(14)? != 0,
                        tradeskills: r.get::<_, i64>(15)? != 0,
                        stats: serde_json::from_str(&r.get::<_, String>(16)?).unwrap_or_default(),
                        effects: effects
                            .into_iter()
                            .map(|(k, v)| (k, v, String::new()))
                            .collect(),
                        augslots: serde_json::from_str(&r.get::<_, String>(18)?)
                            .unwrap_or_default(),
                        submitter: r.get(19)?,
                        verified: r.get(20)?,
                        verified_by: r.get(21)?,
                        source: r.get(22)?,
                    })
                },
            )
            .optional()?;

        // Name each effect's spell, so the page can link it rather than
        // printing an id. The spell tables are eqldb's own, from the client.
        let Some(mut entry) = row else {
            return Ok(None);
        };
        for (_, id, spell) in &mut entry.effects {
            if let Some(n) = self
                .conn
                .query_row(
                    "SELECT name FROM spells WHERE id = $1",
                    &params![*id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                *spell = n;
            }
        }
        Ok(Some(entry))
    }
    /// Items that carry this spell as an effect.
    ///
    /// Behind the same gate as everything else the catalogue holds: an item
    /// this site has not met does not appear, so a spell page cannot be used
    /// to enumerate items the item pages will not show. Faerune is on 2,412
    /// catalogue rows and on 14 that somebody here has actually seen.
    ///
    /// Distinct on name and kind, because the catalogue holds the same item
    /// name many times over and a reader wants the list of things rather than
    /// the list of rows.
    pub fn items_with_effect(
        &self,
        spell_id: u32,
        limit: usize,
    ) -> Result<(Vec<(String, String)>, i64)> {
        let matched = format!(
            "FROM item_catalogue_effects f
             WHERE f.spell_id = $1 AND {}",
            met("f.base_key")
        );
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM (SELECT DISTINCT f.name, f.kind {matched})"),
            &params![spell_id as i64],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT f.name, f.kind {matched} ORDER BY f.kind, f.name LIMIT $2"
        ))?;
        let rows = stmt
            .query_map(&params![spell_id as i64, limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok((rows, total))
    }
    /// How much of the catalogue is visible, and how much is waiting.
    ///
    /// Takes an alias or a slug. The loader is handed "eq" from a file and
    /// the rest of the store speaks slugs, and asking with the wrong one
    /// answered "0 of 0" for a catalogue of 144,615 — a reading that looks
    /// like a broken gate rather than a mismatched name.
    pub fn catalogue_census(&self) -> Result<(i64, i64)> {
        let total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM item_catalogue", &[], |r| r.get(0))?;
        let shown: i64 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM item_catalogue c
                 WHERE {}",
                met("c.base_key")
            ),
            &[],
            |r| r.get(0),
        )?;
        Ok((shown, total))
    }
    /// Every patch, newest first.
    /// The items that most recently became known to the site.
    ///
    /// "Added" is the ingest that first saw the item, not the day it was
    /// looted: `item_expansion.first_at` is stamped `OR IGNORE` when a
    /// bundle introduces a key, so it answers "what is new here" rather than
    /// "what did somebody kill recently". The two are different questions and
    /// only this one has a stamp — a creature carries the log's clock, which
    /// is when it was seen in the game, so the two cannot be merged into one
    /// list without silently mixing clocks.
    ///
    /// 1,753 items share the stamp of the ingest that introduced the table
    /// and are all older than anything this returns, so the backfill never
    /// crowds out a real arrival.
    ///
    /// A key whose every source has since gone is dropped rather than shown
    /// nameless: `item_expansion` is never cleaned, by design, so it can
    /// outlive the rows that named it.
    /// The items that most recently got their facts.
    ///
    /// The companion to [`Store::recent_items`], and the one that answers
    /// what a contributor actually did lately. A key arrives the first time
    /// something drops the item, off a loot log, and that is what
    /// `recent_items` reports; the item stays a name on an empty page until
    /// somebody photographs its window, which is usually weeks later and for
    /// 1,557 keys has not happened yet. Filling one in is the work, and it
    /// moved nothing a reader could see.
    ///
    /// Two lists rather than one merged one, for the reason `recent_items`
    /// gives about creatures: these are two different events with two
    /// different clocks, and an item can honestly appear on both --- named
    /// in August, read in September.
    ///
    /// `facts_at > 0` excludes both the keys with no facts (`0`) and the
    /// ones that had facts before the stamp existed (`-1`), which is what
    /// keeps 2,170 backfilled items from filling this list on the day it
    /// shipped. It is short until the batches land, and short is honest.
    ///
    /// # Why the naming is fenced into a `MATERIALIZED` CTE
    ///
    /// `ITEM_NAME` is nine correlated subqueries. Written as a plain
    /// subselect, neither database keeps one copy of it: the name is
    /// mentioned three times in what follows --- `IS NOT NULL`, `<> ''`, and
    /// the ORDER BY tiebreak --- and PostgreSQL plans a separate SubPlan for
    /// each, so every one of the 3,453 keys was named three times over. The
    /// plan showed SubPlans 1 through 27 and 75,062 buffer hits to return ten
    /// rows.
    ///
    /// `MATERIALIZED` is the fence that stops the inlining. Same rows, same
    /// order: 167ms to 47ms on eqldb-dev. It applies to `recent_items` below
    /// for the same reason.
    pub fn recently_filled(&self, limit: i64) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(&format!(
            "WITH named AS MATERIALIZED (
                 SELECT {ITEM_NAME} AS name, facts_at
                 FROM (SELECT base_key AS k, facts_at FROM item_expansion
                        WHERE facts_at > 0)
             )
             SELECT name, facts_at FROM named
             WHERE name IS NOT NULL AND name <> ''
             ORDER BY facts_at DESC, name ASC
             LIMIT $1"
        ))?;
        let rows = stmt
            .query_map(&params![limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn recent_items(&self, limit: i64) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(&format!(
            "WITH named AS MATERIALIZED (
                 SELECT {ITEM_NAME} AS name, first_at
                 FROM (SELECT base_key AS k, first_at FROM item_expansion
                        WHERE first_at > 0)
             )
             SELECT name, first_at FROM named
             WHERE name IS NOT NULL AND name <> ''
             ORDER BY first_at DESC, name ASC
             LIMIT $1"
        ))?;
        let rows = stmt
            .query_map(&params![limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// Whether the client marks an item No Trade.
///
/// `flags` is a `|`-joined string, bracketed with separators before matching
/// so a future `No Trade Except...` cannot pass for this one.
fn no_trade(flags: &str) -> bool {
    format!(",{},", flags.replace('|', ",")).contains(",No Trade,")
}

/// Whether the item is an augment rather than a thing you wear.
///
/// Bracketed the same way [`no_trade`] is, and for the reason the SQL version
/// of this states: a bare `contains("Augmentation")` is right today and wrong
/// the day something is flagged `AugmentationSlot`.
///
/// This is the difference between an item and a thing that goes *in* an item,
/// and a ranking that cannot tell them apart is offering you a belt you
/// cannot wear. Nothing surfaced today only because no augment on file
/// carries a scoring figure -- all 71 score 0.00 and never reach a top five.
/// That is luck, not a rule, and the first augment with an AC on it would
/// have ranked as a belt.
fn is_augment(flags: &str) -> bool {
    format!(",{},", flags.replace('|', ",")).contains(",Augmentation,")
}

/// Whether a compound slot string covers one slot.
///
/// Whole words only, the same test the item filter uses: "Primary" is in
/// "Range Primary Secondary" and must not be found inside a longer word that
/// happens to contain it.
pub(super) fn slot_holds(stored: &str, want: &str) -> bool {
    // The wildcard takes anything that can be worn at all. Nothing states it,
    // so it cannot be read off the item; what makes an item a candidate is
    // simply that it has a slot.
    if want == ANY_SLOT {
        return !stored.trim().is_empty();
    }
    let want = base_slot(want);
    stored
        .split_whitespace()
        .any(|s| s.eq_ignore_ascii_case(want))
}

/// Whether any of the picked classes can use an item.
///
/// No pick means no filter. `ALL` is the client saying everyone, and `None` is
/// the client saying nobody — the second is dropped only when a class was
/// actually named, so an unfiltered ranking still shows it rather than hiding
/// an item for a reason the reader did not ask for.
pub(super) fn wearable_by(classes: &str, picked: &[String]) -> bool {
    if picked.is_empty() {
        return true;
    }
    if classes.eq_ignore_ascii_case("all") {
        return true;
    }
    if classes.eq_ignore_ascii_case("none") || classes.is_empty() {
        return false;
    }
    classes
        .split('|')
        .any(|c| picked.iter().any(|p| p.eq_ignore_ascii_case(c.trim())))
}
