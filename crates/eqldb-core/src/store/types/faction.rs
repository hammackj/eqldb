//! Factions: summaries, profiles, and the client's faction file.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct FactionSummary {
    pub name: String,
    /// From the client's table. Zero for a faction known only from a log.
    #[serde(default)]
    pub id: i64,
    /// Which expansion's faction window it sits in.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub floor: i64,
    #[serde(default)]
    pub ceiling: i64,
    /// How many races, classes and deities shift the starting standing.
    #[serde(default)]
    pub starts: i64,
    /// Whether the client's own table lists it. False for one seen in a log
    /// and absent from the catalogue, which is worth showing rather than
    /// hiding: it means the catalogue is incomplete or the name differs.
    #[serde(default)]
    pub in_catalogue: bool,
    pub creatures: i64,
    pub kills: u64,
    /// Distinct items handed over for it. A faction can have these and no
    /// creatures at all — some are moved only by trading.
    pub items: i64,
    /// Creatures whose death raises it, and whose lowers it. A creature can
    /// be in neither if every amount recorded was zero, and in principle in
    /// both if the amount varies in sign.
    pub raises: i64,
    pub lowers: i64,
}

/// A faction as the client's own table describes it.
#[derive(Debug, Clone, Serialize)]
pub struct FactionProfile {
    pub name: String,
    /// Where standing can go. A value means little without its range.
    pub floor: i64,
    pub ceiling: i64,
    pub category: String,
    /// Every race, class and deity that shifts where a character starts,
    /// worst first inside each band.
    pub starting: Vec<FactionStart>,
    /// The achievement for maxing standing with it, and what it is worth.
    /// 82 of the 185 factions have one. See `achievements` for why this is
    /// matched on the description rather than the name.
    pub achievement: Option<(String, i64)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FactionRow {
    pub creature: String,
    /// Where these kills happened.
    pub zone: String,
    pub faction: String,
    pub adjustments: Vec<crate::bundle::FactionAmount>,
    /// Attributed kills. A floor: bursts the log could not tie to a death
    /// were dropped rather than guessed at.
    pub kills: u64,
}

impl FactionRow {
    /// The largest adjustment by magnitude, for sorting and for the one-line
    /// summary. Where a hit varies, the page shows every value.
    pub fn peak(&self) -> i64 {
        self.adjustments
            .iter()
            .map(|a| a.amount)
            .max_by_key(|a| a.abs())
            .unwrap_or(0)
    }

    pub fn varies(&self) -> bool {
        self.adjustments.len() > 1
    }
}

/// The file `tools/import-faction-client.py` writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactionFile {
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub factions: Vec<FactionRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactionRecord {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub floor: i64,
    #[serde(default)]
    pub ceiling: i64,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub starting: Vec<FactionStart>,
}

/// One row of the starting-standing table: what a race, class or deity is
/// worth against a faction before anybody plays.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactionStart {
    /// The race, class or deity. A name and not an id — see the schema.
    #[serde(default)]
    pub who: String,
    /// `race`, `class`, `deity`, or `unknown` where the client's bands do
    /// not place it. Never guessed.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub adjust: i64,
}
