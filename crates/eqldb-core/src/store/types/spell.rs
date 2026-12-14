//! Spells: the client's file, the wiki's tags, the list, and a spell's page.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// How a spell list is ordered.
///
/// Level is the one people actually want — "what can my Druid learn next" is
/// a question about level, not about the alphabet — but it needs care. A
/// spell has a level *per class*, so ordering by level only means one thing
/// once a class is chosen. Without one, the earliest level any class can cast
/// it is the closest honest answer, and the page says which it is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpellSort {
    Name,
    /// Reverse alphabetical. Not the same thing as high level first, which is
    /// what somebody reaching for it usually wants: Z-A opens on Zuriki at 67
    /// and Zumaik at 55, because it is sorting the alphabet, not the game.
    NameDesc,
    Level,
    /// Highest first, which is where the current content is.
    #[default]
    LevelDesc,
    Mana,
    /// Longest first: the answer to "what is worth recasting".
    Duration,
    /// Slowest first, which is the interesting end.
    CastTime,
}

/// Shorter than this and the trigram index has nothing to look up.
///
/// FTS5's trigram tokenizer indexes three-character runs, so a one or two
/// character needle cannot be answered from it at all — not slowly, but
/// wrongly, returning nothing. Those fall back to the scan.
pub(crate) const TRIGRAM_MIN: usize = 3;

/// The lowest value in the class-level column that is not a real level.
///
/// Player levels stop at 130 and the data then jumps straight to 250 and 254 —
/// 630 rows at 250, all "Dichotomic Shielding Trigger" and its like, and
/// 25,554 at 254, the abilities a class has without ever learning them at a
/// level: AA-granted spells, disciplines, the NPC-only copies. 255 never
/// arrives, being dropped at import as "this class cannot cast it".
///
/// They are levels the way 0 is a level, so highest-first treats them the way
/// lowest-first already treats 0, and sorts them last. Without this, "highest
/// level first" opens on 10,216 spells nobody reaches before the first real
/// level-130 line.
impl SpellSort {
    /// Read a sort back from a query string, falling back to the default
    /// rather than erroring — a bad `sort=` in a URL should give a page.
    pub fn parse(s: &str) -> SpellSort {
        match s {
            "name" => SpellSort::Name,
            "name-desc" => SpellSort::NameDesc,
            "level" => SpellSort::Level,
            "mana" => SpellSort::Mana,
            "duration" => SpellSort::Duration,
            "cast" => SpellSort::CastTime,
            _ => SpellSort::LevelDesc,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SpellSort::Name => "name",
            SpellSort::NameDesc => "name-desc",
            SpellSort::Level => "level",
            SpellSort::LevelDesc => "level-desc",
            SpellSort::Mana => "mana",
            SpellSort::Duration => "duration",
            SpellSort::CastTime => "cast",
        }
    }

    /// The ORDER BY, always ending in the name so that ties are stable and
    /// paging cannot show the same spell twice.
    ///
    /// `by_class` says whether the query joined `spell_classes`, in which case
    /// that class's own level is available and is the right one to sort on.
    pub(crate) fn sql(self, by_class: bool) -> &'static str {
        match self {
            SpellSort::Name => "s.name, s.id",
            SpellSort::NameDesc => "s.name DESC, s.id",
            SpellSort::Level if by_class => "lvl, s.name, s.id",
            SpellSort::LevelDesc if by_class => concat!(
                "CASE WHEN lvl = 0 OR lvl >= ",
                not_a_level!(),
                " THEN 1 ELSE 0 END, lvl DESC, s.name, s.id"
            ),
            SpellSort::LevelDesc => concat!(
                "CASE WHEN s.min_level = 0 OR s.min_level >= ",
                not_a_level!(),
                " THEN 1 ELSE 0 END, s.min_level DESC, s.name, s.id"
            ),
            // Without a class, `min_level` is the earliest anybody can cast
            // it. Spells nobody can cast have 0 and would otherwise lead the
            // page, so they sort last.
            SpellSort::Level => {
                "CASE WHEN s.min_level = 0 THEN 1 ELSE 0 END, s.min_level, s.name, s.id"
            }
            SpellSort::Mana => "s.mana, s.name, s.id",
            SpellSort::Duration => "s.duration_ticks DESC, s.name, s.id",
            SpellSort::CastTime => "s.cast_ms DESC, s.name, s.id",
        }
    }
}

/// The file `tools/import-spells.py` writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpellFile {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub spells: Vec<SpellRecord>,
}

/// One spell as the game's own file records it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpellRecord {
    pub id: u32,
    pub name: String,
    /// Which progression it belongs to, or empty. The client numbers these
    /// the same across both games.
    ///
    /// Not what the site groups ranks by; see `upgrade_of`. 398 of this
    /// column's values are small numbers that group nothing — line 83 holds
    /// 2,083 spells including Knee Strike, Rampage and Shield of Songs.
    #[serde(default)]
    pub line: String,
    /// The group of ranks this belongs to: Knee Strike I through XVII share
    /// one. A group id and not a spell id, though 1,085 of the 8,352 groups
    /// are led by a number that is also their first rank's — group 9519 is
    /// the ranks of Pyre of the Forsaken while spell 9519 is Pelzia's Gift.
    #[serde(default)]
    pub upgrade_of: i64,
    /// The spell cast back on the caster, or zero. `*%R` in a description.
    #[serde(default)]
    pub recourse: i64,
    /// Hate the spell adds, which a sentence quotes as `%H`.
    #[serde(default)]
    pub hate: i64,
    /// How many hits it lasts, quoted as `%L`.
    #[serde(default)]
    pub hit_number: i64,
    /// How many it can strike, quoted as `%T`.
    #[serde(default)]
    pub max_targets: i64,
    /// Endurance it costs. A discipline spends this instead of mana.
    #[serde(default)]
    pub endurance: i64,
    /// The client's kind: 1 for a discipline, 2 for the smaller set of
    /// activated abilities beside them, 0 for a spell. Carried as the number
    /// because what separates 1 from 2 has not been established.
    #[serde(default)]
    pub discipline: i64,
    /// A second hate number, quoted as `%M`.
    #[serde(default)]
    pub bonus_hate: i64,
    /// How long an area effect has to find targets, in milliseconds.
    #[serde(default)]
    pub aoe_duration: i64,
    /// The expansion that owns it, by name, or empty.
    #[serde(default)]
    pub expansion: String,
    /// That expansion's place in the release order, or zero.
    #[serde(default)]
    pub expansion_order: i64,
    /// Class to the level it becomes available. A class that cannot cast the
    /// spell is absent rather than present with a sentinel.
    #[serde(default)]
    pub classes: std::collections::BTreeMap<String, i64>,
    #[serde(default)]
    pub mana: i64,
    #[serde(default)]
    pub range: i64,
    #[serde(default)]
    pub aoe_range: i64,
    #[serde(default)]
    pub cast_ms: i64,
    #[serde(default)]
    pub recovery_ms: i64,
    #[serde(default)]
    pub recast_ms: i64,
    #[serde(default)]
    pub duration_formula: i64,
    #[serde(default)]
    pub duration_ticks: i64,
    #[serde(default)]
    pub resist: i64,
    #[serde(default)]
    pub target: i64,
    #[serde(default)]
    pub skill: i64,
    #[serde(default)]
    pub icon: u32,
    #[serde(default)]
    pub gem_icon: u32,
    #[serde(default)]
    pub effects: Vec<crate::spells::Effect>,
    #[serde(default)]
    pub reagents: Vec<Reagent>,
    #[serde(default)]
    pub description: String,
    /// What the client prints when it is cast, lands and fades. The only
    /// part of a spell record a log ever shows.
    #[serde(default)]
    pub messages: std::collections::BTreeMap<String, String>,
}

/// An item a cast needs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Reagent {
    pub item_id: u32,
    #[serde(default = "one")]
    pub count: u32,
    /// Whether casting uses it up. A focus item is required but handed back,
    /// the same distinction a tradeskill tool has.
    #[serde(default)]
    pub consumed: bool,
}

pub(crate) fn one() -> u32 {
    1
}

/// The equipment slots a character wears something in, lower-cased.
///
/// Everything else the client can write in the Location column -- `General1`,
/// `Bank2`, `Any Slot`, the cursor -- describes a bag, and is kept but not
/// counted as worn.
pub(crate) const WORN_SLOTS: [&str; 23] = [
    // EverQuest Legends renames the charm and power source slots to `ANY`,
    // because any item you can use goes in them. Both spellings are accepted:
    // the client is what writes this column and it has been renamed once
    // already, so a dump taken before or after should read the same here.
    "any slot",
    "any",
    "charm",
    "power source",
    "ear",
    "head",
    "face",
    "neck",
    "shoulders",
    "arms",
    "back",
    "wrist",
    "range",
    "ranged",
    "hands",
    "primary",
    "secondary",
    "fingers",
    "chest",
    "legs",
    "feet",
    "waist",
    "ammo",
];

/// Where one row of a dump sits: which equipment slot, and how deep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotAt<'a> {
    /// The equipment slot, with any `-SlotN` cut off.
    pub equipment: &'a str,
    /// 0 for the item itself, 1..n for what is socketed into it.
    pub aug: i64,
    pub worn: bool,
}

/// Read the client's Location column.
///
/// `Chest` is the breastplate. `Chest-Slot1` is the augment in it -- and that
/// distinction is the reason this column is kept at all. The site can say
/// which exaltation Fangol drops; it cannot say which one is socketed into
/// the piece a character is actually wearing, because that is a choice the
/// player made and only the dump records it.
///
/// `General1-Slot3` has the same shape and is not worn: the suffix says where
/// in a container something sits, and a container is only an equipment slot
/// if its prefix is one.
pub fn parse_slot(slot: &str) -> SlotAt<'_> {
    let slot = slot.trim();
    let (equipment, aug) = match slot.rsplit_once("-Slot") {
        Some((head, n)) => match n.trim().parse::<i64>() {
            Ok(n) => (head.trim(), n),
            // `-Slot` followed by something that is not a number is part of
            // the name, not a socket.
            Err(_) => (slot, 0),
        },
        None => (slot, 0),
    };
    let worn = WORN_SLOTS.contains(&equipment.to_ascii_lowercase().as_str());
    SlotAt {
        equipment,
        aug,
        worn,
    }
}

/// The file `tools/import-wiki-spells.py` writes.
///
/// Names, and nothing else. The matching happens here rather than in the
/// importer so the rules for turning a name into a spell live in one place —
/// the same [`key`] and [`spells::loose_key`] every other lookup uses — and
/// cannot drift into a second Python copy of themselves.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WikiSpellFile {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub names: Vec<String>,
}

/// What a wiki cross-reference did, in enough detail to check it.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct WikiTagged {
    /// Names in the file.
    pub names: usize,
    /// Names that found a castable spell.
    pub matched: usize,
    /// …of those, ones that needed the punctuation-insensitive key.
    pub loosely: usize,
    /// Names whose loose key covered more than one real spell name, so it was
    /// refused rather than guessed at.
    pub ambiguous: usize,
    /// Spells whose expansion was changed by this.
    pub retagged: usize,
    /// …of those, ones that had said something else.
    pub overwritten: usize,
}

/// What an era filter is holding back, and why.
///
/// Two numbers rather than one, because they are two different claims. A
/// spell above the cap has been *shown* to be out of era: the file names a
/// level and the level is too high. A spell with no level has been shown
/// nothing — its column reads 0, or one of the sentinels that mean "no class
/// reaches this" — so hiding it is a decision about what a spell book can
/// contain, not a measurement.
///
/// Reported separately so a page can say which is which. Summed into one
/// "hidden" count they would read as a single confident statement, and the
/// larger half of it would be the half nothing established.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct SpellEra {
    /// The cap the counts below were taken against.
    pub cap: i64,
    /// Castable spells at a level from 1 to the cap.
    pub in_era: i64,
    /// Castable spells whose level is above the cap.
    pub above: i64,
    /// Castable spells with no level on file — 0, or a sentinel.
    pub unlevelled: i64,
}

/// A spell in a list.
#[derive(Debug, Clone, Serialize)]
pub struct SpellRow {
    pub id: u32,
    pub name: String,
    pub mana: i64,
    pub icon: u32,
    pub duration_formula: i64,
    pub duration_ticks: i64,
    pub resist: i64,
    pub target: i64,
    pub skill: i64,
    /// The earliest level anybody can cast it, 0 if nobody can.
    pub min_level: i64,
    pub class_count: usize,
    pub description: String,
    pub effects: Vec<crate::spells::Effect>,
    /// What a description sentence can quote by name.
    ///
    /// The list renders the same sentences the spell page does, so it needs
    /// the same columns. Without them a sentence reading "up to %T nearby
    /// enemies" rendered `%T` verbatim in the list and `8` on the page —
    /// which is one spell described two ways by one site.
    pub recourse: i64,
    pub hate: i64,
    pub bonus_hate: i64,
    pub aoe_duration: i64,
    pub hit_number: i64,
    pub max_targets: i64,
}

/// The numbers a spell page's sentences quote, gathered from the row.
pub fn quoted(p: &SpellPage) -> crate::spells::Quoted {
    crate::spells::Quoted {
        recourse: p.recourse,
        hate: p.hate,
        bonus_hate: p.bonus_hate,
        aoe_duration: p.aoe_duration,
        hit_number: p.hit_number,
        max_targets: p.max_targets,
        skill: p.skill,
    }
}

/// The same, for a row in a list. See [`quoted`].
pub fn quoted_row(r: &SpellRow) -> crate::spells::Quoted {
    crate::spells::Quoted {
        recourse: r.recourse,
        hate: r.hate,
        bonus_hate: r.bonus_hate,
        aoe_duration: r.aoe_duration,
        hit_number: r.hit_number,
        max_targets: r.max_targets,
        skill: r.skill,
    }
}

/// Everything about one spell.
#[derive(Debug, Clone, Serialize)]
pub struct SpellPage {
    pub id: u32,
    pub name: String,
    /// Whether anybody can actually get it.
    ///
    /// False keeps the page and takes it out of every list and the search —
    /// see [`Store::mark_unobtainable`]. The page says so, because a reader
    /// who followed a link here from somewhere else deserves the reason
    /// rather than a page that looks like every other one.
    pub obtainable: bool,
    /// The progression this belongs to, and its members in level order.
    /// Empty for a spell the client puts in no line.
    ///
    /// Carried but not used to group: see `upgrade_of`, which is what the
    /// spell line on the page is built from.
    #[serde(default)]
    pub line: String,
    /// The rank group. Zero for a spell in none.
    #[serde(default)]
    pub upgrade_of: i64,
    /// Spells this one's description names with `*<id>`.
    #[serde(skip)]
    pub refs: Vec<crate::spells::SpellRef>,
    #[serde(default)]
    pub recourse: i64,
    #[serde(default)]
    pub hate: i64,
    #[serde(default)]
    pub hit_number: i64,
    #[serde(default)]
    pub max_targets: i64,
    /// Endurance it costs. A discipline spends this instead of mana.
    #[serde(default)]
    pub endurance: i64,
    /// 1 for a discipline, 2 for the activated abilities beside them, 0 for
    /// a spell.
    #[serde(default)]
    pub discipline: i64,
    /// A second hate number, quoted as `%M`.
    #[serde(default)]
    pub bonus_hate: i64,
    /// How long an area effect has to find targets, in milliseconds.
    #[serde(default)]
    pub aoe_duration: i64,
    #[serde(default)]
    pub expansion: String,
    #[serde(default)]
    pub line_members: Vec<(u32, String, i64)>,
    /// Items carrying this spell as an effect, and how — worn, click, proc.
    /// Only ones eqldb has met; see `items_with_effect`.
    #[serde(default)]
    pub on_items: Vec<(String, String)>,
    /// How many there are in all, which can exceed what is listed.
    #[serde(default)]
    pub on_items_total: i64,
    pub mana: i64,
    pub range: i64,
    pub aoe_range: i64,
    pub cast_ms: i64,
    pub recovery_ms: i64,
    pub recast_ms: i64,
    pub duration_formula: i64,
    pub duration_ticks: i64,
    pub resist: i64,
    pub target: i64,
    pub skill: i64,
    pub icon: u32,
    pub gem_icon: u32,
    pub description: String,
    pub effects: Vec<crate::spells::Effect>,
    pub reagents: Vec<Reagent>,
    pub messages: std::collections::BTreeMap<String, String>,
    pub classes: Vec<(String, i64)>,
    /// Items that grant the spell: scrolls that scribe it, gear that casts it.
    pub items: SpellItems,
    /// Item names for `reagents`, where an inventory dump has taught eqldb the
    /// id. `None` where it has not, and the page shows the bare number.
    pub reagent_names: Vec<Option<String>>,
}

/// Everything on file that grants one spell.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SpellItems {
    /// Items whose name is the spell's with a word in front. Inferred from
    /// the name and nothing else.
    pub scrolls: Vec<String>,
    /// Items whose tooltip names the spell as an effect.
    pub effects: Vec<SpellItem>,
}

impl SpellItems {
    pub fn is_empty(&self) -> bool {
        self.scrolls.is_empty() && self.effects.is_empty()
    }
}

/// An item that casts a spell, seen from the spell's side.
#[derive(Debug, Clone, Serialize)]
pub struct SpellItem {
    pub item: String,
    /// proc, click, charge, worn or focus.
    pub kind: String,
    pub detail: String,
}

/// A spell an item casts, seen from the item's side.
#[derive(Debug, Clone, Serialize)]
pub struct ItemSpell {
    pub kind: String,
    /// The tooltip's own wording.
    pub spell: String,
    pub detail: String,
    /// Set only where that wording names a spell the database holds.
    pub spell_id: Option<u32>,
    /// The upgrade rank the tooltip's wording carried, where it carried one.
    /// The spell it links to is the base; this says which copy was seen.
    pub rank: Option<u8>,
}
