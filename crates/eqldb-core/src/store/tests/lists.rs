//! Quest locations, sorting, kill markers, augments, the bestiary filter and the
//! spell list.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// A quest location is drawn on the map and is not a creature.
///
/// The `-- EQLDB -- Quest Location` macro names its marker with the
/// objective's own text, which is a sentence: `Find a scroll that details who
/// cursed the forest.` Every other kind of marker names a thing standing
/// somewhere, and the six queries that build creature pages out of markers
/// would have built one for that sentence — a bestiary entry, a search
/// result, and a link from the map to a page about a task.
#[test]
fn a_quest_location_never_becomes_a_creature() {
    use crate::bundle::{ZoneMarker, ZoneShortname};
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut b = Bundle::new("hammackj", 1_000);
    // A zone page is built out of evidence, and a marker is not among the
    // things that make one. Something has to have been killed here for there
    // to be a map to draw the markers on.
    b.creatures.push(NpcProfile {
        key: "a rotting hand".into(),
        name: "a rotting hand".into(),
        zone: "New Sebilis Expedition".into(),
        mode: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 1,
        deaths_to_it: 0,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
        kind: None,
    });
    b.zone_shortnames.push(ZoneShortname {
        zone: "New Sebilis Expedition".into(),
        zone_short: "newsebexp".into(),
    });
    let objective = "Find a scroll that details who cursed the forest.";
    b.markers.push(ZoneMarker {
        name: objective.into(),
        zone_short: "newsebexp".into(),
        x: -213.54,
        y: 69.08,
        z: -0.19,
        kind: "quest".into(),
        role: String::new(),
    });
    b.markers.push(ZoneMarker {
        name: "Loom".into(),
        zone_short: "newsebexp".into(),
        x: 57.08,
        y: -293.22,
        z: -20.19,
        kind: "craft".into(),
        role: String::new(),
    });

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    // It is on the map, where it belongs, and links to nothing.
    let page = s.zone("New Sebilis Expedition").unwrap().unwrap();
    let q = page.markers.iter().find(|m| m.kind == "quest").unwrap();
    assert_eq!(q.name, objective);
    assert_eq!(
        q.page, None,
        "the map linked an objective to a creature page"
    );

    // No page, no search result, no key. Each is a separate query, and each
    // used to say only "not a zone line".
    assert!(s
        .creature(&crate::store::keys::base_key(objective), None, None, None)
        .unwrap()
        .is_none());
    assert!(!s
        .npc_page_keys()
        .unwrap()
        .iter()
        .any(|k| k.contains("scroll")));
    assert!(s.npc_names_matching("scroll", 20).unwrap().is_empty());

    // The station beside it is unaffected: an object is a thing standing
    // somewhere, and its stub page is deliberate.
    assert_eq!(
        page.markers
            .iter()
            .find(|m| m.kind == "craft")
            .unwrap()
            .page
            .as_deref(),
        Some("Loom")
    );
}

/// The tier is inside the name, and text order does not read it.
#[test]
fn a_name_sorts_by_the_number_in_it() {
    let mut v = vec![
        "Baking (100)",
        "Baking (50)",
        "Baking (300)",
        "Baking (150)",
    ];
    v.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        v,
        [
            "Baking (50)",
            "Baking (100)",
            "Baking (150)",
            "Baking (300)"
        ]
    );

    let mut lv = vec!["Level 50", "Level 5", "Level 45", "Level 10"];
    lv.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(lv, ["Level 5", "Level 10", "Level 45", "Level 50"]);

    // Text still decides where no number does.
    assert_eq!(natural_cmp("Baking", "Brewing"), std::cmp::Ordering::Less);
    // A longer number is not a bigger one by length alone, and a shared
    // prefix must not tip it: 9 is above 10 on the first character.
    assert_eq!(natural_cmp("Level 9", "Level 10"), std::cmp::Ordering::Less);
    // Leading zeros are the same number, and the order stays total.
    assert_eq!(
        natural_cmp("Level 05", "Level 5"),
        std::cmp::Ordering::Equal
    );
}

/// The boundary reaches the query through the macro, so this checks the
/// behaviour rather than the spelling: the non-levels sort last and the
/// sort actually descends.
#[test]
fn highest_level_first_puts_the_non_levels_last() {
    let bound = not_a_level!();
    for by_class in [true, false] {
        let sql = SpellSort::LevelDesc.sql(by_class);
        assert!(
            sql.contains(bound),
            "LevelDesc(by_class={by_class}) does not mention {bound}: {sql}"
        );
        assert!(
            sql.contains("DESC"),
            "LevelDesc must actually descend: {sql}"
        );
    }
    // And the ascending sort needs no such help: 0 is already handled and
    // 250 upward sort to the end on their own.
    assert!(!SpellSort::Level.sql(true).contains("DESC"));
}

/// A kill position is not a marker, and the two do not merge.
///
/// They were both called `CreatureSpot` once, in two crates, meaning two
/// different facts — a curated pin somebody decided was worth drawing, and
/// every kill that happened to have a `/loc` beside it. This is the test that
/// says they stay apart: one creature carrying both must show both, with the
/// right count on each side.
#[test]
fn a_kill_position_is_not_a_marker() {
    use crate::bundle::{ZoneMarker, ZoneShortname};
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(NpcProfile {
        key: "shadowknight".into(),
        name: "shadowknight".into(),
        zone: "Befallen".into(),
        mode: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 3,
        deaths_to_it: 0,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
        kind: None,
    });
    b.zone_shortnames.push(ZoneShortname {
        zone: "Befallen".into(),
        zone_short: "befallen".into(),
    });
    // One curated pin.
    b.markers.push(ZoneMarker {
        name: "a shadowknight".into(),
        zone_short: "befallen".into(),
        x: -181.98,
        y: 333.3,
        z: 0.0,
        kind: "npc".into(),
        role: String::new(),
    });
    // Three kills, two of them at the same place an hour apart. Nothing may
    // collapse those two: a repeat sighting of a spawn point is evidence
    // about that point, and the third is a different point entirely.
    for (at, x, y, gap) in [
        (1_786_315_176_i64, -181.98, 333.3, 1_i64),
        (1_786_318_776, -181.98, 333.3, 2),
        (1_786_319_000, -153.60, 841.25, 9),
    ] {
        b.spots.push(CreatureSpotRow {
            // The article is in the log and the key drops it, the same way a
            // marker's does.
            name: "a shadowknight".into(),
            zone: "Befallen".into(),
            zone_short: "befallen".into(),
            x,
            y,
            z: 0.0,
            gap,
            at,
        });
    }
    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    let c = s
        .creature("shadowknight", None, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(c.markers.len(), 1, "one curated pin");
    assert_eq!(c.spots.len(), 3, "three kills, none merged");

    // The gap survives the whole way. It is the row's reliability, and a page
    // that cannot tell a one-second reading from a nine-second one is
    // asserting they are worth the same.
    assert_eq!(
        c.spots.iter().map(|sp| sp.gap).collect::<Vec<_>>(),
        vec![1, 2, 9]
    );
    // Two readings at one position stayed two rows.
    let repeats = c
        .spots
        .iter()
        .filter(|sp| (sp.x - -181.98).abs() < 1e-9)
        .count();
    assert_eq!(repeats, 2, "a spawn point seen twice is two sightings");
    // And the shortname travelled, so these can reach a map.
    assert!(c.spots.iter().all(|sp| sp.zone_short == "befallen"));

    // The page groups them by zone in the order they happened, which is what
    // lets it print the zone once per run instead of once per row.
    assert_eq!(
        c.spots.iter().map(|sp| sp.at).collect::<Vec<_>>(),
        vec![1_786_315_176, 1_786_318_776, 1_786_319_000],
        "oldest first"
    );
}

/// A spot with no shortname of its own takes its zone's.
///
/// The parser stamps each reading with what it knew at that moment and does
/// not always know: two of the first eleven spots arrived blank from zones
/// that were paired, one of them a `froglok gaz knight` in The City of Guk
/// whose sibling reading in the same log carried `guktop` fine. Trusting the
/// stamp alone left those two unable to reach a map for no reason.
#[test]
fn a_spot_with_no_shortname_takes_its_zones() {
    use crate::bundle::{CreatureSpotRow, ZoneShortname};
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(NpcProfile {
        key: "froglok gaz knight".into(),
        name: "froglok gaz knight".into(),
        zone: "The City of Guk".into(),
        mode: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 2,
        deaths_to_it: 0,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
        kind: None,
    });
    b.zone_shortnames.push(ZoneShortname {
        zone: "The City of Guk".into(),
        zone_short: "guktop".into(),
    });
    for (at, short) in [(10_i64, "guktop"), (20, "")] {
        b.spots.push(CreatureSpotRow {
            name: "froglok gaz knight".into(),
            zone: "The City of Guk".into(),
            zone_short: short.into(),
            x: 464.4,
            y: -244.2,
            z: 0.0,
            gap: 5,
            at,
        });
    }

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();
    let c = s
        .creature("froglok gaz knight", None, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(c.spots.len(), 2);
    assert!(
        c.spots.iter().all(|sp| sp.zone_short == "guktop"),
        "the blank one takes the zone's pairing: {:?}",
        c.spots.iter().map(|sp| &sp.zone_short).collect::<Vec<_>>()
    );

    // But an unpaired zone stays blank rather than inventing one. A spot that
    // cannot reach a map is a fact about the collection, not a thing to fill.
    let mut b2 = Bundle::new("other", 1_000);
    b2.creatures.push(NpcProfile {
        key: "dune tarantula".into(),
        name: "dune tarantula".into(),
        zone: "Nowhere At All".into(),
        mode: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 1,
        deaths_to_it: 0,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
        kind: None,
    });
    b2.spots.push(CreatureSpotRow {
        name: "dune tarantula".into(),
        zone: "Nowhere At All".into(),
        zone_short: String::new(),
        x: 1.0,
        y: 2.0,
        z: 0.0,
        gap: 3,
        at: 30,
    });
    s.ingest(&b2, "b2", 20).unwrap();
    let d = s
        .creature("dune tarantula", None, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(d.spots.len(), 1);
    assert_eq!(d.spots[0].zone_short, "", "an unpaired zone stays unpaired");
}

/// An item and its `(Exaltation)` augment share an id and stay two items.
///
/// They share the game's own item id -- 42 pairs on file do -- and that very
/// nearly got them merged, on the reasoning that an id is grade independent
/// so a suffix must be a state of one object. It is not. The id is
/// item/augment independent as well, so it identifies a family rather than a
/// thing, and merging would delete the augment.
///
/// SCREENSHOT_PROCESSING settled it with both sides photographed: every
/// `(Exaltation)` reading carries the Augmentation flag, is size TINY, prints
/// no weight and has no stats, and no plain reading carries the flag at all.
/// This is the test that stops the merge being attempted again from the id.
#[test]
fn an_exaltation_augment_is_not_its_host() {
    use crate::bundle::{ItemFacts, ItemId};
    let mut b = Bundle::new("hammackj", 1_000);
    // One id, two names, as the game states it.
    for name in [
        "Shield of the Immaculate",
        "Shield of the Immaculate (Exaltation)",
    ] {
        b.item_ids.push(ItemId {
            item: name.into(),
            item_id: 11551,
            ..Default::default()
        });
    }
    b.item_facts.push(ItemFacts {
        item: "Shield of the Immaculate".into(),
        size: "MEDIUM".into(),
        weight: Some(7.3),
        stats: vec![crate::bundle::ItemStat {
            name: "AC".into(),
            value: 25,
            heroic: None,
        }],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Shield of the Immaculate (Exaltation)".into(),
        size: "TINY".into(),
        weight: None,
        flags: vec!["Augmentation".into()],
        ..Default::default()
    });

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    // Two pages, both reachable, and each with its own numbers.
    let host = s.item("Shield of the Immaculate", None).unwrap().unwrap();
    let aug = s
        .item("Shield of the Immaculate (Exaltation)", None)
        .unwrap()
        .unwrap();
    assert_ne!(host.name, aug.name);
    assert_eq!(host.item_ids, vec![11551], "the id is on the host");
    assert_eq!(
        aug.item_ids,
        vec![11551],
        "and on the augment, which is the point"
    );

    let hf = &host.facts[0];
    let af = &aug.facts[0];
    assert_eq!(hf.size, "MEDIUM");
    assert_eq!(af.size, "TINY");
    assert!(
        hf.weight.is_some() && af.weight.is_none(),
        "the augment prints no weight"
    );
    assert!(
        !hf.stats.is_empty() && af.stats.is_empty(),
        "the augment has no stats"
    );
    assert!(
        af.flags.iter().any(|f| f.contains("Augment"))
            && !hf.flags.iter().any(|f| f.contains("Augment")),
        "the Augmentation flag is the one that separates them without exception"
    );
}

/// The bestiary's zone filter is an any-of, and an unknown zone is ignored.
///
/// A reader ticking two zones wants creatures from either, not creatures that
/// somehow live in both — the same reading the item list's classes and slots
/// already take.
///
/// The difficulty variants need no folding here, which is worth recording
/// because the first version of this test asserted that they did. The log
/// writes "Befallen", "Befallen 1 (Awakened)" and "Befallen 4 (Refined)" for
/// one dungeon, and the *parser* resolves that before a bundle is written:
/// zero rows in `creatures` and zero in `drop_zones` carry a parenthesised
/// zone. `zone_fold` exists in `keys.rs` for the faction table's own SQL and
/// is not in this path.
///
/// So the filter matches a key that is already one zone per dungeon. If the
/// parser ever stopped folding, this filter would split a dungeon by tier and
/// nothing here would notice — which is the reason to write down where the
/// fold lives rather than assume it is local.
#[test]
fn the_bestiary_filters_by_zone_any_of() {
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut b = Bundle::new("hammackj", 1_000);
    for (name, zone) in [
        ("a shadowknight", "Befallen"),
        ("a skeleton", "Befallen"),
        ("an orc pawn", "Oggok"),
    ] {
        b.creatures.push(NpcProfile {
            key: name.into(),
            name: name.into(),
            zone: zone.into(),
            mode: Default::default(),
            difficulty: 0,
            game: Game::EverQuestLegends,
            kills: 1,
            deaths_to_it: 0,
            health_samples: 0,
            health_min: 0,
            health_median: 0,
            health_max: 0,
            max_hit: 0,
            melee: Vec::new(),
            casts: Vec::new(),
            considered: Vec::new(),
            rare: false,
            first_seen: 1,
            last_seen: 2,
            kind: None,
        });
    }
    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    let names = |zones: &[String]| -> Vec<String> {
        let mut v: Vec<String> = s
            .creature_list("", "", zones, 100, 0)
            .unwrap()
            .rows
            .into_iter()
            .map(|r| r.name)
            .collect();
        v.sort();
        v
    };

    assert_eq!(
        names(&["Befallen".into()]),
        ["a shadowknight", "a skeleton"]
    );
    assert_eq!(names(&["Oggok".into()]), ["an orc pawn"]);
    // Any-of, not all-of.
    assert_eq!(
        names(&["Befallen".into(), "Oggok".into()]),
        ["a shadowknight", "a skeleton", "an orc pawn"]
    );
    assert_eq!(names(&[]).len(), 3, "no filter is every creature");
    // A zone nobody has been to is dropped from the filter rather than
    // matching nothing, which is the idiom the class and slot filters already
    // use: a value outside the vocabulary is a typo, and answering a typo
    // with an empty page reads as "there are none" rather than "I did not
    // understand you".
    assert_eq!(names(&["Nowhere At All".into()]).len(), 3);

    let vocab = s.creature_zone_vocabulary().unwrap();
    assert!(vocab.contains(&"Befallen".to_string()));
    assert!(vocab.contains(&"Oggok".to_string()));
    assert_eq!(vocab.len(), 2, "only zones something has been met in");
}

/// The spell list can be narrowed to what the game hands over.
///
/// A change of invocation grants every spell the new classes already qualify
/// for, all at once — hammackj switched to Warrior/Cleric/Bard and was given
/// six in one second. The site already flagged each of them on its own page;
/// what it could not do was show them as a list.
///
/// This is the one filter on that page narrowed by an *observation* rather
/// than by the client's own file. A spell missing from it is one nobody has
/// been seen to be given, not one the game withholds — 68 of 73,971 have been
/// observed and there is no reason to think that is all of them.
#[test]
fn the_spell_list_can_show_only_what_the_game_grants() {
    use crate::bundle::SpellGrant;

    let mut s = Store::scratch().unwrap();
    s.conn
        .execute_batch(
            "INSERT INTO spells
                 (id, name, name_key, mana, range_, aoe_range, cast_ms, recovery_ms,
                  recast_ms, duration_formula, duration_ticks, resist, target, skill,
                  icon, gem_icon, description, effects, reagents, messages,
                  min_level, class_count)
             VALUES (202,'Courage','courage',10,0,0,0,0,0,0,0,0,0,0,0,0,'','[]','[]','[]',1,1),
                    (999,'Not Granted','not granted',10,0,0,0,0,0,0,0,0,0,0,0,0,'','[]','[]','[]',1,1);
             INSERT INTO spell_classes (id, class, level) VALUES (202,'Cleric',1),(999,'Cleric',1);",
        )
        .unwrap();

    let mut b = Bundle::new("hammackj", 1_000);
    // The id is resolved by the ingest from the spell's own name, which is
    // why a grant for a spell the client's file does not carry lands with a
    // null id and is reported rather than guessed at.
    b.spell_grants.push(SpellGrant {
        spell: "Courage".into(),
        level: 0,
        observations: 1,
    });
    s.ingest(&b, "b1", 10).unwrap();

    let names = |granted_only: bool| -> Vec<String> {
        s.spells(
            "",
            &[],
            false,
            granted_only,
            SpellSort::default(),
            &[],
            None,
            None,
            50,
            0,
        )
        .unwrap()
        .0
        .into_iter()
        .map(|r| r.name)
        .collect()
    };
    let all = names(false);
    assert!(all.contains(&"Courage".to_string()));
    assert!(all.contains(&"Not Granted".to_string()));

    assert_eq!(
        names(true),
        ["Courage"],
        "only what a grant was observed for"
    );
}
