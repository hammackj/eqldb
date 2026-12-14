//! A creature's page and its list rows: places, spawns, drops.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct CreaturePage {
    /// eqldb's own id — see [`npc_id`].
    pub id: String,
    pub name: String,
    /// The zone this page is scoped to, or `None` for the pooled view a link
    /// with no zone in hand resolves to.
    #[serde(default)]
    pub zone: Option<String>,
    /// Every death seen. On a zone page this is that zone's, and equals what
    /// the places below it add up to; on a pooled page it is the parser's
    /// whole tally, which can exceed them — see `unplaced`.
    pub kills: u64,
    /// Deaths counted in `kills` that no place could be found for: recorded
    /// before the log said which zone you were in, or left out of the
    /// bestiary as a summoned pet. Zero on a zone page, where the question
    /// cannot arise.
    #[serde(default)]
    pub unplaced: u64,
    /// Positions somebody walked to and wrote down, one per spawn point.
    /// Curated pins: see [`CreatureMarker`]. Kill positions are `spots`.
    pub markers: Vec<CreatureMarker>,
    /// What an editor wrote about this creature on this page: the subtitle a
    /// merchant's window never states, and the pictures somebody attached.
    #[serde(default)]
    pub note: Option<NpcNote>,
    /// Where this creature was standing when it died, one row per kill that
    /// had a `/loc` beside it. Raw where `markers` is curated, and several
    /// per creature is the answer rather than noise: see [`CreatureKillSpot`].
    pub spots: Vec<CreatureKillSpot>,
    pub places: Vec<CreaturePlace>,
    pub melee: Vec<MeleeRow>,
    /// What it cast, per spell and tier (EQLDB-197).
    #[serde(default)]
    pub casts: Vec<CastRow>,
    /// Whether a raid names this creature as an encounter. Where it does and
    /// nothing was seen cast, the page says "no casts recorded" rather than
    /// leaving the section out: Innoruuk has 79 kills and no cast line, and
    /// silence there would read as an oversight.
    #[serde(default)]
    pub encounter: bool,
    pub drops: Vec<CreatureDrop>,
    /// What killing it does to standing, where the log could attribute it.
    pub faction: Vec<FactionRow>,
    /// What handing things to this creature is worth.
    pub turnins: Vec<TurnInRow>,
    /// Level and rarity, where somebody has considered it.
    pub considered: Option<ConsiderView>,
    /// How it comes back, where somebody has established it.
    pub spawn: Option<SpawnView>,
    /// The `Hunter of <Zone>` achievements that ask for this creature.
    ///
    /// The game's own list of what is worth hunting where — 46 achievements
    /// naming 268 creatures between them, which is the only enumeration of
    /// named mobs Legends has. A creature knowing it is on one is how the
    /// list gets back to the page.
    pub hunters: Vec<String>,
    /// Every difficulty tier this creature has been looted at.
    pub difficulties: Vec<u8>,
    /// Which tier the loot below is narrowed to, if any.
    pub difficulty: Option<u8>,
}

/// Where a creature was standing when it died.
///
/// The read side of `creature_spots`. Unlike [`CreatureMarker`] this is not
/// one row per spawn point — it is one row per *kill*, and two readings twenty
/// units apart are two sightings rather than one place measured twice.
/// Whether that is one wandering spawn or two spawn points is a question for
/// whatever draws them, and the answer changes as more arrive, so nothing
/// here may average or dedupe them.
///
/// `gap` is the seconds between the death and the reading, and it is carried
/// rather than filtered on. A one-second reading is a corpse; a nine-second
/// one is where somebody had wandered to by the time they typed. Both are
/// worth keeping and they are not worth the same, which is a distinction only
/// the number can make.
#[derive(Debug, Clone, Serialize)]
pub struct CreatureKillSpot {
    pub zone: String,
    /// The archive the position plots against. Empty where no log has paired
    /// this zone with one yet, which means the spot cannot reach a map — the
    /// creature page can still say where it was.
    pub zone_short: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Seconds between the death and the reading. See the type's own note.
    pub gap: i64,
    /// When, seconds since the epoch.
    pub at: i64,
}

/// One place a creature was seen standing, in EQ map coordinates.
///
/// One row per spawn point, not per sighting: a zone holds several spawns
/// sharing a name, and they are separate positions rather than repeat
/// readings of one.
///
/// This comes from `markers` — somebody walked up to the thing, hailed it and
/// typed `/loc`, then wrote down what it was for. It is **not** a
/// [`crate::bundle::CreatureSpotRow`], which is where a creature was standing
/// when it died and is raw where this is curated. The two were both called
/// `CreatureSpot` for a while, in two crates, meaning two different facts;
/// this one is a marker and now says so.
#[derive(Debug, Clone, Serialize)]
pub struct CreatureMarker {
    pub zone: String,
    /// What the player wrote down that it is for, or empty.
    pub role: String,
    /// `npc` for something that stands there, `craft` for a forge or an
    /// oven. An object is not a creature with an odd name, and the page
    /// should not call it one.
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// How a creature comes back, as a page needs it.
///
/// `seconds` is already resolved against the game default, and
/// `seconds_is_default` says which it is — the difference between "somebody
/// timed this one" and "this is the ordinary timer and nobody has said
/// otherwise", which a reader deciding whether to trust it needs.
#[derive(Debug, Clone, Serialize)]
pub struct SpawnView {
    pub kind: crate::bundle::SpawnKind,
    pub seconds: Option<u32>,
    pub seconds_is_default: bool,
    pub lockout: Option<crate::bundle::Lockout>,
    pub evidence: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConsiderView {
    pub levels: Vec<crate::bundle::ConsiderLevel>,
    pub rare: bool,
    pub raid: bool,
    pub considers: u64,
}

/// What a zone yields to forage, as a page shows it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ZoneForage {
    /// Items, commonest first. Empty where every attempt found nothing.
    pub items: Vec<ZoneForagedItem>,
    /// Attempts that yielded something.
    pub hits: u64,
    /// Attempts that yielded nothing.
    pub empty: u64,
}

impl ZoneForage {
    pub fn attempts(&self) -> u64 {
        self.hits + self.empty
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneForagedItem {
    pub item: String,
    pub item_key: String,
    pub times: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreaturePlace {
    pub zone: String,
    pub mode: String,
    pub difficulty: u8,
    pub kills: u64,
    pub deaths_to_it: u64,
    pub health_samples: u64,
    pub health_min: u64,
    pub health_max: u64,
    /// Present only when a single contributor supplied the samples.
    pub health_median: Option<u64>,
    pub max_hit: u64,
    pub first_seen: i64,
    pub last_seen: i64,
    pub contributors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MeleeRow {
    /// Solo, open, and so on — the same mode the loot rows carry.
    pub mode: String,
    pub difficulty: u8,
    pub stance: String,
    pub swings: u64,
    pub hits: u64,
    pub misses: u64,
    pub avoided: u64,
    pub damage: u64,
    pub max_hit: u64,
}

/// One spell a creature was seen using, at one tier.
///
/// Three counts that are never added: `casts` is the `begins casting` line,
/// `hits` is direct damage landing and `ticks` is damage over time. A
/// dragon's breath is never announced and only lands; Avatar Power is
/// announced 173 times and lands 323. Each is true, and a total would be
/// none of them.
#[derive(Debug, Clone, Serialize)]
pub struct CastRow {
    pub mode: String,
    pub difficulty: u8,
    /// As the log wrote it.
    pub spell: String,
    /// Every spell in the game's tables by that name. One is a link; several
    /// means the log cannot say which, and the page must not pick.
    pub spell_ids: Vec<i64>,
    pub casts: u64,
    pub hits: u64,
    /// The spread of `hits`; both 0 where nothing landed.
    pub damage_min: u64,
    pub damage_max: u64,
    /// The resist the damage line named, `""` where none did.
    pub element: String,
    pub ticks: u64,
    pub tick_damage: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatureDrop {
    /// The base item. Grades of it are in `grades`.
    pub item: String,
    pub zones: Vec<String>,
    pub looted: u64,
    pub quantity: u64,
    pub first_seen: i64,
    pub last_seen: i64,
    pub contributors: u64,
    /// Which grades of this item the creature was seen dropping, ascending.
    /// A lone entry at tier 0 is an ordinary ungraded item.
    pub grades: Vec<DropGrade>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DropGrade {
    pub tier: u8,
    pub looted: u64,
    pub quantity: u64,
    pub last_seen: i64,
}

/// `grade:times` pairs as the drops table stores them.
///
/// `quantity` comes back zero: the fold records how often each grade dropped
/// and not how many items each drop was, and a zero there means unrecorded
/// rather than none — a grade cannot have been looted without an item.
pub(crate) fn parse_grades(packed: &str, last_seen: i64) -> Vec<DropGrade> {
    let mut by: std::collections::BTreeMap<u8, u64> = std::collections::BTreeMap::new();
    for part in packed.split(',') {
        let Some((g, n)) = part.trim().split_once(':') else {
            continue;
        };
        let (Ok(g), Ok(n)) = (g.trim().parse::<u8>(), n.trim().parse::<u64>()) else {
            continue;
        };
        *by.entry(g).or_default() += n;
    }
    by.into_iter()
        .map(|(tier, looted)| DropGrade {
            tier,
            looted,
            quantity: 0,
            last_seen,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatureList {
    pub rows: Vec<CreatureListRow>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatureListRow {
    pub name: String,
    pub kills: u64,
    /// Zones it has been met in.
    pub zones: u64,
    /// Distinct items seen dropping from it.
    pub items: u64,
    /// The lowest level anybody has considered it at, where anybody has.
    pub level: Option<u32>,
    pub rare: bool,
    /// The zone this row is about, or empty for a creature filed in none —
    /// known from a kill line, a drop or a Hunter achievement and never
    /// placed. A row is one zone now, because a page is.
    #[serde(default)]
    pub zone: String,
}
