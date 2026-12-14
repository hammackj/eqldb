//! An item's page, its list rows, and the facts a tooltip carried.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// `Default` is for tests that render the page: it has thirty-odd fields and
/// a view test cares about two of them, so building one by hand buries the
/// thing being tested in furniture. Nothing in the store constructs one this
/// way -- a real page is assembled from queries.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ItemPage {
    /// eqldb's own id — see [`item_id`]. Carried so a consumer that looked an
    /// item up by name can pin the answer without hashing anything itself.
    pub id: String,
    pub name: String,
    /// The item's `(Exaltation)` augment, or — if this *is* one — its host.
    ///
    /// They share the game's item id and are two different things: every
    /// augment reading carries the Augmentation flag, is size TINY, prints no
    /// weight and has no stats, and no plain reading carries that flag at
    /// all. See `bundle::ItemId` for why the shared id is not grounds to
    /// merge them.
    ///
    /// Which leaves them correctly separate and, until this, unreachable from
    /// each other: 60 pages whose obvious next click did not exist.
    pub twin: Option<String>,
    /// The other pages of a scroll the game sells as one copy per class
    /// (`keys::SCROLL_SPLITS`): the class copies from the plain name, and
    /// the plain name and the other classes from a class copy.
    pub scroll_copies: Vec<String>,
    pub sources: Vec<DropSource>,
    pub vendors: Vec<VendorPrice>,
    pub made_by: Vec<RecipeView>,
    pub used_in: Vec<RecipeView>,
    /// Every grade this item has been seen at, ascending; `0` is the ungraded
    /// base. A single `[0]` means an item nobody has seen a graded copy of,
    /// which for classic EverQuest is every item there is.
    pub tiers: Vec<u8>,
    /// Quests that ask for this item.
    pub wanted_by: Vec<QuestView>,
    /// Quests that give this item as their reward.
    #[serde(default)]
    pub rewarded_by: Vec<QuestView>,
    /// Spells the item's tooltip says it casts, resolved to spell pages
    /// where the name matches one.
    pub spells: Vec<ItemSpell>,
    /// The spell this item scribes, if its name says it is a scroll: the
    /// name as written, the spell it resolves to, and any rank the name
    /// carried.
    pub teaches: Option<(String, Option<u32>, Option<u8>)>,
    /// Who takes it as a hand-in, and what that is worth. An item's value to
    /// a faction is a fact about the item, so it belongs here as much as on
    /// the quest that happens to ask for it.
    pub turnins: Vec<TurnInRow>,
    /// Tooltip readings, one per grade observed.
    pub facts: Vec<ItemFactsView>,
    /// The game's own id(s). More than one means two items share a name.
    pub item_ids: Vec<u32>,
    /// Recipes reconstructed from watching this item being made, and being
    /// used. Kept apart from `made_by`/`used_in`, which come from the book.
    pub seen_made_by: Vec<ObservedView>,
    pub seen_used_in: Vec<ObservedView>,
    /// A combine hands its tools back rather than consuming them, so a tool
    /// appearing in a component list means something different.
    pub is_tool: bool,
    /// The expansion this item was first seen in. Empty for one whose row
    /// predates the stamp; see the `item_expansion` table.
    #[serde(default)]
    pub expansion: String,
    /// The icon the client draws for it, if one is known.
    ///
    /// The item's own, not a reading's: `ItemFactsView` carries one too, and
    /// that one is the icon on the tooltip somebody photographed. An item
    /// nobody has photographed can still have an icon — the loot filter
    /// states 692 of them — and this is what lets the page show it.
    #[serde(default)]
    pub icon: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DropSource {
    pub npc: String,
    pub zones: Vec<String>,
    pub looted: u64,
    pub quantity: u64,
    pub first_seen: i64,
    pub last_seen: i64,
    pub contributors: u64,
    /// Kills of this creature on file. Not a denominator anybody verified
    /// against the looting: corpses go unlooted, so `looted / kills` is a
    /// floor on the drop rate and nothing stronger.
    pub kills: u64,
    /// Which grade of the item this creature was seen dropping.
    pub tier: u8,
    /// Where those loots happened, and how many in each — with the kills on
    /// file for the same place beside them, so each line has its own rate.
    ///
    /// Empty where nobody has rescanned the logs since drops began carrying
    /// a place. That is unknown rather than "nowhere", and the row keeps its
    /// combined figure instead of pretending to a breakdown.
    pub places: Vec<DropPlaceView>,
    /// Loots the places do not account for, and the zones they are known to
    /// have happened in anyway.
    ///
    /// The distinction matters and the page got it wrong first. A drop
    /// recorded before drops carried a place still names its zone in
    /// `drops.zones` — 11,156 of the 11,267 such rows name exactly one. So
    /// the zone is known and only the *instance* is not, and saying "no zone
    /// recorded" of those threw away a fact the database was holding.
    ///
    /// `zones` empty means genuinely nothing is known about where: 35 rows.
    pub unplaced: u64,
    pub unplaced_zones: Vec<String>,
}

/// One place a drop was seen, with its own numerator and denominator.
#[derive(Debug, Clone, Serialize)]
pub struct DropPlaceView {
    pub zone: String,
    /// `open`, `solo` or `instance`.
    pub mode: String,
    pub difficulty: u8,
    pub looted: u64,
    pub quantity: u64,
    /// Kills of this creature in this same place. The denominator grouped
    /// the way the numerator is, which is the whole point of the split.
    pub kills: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct VendorPrice {
    pub merchant: String,
    pub zone: String,
    pub unit_copper: u64,
    /// Bought at this price.
    pub bought: u64,
    /// Quoted at this price without a sale.
    pub quoted: u64,
    pub last_bought: i64,
    pub tier: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecipeView {
    pub id: String,
    pub product: String,
    pub skill: String,
    pub yields: Option<u32>,
    pub trivial: Option<u32>,
    pub containers: Vec<String>,
    pub notes: Vec<String>,
    pub components: Vec<Component>,
    /// False means the inputs were never recorded — which is not the same as
    /// a recipe that takes nothing.
    pub has_components: bool,
    pub contributors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemList {
    pub rows: Vec<ItemListRow>,
    /// Matching items before paging, so the page can say what it is showing
    /// a slice of.
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemListRow {
    pub name: String,
    pub looted: u64,
    /// Distinct creatures seen dropping it.
    pub creatures: i64,
    pub vendors: i64,
    pub recipes: i64,
    /// Whether a tooltip has been read for it at any grade.
    pub has_stats: bool,
    /// Whether the game's own item id is on file for it.
    pub has_item_id: bool,
    /// The figure the list was ordered by, where it was ordered by one.
    ///
    /// `None` both when nothing was asked for and when this item has no
    /// reading for it — and the page draws those the same way, because they
    /// mean the same thing to a reader: there is no number here. An item with
    /// no AC on file sorts last rather than sorting as zero, which would rank
    /// "nobody has photographed it" alongside "it genuinely has none".
    pub figure: Option<f64>,
    /// The figures the table draws, aligned to `Ordering::columns`.
    ///
    /// `None` for an item with no reading of that figure, drawn the same as a
    /// genuine absence — to a reader they are the same thing.
    pub figures: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EffectLine {
    pub text: String,
    /// The slotted augment this effect came from, when one of them lists the
    /// same effect on its own page. `None` means it is the item's own, or
    /// that nothing on file can say otherwise.
    pub from: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AugmentView {
    pub slot: String,
    pub item: String,
    /// Whether the item the augment is made from has a page here.
    pub known: bool,
}

/// One tooltip reading, as the site shows it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ItemFactsView {
    pub item: String,
    /// The augment slots the tooltip listed, in its order.
    ///
    /// Empty means the reading did not record them, not that the item has
    /// none — 618 of 1,478 readings carry this and the rest predate the
    /// field. The page falls back to projecting from the tier where it is
    /// empty, and says which it is doing.
    pub augment_slots: Vec<String>,
    /// A scroll's `Level Needed` line, as the window printed it.
    #[serde(default)]
    pub level_needed: String,
    /// The description the window printed, kept for where the client's own
    /// file holds a template or does not know the spell.
    #[serde(default)]
    pub description: String,
    /// The community catalogue's icon number, where it has one for this item.
    /// Absent is the common case and renders nothing.
    #[serde(default)]
    pub icon: Option<i64>,
    pub tier: u8,
    pub source: String,
    pub evidence: String,
    /// Where the tooltip was read. Shown because an item's flags are not
    /// universal — the same weapon is No Trade on a standard server and
    /// tradeable on Firiona Vie — so a reading without its server is a claim
    /// about the game that the game does not make.
    pub server: String,
    pub ruleset: String,
    pub flags: Vec<String>,
    pub classes: Vec<String>,
    pub races: Vec<String>,
    pub slot: String,
    pub size: String,
    pub weight: Option<f64>,
    pub skill: String,
    pub base_dmg: Option<u32>,
    pub delay: Option<u32>,
    pub dmg_bon: Option<u32>,
    pub ratio: Option<f64>,
    pub stats: Vec<(String, i64, Option<i64>)>,
    /// Each effect with, where it can be established, the augment that grants
    /// it rather than the item itself.
    pub effects: Vec<EffectLine>,
    pub augments: Vec<AugmentView>,
    pub note: String,
    pub lore: String,
    /// The item this one turns into, where the tooltip named one, and where
    /// that item has a page here. Empty otherwise — a name with no page would
    /// be a dead link, and 6 readings of 1,618 carry this at all.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub converts_to: String,
    pub value_copper: Option<u64>,
    pub contributor: String,
    /// Whether the client's "Unmodified" box was ticked for this reading.
    /// `None` where nobody recorded it, which is not the same as `false`.
    pub unmodified: Option<bool>,

    /// The Value line as printed, which `value_copper` was read from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value_text: String,
    /// The window's `Type:` line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub type_line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgradeable: Option<bool>,
    /// The upgrade counter as printed — "10 / 10".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tier_progress: String,
    /// What the window's own Tier line said, where it disagreed with the
    /// grade in the name that `tier` follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_observed: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tier_note: String,
    /// A container's slots, the size it takes, and what it saves.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub container: String,
    /// Whether the item's window has a Lore tab.
    ///
    /// `None` where no tab row was read, which every reading taken before
    /// 5 September is. Absence is not "no Lore tab": it is the state that
    /// keeps an unread window off a worklist asking for a tab that may not
    /// exist. See `bundle::ItemFacts::has_lore_tab`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_lore_tab: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub size_capacity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_reduction: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backstab_dmg: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_dmg: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cold_dmg: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<u32>,
    /// Deities the item is restricted to, as `classes` and `races` are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deities: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub socket_note: String,
    /// Effects on this copy that belong to something slotted into it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_effects: Vec<crate::bundle::GrantedEffect>,
}
