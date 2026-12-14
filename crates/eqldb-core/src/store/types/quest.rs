//! Quests and turn-ins, and the marks editors put on quests, recipes and raids.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// What one item handed to one NPC does to one faction.
#[derive(Debug, Clone, Serialize)]
pub struct TurnInRow {
    pub npc: String,
    pub item: String,
    pub faction: String,
    pub adjustments: Vec<crate::bundle::FactionAmount>,
    /// How many of the item crossed, over how many gestures.
    pub offered: u64,
    pub handins: u64,
    /// Whether eqldb knows the item from anywhere but this hand-in. False
    /// means there is no page to link to — see `turnins_where`.
    #[serde(default)]
    pub known: bool,
}

impl TurnInRow {
    /// The largest adjustment by magnitude. **This is the answer to "what is
    /// this item worth"** — unlike the totals below it, it does not depend on
    /// how much anybody happened to hand in.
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

    /// How many adjustments were seen at all.
    ///
    /// A floor, and often well short of the number of items: the client
    /// collapses repeated acknowledgements, so four hundred Metal Bits
    /// produced sixty of these. Shown as evidence of how well attested the
    /// amount is, never divided into `offered` to make a per-item rate — that
    /// quotient would be a statement about the client's message throttling.
    pub fn times(&self) -> u64 {
        self.adjustments.iter().map(|a| a.times).sum()
    }
}

/// What the `published` table says about one quest.
#[derive(Debug, Clone, Serialize)]
pub struct QuestMarks {
    /// The quest's own key, which is what the marks hang on.
    pub key: String,
    pub published: bool,
    pub verified: bool,
    pub draft: bool,
}

impl QuestMarks {
    /// Whether a reader who is not the operator can see it at all.
    pub fn released(&self) -> bool {
        self.published && self.verified
    }
}

/// Which of a recipe's three marks is being set.
///
/// An enum rather than a string, so the set of kinds the writer can produce
/// is the set the gate reads. A caller that could pass `"recipe-verifed"`
/// would write a row nothing ever looks at, and the recipe would stay hidden
/// with a mark against it saying otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeMark {
    /// Worth showing at all.
    Published,
    /// The ingredient list is the recipe, not just what a log saw drawn.
    Verified,
    /// Reconstructed from combines and not yet stated by anybody.
    Draft,
}

impl RecipeMark {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Published => "recipe",
            Self::Verified => "recipe-verified",
            Self::Draft => "recipe-draft",
        }
    }

    /// From the verb in a URL. `None` for anything else, which the caller
    /// answers with 400 rather than by guessing.
    pub fn from_action(action: &str) -> Option<(Self, bool)> {
        Some(match action {
            "publish" => (Self::Published, true),
            "unpublish" => (Self::Published, false),
            "verify" => (Self::Verified, true),
            "unverify" => (Self::Verified, false),
            "draft" => (Self::Draft, true),
            "undraft" => (Self::Draft, false),
            _ => return None,
        })
    }
}

/// Which of a raid's three marks is being set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaidMark {
    Published,
    Verified,
    Draft,
}

impl RaidMark {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Published => "raid",
            Self::Verified => "raid-verified",
            Self::Draft => "raid-draft",
        }
    }

    pub fn from_action(action: &str) -> Option<(Self, bool)> {
        Some(match action {
            "publish" => (Self::Published, true),
            "unpublish" => (Self::Published, false),
            "verify" => (Self::Verified, true),
            "unverify" => (Self::Verified, false),
            "draft" => (Self::Draft, true),
            "undraft" => (Self::Draft, false),
            _ => return None,
        })
    }
}

/// What the `published` table says about one raid.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RaidMarks {
    pub key: String,
    pub raid: String,
    pub expansion: String,
    pub zone: String,
    pub encounters: usize,
    /// Encounters naming a creature the bestiary does not have. A stated
    /// raid that points at nothing is the one failure worth catching before
    /// release, because the page would simply show an empty row.
    pub missing: Vec<String>,
    pub published: bool,
    pub verified: bool,
    pub draft: bool,
}

impl RaidMarks {
    pub fn released(&self) -> bool {
        self.published && self.verified
    }
}

/// What the `published` table says about one recipe.
///
/// Keyed on `product_key/skill_key` rather than the recipe's `id` -- see
/// `RecipeGate` for why the coarser key is the stable one.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RecipeMarks {
    pub key: String,
    /// The product and skill the key is made of, so a worklist row can name
    /// what it is offering to release without a second query.
    pub product: String,
    pub skill: String,
    pub published: bool,
    pub verified: bool,
    pub draft: bool,
    /// How the site knows about it at all: whether a recipe was stated, and
    /// how many combines were watched. A reviewer deciding whether to release
    /// one wants to know which of the two they are looking at.
    pub stated: bool,
    pub combines: u64,
}

impl RecipeMarks {
    /// Whether a reader who is not the operator can see it at all.
    pub fn released(&self) -> bool {
        self.published && self.verified
    }
}

/// A quest as the site shows it.
///
/// Deliberately without the parser's `status`: whether a given player has
/// finished a quest is their progress, not a fact about the game.
#[derive(Debug, Clone, Serialize)]
pub struct QuestView {
    pub name: String,
    pub giver: String,
    pub zone: String,
    pub classes: Vec<String>,
    pub start: String,
    pub steps: Vec<String>,
    pub items: Vec<String>,
    pub reward: String,
    /// The ends of what the coin actually came to, where anybody watched it
    /// more than once. `None` where nobody has, which is every quest but one.
    #[serde(default)]
    pub reward_coin: Option<crate::bundle::CoinReward>,
    /// The set the game rolls one piece out of. Empty where a reward is not
    /// decided that way, which is every quest but one.
    #[serde(default)]
    pub reward_one_of: Vec<String>,
    pub notes: String,
    pub dialogue: Vec<crate::bundle::QuestLine>,
    /// "manual", "task" or "sky" — a hand-written walkthrough is a different
    /// kind of claim from one the client announced, and the page says which.
    pub source: String,
    /// The achievement this completes, as claimed, and only when the client's
    /// own table actually has one by that name. An unmatched claim is carried
    /// as empty rather than shown, so a typo reads as no link instead of a
    /// link to nothing.
    pub achievement: String,
    /// What that achievement is worth, where it was matched.
    pub achievement_points: i64,
    pub updated: i64,
    pub contributors: u64,
    /// Whether the game tracks this as a task.
    pub task: bool,
    pub weekly: bool,
    /// Whether somebody has run this walkthrough and found it right. A
    /// person's word and never derived — see `bundle::Quest::verified`.
    #[serde(default)]
    pub verified: bool,
    /// Whether this was written from a log or a transcript and not yet walked
    /// through. A warning rather than an absence.
    #[serde(default)]
    pub draft: bool,
}
