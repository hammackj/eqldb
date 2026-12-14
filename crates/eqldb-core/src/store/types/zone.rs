//! Zones: the list, a zone's page, its creatures, markers and loot.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct ZoneSummary {
    /// Which landmass, from the game's Explorer achievements. Empty for a
    /// zone somebody has been to that the roster does not name.
    pub continent: String,
    /// Whether anything at all has been filed here. False for a zone the
    /// game has that nobody has walked into — 110 of the 140 at the moment.
    pub visited: bool,
    pub name: String,
    /// Zero means no creature profile mentions this zone, not that it is
    /// empty — see [`Store::zones`].
    pub creatures: i64,
    pub kills: i64,
    pub items: i64,
    /// What level the creatures here are, where anybody has considered any.
    /// `None` where nobody has, which is a different thing from a zone whose
    /// creatures are all level 1.
    pub levels: Option<ZoneLevels>,
}

/// The levels of the creatures filed in one zone.
///
/// The question a hunting ground has to answer, and the reason both numbers
/// are here: a range alone cannot separate Kedge Keep, where two level 1 fish
/// swim among forty-somethings, from a zone that really does run 1 to 53.
///
/// **Every distinct creature-and-level pair counts once.** Not weighted by
/// kills or by consider counts, both of which describe what the contributor
/// chose to fight or click on rather than what stands in the zone. A creature
/// met at two levels contributes both, because both are spawns a hunter can
/// walk into.
///
/// A level is only ever read from a consider line, so this covers the
/// creatures somebody has considered and not the zone's whole population —
/// `creatures` says how many that was, against the zone's own count beside it.
#[derive(Debug, Clone, Serialize)]
pub struct ZoneLevels {
    pub low: u32,
    pub high: u32,
    /// The mean over those same pairs.
    pub mean: f64,
    /// How many creatures the levels were read from.
    pub creatures: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZonePage {
    pub name: String,
    pub creatures: Vec<ZoneCreature>,
    pub drops: Vec<ZoneLoot>,
    /// What the zone's reward chest has given, by mode and difficulty. Kept
    /// out of `drops`, whose sources are creatures (EQLDB-251).
    #[serde(default)]
    pub chest: Vec<ZoneChestLoot>,
    pub merchants: Vec<(String, i64)>,
    /// Quests whose giver stands in this zone.
    pub quests: Vec<QuestView>,
    /// What forage has yielded here, and how often it has yielded nothing.
    pub forage: ZoneForage,
    /// The archive this zone's map is drawn from, when somebody has walked it.
    pub zone_short: Option<String>,
    /// Things somebody stood next to and wrote down the position of.
    pub markers: Vec<ZoneMarkerView>,
}

/// One marker as a page wants it: where it is, and whether it goes anywhere.
#[derive(Debug, Clone, Serialize)]
pub struct ZoneMarkerView {
    pub name: String,
    /// EQ map coordinates, which is also what the exported SVG's viewBox is
    /// in — so drawing this needs no projection, only `cy = -y`.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub kind: String,
    /// What the player wrote the thing down as — `Banker`, `Ranger
    /// Guildmaster`. Empty for most.
    pub role: String,
    /// The name to link to, when eqldb holds a creature page for it.
    pub page: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneCreature {
    pub name: String,
    /// Every level it has been considered at, lowest first. Empty where
    /// nobody has considered it — which is most of them, and is why the
    /// column is blank rather than zero.
    pub levels: Vec<u32>,
    /// The client interjected "- a rare creature -" when considered.
    ///
    /// Asymmetric evidence, and the zone page has to word it that way: the
    /// mark proves a rare exists, its absence proves only that nobody has
    /// met one.
    pub rare: bool,
    /// A raid target, from the spawn registry rather than from a consider.
    ///
    /// Nothing in a consider line says so. 428 consider lines carry exactly
    /// one interjection — "- a rare creature -", 53 times — and Cazic-Thule
    /// cons with none at all, so the game does not mark a raid mob the way it
    /// marks a rare one. What does mark one is `spawn_rules.kind =
    /// 'instanced'`, which is asserted by hand in assets/spawn-rules.json
    /// because a weekly lockout is not something a log states either.
    pub raid: bool,
    /// Summed over every difficulty the creature was met at here.
    pub kills: u64,
    pub deaths_to_it: u64,
    pub health_min: u64,
    pub health_max: u64,
    pub max_hit: u64,
    /// The same creature per mode and tier. More than one entry means the
    /// zone is played at several difficulties, not that there are several
    /// creatures.
    pub tiers: Vec<ZoneCreatureTier>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneCreatureTier {
    pub mode: String,
    pub difficulty: u8,
    pub kills: u64,
    pub deaths_to_it: u64,
    pub health_min: u64,
    pub health_max: u64,
    pub max_hit: u64,
}

/// One item looted in a zone, with every creature there seen to drop it.
///
/// The totals are the sum over `sources`, so the summary and the detail can
/// never disagree.
#[derive(Debug, Clone, Serialize)]
pub struct ZoneLoot {
    pub item: String,
    pub looted: u64,
    pub quantity: u64,
    pub last_seen: i64,
    pub sources: Vec<ZoneLootSource>,
}

/// One item from a zone's reward chest, at one mode and difficulty.
///
/// No rate. Completions are counted nowhere, so this is what the chest has
/// been seen to give and how often, not a chance (EQLDB-251).
#[derive(Debug, Clone, Serialize)]
pub struct ZoneChestLoot {
    pub mode: String,
    pub difficulty: i64,
    pub item: String,
    pub looted: u64,
    pub quantity: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneLootSource {
    pub npc: String,
    pub looted: u64,
    pub quantity: u64,
    pub last_seen: i64,
}
