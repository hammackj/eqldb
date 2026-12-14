//! Characters: profiles, snapshots, gear, and what a profile file says.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// What `load_profile` did.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProfileLoad {
    pub worn: usize,
    pub carried: usize,
    /// Whether a snapshot for this character at this moment was already held.
    pub replaced: bool,
}

/// A character with at least one snapshot on file.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CharacterRow {
    pub character: String,
    pub character_key: String,
    pub server: String,
    pub server_key: String,
    pub snapshots: i64,
    pub last_seen: i64,
    pub level: i64,
}

/// One inventory dump.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub id: i64,
    pub character: String,
    pub server: String,
    pub taken_at: i64,
    pub build: String,
    pub build_from: String,
    pub build_context: String,
    pub build_away: i64,
    pub level: i64,
    pub source: String,
}

/// One row of one dump.
#[derive(Debug, Clone, Default, Serialize)]
pub struct GearRow {
    pub slot: String,
    /// The catalogue's icon number, where one is known.
    pub icon: Option<i64>,
    pub slot_key: String,
    pub worn: bool,
    pub aug: i64,
    pub slots: i64,
    pub item: String,
    pub base_key: String,
    pub grade: i64,
    pub item_id: Option<i64>,
    pub count: i64,
    pub known: bool,
}

/// What folding the observations into the catalogue came to.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct AaFold {
    /// Unpriced ranks the observations answered.
    pub filled: usize,
    /// Ranks where the observation agreed with what was already stated.
    pub confirmed: usize,
    /// Ranks where it did not. Nothing is overwritten; the count is the point.
    pub disagreed: usize,
}

/// What the grant log came to.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct GrantCensus {
    pub spells: i64,
    pub unmatched: i64,
    pub rows: i64,
    /// Grants recorded above [`GRANT_CEILING`]. One falsifies the rule.
    pub above_ceiling: i64,
    /// Grants with no level, matched to a spell nobody reaches inside the
    /// ceiling. Either the rule is wrong or the match is.
    pub beyond_reach: i64,
}

/// The file `tools/import-profile.py` writes.
///
/// Not a bundle. A bundle is a contributor's statement about the game and is
/// replaced whole when they say it again; this is one character's inventory at
/// one moment, it names no contributor, and nothing exports it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileFile {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub game: String,
    pub character: String,
    pub server: String,
    pub taken_at: i64,
    /// `WAR/BRD/SHM`, or empty when the parser history had nothing to say.
    #[serde(default)]
    pub build: String,
    /// Which record the build came from -- `encounter`, `level`, `boss kill`,
    /// `stated` -- and how far from the moment it was.
    #[serde(default)]
    pub build_from: String,
    #[serde(default)]
    pub build_context: String,
    #[serde(default)]
    pub build_away: i64,
    #[serde(default)]
    pub level: i64,
    #[serde(default)]
    pub gear: Vec<ProfileGear>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileGear {
    /// The client's `Location`, verbatim.
    pub slot: String,
    pub item: String,
    #[serde(default)]
    pub grade: i64,
    #[serde(default)]
    pub item_id: Option<i64>,
    #[serde(default = "one_i64")]
    pub count: i64,
    /// The dump's `Slots` column: how many sockets the item has.
    #[serde(default)]
    pub slots: i64,
}

pub(crate) fn one_i64() -> i64 {
    1
}

/// The file `assets/unobtainable-spells.json` holds.
///
/// Keyed on the id, with the name carried beside it. The id is what the file
/// and the pages agree on; the name is a checksum, so that if a patch ever
/// renumbers a spell this refuses rather than quietly marking whatever now
/// sits at 22486.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnobtainableFile {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub spells: Vec<Unobtainable>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Unobtainable {
    pub id: u32,
    /// What the spell was called when somebody decided this. Checked on load.
    #[serde(default)]
    pub name: String,
    /// Why it is here. Required in spirit: a list of ids with no reasons is a
    /// list nobody can audit or undo.
    #[serde(default)]
    pub why: String,
}
