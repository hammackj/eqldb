//! What a query hands back: the shapes the pages are written against.
//!
//! Eighty-odd structs, split out of store.rs where they sat between the
//! queries that build them and the ones that do not, so a reader
//! following a query to its return type scrolled through forty
//! unrelated ones to reach it.
//!
//! These are deliberately not the database's rows. A `CreaturePage` is
//! what a page needs in the order it needs it, assembled from six
//! tables; the schema is in `super::schema`. Keeping them apart is what
//! lets a page change without a migration.

use super::*;

// By domain, split out of this file by EQLDB-204 and re-exported.
mod achievement;
mod character;
mod creature;
mod faction;
mod item;
mod quest;
mod records;
mod spell;
mod zone;

pub use achievement::*;
pub use character::*;
pub use creature::*;
pub use faction::*;
pub use item::*;
pub use quest::*;
pub use records::*;
pub use spell::*;
pub use zone::*;

/// How much of each section a game has. Zero means the section is not offered
/// for that game at all, rather than offered and empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sections {
    pub servers: i64,
    pub expansions: i64,
    pub items: i64,
    pub creatures: i64,
    pub zones: i64,
    pub recipes: i64,
    pub quests: i64,
    pub aa: i64,
    pub achievements: i64,
    pub factions: i64,
    pub spells: i64,
    /// Characters with an inventory snapshot. Not bundle data and not
    /// released by default: a profile is one player's loadout, kept local.
    pub characters: i64,
    /// Skills something is filed under — the combat and casting skills the
    /// client names, not the tradeskills, which are `recipes`.
    pub skills: i64,
    /// Patches compared. Not bundle data: a patch is something the game did,
    /// established by diffing two copies of the client's own files.
    pub patches: i64,
    /// Raids the site shows — released ones on a deployed server, all of
    /// them locally. Counted rather than assumed present: six are stated and
    /// the bar has no business offering a page that would come up empty.
    pub raids: i64,
}

/// Every section key the site gates on, which is every key
/// `hide_unreleased` asks about. Kept beside it so the two are read together;
/// a key here that is not there gates nothing, and one there that is not here
/// is missing from the startup summary.
pub const SECTION_KEYS: [&str; 13] = [
    "achievements",
    "aa",
    "characters",
    "expansions",
    "factions",
    "items",
    "patches",
    "quests",
    "servers",
    "skills",
    "spells",
    "tradeskills",
    "zones",
];

impl Sections {
    /// Zero the count of any section the caller says is not released.
    ///
    /// Done by emptying the count rather than by a second flag, so everything
    /// downstream keeps asking the one question it already asks — "has this
    /// section anything in it" — and a locked section is indistinguishable
    /// from an empty one. There is no second code path to forget.
    pub fn hide_unreleased(&mut self, open: impl Fn(&str) -> bool) {
        for (key, count) in [
            ("servers", &mut self.servers),
            ("expansions", &mut self.expansions),
            ("items", &mut self.items),
            ("zones", &mut self.zones),
            // Creatures have no section of their own — a creature page is
            // reached through a zone and is gated on "zones" — but the count
            // is displayed, so leaving it out of this list let it through on
            // the front page and the game page while every link it described
            // was a 404.
            ("zones", &mut self.creatures),
            ("tradeskills", &mut self.recipes),
            ("patches", &mut self.patches),
            ("quests", &mut self.quests),
            ("spells", &mut self.spells),
            ("aa", &mut self.aa),
            ("achievements", &mut self.achievements),
            ("factions", &mut self.factions),
            ("characters", &mut self.characters),
            ("skills", &mut self.skills),
        ] {
            if !open(key) {
                *count = 0;
            }
        }
    }

    /// Whether the search box has anything to search.
    ///
    /// Search reads items, creatures and zones and nothing else — not spells.
    /// With all three held back it returns pages of names that every link
    /// leads off a cliff, so the box is not offered.
    pub fn searchable(&self) -> bool {
        // Spells count. Left out, this said a site whose only released
        // section is spells has nothing to search — so the box was not
        // rendered and /search answered 404, on the one section actually
        // published.
        self.items > 0 || self.creatures > 0 || self.zones > 0 || self.spells > 0
    }

    /// Whether a section, named by its URL segment, has anything in it.
    ///
    /// `""` is the game's own front page, which always exists.
    pub fn has(&self, section: &str) -> bool {
        match section {
            "" => true,
            // Only where there is a choice to explain. EverQuest Legends has
            // one server, and a page listing it would say nothing.
            "servers" => self.servers > 1,
            "expansions" => self.expansions > 0,
            "zones" => self.zones > 0,
            "tradeskills" => self.recipes > 0,
            "quests" => self.quests > 0,
            "aa" => self.aa > 0,
            "achievements" => self.achievements > 0,
            "factions" => self.factions > 0,
            "spells" => self.spells > 0,
            "items" => self.items > 0,
            // Creatures have a list of their own now. It answers to the zones
            // lock, like every `/npc/` page — this is the nav key, not a
            // gate of its own, which is why `SECTION_KEYS` does not carry it.
            "npcs" => self.creatures > 0,
            // Every other arm here was written when its section was, and this
            // one was not: `patches` had a count, a gate in `hide_unreleased`
            // and an entry in the bar's own list, so it looked done from
            // three sides while `_ => false` kept it out of the bar entirely.
            "patches" => self.patches > 0,
            "characters" => self.characters > 0,
            // Beside Items, which is where a reader looks: a raid is a place
            // to get gear. Answers to the items lock as well as its own
            // count, because every page it leads to is an item page.
            "raids" => self.raids > 0 && self.items > 0,
            "skills" => self.skills > 0,
            // The Actions window's abilities. Answers to the skills lock —
            // `/abilities` is a skills page and `ability_link` gates it that
            // way — so this is the nav key rather than a gate of its own,
            // like `npcs` above. It had a route, a page and 63 rows on it and
            // no way to reach any of them but a link inside another page.
            "abilities" => self.skills > 0,
            // Creatures have detail pages but no list of their own; they are
            // reached from a zone, or by search, which is always available.
            "search" => true,
            _ => false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items == 0
            && self.creatures == 0
            && self.zones == 0
            && self.recipes == 0
            && self.quests == 0
            && self.aa == 0
            && self.achievements == 0
            && self.factions == 0
            // Spells were left out while every game had some and the answer
            // could not turn on them. Holding everything else back made a
            // game of 71,000 spells report itself as empty.
            && self.spells == 0
    }
}

/// Which sections have anything in them, without the count of what.
///
/// # Why this is a type and not a flag on `Sections`
///
/// Every reader of a section count asks `> 0` --- `has`, `searchable`,
/// `is_empty`, and `hide_unreleased`, which zeroes a held-back section
/// precisely so that everything downstream keeps asking that one question.
/// Only two places on the site print a number: the front page's cards and
/// `/about`'s census.
///
/// Answering "> 0" is far cheaper than counting. Three of the counts ---
/// items, creatures and zones --- were 61ms of *every page*, against 3.4ms
/// for the same three questions asked as `EXISTS`. See [`Store::present`].
///
/// So the cheap answer needs somewhere to live where nobody can print it.
/// A `bool` field on `Sections` saying "these are not counts" would put
/// "1 Items" one careless `@for` away; a wrapper with a private inside puts
/// it out of reach. The four questions are answered by delegating to the
/// definitions on `Sections`, so there is one copy of each rule and not two.
///
/// It is deliberately not `Copy` and deliberately not `Serialize`: nothing
/// should be able to hand one of these to a template or an API and have it
/// render as a set of figures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Present(Sections);

impl Present {
    /// Whether a section, named by its URL segment, has anything in it.
    pub fn has(&self, section: &str) -> bool {
        self.0.has(section)
    }

    /// Whether the search box has anything to search.
    pub fn searchable(&self) -> bool {
        self.0.searchable()
    }

    /// Whether the site has nothing at all.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forget any section the caller says is not released.
    pub fn hide_unreleased(&mut self, open: impl Fn(&str) -> bool) {
        self.0.hide_unreleased(open);
    }
}

impl Sections {
    /// The four questions this answers, without the figures behind them.
    ///
    /// For the two pages that need exact counts anyway: they build a
    /// `Sections`, print from it, and hand this to the chrome, so neither
    /// pays for both.
    ///
    /// # Why the counts are flattened rather than carried
    ///
    /// A `Present` built from three rows and a `Present` built from an
    /// `EXISTS` must be the same value, because they are the same answer ---
    /// and holding the counts inside would make the two compare unequal and
    /// the equality meaningless. So every field is flattened to what the
    /// questions can distinguish: `has` asks `> 0` of everything except
    /// `servers`, which asks `> 1` because a picker offering one server is
    /// not a choice. That is two thresholds, so two is as far as anything
    /// needs to count.
    ///
    /// Which also means the figures are genuinely gone, not merely private:
    /// nothing inside a `Present` remembers how much is behind a section.
    pub fn present(&self) -> Present {
        let any = |n: i64| i64::from(n > 0);
        Present(Sections {
            // The one field with a threshold of its own.
            servers: self.servers.min(2),
            expansions: any(self.expansions),
            items: any(self.items),
            creatures: any(self.creatures),
            zones: any(self.zones),
            recipes: any(self.recipes),
            quests: any(self.quests),
            aa: any(self.aa),
            achievements: any(self.achievements),
            factions: any(self.factions),
            spells: any(self.spells),
            characters: any(self.characters),
            skills: any(self.skills),
            patches: any(self.patches),
            raids: any(self.raids),
        })
    }
}

/// A recipe reconstructed from combines, as the site shows it.
#[derive(Debug, Clone, Serialize)]
pub struct ObservedView {
    pub product: String,
    pub skill: String,
    /// Attempts that raised the skill, summed across contributors.
    ///
    /// The thing a person choosing what to grind on actually compares, and
    /// the one number in the scan's `crafts` block that had nowhere to go
    /// until 0.8.
    #[serde(default)]
    pub skill_ups: u64,
    /// The skill level the combine stops granting skill-ups at.
    ///
    /// Not observable: a log says a combine happened and says nothing about
    /// the ladder it sits on. It comes from a stated recipe for the same
    /// product — see `assets/recipes.json` — so an observation and an
    /// assertion about one recipe are one row rather than two.
    #[serde(default)]
    pub trivial: Option<u32>,
    /// Whether `components` is what a person wrote down rather than what the
    /// combines revealed.
    ///
    /// A log can only report what came out of a depot, so an observed list is
    /// a floor: Sheet Metal was watched 20 times and announced one Water
    /// Flask, where the recipe takes two Small Bricks of Ore as well. A
    /// stated recipe says what the combine *takes*, so where one exists it
    /// replaces the observation for this one purpose — the counts either side
    /// of it are still the log's.
    #[serde(default)]
    pub components_stated: bool,
    /// "observed" if the components were seen in the log, "recipe" if the
    /// figure came from the book because the log never revealed any.
    pub basis: String,
    pub combines: u64,
    /// How many of those combines revealed their inputs — the denominator
    /// behind every per-combine figure, and the honest measure of how much
    /// this recipe rests on.
    pub costed: u64,
    pub successes: u64,
    pub failures: u64,
    pub components: Vec<ObservedComponentView>,
    pub unpriced: Vec<String>,
    pub contributors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservedComponentView {
    pub item: String,
    pub per_combine: f64,
    /// Combines that announced this component. Zero from the recipe book.
    pub seen_in: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AaSummary {
    pub name: String,
    pub key: String,
    pub category: String,
    /// The expansion it arrived in, where the AA window said so.
    pub expansion: String,
    /// Every class that can buy it; empty for General, Archetype and Special.
    pub classes: Vec<String>,
    pub ranks: u32,
    pub costs: Vec<Option<u32>>,
    pub description: String,
    /// How many observation rows back this ability. Zero means the catalogue
    /// lists it and nobody on file has bought it.
    pub observed_rows: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AaPage {
    pub name: String,
    pub category: String,
    pub expansion: String,
    pub classes: Vec<String>,
    pub ranks: u32,
    pub description: String,
    pub requirements: String,
    pub rows: Vec<crate::aa::RankRow>,
    /// False for an ability seen in play that the catalogue does not list.
    pub in_catalogue: bool,
    /// The game's own id, where a client dump supplied one.
    pub ability_id: Option<u32>,
    /// What each rank does, in the client's words, in rank order.
    pub rank_descriptions: Vec<String>,
}

/// One ability, as the Actions window describes it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AbilityView {
    pub name: String,
    pub tooltip_title: String,
    pub category: String,
    pub classes: Vec<String>,
    pub reuse_seconds: Option<i64>,
    pub reuse_text: String,
    pub reuse_column: String,
    pub description: Vec<String>,
    pub macro_command: String,
    pub note: String,
    /// Whether these words came out of the client rather than off a screen.
    ///
    /// Carried because the page says where its text is from, and that answer
    /// stopped being the same for every row. Most abilities are described by
    /// strings in the client's own binary. The handful filed under `Alt Adv`
    /// are alternate advancement abilities, a different system whose text
    /// lives elsewhere, and for those a transcribed tooltip is still the only
    /// source. A page that claimed the client's authority for those would be
    /// overstating it.
    pub client_text: bool,
    /// The icon on the client's spell sheets, where somebody has matched it
    /// off a tooltip (`assets/ability-icons.json`, EQLDB-108).
    ///
    /// Not a database column: nothing in a log or a bundle states an
    /// ability's art, so the store always says `None` and the web app fills
    /// it from the asset file, the way it reads the spell sheets themselves.
    pub icon: Option<u32>,
}

/// One skill, and how much of the site is filed under it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SkillRow {
    pub name: String,
    /// The highest value anybody has been seen to reach. A floor on the cap.
    pub at_least: i64,
    /// Spells and disciplines that use it, in era.
    pub spells: i64,
    /// Weapons whose tooltip names it.
    pub items: i64,
}

/// One skill's page.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SkillPage {
    pub name: String,
    /// The highest value anybody has been seen to reach. A floor on the cap.
    pub at_least: i64,
    /// The client's own number for it, where the decoder knows one. A skill
    /// reached only through a weapon tooltip has none.
    pub code: Option<i64>,
    /// `(id, name, lowest level any class reaches it at)`.
    pub spells: Vec<(u32, String, i64)>,
    pub items: Vec<String>,
    /// How many products are on file under this skill, where any are.
    ///
    /// `/skill/jewelry_making` said "Nothing is filed under this skill yet"
    /// while `/tradeskill/jewelry_making` listed sixteen products and 1,152
    /// combines. Two pages about one skill, disagreeing about whether it has
    /// anything, because neither knew the other existed.
    #[serde(default)]
    pub made: i64,
    /// Ladder achievements for this skill, in the order the client numbers
    /// them, with the name they are filed under.
    ///
    /// The client names one skill two ways: the skill window says *Jewelry
    /// Making* and *Blacksmithing*, the achievement window says *Jewelcrafting
    /// (250)* and *Smithing (200)*. Neither is a misspelling and neither is
    /// wrong; they are two of the game's own words for one thing.
    #[serde(default)]
    pub ladder: Vec<(String, i64)>,
}

/// A level the game was seen to grant a spell at.
#[derive(Debug, Clone, Default, Serialize)]
pub struct GrantedAt {
    /// 0 means it was granted without a level being gained -- a change of
    /// invocation, which says the spell is given and nothing about when.
    pub level: i64,
    pub observations: i64,
    pub contributors: i64,
}

/// Every castable spell, by both of the keys a name can be matched on.
///
/// Built once per load: the alternative is two lookups per name against
/// 34,000 rows. Two callers share it -- the wiki list and the grant log --
/// and that is the point. "How a spell name becomes a spell" is one rule, and
/// a second copy of it would drift from this one silently, in the direction
/// of matching slightly more or slightly less.
pub(super) struct SpellIndex {
    exact: BTreeMap<String, Vec<i64>>,
    loose: BTreeMap<String, Vec<i64>>,
    /// How many distinct exact keys collapse onto each loose one, which is
    /// what makes a loose match safe or not.
    loose_names: BTreeMap<String, std::collections::BTreeSet<String>>,
}

/// What a name resolved to.
pub(super) enum Resolved<'a> {
    /// Matched on the name as written.
    Exact(&'a [i64]),
    /// Matched only after collapsing punctuation.
    Loose(&'a [i64]),
    /// Collapsing punctuation reached more than one spell, so it is refused.
    Ambiguous,
    Unknown,
}

impl SpellIndex {
    pub(super) fn build(conn: &impl super::db::Queries) -> Result<SpellIndex> {
        let mut out = SpellIndex {
            exact: BTreeMap::new(),
            loose: BTreeMap::new(),
            loose_names: BTreeMap::new(),
        };
        let mut stmt = conn.prepare("SELECT id, name FROM spells WHERE class_count > 0")?;
        let rows = stmt
            .query_map(&[], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        for (id, name) in rows {
            let k = key(&name);
            let lk = crate::spells::loose_key(&name);
            out.exact.entry(k.clone()).or_default().push(id);
            out.loose.entry(lk.clone()).or_default().push(id);
            out.loose_names.entry(lk).or_default().insert(k);
        }
        Ok(out)
    }

    pub(super) fn resolve(&self, raw: &str) -> Resolved<'_> {
        let name = strip_disambiguator(raw);
        if let Some(ids) = self.exact.get(&key(name)) {
            return Resolved::Exact(ids);
        }
        let lk = crate::spells::loose_key(name);
        let Some(ids) = self.loose.get(&lk) else {
            return Resolved::Unknown;
        };
        // Collapsing punctuation merges genuinely different names -- Frost
        // Bolt and Frostbolt among them -- so a loose key covering more than
        // one is refused rather than resolved to whichever sorted first.
        // See [`crate::spells::loose_key`].
        if self.loose_names.get(&lk).map(|n| n.len()) != Some(1) {
            return Resolved::Ambiguous;
        }
        Resolved::Loose(ids)
    }
}

/// The last level the game hands spells over at.
///
/// EverQuest Legends grants spells through the early levels and then stops;
/// past 20 they have to be found, bought or taught like anywhere else. That
/// matters most for the grants that carry no level of their own — a change of
/// invocation hands over everything the new classes already qualify for, and
/// says nothing about when — because it turns "sometime" into "somewhere in
/// the first 20 levels".
///
/// **Stated, not measured.** This is a player's account of the mechanic, not
/// something the logs on file establish: the longest of them reaches level 15
/// and every grant in it is at or below that, so they are consistent with the
/// rule and cannot confirm it. What would falsify it is a single grant
/// recorded above this level, which is why `grant_census` counts them rather
/// than assuming there are none.
pub const GRANT_CEILING: i64 = 20;

/// What the client calls base-game content in its own expansion column.
///
/// Not [`SITE_GAME`](crate::bundle::SITE_GAME)'s label, which is "EverQuest
/// Legends" and names the *game*. This names the *expansion*, and the client
/// files Classic under "EverQuest" — 1,113 spells already say so, at
/// expansion order 1. Writing anything else would put the wiki's spells in a
/// group of their own beside the ones the client had already filed correctly,
/// which is the opposite of the point.
pub(super) const BASE_EXPANSION: &str = "EverQuest";

/// Its place in the release order, which is first.
pub(super) const BASE_EXPANSION_ORDER: i64 = 1;

/// The day EverQuest Legends launched, as hammackj gives it.
///
/// A constant rather than a column because there is exactly one expansion
/// and the `expansions` table is empty — the list is synthesised from these
/// consts, and a date is a fact about the game rather than about anything
/// anybody observed. It moves into the catalogue on the day a second
/// expansion needs one of its own.
pub(super) const BASE_EXPANSION_RELEASED: &str = "2026-07-28";

/// One of the game's own expansions, as its publisher announced it.
///
/// Legends is not EverQuest's release order replayed: its first expansion is
/// *Rulers of Kunark*, not *Ruins of Kunark*, with 27 zones of its own
/// choosing -- Tomar's Terrorfields among them, which no EverQuest expansion
/// had. So the catalogue in `assets/expansions.json`, which is EverQuest's,
/// cannot say which zones are in it, and this list is the game's instead.
#[derive(Debug, Clone, Copy)]
pub struct LegendsExpansion {
    /// What the client's expansion column and the publisher call it.
    pub name: &'static str,
    pub sort_order: i64,
    /// `YYYY-MM-DD`, as announced. Also the day it appears to the public:
    /// before it, only an editor sees it. See [`LegendsExpansion::is_out`].
    pub released: &'static str,
    /// The roster group its zones are filed under. `None` for Classic,
    /// which is every shown group no later expansion claims.
    pub continent: Option<&'static str>,
    /// Zones the announcement names, listed before the game's own roster
    /// can: the roster comes from Traveler achievements, and those arrive
    /// with the expansion. A zone named here and on the roster is one zone.
    pub announced_zones: &'static [&'static str],
    /// The root the client files this expansion's achievements under. Its
    /// `<Zone> Traveler`s are zones of the expansion before the roster has
    /// them -- the client ships the table ahead of the release, and the
    /// roster is read off the window, which shows only what is out.
    pub achievement_root: Option<&'static str>,
}

impl LegendsExpansion {
    /// Whether it is out on `today` (`YYYY-MM-DD`). ISO dates compare as
    /// strings.
    pub fn is_out(&self, today: &str) -> bool {
        self.released <= today
    }
}

/// Every expansion Legends has or has announced, in release order.
pub const LEGENDS_EXPANSIONS: &[LegendsExpansion] = &[
    LegendsExpansion {
        name: BASE_EXPANSION,
        sort_order: BASE_EXPANSION_ORDER,
        released: BASE_EXPANSION_RELEASED,
        continent: None,
        announced_zones: &[],
        achievement_root: None,
    },
    // https://www.everquestlegends.com/rulers-of-kunark, read 12 Nov 2026:
    // "Available Dec 8, 2026", 27 zones for levels 1 to 55, six of them by
    // name. The rest come from the client's Traveler achievements now and
    // from the roster once the game is out.
    LegendsExpansion {
        name: "Rulers of Kunark",
        sort_order: 2,
        released: "2026-12-08",
        continent: Some("Kunark"),
        // "Cabilis" is left out: the client names its two halves, East
        // Cabilis and West Cabilis, and listing the city as well would make
        // one place three.
        announced_zones: &[
            "Chardok",
            "Field of Bone",
            "Karnor's Castle",
            "The Overthere",
            "Tomar's Terrorfields",
        ],
        // The client's tree keeps EverQuest's name for the branch. On
        // 12 Nov 2026 it held 28 Travelers under it, Veksar and Chardok:
        // The Halls of Betrayal among them and no Tomar's Terrorfields --
        // EverQuest's list rather than Legends' 27, until the release says
        // which (hammackj: "We will know more after release").
        achievement_root: Some("Ruins of Kunark"),
    },
];

/// What to call the base expansion on a page.
///
/// The client's column says "EverQuest" and that is the key: it is what the
/// spell rows carry, what `EQLDB_EXPANSIONS` is matched against, and what the
/// achievement tree roots its own branch at. None of that changes here.
///
/// What changes is the word a reader sees. On a site about EverQuest Legends,
/// a column headed Expansion reading "EverQuest" says the row belongs to the
/// other game — which is the confusion the shared client causes everywhere
/// else in this codebase, and the one thing this site cannot afford to invite
/// twice. "Classic" is what a player calls it and carries no such reading.
///
/// Relabelled rather than renamed on purpose. Rewriting the stored value would
/// disagree with the client's own file, break `EQLDB_EXPANSIONS`, and have to
/// be undone every time the spell table is reloaded.
pub fn expansion_label(name: &str) -> &str {
    if name == BASE_EXPANSION {
        "Classic"
    } else {
        name
    }
}

/// The contributor name reserved for text read out of the client itself.
///
/// Not a person, and that is the point of giving it a name rather than a
/// column. The bundle contract is already exactly the right shape for this:
/// one contributor, one set of facts, replaced wholesale on ingest. Re-read
/// the binary after a patch and it replaces what the last read said, while
/// every player's own captures sit untouched beside it.
///
/// A contributor name is assigned by whoever issues the token, never chosen
/// by an uploader, so this being taken is a convention between operators
/// rather than something to defend against. Naming a person `client` would
/// give their captures the binary's precedence in [`Store::abilities`],
/// which is wrong but is a mistake to avoid, not an attack to block.
pub const CLIENT: &str = "client";

/// Keep one of two values for a field, given which source each came from.
///
/// `mine` and `theirs` say whether each value came from the source that
/// should win this field; [`Store::abilities`] passes them one way round for
/// the text the client renders and the other way round for everything the
/// client does not carry. An empty value never wins, whoever it came from,
/// so a preferred source with nothing to say still yields to one that has
/// something.
pub(super) fn prefer<T>(
    have: &mut T,
    mine: bool,
    incoming: T,
    theirs: bool,
    empty: impl Fn(&T) -> bool,
) {
    if empty(&incoming) {
        return;
    }
    if empty(have) || (theirs && !mine) {
        *have = incoming;
    }
}

/// An expansion in a list.
#[derive(Debug, Clone, Serialize)]
pub struct ExpansionView {
    pub name: String,
    pub sort_order: i64,
    /// Whether it is out today. An unreleased expansion is only ever handed
    /// to an editor; the flag is what lets the page say "releases".
    #[serde(default)]
    pub out: bool,
    /// The day it launched, `YYYY-MM-DD`, or empty where nobody has said.
    #[serde(default)]
    pub released: String,
    pub zones: u64,
    /// How many of those zones anything here has been seen in. The gap is the
    /// point: a catalogue of 63 Classic zones next to the handful somebody has
    /// actually played says plainly how much of the game is still unwritten.
    pub zones_known: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExpansionPage {
    pub name: String,
    /// The day it launched, `YYYY-MM-DD`, or empty where nobody has said.
    #[serde(default)]
    pub released: String,
    /// Whether it is out today; see [`ExpansionView::out`].
    #[serde(default)]
    pub out: bool,
    /// Whether a later expansion is out, which is what ends "Everything in
    /// Legends is Classic".
    #[serde(default)]
    pub later_out: bool,
    pub zones: Vec<ExpansionZoneView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExpansionZoneView {
    pub zone: String,
    /// Whether eqldb has a zone page worth linking to.
    pub known: bool,
}

/// A server as the picker needs it.
#[derive(Debug, Clone, Serialize)]
pub struct ServerView {
    pub server: String,
    pub display: String,
    pub ruleset: String,
    pub ruleset_display: String,
    /// The client's own label for the server's rules.
    #[serde(default)]
    pub client_ruleset: String,
    #[serde(default)]
    pub expansion: String,
    #[serde(default)]
    pub true_box: bool,
    #[serde(default)]
    pub all_access: bool,
    #[serde(default)]
    pub free_trade: bool,
    /// Whether anything has actually been observed here.
    #[serde(default)]
    pub observed: bool,
    /// Whether this ruleset shuffles loot tables. The site says so out loud:
    /// a drop recorded here is evidence about these rules and nowhere else.
    pub random_loot: bool,
    /// Whether this is the server the reader currently has chosen. Set by the
    /// web layer rather than the query, because it is a fact about the request
    /// and not about the database.
    #[serde(default)]
    pub on: bool,
}

/// What an editor says about one creature on one zone's page.
///
/// The three things a log cannot state and a photograph cannot either: what
/// the thing is *for*, where it actually stands, and which picture shows it.
///
/// # Why it carries positions at all
///
/// A marker's position is a `/loc` typed by somebody standing next to the
/// thing, so it is a body's width out by construction, and a few are further:
/// the reading is taken after the hail, and the hail happens while you are
/// still walking. Nothing downstream can correct that, because nothing
/// downstream knows where the NPC was as opposed to where the player was.
///
/// So an editor may place it, and what they place **replaces** the
/// observations for that creature in that zone rather than joining them. That
/// is what "tweak the position" means: a second pin a few feet from the first
/// is not a correction, it is a duplicate. The observations are untouched in
/// the contributor's own rows and in the bundle they came from, and the
/// editor's page lists the ones it is standing in front of — see
/// `views::npc_editor`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NpcNote {
    pub name: String,
    /// As a player names it. The creature page is keyed on this, so it is
    /// which page the note belongs to and not merely where the thing is.
    pub zone: String,
    /// The subtitle: `Banker`, `Smithing Supplies`. Nothing in the game
    /// states it, which is the whole reason this type exists.
    #[serde(default)]
    pub role: String,
    /// Anything the subtitle cannot hold.
    #[serde(default)]
    pub note: String,
    /// `npc`, `craft`, `zone`, `quest`. Carried so an editor can say that the
    /// thing they are placing is a forge rather than a person — the page
    /// counts no kills against a `craft` and words it differently.
    #[serde(default)]
    pub kind: String,
    /// Where it stands. Empty leaves every observation drawn as it was, which
    /// is the ordinary case: most edits are a subtitle and nothing else.
    #[serde(default)]
    pub spots: Vec<NpcSpot>,
    /// Shot keys, as `POST /api/shots` answered with them.
    ///
    /// **A key here is what makes that picture public.** Nothing else in the
    /// uploads directory is reachable without a sign-in, and attaching one is
    /// the decision that publishes it — see `Store::public_shot_keys`.
    #[serde(default)]
    pub shots: Vec<String>,
}

/// One position an editor placed, in map space.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NpcSpot {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub z: f64,
}
