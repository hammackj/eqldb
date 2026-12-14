//! Achievements: requirements, the client's file, and a page's view of one.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// One achievement, with whatever is known about it.
/// One line of what an achievement asks for.
///
/// A string until the client started marking some of them "(Optional) ",
/// which is a different claim about the same requirement rather than part of
/// its name — and leaving it in the text stopped the line linking to the
/// achievement or zone it names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchievementRequirement {
    pub text: String,
    /// The client says you do not have to meet this one.
    #[serde(default)]
    pub optional: bool,
}

impl AchievementRequirement {
    /// Read a requirement list that may be either shape.
    ///
    /// The client's catalogue supplies objects, because it knows which
    /// requirements are optional. The `achievements` table — what a window
    /// dump or a log line reported — supplies bare strings and always has.
    /// Deserialising straight into the object form turns every one of those
    /// into an empty list, which is how the four achievements this patch
    /// withdrew would have lost their steps: they exist only in the observed
    /// table now.
    pub fn parse(json: &str) -> Vec<AchievementRequirement> {
        if let Ok(v) = serde_json::from_str::<Vec<AchievementRequirement>>(json) {
            return v;
        }
        serde_json::from_str::<Vec<String>>(json)
            .unwrap_or_default()
            .into_iter()
            .map(|text| AchievementRequirement {
                text,
                optional: false,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AchievementView {
    pub name: String,
    /// Empty for one known only from the log line that announced it.
    pub category: String,
    pub requirements: Vec<AchievementRequirement>,
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub points: i64,
    /// The category and everything above it, outermost first.
    #[serde(default)]
    pub path: Vec<String>,
    /// The faction this is the standing achievement for, where it is one.
    /// Taken from the description, which is the game stating the pairing.
    #[serde(default)]
    pub faction: String,
    /// True where the client's own table lists it.
    #[serde(default)]
    pub in_catalogue: bool,
}

/// The file `tools/import-achievements-client.py` writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AchievementFile {
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub achievements: Vec<AchievementRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AchievementRecord {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub points: i64,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub components: Vec<AchievementStep>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AchievementStep {
    #[serde(default)]
    pub index: i64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub text: String,
    /// Whether the client marks this one as not required.
    ///
    /// It says so by writing "(Optional) " on the front of the requirement's
    /// own text and nowhere else — the type field looks like it should carry
    /// this and does not. The importer strips the prefix and sets this, so
    /// what is shown is the requirement's name and the fact travels beside
    /// it rather than inside it.
    #[serde(default)]
    pub optional: bool,
}
