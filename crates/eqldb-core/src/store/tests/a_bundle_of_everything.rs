use super::*;
use crate::bundle::*;
use eqlparser_core::bestiary::{MeleeAgainst, NpcProfile};
use eqlparser_core::game::Game;

/// A bundle with something in every field it has.
///
/// Longer than a fixture usually deserves to be, and shorter than the
/// alternative: a fixture built from a real export would have to be
/// checked in and kept in step with two schemas, and one built by
/// reflection would only ever fill the tables somebody remembered to
/// reflect over. The test above fails if any row of this is dropped, so
/// the length is load-bearing.
///
/// It used to say "all thirty-nine" and it was not thirty-nine of
/// anything: four fields had been added to `Bundle` since, and the count
/// went on reading as a guarantee while the fixture quietly stopped
/// covering them. The claim is now a test --- see
/// `the_fixture_fills_every_field_a_bundle_has` --- and this sentence no
/// longer carries a number that nothing checks.
pub(super) fn everything(who: &str) -> Bundle {
    let mut b = bundle_with(who, 4, 9);
    b.generated_at = 1_000;
    // What built it. `Bundle::new` leaves this empty and eqlparserd fills
    // it in, so a bundle that never crossed the wire has no generator ---
    // and the column the ingest records it in was therefore never written
    // by any test.
    b.generator = "eqlparser 0.0.0-test".into();

    b.drops[0].places = vec![DropPlaceRow {
        zone: "Befallen".into(),
        mode: "open".into(),
        difficulty: 0,
        looted: 4,
        quantity: 4,
    }];
    b.logs = vec![LogSource {
        id: "eqlog_Soandso_freeport".into(),
        character: "Soandso".into(),
        server: "freeport".into(),
        bytes: 4_096,
        last_seen: 2,
    }];
    b.vendors = vec![VendorRow {
        item: "Iron Ration".into(),
        merchant: "Grum".into(),
        zone: "Befallen".into(),
        unit_copper: 12,
        bought: 3,
        quoted: 5,
        last_bought: 2,
    }];
    b.creatures = vec![NpcProfile {
        key: "decaying skeleton".into(),
        name: "a decaying skeleton".into(),
        zone: "Befallen".into(),
        mode: Default::default(),
        kind: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 9,
        deaths_to_it: 0,
        health_samples: 1,
        health_min: 10,
        health_median: 10,
        health_max: 10,
        max_hit: 3,
        melee: vec![MeleeAgainst {
            character: "Soandso".into(),
            level: 12,
            stance: "offensive".into(),
            swings: 20,
            hits: 11,
            misses: 9,
            avoided: 0,
            damage: 44,
            max_hit: 3,
        }],
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
    }];
    b.faction_hits = vec![FactionHit {
        creature: "a decaying skeleton".into(),
        zone: "Befallen".into(),
        faction: "Knights of Truth".into(),
        kills: 9,
        adjustments: vec![FactionAmount {
            amount: -5,
            times: 9,
        }],
    }];

    b.raids = vec![RaidRow {
        raid: "Plane of Sky".into(),
        zone: "Plane of Sky".into(),
        expansion: "Kunark".into(),
        order: 1,
        encounters: vec!["The Spiroc Lord".into(), "Bazzt Zzzt".into()],
    }];
    b.class_armor = vec![ClassArmorRow {
        class: "Cleric".into(),
        classes: vec!["Cleric".into()],
        set: "Crafted".into(),
        expansion: "Classic".into(),
        order: 1,
    }];
    b.class_armor_slots = vec!["Head".into(), "Chest".into()];

    b.recipes = vec![eqlparser_core::recipe::Recipe {
        product: "Iron Ration".into(),
        skill: "Baking".into(),
        game: SITE_GAME,
        yields: Some(1),
        trivial: Some(21),
        containers: vec!["Oven".into()],
        notes: Vec::new(),
        components: Some(vec![eqlparser_core::recipe::Component {
            item: "Flour".into(),
            qty: 2,
            vendor: true,
        }]),
    }];
    b.recipe_tools = vec!["Oven".into()];

    b.quests = vec![
        Quest {
            name: "The Errand".into(),
            giver: "Grum".into(),
            zone: "Befallen".into(),
            classes: Vec::new(),
            start: "Hail".into(),
            steps: vec!["Hand him the ration".into()],
            items: vec!["Iron Ration".into()],
            reward: "A coin".into(),
            ..Default::default()
        },
        Quest {
            // A quest somebody hailed and never finished. The site counts
            // these so an editor can go find the rest of the chain, and a
            // fixture with only finished quests makes that count zero --- an
            // answer both engines agree on while proving nothing.
            name: "The Longer Errand".into(),
            giver: "Grum".into(),
            zone: "Befallen".into(),
            classes: Vec::new(),
            start: "Hail".into(),
            steps: Vec::new(),
            items: Vec::new(),
            reward: String::new(),
            ..Default::default()
        },
    ];
    b.achievements = vec![Achievement {
        name: "A Force of Nature".into(),
        category: "Exploration".into(),
        ..Default::default()
    }];
    b.turnins = vec![TurnIn {
        npc: "Grum".into(),
        item: "Iron Ration".into(),
        faction: "Knights of Truth".into(),
        offered: 4,
        handins: 1,
        adjustments: vec![FactionAmount {
            amount: 5,
            times: 1,
        }],
    }];
    b.considers = vec![Consider {
        creature: "a decaying skeleton".into(),
        rare: false,
        raid: false,
        considers: 3,
        levels: vec![ConsiderLevel {
            level: 12,
            times: 3,
        }],
    }];
    // Two zones: one that yields and one that has only ever failed. The
    // second is the case the schema exists for.
    b.forage = vec![
        ZoneForaged {
            zone: "Befallen".into(),
            items: vec![ForagedItem {
                item: "Berries".into(),
                times: 2,
            }],
            empty: 1,
            first_seen: 1_000,
            last_seen: 2_000,
        },
        ZoneForaged {
            zone: "Nagafen's Lair".into(),
            items: Vec::new(),
            empty: 4,
            first_seen: 1_500,
            last_seen: 2_500,
        },
    ];
    b.spawn_rules = vec![SpawnRule {
        creature: "a decaying skeleton".into(),
        kind: Default::default(),
        seconds: Some(400),
        lockout: None,
        evidence: "seen twice".into(),
        note: String::new(),
    }];
    b.spawn_default_seconds = Some(400);
    b.markers = vec![ZoneMarker {
        name: "Grum".into(),
        zone_short: "befallen".into(),
        x: 1.0,
        y: 2.0,
        z: 3.0,
        role: "merchant".into(),
        kind: "npc".into(),
    }];
    b.spots = vec![CreatureSpotRow {
        name: "a decaying skeleton".into(),
        zone: "Befallen".into(),
        zone_short: "befallen".into(),
        x: 1.0,
        y: 2.0,
        z: 3.0,
        gap: 400,
        at: 2,
    }];
    b.zone_shortnames = vec![ZoneShortname {
        zone: "Befallen".into(),
        zone_short: "befallen".into(),
    }];

    // The one table this fixture claimed to fill and did not. Missing it
    // left `items_where("1", ..)` -- the lookup behind /item?id= -- with
    // nothing to find on either engine, so the parity test compared an
    // empty list against an empty list. On the item the bundle already
    // carries, so the id resolves to a page rather than to a row nothing
    // else mentions.
    b.item_ids = vec![ItemId {
        item: "Rusty Dagger".into(),
        item_id: 1,
        ..Default::default()
    }];

    b.aa = vec![AaAbility {
        name: "Innate Strength".into(),
        category: "General".into(),
        class: "Warrior".into(),
        expansion: "Classic".into(),
        ranks: 3,
        ..Default::default()
    }];
    b.aa_observed = vec![AaObserved {
        ability: "Innate Strength".into(),
        rank: 1,
        invested: 3,
        observations: 1,
    }];
    b.spell_grants = vec![SpellGrant {
        spell: "Minor Healing".into(),
        level: 1,
        observations: 1,
    }];
    b.skills = vec![SkillObserved {
        skill: "Baking".into(),
        at_least: 21,
    }];
    b.abilities = vec![Ability {
        name: "Taunt".into(),
        tooltip_title: "Taunt".into(),
        category: "Combat".into(),
        classes: vec!["Warrior".into()],
        reuse_seconds: Some(6),
        reuse_text: "6s".into(),
        reuse_column: "Reuse".into(),
        ..Default::default()
    }];

    b.observed_recipes = vec![ObservedRecipe {
        product: "Iron Ration".into(),
        skill: "Baking".into(),
        basis: "combines".into(),
        combines: 4,
        costed: 4,
        successes: 3,
        failures: 1,
        skill_ups: 1,
        unpriced: Vec::new(),
        components: vec![ObservedComponent {
            item: "Flour".into(),
            per_combine: 2.0,
            seen_in: 4,
        }],
    }];
    b.books = vec![Book {
        name: "On Tailoring".into(),
        pages: vec![BookPage {
            page: 1,
            text: "TAILORING".into(),
            evidence: String::new(),
        }],
    }];

    b.item_facts = vec![
        ItemFacts {
            item: "Rusty Dagger".into(),
            source: "screenshot".into(),
            // Slot, class and skill, because `best_in_slot` reads
            // `item_facts WHERE tier = 0 AND slot <> ''` and this fixture
            // named no slot --- so both rankings answered
            // `BestInSlot { slots: [], scored: 0, graded_only: 0 }` on both
            // engines, which is two comparisons of nothing dressed as a
            // struct rather than as `[]`.
            slot: "Primary".into(),
            classes: vec!["Warrior".into(), "Rogue".into()],
            skill: "1H Slashing".into(),
            base_dmg: Some(3),
            delay: Some(28),
            ratio: Some(0.107),
            stats: vec![
                ItemStat {
                    name: "Damage".into(),
                    value: 3,
                    heroic: None,
                },
                // A second figure, so the narrow ranking (`Ranking::Stamina`)
                // has something to rank and is not the same query as the
                // wide one with a different name.
                ItemStat {
                    name: "Stamina".into(),
                    value: 5,
                    heroic: None,
                },
            ],
            augments: vec![Augment {
                slot: "1".into(),
                item: "Ornate Gem".into(),
            }],
            granted_effects: vec![
                GrantedEffect {
                    by: "Rusty Dagger".into(),
                    effect: "Sharpness".into(),
                    slot: "1".into(),
                },
                GrantedEffect {
                    // A click that came from an augment rather than from the
                    // item. `granted_clicks` reads these out of the JSON column
                    // and shows them apart from the list, so it needs one to
                    // find -- and a non-click beside it, so the filter is doing
                    // something.
                    by: "Ornate Gem".into(),
                    effect: "Click Effect: Gate (Must Equip), Cast Time: Instant".into(),
                    slot: "1".into(),
                },
            ],
            effects: vec![
                "Worn Effect: Sharpness (Any Slot)".into(),
                // A click of the item's own, naming a spell this fixture
                // loads so the id resolves and the page can link it, with
                // every clause `read_click` knows about. Without one of
                // these `click_items` compared `[]` against `[]`.
                "Click Effect: Gate (Must Equip), Cast Time: Instant, \
                 Required Level: 20, Cooldown: 300 seconds"
                    .into(),
            ],
            ..Default::default()
        },
        ItemFacts {
            // Known only at a grade, which is the case `graded_only` counts:
            // there is no base reading to score it against, so it is held
            // back from the ranking and said to be held back. Nothing in
            // this fixture was graded, so that denominator was always zero.
            item: "Iron Ration".into(),
            source: "screenshot".into(),
            tier: 4,
            slot: "Primary".into(),
            classes: vec!["Warrior".into()],
            skill: "1H Slashing".into(),
            stats: vec![ItemStat {
                name: "Stamina".into(),
                value: 9,
                heroic: None,
            }],
            ..Default::default()
        },
    ];
    // The three tables a bundle carries that describe the *game* rather
    // than anybody's evening: which zones exist, which servers run which
    // rules, and what those rulesets are. All three were missing from a
    // fixture that says it fills everything, which is how `servers`
    // compared `[]` against `[]` and how the expansion page's grouped
    // `EXISTS` --- the statement that answered 500 against production,
    // and the reason its comment is as long as it is --- was still
    // reaching no rows a year after it was fixed.
    //
    // `expansions` and `expansion_zones` are deliberately still empty:
    // `one_expansion()` means "the expansions table has nothing in it",
    // and Legends is that case, so filling them here would move every
    // read in this fixture onto the branch production does not run. The
    // other branch has its own test.
    b.zone_roster = vec![
        RosterZone {
            zone: "Befallen".into(),
            bestiary: true,
            continent: "Antonica".into(),
            from_achievement: true,
        },
        RosterZone {
            // A zone in the roster nobody has been to, so the `known`
            // column has both answers to give.
            zone: "Kithicor Forest".into(),
            bestiary: true,
            continent: "Antonica".into(),
            from_achievement: false,
        },
    ];
    b.servers = vec![ServerRules {
        server: "freeport".into(),
        display: "Freeport".into(),
        ruleset: "legends".into(),
        client_ruleset: "legends".into(),
        expansion: "EverQuest".into(),
        true_box: true,
        all_access: false,
        random_loot: true,
        free_trade: true,
        observed: true,
    }];
    b.rulesets = vec![Ruleset {
        id: "legends".into(),
        display: "Legends".into(),
        note: "the one this site is about".into(),
        random_loot: true,
    }];
    b.aa_note = "read off the window".into();
    b.aa_source = "screenshot".into();
    b.recipe_note = "from the book".into();

    b.item_icons = vec![ItemIcon {
        item: "Rusty Dagger".into(),
        icon: 601,
        score: 0.9,
        gap: 0.3,
        evidence: "picker".into(),
    }];
    b
}

/// Every table the fixture below fills.
///
/// Deliberately spelled out rather than derived from `INGEST_CLEARS`:
/// a list derived from the thing under test cannot fail when that thing
/// is wrong. It is also not the complement of anything -- the complement
/// of `INGEST_CLEARS` is everything in the schema, including the fourteen
/// tables the ingest never touches and the server-side ones a publish
/// carries across.
pub(super) const KEPT: &[&str] = &[
    "logs",
    "raids",
    "raid_encounters",
    "class_armor",
    "class_armor_slots",
    "recipes",
    "recipe_components",
    "recipe_tools",
    "quests",
    "quest_items",
    "achievements",
    "turnins",
    "considers",
    "forage",
    "spawn_rules",
    "spawn_defaults",
    "markers",
    "books",
    "book_pages",
    "creature_spots",
    "zone_shortnames",
    "aa",
    "aa_observed",
    "spell_grants",
    "skills_seen",
    "abilities",
    "observed_recipes",
    "observed_components",
    "item_facts",
    "item_facts_stats",
    "item_augments",
    "item_effects",
    "item_icons",
];

fn component_qty(s: &Store) -> i64 {
    s.conn
        .query_row(
            "SELECT COALESCE(SUM(qty), 0)::BIGINT FROM recipe_components",
            &[],
            |r| r.get(0),
        )
        .unwrap()
}

fn counts(s: &Store, tables: &[&str]) -> Vec<(String, i64)> {
    tables.iter().map(|t| (t.to_string(), rows(s, t))).collect()
}

/// An incomplete bundle changes nothing it does not carry.
#[test]
fn an_incomplete_one_leaves_every_table_it_does_not_name() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&everything("someone"), "one", 1_000).unwrap();

    let before = counts(&s, KEPT);
    let empty: Vec<&str> = before
        .iter()
        .filter(|(_, n)| *n == 0)
        .map(|(t, _)| t.as_str())
        .collect();
    assert!(
        empty.is_empty(),
        "the fixture leaves {empty:?} empty, so this test proves nothing \
             about them -- fill them or the coverage is imaginary"
    );

    // The widest claim an incomplete bundle can make: every source in
    // the list declared, nothing carried. Under the contract this
    // replaced, that emptied the database -- and `sources` is exactly
    // what used to make it authoritative. It now decides nothing, so the
    // bundle is a no-op however loudly it declares.
    let mut silent = Bundle::new("someone", 2_000);
    silent.sources = Some(
        crate::bundle::TABLE_SOURCES
            .iter()
            .flat_map(|(_, srcs)| srcs.iter().map(|s| s.to_string()))
            .collect(),
    );
    assert!(!silent.complete);
    s.ingest(&silent, "two", 2_000).unwrap();

    assert_eq!(counts(&s, KEPT), before);
}

/// The other half, and it is what keeps the test above honest.
///
/// A fixture that filled nothing would pass the test above perfectly.
/// This is the same empty bundle with one bool flipped: it empties the
/// thirty-four and leaves the five `NEVER_CLEARED` ones standing, so the
/// ingest under test is demonstrably the one that deletes and the tables
/// above survived it rather than never having been reached.
#[test]
fn a_complete_one_empties_everything_it_is_allowed_to() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&everything("someone"), "one", 1_000).unwrap();

    let mut empty = Bundle::new("someone", 2_000);
    empty.complete = true;
    s.ingest_allowing_shrink(&empty, "two", 2_000).unwrap();

    for t in crate::store::INGEST_CLEARS {
        assert_eq!(rows(&s, t), 0, "{t} survived a complete bundle");
    }
    for t in crate::bundle::NEVER_CLEARED {
        assert!(
            rows(&s, t) > 0,
            "{t} was emptied, and the site's accepted readings live there"
        );
    }
}

/// And nothing doubles when the same bundle arrives twice, **without**
/// the clear having to save it.
///
/// Asserted of an *incomplete* bundle on purpose. A complete one deletes
/// first, so it would pass this whatever the writes did underneath; the
/// question worth asking is whether the writes are idempotent on their
/// own. Every one of them upserts on a key beginning with `contributor`,
/// so a re-ingest lands on the row it wrote last time -- and
/// `recipe_components`, which used to fold a repeated item by *adding*
/// its quantity, now sums within the bundle and states the total.
#[test]
fn does_not_double_when_it_arrives_twice() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&everything("someone"), "one", 1_000).unwrap();
    let before = counts(&s, KEPT);
    let qty = component_qty(&s);

    s.ingest(&everything("someone"), "two", 2_000).unwrap();

    assert_eq!(counts(&s, KEPT), before);
    assert_eq!(
        component_qty(&s),
        qty,
        "a re-read doubled the quantities in the recipe book"
    );
}

/// Every field of a bundle carries something.
///
/// Asked of the wire format rather than of a list beside it, because a
/// list is a second copy of the thing it checks and goes stale in the one
/// direction that matters: a field is added to `Bundle`, nothing here
/// mentions it, and the fixture that says it fills everything quietly
/// stops doing so.
///
/// Four had already gone that way when this was written --- `item_ids`,
/// `zone_roster`, `servers` and `rulesets` --- and the cost was not a
/// failing test. It was `servers` comparing `[]` against `[]` across the
/// engines, and the expansion page's grouped `EXISTS` --- the statement
/// that answered 500 against production --- reaching no rows in the test
/// written to stop it happening again.
///
/// Serialised rather than reflected over because serde already walks
/// every field, and the JSON is what actually crosses the wire: a field
/// the fixture fills but `#[serde(skip)]` drops is a field the site never
/// receives, and that is worth failing on too.
#[test]
fn the_fixture_fills_every_field_a_bundle_has() {
    // The envelope, and the two deliberate omissions. Everything named
    // here needs a reason, and the reasons are:
    //
    //  * `complete` is false because a field bundle's is --- eqlparserd
    //    never sets it, and two tests in that tree say so;
    //  * `note` and `sources` are the sender's framing of the bundle, not
    //    evidence in it, and `sources` is filled by the ingest path;
    //  * `expansions` and `expansion_zones` are empty on purpose:
    //    `one_expansion()` means "the expansions table is empty", which
    //    is the shape Legends has and production runs, so filling them
    //    would move every read in the parity test onto the branch
    //    production does not take.
    const NOT_EVIDENCE: &[&str] = &[
        "complete",
        "note",
        "sources",
        "expansions",
        "expansion_zones",
    ];

    let b = everything("someone");
    let serde_json::Value::Object(map) = serde_json::to_value(&b).unwrap() else {
        panic!("a bundle serialises as an object");
    };

    let empty = |v: &serde_json::Value| match v {
        serde_json::Value::Null => true,
        serde_json::Value::Bool(x) => !x,
        serde_json::Value::String(s) => s.is_empty(),
        serde_json::Value::Array(a) => a.is_empty(),
        serde_json::Value::Object(o) => o.is_empty(),
        serde_json::Value::Number(n) => n.as_f64() == Some(0.0),
    };

    let bare: Vec<&String> = map
        .iter()
        .filter(|(k, v)| !NOT_EVIDENCE.contains(&k.as_str()) && empty(v))
        .map(|(k, _)| k)
        .collect();
    assert!(
        bare.is_empty(),
        "the fixture calls itself everything and left these empty: {bare:?}. \
             Fill them, or name them in NOT_EVIDENCE with the reason."
    );
    assert!(map.len() > 40, "only {} fields serialised", map.len());
}
