//! Spell data as JSON, for a consumer that renders its own tooltip.
//!
//! The embed route hands back a finished card, which is the wrong shape for
//! hammackj.com: it bakes tooltips into the page at build time and promises
//! in its privacy policy that viewing a page fetches nothing off-domain. An
//! iframe would break that promise, so it wants the numbers and will draw
//! them itself.
//!
//! Two decisions run through everything here.
//!
//! **Coded values carry both halves.** `resisted_by`, `target`, `skill` and
//! `duration` are numbers in the database and words on the page. Sending only
//! the number makes every consumer reimplement a mapping they cannot check;
//! sending only the word makes the value unusable for anything but printing.
//! Each arrives as `{code, name}`, so a consumer can render `name` verbatim
//! and still switch on `code`.
//!
//! **The icon is described, not rendered.** The page emits a CSS declaration
//! with a URL in it. A consumer that self-hosts would have to unpick that
//! string, so the sheet, the file and the offsets come as fields.

use eqldb_core::spells;
use eqldb_core::store::quoted;
use eqldb_core::store::SpellPage;
use serde::Serialize;

/// A number the database stores and a word the site prints for it.
///
/// `name` is null where the code is one nothing has a word for, which is
/// commoner in the data than it ought to be and is not worth inventing text
/// to cover.
#[derive(Serialize)]
pub struct Coded {
    pub code: i64,
    pub name: Option<&'static str>,
}

impl Coded {
    fn new(code: i64, name: Option<&'static str>) -> Coded {
        Coded { code, name }
    }
}

/// A time, in the unit stored and in the words the page uses.
#[derive(Serialize)]
pub struct Timing {
    pub ms: i64,
    pub text: String,
}

impl Timing {
    fn new(ms: i64) -> Timing {
        Timing {
            ms,
            text: spells::seconds(ms),
        }
    }
}

#[derive(Serialize)]
pub struct DurationJson {
    /// Ticks as stored. Zero for instant and for permanent alike, which is
    /// why `kind` is here rather than left to be inferred from it.
    pub ticks: i64,
    /// `instant`, `permanent` or `up_to`.
    pub kind: &'static str,
    pub text: String,
}

/// Enough to fetch the sheet and cut the icon out of it.
///
/// `x` and `y` are the CSS `background-position` a 40x40 window needs, so
/// they are negative or zero. A consumer mirroring the sheets rewrites
/// `path` against its own host and uses the rest unchanged.
#[derive(Serialize)]
pub struct IconJson {
    pub id: u32,
    pub sheet: u32,
    pub file: String,
    pub path: String,
    pub x: i32,
    pub y: i32,
    pub size: u32,
}

impl IconJson {
    fn new(icon: u32) -> IconJson {
        let slot = spells::IconSlot::of(icon);
        let (x, y) = slot.offset();
        let file = format!("{:02}.png", slot.sheet);
        IconJson {
            id: icon,
            sheet: slot.sheet,
            path: format!("/static/spells/spells/{file}"),
            file,
            x,
            y,
            size: 40,
        }
    }
}

/// An item's icon, resolved the same way a spell's is.
///
/// The item API used to hand out the client's bare icon number and leave the
/// geometry to whoever drew it — which meant the hover card would have had to
/// reimplement `items::IconSlot`, in JavaScript, and drift from it. The sheet
/// and the offset are computed once, here, exactly as `views::item_icon`
/// computes them for the server-rendered page.
#[derive(Serialize)]
pub struct ItemIconJson {
    pub id: u32,
    pub sheet: u32,
    pub path: String,
    pub x: i32,
    pub y: i32,
    pub size: u32,
}

impl ItemIconJson {
    pub fn new(icon: i64) -> Option<ItemIconJson> {
        let id = u32::try_from(icon).ok()?;
        let slot = eqldb_core::items::IconSlot::of(id)?;
        let (x, y) = slot.offset();
        Some(ItemIconJson {
            id,
            sheet: slot.sheet,
            path: format!("/static/items/{:03}.png", slot.sheet),
            x,
            y,
            size: 40,
        })
    }
}

#[derive(Serialize)]
pub struct ClassJson {
    pub class: String,
    pub level: i64,
}

#[derive(Serialize)]
pub struct EffectJson {
    pub slot: i64,
    pub spa: i64,
    /// What the slot does, where there is a word for it.
    pub affect: Option<&'static str>,
    pub base: i64,
    pub base2: i64,
    pub max: i64,
}

#[derive(Serialize)]
pub struct ReagentJson {
    pub item_id: u32,
    /// The item's name where an inventory dump has taught eqldb the id, null
    /// where it has not. A consumer showing the bare number is doing the same
    /// thing the site does.
    pub item: Option<String>,
    pub count: u32,
    /// A focus item is required and handed back; a reagent is consumed.
    pub consumed: bool,
}

#[derive(Serialize)]
pub struct SpellJson {
    pub id: u32,
    pub name: String,
    /// The game's own sentence with this spell's numbers substituted in —
    /// the same string the tooltip shows, not the raw template.
    pub description: String,
    pub classes: Vec<ClassJson>,
    /// The lowest level any class casts it at, ignoring the values that are
    /// not levels. Null when no class can cast it at a level at all.
    pub min_level: Option<i64>,
    pub mana: i64,
    /// Endurance it costs. A discipline spends this instead of mana, and
    /// reads mana zero, so a consumer showing only mana shows nothing.
    pub endurance: i64,
    /// 1 for a discipline, 2 for the activated abilities beside them, 0 for
    /// an ordinary spell. The client's own number: what separates 1 from 2
    /// has not been established, so it is not turned into a word here.
    pub discipline: i64,
    pub cast_time: Timing,
    pub recovery: Timing,
    pub recast: Timing,
    pub duration: DurationJson,
    pub range: i64,
    pub aoe_range: i64,
    pub target: Coded,
    pub resisted_by: Coded,
    pub skill: Coded,
    pub icon: IconJson,
    pub gem_icon: IconJson,
    pub effects: Vec<EffectJson>,
    pub reagents: Vec<ReagentJson>,
    /// What the client prints when it lands, wears off, and so on.
    pub messages: std::collections::BTreeMap<String, String>,
    /// The progression this belongs to. Null for a spell in no line.
    pub line: Option<LineJson>,
    /// Where the game was seen to hand this spell over. Empty for a spell
    /// nobody has been observed being granted, which is not the same as one
    /// the game does not grant.
    pub granted: Vec<GrantedJson>,
}

/// A level the game was seen to grant a spell at.
#[derive(Serialize)]
pub struct GrantedJson {
    /// Null when the grant came with no level gained — a change of
    /// invocation, which hands over everything the new classes already
    /// qualify for. Null says the spell is given and nothing about when;
    /// zero would read as "granted at level 0".
    pub level: Option<i64>,
    pub observations: i64,
    pub contributors: i64,
}

/// A spell line: the ranks a spell sits among, and their order.
///
/// `id` is the client's rank-group number. Not the `line` column, which
/// looks like the right one and groups 2,083 unrelated spells under its
/// commonest value.
#[derive(Serialize)]
pub struct LineJson {
    pub id: String,
    pub spells: Vec<LineMember>,
}

#[derive(Serialize)]
pub struct LineMember {
    pub id: u32,
    pub name: String,
    /// The lowest level any class learns it at. Zero where none does.
    pub min_level: i64,
}

/// Levels at or above this are not levels. See `NOT_A_LEVEL` in the store:
/// players stop at 130 and the column then jumps to 250 and 254 for the
/// abilities a class has without ever learning them.
const NOT_A_LEVEL: i64 = 250;

impl SpellJson {
    pub fn of(p: &SpellPage, granted: &[eqldb_core::store::GrantedAt]) -> SpellJson {
        let dur = spells::duration(p.duration_formula, p.duration_ticks);
        SpellJson {
            id: p.id,
            name: p.name.clone(),
            description: spells::render_full(&p.description, &p.effects, dur, &p.refs, quoted(p)),
            classes: p
                .classes
                .iter()
                .map(|(class, level)| ClassJson {
                    class: class.clone(),
                    level: *level,
                })
                .collect(),
            min_level: p
                .classes
                .iter()
                .map(|(_, lv)| *lv)
                .filter(|lv| *lv > 0 && *lv < NOT_A_LEVEL)
                .min(),
            mana: p.mana,
            endurance: p.endurance,
            discipline: p.discipline,
            cast_time: Timing::new(p.cast_ms),
            recovery: Timing::new(p.recovery_ms),
            recast: Timing::new(p.recast_ms),
            duration: DurationJson {
                ticks: p.duration_ticks,
                kind: match dur {
                    spells::Duration::Instant => "instant",
                    spells::Duration::Permanent => "permanent",
                    spells::Duration::UpTo { .. } => "up_to",
                },
                text: dur.text(),
            },
            range: p.range,
            aoe_range: p.aoe_range,
            target: Coded::new(p.target, spells::target(p.target)),
            resisted_by: Coded::new(p.resist, spells::resist(p.resist)),
            skill: Coded::new(p.skill, spells::skill(p.skill)),
            icon: IconJson::new(p.icon),
            gem_icon: IconJson::new(p.gem_icon),
            effects: p
                .effects
                .iter()
                .map(|e| EffectJson {
                    slot: e.slot,
                    spa: e.spa,
                    affect: spells::affect(e.spa),
                    base: e.base,
                    base2: e.base2,
                    max: e.max,
                })
                .collect(),
            reagents: p
                .reagents
                .iter()
                .zip(p.reagent_names.iter().chain(std::iter::repeat(&None)))
                .map(|(r, name)| ReagentJson {
                    item_id: r.item_id,
                    item: name.clone(),
                    count: r.count,
                    consumed: r.consumed,
                })
                .collect(),
            messages: p.messages.clone(),
            line: if p.upgrade_of == 0 {
                None
            } else {
                Some(LineJson {
                    id: p.upgrade_of.to_string(),
                    spells: p
                        .line_members
                        .iter()
                        .map(|(id, name, level)| LineMember {
                            id: *id,
                            name: name.clone(),
                            min_level: *level,
                        })
                        .collect(),
                })
            },
            granted: granted
                .iter()
                .map(|g| GrantedJson {
                    level: (g.level > 0).then_some(g.level),
                    observations: g.observations,
                    contributors: g.contributors,
                })
                .collect(),
        }
    }
}

/// What a name lookup answers with.
///
/// Always a list, even for one hit and even for none, so a consumer writes
/// one code path. A name is routinely several spells — every rank carries the
/// base name — and picking a winner here would be this host deciding which
/// rank a guide meant.
/// Generic in what it holds, so a consumer written against one search works
/// against the next. Spells, items and creatures all answer this shape.
#[derive(Serialize)]
pub struct Matches<T> {
    pub name: String,
    pub count: usize,
    pub matches: Vec<T>,
}

/// The one place a consumer reads an item's numbers, and what they describe.
///
/// The top-level `stats` used to come from the community item catalogue,
/// which `985e31e` removed because its numbers were live EverQuest's rather
/// than this game's. Nothing replaced it, so the field was null for every
/// item and could never be anything else — a promise the site cannot keep,
/// sitting in the shape a consumer is about to bind to.
///
/// It is now built from the tooltip readings, which is where an item's
/// numbers actually live here. A panel gets one field to read instead of
/// digging into `facts[]` and working out what a grade means.
///
/// # Why this is not always the base item
///
/// The lowest-graded reading on file wins, and `basis` says which grade that
/// was. Where it is 0 these are the base item's own numbers, observed.
///
/// Where it is not, they are that grade's numbers and are published as such
/// rather than run back to base, because a graded reading **cannot** be run
/// back: the grade rule rounds down, so several bases produce the same
/// printed number and the remainder is gone. 81 of the 549 items with a
/// reading are in this state — Fangol is on file only at +10.
///
/// Publishing the +10 numbers labelled `read_at_tier: 10` is a true statement
/// a consumer can act on. Publishing a back-computed base would be a guess
/// wearing the same clothes as an observation, which is the mistake the
/// catalogue was removed for making.
#[derive(Serialize)]
pub struct ItemStats {
    /// Stat name to value, as the client's tooltip printed them.
    pub stats: std::collections::BTreeMap<String, i64>,
    /// The heroic half, for the stats that have one.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub heroic: std::collections::BTreeMap<String, i64>,
    pub basis: StatsBasis,
}

/// What the numbers beside this describe.
#[derive(Serialize)]
pub struct StatsBasis {
    /// The grade the reading was taken at. 0 means the base item.
    pub read_at_tier: u8,
    /// Whether these are the base item's numbers. False means the item has
    /// never been photographed at base and these belong to `read_at_tier`.
    pub is_base: bool,
    /// The weapon triple, which is not in `stats` because a consumer treats
    /// it differently — a ratio is computed from the pair and printing one
    /// without the other is useless.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_dmg: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    /// The tooltip this came from, so a surprising number can be checked
    /// against the pixels it was read from.
    pub evidence: String,
}

impl ItemStats {
    /// From an item page's readings, or `None` if it has none.
    ///
    /// The lowest grade wins. A base reading is worth more than any graded
    /// one and 468 of 549 items have one; where several graded readings exist
    /// and no base, the least-graded is the closest to the item.
    pub fn of(facts: &[eqldb_core::store::ItemFactsView]) -> Option<ItemStats> {
        let f = eqldb_core::store::shown_reading(facts)?;
        let mut stats = std::collections::BTreeMap::new();
        let mut heroic = std::collections::BTreeMap::new();
        for (name, value, h) in &f.stats {
            stats.insert(name.clone(), *value);
            if let Some(h) = h {
                heroic.insert(name.clone(), *h);
            }
        }
        Some(ItemStats {
            stats,
            heroic,
            basis: StatsBasis {
                read_at_tier: f.tier,
                is_base: f.tier == 0,
                base_dmg: f.base_dmg,
                delay: f.delay,
                ratio: f.ratio,
                evidence: f.evidence.clone(),
            },
        })
    }
}

/// A quest, as the hover card needs it.
///
/// A summary and not the page. The page carries the walkthrough — every step,
/// the dialogue, the notes — and a hover that reproduced it would be a second
/// page floating over the first. This is what somebody wants before deciding
/// to click: who gives it, where, what it wants, and what it pays.
#[derive(Serialize)]
pub struct QuestJson {
    pub name: String,
    pub giver: String,
    pub zone: String,
    /// Empty means any class, which is what the quest data means by it.
    pub classes: Vec<String>,
    /// What it pays, or empty. The reason the card exists.
    pub reward: String,
    /// Items it asks for.
    pub items: Vec<String>,
    /// How many steps the walkthrough has. The steps themselves are the
    /// page's business; the count is what says whether there is one.
    pub steps: usize,
    /// Whether the game tracks it as a task rather than as a conversation.
    pub task: bool,
    pub weekly: bool,
}

impl QuestJson {
    pub fn of(q: &eqldb_core::store::QuestView) -> QuestJson {
        QuestJson {
            name: q.name.clone(),
            giver: q.giver.clone(),
            zone: q.zone.clone(),
            classes: q.classes.clone(),
            reward: q.reward.clone(),
            items: q.items.clone(),
            steps: q.steps.len(),
            task: q.task,
            weekly: q.weekly,
        }
    }
}

/// Every released recipe, for the parser (EQLDB-258).
///
/// The parser used to compile a recipe book in, to say which tradeskill a
/// combine belongs to when the log has no skill-up to go by. The open-source
/// parser cannot ship that book, so it asks here instead, and is told what
/// the site has released --- the same rows, behind the same gate, as the
/// tradeskill pages.
#[derive(Serialize)]
pub struct RecipesJson {
    pub recipes: Vec<RecipeJson>,
}

#[derive(Serialize)]
pub struct RecipeJson {
    pub product: String,
    pub skill: String,
    pub trivial: Option<u32>,
    pub yields: Option<u32>,
    pub containers: Vec<String>,
    pub components: Vec<ComponentJson>,
    /// False when the inputs were never recorded, which is not the same as a
    /// recipe that takes nothing: `components` is then empty because nobody
    /// knows, and a consumer must not read it as "free".
    pub components_known: bool,
    /// `stated` when somebody wrote the recipe down; `observed` when a log
    /// saw the product made with this skill and nothing more is on file.
    pub source: &'static str,
}

#[derive(Serialize)]
pub struct ComponentJson {
    pub item: String,
    pub qty: u32,
    /// Sold by a merchant.
    pub vendor: bool,
}

impl RecipesJson {
    /// The stated recipes, then every observed product and skill that no
    /// stated recipe already covers. An observed combine that a stated
    /// recipe describes is that recipe seen in use, not a second one.
    pub fn of(
        rs: &[eqldb_core::store::RecipeView],
        seen: &[eqldb_core::store::ObservedView],
    ) -> RecipesJson {
        let fold = |p: &str, s: &str| (p.trim().to_lowercase(), s.trim().to_lowercase());
        let stated: std::collections::HashSet<_> =
            rs.iter().map(|r| fold(&r.product, &r.skill)).collect();
        let observed = seen
            .iter()
            .filter(|o| !stated.contains(&fold(&o.product, &o.skill)))
            .map(|o| RecipeJson {
                product: o.product.clone(),
                skill: o.skill.clone(),
                trivial: o.trivial,
                yields: None,
                containers: Vec::new(),
                components: Vec::new(),
                components_known: false,
                source: "observed",
            });
        RecipesJson {
            recipes: rs
                .iter()
                .map(|r| RecipeJson {
                    product: r.product.clone(),
                    skill: r.skill.clone(),
                    trivial: r.trivial,
                    yields: r.yields,
                    containers: r.containers.clone(),
                    components: r
                        .components
                        .iter()
                        .map(|c| ComponentJson {
                            item: c.item.clone(),
                            qty: c.qty,
                            vendor: c.vendor,
                        })
                        .collect(),
                    components_known: r.has_components,
                    source: "stated",
                })
                .chain(observed)
                .collect(),
        }
    }
}

#[cfg(test)]
mod item_stats_tests {
    use super::*;
    use eqldb_core::store::ItemFactsView;

    fn reading(tier: u8, stats: &[(&str, i64)]) -> ItemFactsView {
        ItemFactsView {
            item: format!("Thing +{tier}"),
            // These tests are about how stats scale; a reading with no slots
            // recorded is the ordinary case for anything photographed before
            // the field existed.
            augment_slots: Vec::new(),
            // Two items on file convert into another; these are about how
            // stats scale, which is a different question.
            converts_to: String::new(),
            icon: None,
            level_needed: String::new(),
            description: String::new(),
            tier,
            source: "screenshot".into(),
            evidence: format!("EQ{tier:05}.jpg"),
            server: "freeport".into(),
            ruleset: "legends".into(),
            flags: Vec::new(),
            classes: Vec::new(),
            races: Vec::new(),
            slot: String::new(),
            size: String::new(),
            weight: None,
            skill: String::new(),
            base_dmg: None,
            delay: None,
            dmg_bon: None,
            ratio: None,
            stats: stats
                .iter()
                .map(|(n, v)| (n.to_string(), *v, None))
                .collect(),
            effects: Vec::new(),
            augments: Vec::new(),
            note: String::new(),
            lore: String::new(),
            value_copper: None,
            contributor: "hammackj".into(),
            unmodified: None,
            // Everything else this reading does not exercise. These tests are
            // about how stats scale across grades, so a capacity or a range
            // stated here would be noise.
            ..Default::default()
        }
    }

    /// A base reading wins, however many graded ones are on file.
    #[test]
    fn the_base_reading_is_the_item() {
        let facts = vec![
            reading(5, &[("AC", 21)]),
            reading(0, &[("AC", 14)]),
            reading(2, &[("AC", 17)]),
        ];
        let s = ItemStats::of(&facts).expect("stats");
        assert_eq!(s.stats["AC"], 14);
        assert!(s.basis.is_base);
        assert_eq!(s.basis.read_at_tier, 0);
        assert_eq!(
            s.basis.evidence, "EQ00000.jpg",
            "the base reading's own tooltip"
        );
    }

    /// With no base reading the least-graded one is published *as* graded.
    ///
    /// The number is not run back to base, and this is the test that says so.
    /// The grade rule rounds down, so several bases produce one printed
    /// number and the remainder is gone — 81 of 549 items are only on file at
    /// a grade, Fangol at +10. A back-computed base would be a guess wearing
    /// an observation's clothes, which is what the removed catalogue did.
    #[test]
    fn a_graded_reading_is_published_as_graded_not_run_back() {
        let facts = vec![reading(10, &[("AC", 40)]), reading(4, &[("AC", 22)])];
        let s = ItemStats::of(&facts).expect("stats");
        assert_eq!(s.stats["AC"], 22, "the least-graded reading, verbatim");
        assert!(
            !s.basis.is_base,
            "and it must not claim to be the base item"
        );
        assert_eq!(s.basis.read_at_tier, 4);
    }

    /// An item nobody photographed has no stats rather than empty ones.
    #[test]
    fn no_reading_means_no_stats_at_all() {
        assert!(ItemStats::of(&[]).is_none());
    }

    /// The weapon triple travels in `basis`, together or not at all.
    #[test]
    fn the_weapon_triple_stays_out_of_the_stat_map() {
        let mut r = reading(0, &[("Strength", 7)]);
        r.base_dmg = Some(10);
        r.delay = Some(30);
        r.ratio = Some(0.333);
        let s = ItemStats::of(&[r]).expect("stats");
        assert_eq!(s.basis.base_dmg, Some(10));
        assert_eq!(s.basis.delay, Some(30));
        assert!(
            !s.stats.contains_key("base_dmg"),
            "damage is not a stat line"
        );
        assert_eq!(s.stats["Strength"], 7);
    }
}

#[cfg(test)]
mod recipes_json_tests {
    use super::*;
    use eqldb_core::store::{ObservedView, RecipeView};

    fn stated(product: &str, skill: &str) -> RecipeView {
        RecipeView {
            id: format!("{product}/{skill}"),
            product: product.into(),
            skill: skill.into(),
            yields: None,
            trivial: Some(17),
            containers: vec!["Medicine Bag".into()],
            notes: Vec::new(),
            components: Vec::new(),
            has_components: true,
            contributors: 1,
        }
    }

    fn seen(product: &str, skill: &str) -> ObservedView {
        ObservedView {
            product: product.into(),
            skill: skill.into(),
            skill_ups: 0,
            trivial: None,
            components_stated: false,
            basis: "observed".into(),
            combines: 5,
            costed: 0,
            successes: 5,
            failures: 0,
            components: Vec::new(),
            unpriced: Vec::new(),
            contributors: 1,
        }
    }

    /// A combine a stated recipe already describes is that recipe in use,
    /// so it is listed once; one nobody wrote down is listed as observed.
    /// Folded, because a log and a person spell a product's case alike only
    /// by luck.
    #[test]
    fn an_observed_combine_is_listed_only_where_no_recipe_states_it() {
        let got = RecipesJson::of(
            &[stated("Potion of Lesser Cohesion", "Alchemy")],
            &[
                seen("potion of lesser cohesion", "ALCHEMY"),
                seen("Tumpy Tonic", "Brewing"),
                // Same product, another skill: a different answer to the
                // parser's question, so it stays.
                seen("Potion of Lesser Cohesion", "Brewing"),
            ],
        );
        let rows: Vec<_> = got
            .recipes
            .iter()
            .map(|r| {
                (
                    r.product.as_str(),
                    r.skill.as_str(),
                    r.source,
                    r.components_known,
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                ("Potion of Lesser Cohesion", "Alchemy", "stated", true),
                ("Tumpy Tonic", "Brewing", "observed", false),
                ("Potion of Lesser Cohesion", "Brewing", "observed", false),
            ]
        );
    }
}
