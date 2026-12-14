//! Icons, item ids, the spell card and wiki tags, rulesets, markers, placements.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// An icon read off a tooltip reaches the item's page.
///
/// The path this replaces went through `item_catalogue`, which 985e31e
/// emptied on purpose, so every item rendered without an icon. The point
/// of the test is the join: the icon is filed against the *base* key, so
/// one reading covers every grade of an item rather than only the copy
/// that happened to be photographed.
#[test]
fn an_icon_read_off_a_tooltip_reaches_every_grade_of_the_item() {
    use crate::bundle::{ItemFacts, ItemIcon};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Fangol +10".into(),
        tier: 10,
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Fangol +2".into(),
        tier: 2,
        ..Default::default()
    });
    b.item_icons.push(ItemIcon {
        item: "Fangol".into(),
        icon: 1127,
        score: 0.98,
        gap: 0.11,
        evidence: "eql_fangol_+10.png".into(),
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let facts = s.item_facts("Fangol").unwrap();
    assert_eq!(facts.len(), 2, "both grades");
    for f in &facts {
        assert_eq!(f.icon, Some(1127), "{} lost its icon", f.item);
    }
}

/// An item nobody matched has no icon rather than a wrong one.
#[test]
fn an_item_with_no_reading_gets_no_icon() {
    use crate::bundle::ItemFacts;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Bone Chips".into(),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();
    assert_eq!(s.item_facts("Bone Chips").unwrap()[0].icon, None);
}

/// A leg added to the union must not offer the same item twice.
///
/// Each item leg excludes what the earlier ones already cover, and that
/// is the only thing keeping an item that was both looted and
/// photographed — which is most of the interesting ones — from appearing
/// as two results pointing at one page.
#[test]
fn an_item_with_every_kind_of_evidence_is_offered_once() {
    use crate::bundle::{DropRow, ItemFacts, ItemId};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Cloak of Flames".into(),
        npc: "Efreeti Lord Djarn".into(),
        zones: vec!["Nagafen's Lair".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    });
    b.item_facts.push(ItemFacts {
        item: "Cloak of Flames".into(),
        ..Default::default()
    });
    b.item_ids.push(ItemId {
        item: "Cloak of Flames".into(),
        item_id: 11621,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let hits = s.search("cloak of flames", 50, &[], 20).unwrap();
    let items: Vec<&str> = hits
        .iter()
        .filter(|h| h.kind == "item")
        .map(|h| h.name.as_str())
        .collect();
    assert_eq!(items, ["Cloak of Flames"], "three sources, one result");
}

/// Three classes are a union, counted once, at the earliest of the three.
///
/// The same trap as the single-class case in its next shape. Banish
/// Summoned is Cleric 56, Druid 43, Magician 48: to a character who is all
/// three it arrives at 43, because they are a Druid. `s.min_level` would
/// say 43 by luck here and lie the moment a class outside the three has it
/// earlier; any single `c.level` would say 56 or 48.
///
/// And it must appear once. A join against `spell_classes` would return a
/// row per matching class, so a spell all three can cast would be three
/// rows, three times in the count, and three entries on the page.
#[test]
fn three_classes_are_a_union_counted_once() {
    let mut s = Store::scratch().unwrap();
    let mut banish = spell_named(1, "Banish Summoned");
    banish.classes = [
        ("Cleric".to_string(), 56i64),
        ("Druid".to_string(), 43),
        ("Magician".to_string(), 48),
    ]
    .into_iter()
    .collect();
    // Only a Wizard's, so a Cleric/Druid/Shaman must never see it.
    let mut wizard_only = spell_named(2, "Ice Comet");
    wizard_only.classes = [("Wizard".to_string(), 29i64)].into_iter().collect();
    // A Shaman's alone, to prove the union reaches past the first class.
    let mut shaman_only = spell_named(3, "Spirit of Wolf");
    shaman_only.classes = [("Shaman".to_string(), 24i64)].into_iter().collect();

    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![banish, wizard_only, shaman_only],
    })
    .unwrap();

    let picked = ["Cleric", "Druid", "Shaman"];
    let (rows, total) = s
        .spells(
            "",
            &picked,
            true,
            false,
            SpellSort::Level,
            &[],
            None,
            Some(50),
            50,
            0,
        )
        .unwrap();

    let shown: Vec<(&str, i64)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.min_level))
        .collect();
    assert_eq!(
        shown,
        [("Spirit of Wolf", 24), ("Banish Summoned", 43)],
        "the union, each once, at the earliest of the three"
    );
    assert_eq!(total, 2, "the count agrees with the page");

    // The same spell to a Cleric alone is 56, and out of era at 50.
    let (cleric, _) = s
        .spells(
            "",
            &["Cleric"],
            true,
            false,
            SpellSort::Level,
            &[],
            None,
            Some(50),
            50,
            0,
        )
        .unwrap();
    assert!(cleric.is_empty(), "a Cleric reaches none of these by 50");

    // And an explicit level filter reads the same number as the display.
    let (under_40, _) = s
        .spells(
            "",
            &picked,
            true,
            false,
            SpellSort::Level,
            &[],
            Some((40, false)),
            Some(50),
            50,
            0,
        )
        .unwrap();
    assert_eq!(
        under_40.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["Spirit of Wolf"],
        "40 and below means 40 and below by these classes' own levels"
    );
}

/// An item's id is its identity, not its spelling or its grade.
///
/// The whole reason for having our own: a consumer pins to one, so it has
/// to be the same tomorrow, the same after a rebuild, and the same for
/// every grade of an item that shares one page. The game's own id would
/// have been none of the first two for the 437 of 817 items nobody has
/// ever held while dumping their inventory.
#[test]
fn an_items_id_follows_the_item_and_not_the_spelling() {
    let base = item_id("Fine Steel Dagger");
    assert_eq!(
        base,
        item_id("fine steel dagger"),
        "case is typing, not naming"
    );
    assert_eq!(base, item_id("  Fine Steel Dagger  "), "nor is space");
    assert_eq!(
        base,
        item_id("Fine Steel Dagger +4"),
        "a grade shares the page"
    );
    assert_eq!(base, item_id("Fine Steel Dagger +10"));
    assert_ne!(
        base,
        item_id("Fine Steel Dagger of Doom"),
        "a different item"
    );

    // Pinned, because "stable across rebuilds" is the property and a
    // change to the hashing would otherwise pass every other assertion
    // here while breaking every saved link.
    assert_eq!(base, "02be4d228835becf");
    assert_eq!(base.len(), 16);

    // Creatures are keyed on the canonical name, so the article the
    // client prints does not make a second creature.
    let sk = npc_id("a shadowknight");
    assert_eq!(sk, npc_id("shadowknight"), "the article is the client's");
    assert_eq!(sk, npc_id("A Shadowknight"));
    assert_ne!(
        sk,
        item_id("shadowknight"),
        "and the two kinds do not collide"
    );
}

/// An id round-trips through the database to the item it names.
#[test]
fn an_id_finds_its_item_and_its_creature() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "lethar".into(),
        ruleset: "standard".into(),
        item: "Fine Steel Dagger +2".into(),
        npc: "a shadowknight".into(),
        zones: vec!["Befallen".into()],
        looted: 3,
        quantity: 3,
        grades: vec![(0, 3)],
        first_seen: 1,
        last_seen: 2,
    });
    b.kills.push(KillRow {
        npc: "a shadowknight".into(),
        kills: 9,
    });
    s.ingest(&b, "b1", 1_000).unwrap();

    let id = item_id("Fine Steel Dagger");
    assert_eq!(
        s.item_named_by_id(&id)
            .unwrap()
            .as_deref()
            .map(str::to_lowercase),
        Some("fine steel dagger +2".to_string()),
        "the id resolves to the item, whichever grade was seen"
    );
    assert!(s.item_named_by_id("0000000000000000").unwrap().is_none());

    let nid = npc_id("a shadowknight");
    // The display name keeps the article the log printed; only the key
    // drops it. Either resolves, because the id is built from the key.
    assert_eq!(
        s.npc_named_by_id(&nid).unwrap().as_deref(),
        Some("a shadowknight")
    );

    // And a name gets you to the id, or the id is a wall rather than a key.
    assert!(!s.item_names_matching("steel", 10).unwrap().is_empty());
    assert!(!s.npc_names_matching("shadow", 10).unwrap().is_empty());
    assert!(s
        .item_names_matching("nothing like this", 10)
        .unwrap()
        .is_empty());
}

/// The front page's spell count is the number the spell page shows.
///
/// A card is a doorway. This one offered 73,963 and opened onto 1,448,
/// because it counted every row in the file while the page behind it
/// listed what a character can actually reach. The same mistake the
/// achievements card made once, in the other direction.
///
/// Asserted against the list rather than against a literal, so the two
/// cannot drift: whatever `spells()` decides to show, this is that.
#[test]
fn the_spell_card_counts_what_the_spell_page_lists() {
    let mut s = Store::scratch().unwrap();
    let at = |id: u32, name: &str, level: i64| {
        let mut r = spell_named(id, name);
        r.classes = [("Cleric".to_string(), level)].into_iter().collect();
        r
    };
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            at(1, "Minor Healing", 1),
            at(2, "Superior Healing", 50),
            at(3, "Complete Heal", 51),
            at(4, "Unreachable", 254),
            // No class at all, so no page lists it and no card counts it.
            spell_named(5, "A Lava Defender"),
        ],
    })
    .unwrap();

    for cap in [1, 50, 120] {
        let card = s.sections(cap, &[]).unwrap().spells;
        let (_, page) = s
            .spells(
                "",
                &[],
                true,
                false,
                SpellSort::default(),
                &[],
                None,
                Some(cap),
                500,
                0,
            )
            .unwrap();
        assert_eq!(
            card, page as i64,
            "at a cap of {cap} the card says {card} and the page lists {page}"
        );
    }
}

/// The wiki's list tags what it names, and nothing that merely shares a
/// name with it.
///
/// Three things have to hold at once. A spell the wiki lists is retagged
/// even though the client filed it under an expansion. A copy nobody can
/// cast that happens to share the name is left alone — the wiki page is
/// about the player spell, and tagging the other would file something the
/// wiki never listed. And a name whose punctuation-insensitive form
/// covers two real spells is refused rather than resolved to whichever
/// sorted first.
#[test]
fn the_wiki_tags_the_spell_it_names_and_not_its_namesake() {
    let mut s = Store::scratch().unwrap();
    let castable = |id: u32, name: &str| {
        let mut r = spell_named(id, name);
        r.classes = [("Cleric".to_string(), 10i64)].into_iter().collect();
        r.expansion = "Ruins of Kunark".into();
        r
    };
    let mut npc_copy = spell_named(2, "Abolish Disease");
    npc_copy.expansion = "Scars of Velious".into();

    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            castable(1, "Abolish Disease"),
            npc_copy,                  // same name, no class can cast it
            castable(3, "Boneshear"),  // the wiki disambiguates this one
            castable(4, "Frost Bolt"), // and these two collapse together
            castable(5, "Frostbolt"),
        ],
    })
    .unwrap();

    let file = WikiSpellFile {
        game: "everquest-legends".into(),
        source: "https://eqlwiki.com/Category:Spells".into(),
        names: vec![
            "Abolish Disease".into(),
            "Boneshear (Spell)".into(),
            // Neither spelling exists, so only the loose key could match,
            // and it covers both of them.
            "Frost-Bolt".into(),
        ],
        ..Default::default()
    };
    let t = s.tag_wiki_spells(&file).unwrap();

    assert_eq!(t.matched, 2, "Abolish Disease and Boneshear");
    assert_eq!(
        t.ambiguous, 1,
        "Frost Bolt and Frostbolt collapse, so it is refused"
    );
    assert_eq!(t.retagged, 2);
    assert_eq!(t.overwritten, 2, "both had the client's own expansion");

    let of = |id: i64| -> String {
        s.conn
            .query_row(
                "SELECT expansion FROM spells WHERE id = $1",
                &params![id],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(of(1), "EverQuest", "the spell the wiki names");
    assert_eq!(
        of(3),
        "EverQuest",
        "the disambiguator is the wiki's, not the game's"
    );
    assert_eq!(
        of(2),
        "Scars of Velious",
        "the namesake nobody can cast is untouched"
    );
    assert_eq!(
        of(4),
        "Ruins of Kunark",
        "and an ambiguous match changes nothing"
    );
    assert_eq!(of(5), "Ruins of Kunark");

    // Running it again is a no-op, which is what makes it safe to put in
    // a refresh script after every spell load.
    let again = s.tag_wiki_spells(&file).unwrap();
    assert_eq!(again.retagged, 0, "nothing left to change");
}

/// A spell for the era tests: one class, at one level.
pub(crate) fn spell_at(id: u32, name: &str, class: &str, level: i64) -> SpellRecord {
    let mut r = spell_named(id, name);
    r.classes = [(class.to_string(), level)].into_iter().collect();
    r
}

/// The era filter hides what is above the cap, and says so separately
/// from what has no level at all.
///
/// The two must not be summed. Above the cap is a measurement — the file
/// names a level and it is too high. No level is the absence of one, and
/// the spell file has more of those than it has spells in era, so folding
/// them together would make the larger, weaker half disappear into a
/// confident-looking number.
#[test]
fn the_era_filter_separates_too_high_from_no_level_at_all() {
    let mut s = Store::scratch().unwrap();
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            spell_at(1, "Minor Healing", "Cleric", 1),
            spell_at(2, "Superior Healing", "Cleric", 50),
            spell_at(3, "Complete Heal", "Cleric", 51),
            spell_at(4, "Divine Arbitration", "Cleric", 120),
            // 254 is the file's "no class reaches this" marker.
            spell_at(5, "Unreachable", "Cleric", 254),
        ],
    })
    .unwrap();

    let census = s.spell_era_census(50, &[]).unwrap();
    assert_eq!(
        census.in_era, 2,
        "levels 1 and 50 are both at or under the cap"
    );
    assert_eq!(census.above, 2, "51 and 120 are above it");
    assert_eq!(census.unlevelled, 1, "254 is not a level, so it is neither");

    let all = SpellSort::default();
    let (rows, total) = s
        .spells("", &[], true, false, all, &[], None, Some(50), 50, 0)
        .unwrap();
    assert_eq!(total, 2, "the list shows only what the cap allows");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"Minor Healing") && names.contains(&"Superior Healing"));

    // The cap moves, and the filter has to move with it rather than
    // encoding 50 anywhere.
    let (_, at_120) = s
        .spells("", &[], true, false, all, &[], None, Some(120), 50, 0)
        .unwrap();
    assert_eq!(at_120, 4, "raising the cap reveals the levels below it");

    let (_, off) = s
        .spells("", &[], true, false, all, &[], None, None, 50, 0)
        .unwrap();
    assert_eq!(off, 5, "with the filter off, even the unlevelled one shows");
}

#[test]
fn an_upgraded_spell_finds_the_spell_it_is_a_copy_of() {
    let mut s = Store::scratch().unwrap();
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        spells: vec![
            spell_named(1, "Chords of Dissonance"),
            // Classic EverQuest's own rank system, a real name in the
            // file. Its numeral must survive.
            spell_named(2, "Cure Corruption Rk. II"),
            spell_named(3, "Frost Bolt"),
        ],
        ..Default::default()
    })
    .unwrap();

    // The base resolves as itself, with no rank.
    assert_eq!(
        s.resolve_spell("Chords of Dissonance").unwrap(),
        Some((1, None))
    );
    // A copy the game upgraded reaches the same spell, and says which copy.
    assert_eq!(
        s.resolve_spell("Chords of Dissonance IV").unwrap(),
        Some((1, Some(4)))
    );
    // An exact name is never second-guessed: this one keeps its numeral
    // because the file really holds it.
    assert_eq!(
        s.resolve_spell("Cure Corruption Rk. II").unwrap(),
        Some((2, None))
    );
    // Punctuation still forgiven, and still without inventing a rank.
    assert_eq!(s.resolve_spell("Frostbolt").unwrap(), Some((3, None)));
    // A name nothing answers to stays unresolved rather than being
    // stripped until something matches.
    assert_eq!(s.resolve_spell("Chords of Nothing IV").unwrap(), None);
}

/// Two servers under different rules are two answers, not one bigger
/// sample. Mischief shuffles its loot tables, so summing a sighting there
/// with a standard server's would state a drop rate for a table that
/// exists nowhere — and it would look like better evidence, not worse.
#[test]
fn rulesets_do_not_pool_with_each_other() {
    use crate::bundle::{DropRow, ServerRules};

    let mut b = Bundle::new("hammackj", 1_000);
    for (server, ruleset, looted) in [
        ("blue", "standard", 3u64),
        ("mischief", "random-freetrade", 40),
    ] {
        b.servers.push(ServerRules {
            server: server.into(),
            display: server.into(),
            ruleset: ruleset.into(),
            observed: true,
            ..Default::default()
        });
        b.drops.push(DropRow {
            places: Vec::new(),
            server: server.into(),
            ruleset: ruleset.into(),
            item: "Fungi Tunic".into(),
            npc: "a fungus king".into(),
            zones: vec!["Rathe Mountains".into()],
            looted,
            quantity: looted,
            grades: vec![(0, looted)],
            first_seen: 1,
            last_seen: 2,
        });
    }

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    // Both servers survive ingest: the key includes the server, so the
    // second does not overwrite the first.
    let all = s.item("Fungi Tunic", None).unwrap().unwrap();
    assert_eq!(all.sources.iter().map(|x| x.looted).sum::<u64>(), 43);

    // Asked under one ruleset, only that ruleset answers.
    let std_only = s.item("Fungi Tunic", Some("standard")).unwrap().unwrap();
    assert_eq!(std_only.sources.len(), 1);
    assert_eq!(std_only.sources[0].looted, 3);

    let rand_only = s
        .item("Fungi Tunic", Some("random-freetrade"))
        .unwrap()
        .unwrap();
    assert_eq!(rand_only.sources.len(), 1);
    assert_eq!(rand_only.sources[0].looted, 40);

    // And the picker sees both, with the shuffled one marked.
    let servers = s.servers().unwrap();
    assert_eq!(servers.len(), 2);
}

/// A marker records the name as it was hailed, article and all. A creature
/// is filed without one, because the article is the client's rather than
/// the creature's. If the two are not reconciled the map draws a marker
/// over every generic spawn and none of them go anywhere — which is what
/// happened the first time this was wired up.
#[test]
fn a_marker_with_an_article_still_finds_its_creature() {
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
        zone: "Befallen".into(),
        zone_short: "befallen".into(),
    });
    // Two spawns of the one name, plus something nobody has a page for.
    for (x, y) in [(-181.98, 333.3), (-153.6, 841.25)] {
        b.markers.push(ZoneMarker {
            name: "a shadowknight".into(),
            zone_short: "befallen".into(),
            x,
            y,
            z: 0.0,
            kind: "npc".into(),
            role: String::new(),
        });
    }
    b.markers.push(ZoneMarker {
        name: "Brewing Station".into(),
        zone_short: "befallen".into(),
        x: 10.0,
        y: 20.0,
        z: 0.0,
        kind: "craft".into(),
        role: "Brewing".into(),
    });

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();
    let page = s.zone("Befallen").unwrap().unwrap();

    assert_eq!(page.zone_short.as_deref(), Some("befallen"));
    // Both spawns survive: position is part of the key, so the second
    // does not overwrite the first.
    let sks: Vec<_> = page
        .markers
        .iter()
        .filter(|m| m.name == "a shadowknight")
        .collect();
    assert_eq!(sks.len(), 2);
    // ...and each links to the creature as the parser filed it.
    for m in &sks {
        assert_eq!(m.page.as_deref(), Some("shadowknight"));
    }
    // A crafting station is not a creature, and it still gets a page:
    // a map point that links nowhere is a dead end, and an object with a
    // location and a role is worth a stub. It links to its own name
    // rather than borrowing a creature's.
    let craft = page.markers.iter().find(|m| m.kind == "craft").unwrap();
    assert_eq!(craft.page.as_deref(), Some("Brewing Station"));
    assert_eq!(craft.role, "Brewing");

    // The creature page finds its way back to both positions.
    let c = s
        .creature("shadowknight", None, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(c.markers.len(), 2);
    assert!(c.markers.iter().all(|m| m.zone == "Befallen"));
    // And these are markers, not kill positions. Both used to be called
    // spots, in two crates, meaning two different facts.
    assert!(
        c.spots.is_empty(),
        "no bundle in this test carries a kill position"
    );
}

/// A subtitle is somebody's word, and it reaches the page.
///
/// The gap this exists for: 156 of the 167 creatures with a pin have no role
/// on their marker, because the `-- EQLDB --` macros state a kind and have
/// nowhere to write one. Nothing in the game says a merchant sells smithing
/// supplies.
#[test]
fn a_subtitle_written_afterwards_is_on_the_creatures_page() {
    use crate::bundle::{ZoneMarker, ZoneShortname};

    let mut b = Bundle::new("hammackj", 1_000);
    b.zone_shortnames.push(ZoneShortname {
        zone: "New Sebilis Expedition".into(),
        zone_short: "newsebexp".into(),
    });
    b.markers.push(ZoneMarker {
        name: "Klok Rento".into(),
        zone_short: "newsebexp".into(),
        x: 101.45,
        y: -298.31,
        z: -20.19,
        kind: "npc".into(),
        // What the `-- EQLDB --` macros leave empty, which is the point.
        role: String::new(),
    });

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();

    let before = s.creature("klok rento", None, None, None).unwrap().unwrap();
    assert!(before.note.is_none());
    assert_eq!(before.markers.len(), 1);
    assert_eq!(before.markers[0].role, "");

    let note = serde_json::json!({
        "name": "Klok Rento",
        "zone": "New Sebilis Expedition",
        "role": "Smithing Supplies",
        "note": "Sells sheet metal and the moulds.",
        "kind": "npc",
    });
    s.promote_npc(&note).unwrap();

    let after = s.creature("klok rento", None, None, None).unwrap().unwrap();
    let n = after.note.expect("the note is not on the page");
    assert_eq!(n.role, "Smithing Supplies");
    assert_eq!(n.note, "Sells sheet metal and the moulds.");
    // No position was given, so the observation stands exactly as it was.
    assert_eq!(after.markers.len(), 1);
    assert_eq!(after.markers[0].x, 101.45);
}

/// Placing a creature replaces the observation rather than joining it.
///
/// A `/loc` is typed by somebody standing next to the thing, so a marker is a
/// body's width out by construction. An editor correcting that must not leave
/// two pins four feet apart: that is a duplicate, not a correction.
#[test]
fn a_placement_stands_in_front_of_the_observation_it_corrects() {
    use crate::bundle::{ZoneMarker, ZoneShortname};
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut b = Bundle::new("hammackj", 1_000);
    // A zone page is built out of evidence, and a marker is not among the
    // things that make one.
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
    for (x, y) in [(101.45, -298.31), (57.08, -293.22)] {
        b.markers.push(ZoneMarker {
            name: "Klok Rento".into(),
            zone_short: "newsebexp".into(),
            x,
            y,
            z: -20.19,
            kind: "npc".into(),
            role: String::new(),
        });
    }

    let mut s = Store::scratch().unwrap();
    s.ingest(&b, "b1", 10).unwrap();
    assert_eq!(
        s.creature("klok rento", None, None, None)
            .unwrap()
            .unwrap()
            .markers
            .len(),
        2
    );

    s.promote_npc(&serde_json::json!({
        "name": "Klok Rento",
        "zone": "New Sebilis Expedition",
        "role": "Smithing Supplies",
        "spots": [{"x": 100.0, "y": -300.0, "z": -20.19}],
    }))
    .unwrap();

    // One pin, where the editor put it, on the page and on the map.
    let after = s.creature("klok rento", None, None, None).unwrap().unwrap();
    assert_eq!(
        after.markers.len(),
        1,
        "the observations are still drawn beside it"
    );
    assert_eq!(after.markers[0].x, 100.0);
    assert_eq!(after.markers[0].role, "Smithing Supplies");
    let zone = s.zone("New Sebilis Expedition").unwrap().unwrap();
    let pins: Vec<_> = zone
        .markers
        .iter()
        .filter(|m| m.name == "Klok Rento")
        .collect();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].x, 100.0);

    // And nothing was destroyed: the editor's page can still see both, which
    // is what stops the hiding from being silent.
    let observed = s
        .observed_markers("Klok Rento", "New Sebilis Expedition")
        .unwrap();
    assert_eq!(observed.len(), 2);
    assert_eq!(
        s.placed_markers("Klok Rento", "New Sebilis Expedition")
            .unwrap()
            .len(),
        1
    );

    // Clearing the placement brings them back, so the decision is reversible.
    s.promote_npc(&serde_json::json!({
        "name": "Klok Rento",
        "zone": "New Sebilis Expedition",
        "role": "Smithing Supplies",
        "spots": [],
    }))
    .unwrap();
    assert_eq!(
        s.creature("klok rento", None, None, None)
            .unwrap()
            .unwrap()
            .markers
            .len(),
        2
    );
}

/// A picture is public because it is attached, and only while it is.
///
/// The uploads directory is not a public directory. Attaching a shot to a
/// creature is the one thing that puts a picture there on a page anybody can
/// read, and detaching it takes that back -- the answer is computed from the
/// notes rather than stored as a flag on the file.
#[test]
fn attaching_a_photograph_is_what_publishes_it() {
    let s = Store::scratch().unwrap();
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    assert!(!s.shot_is_public(&a).unwrap());

    s.promote_npc(&serde_json::json!({
        "name": "Klok Rento",
        "zone": "New Sebilis Expedition",
        "shots": [a.clone()],
    }))
    .unwrap();
    assert!(s.shot_is_public(&a).unwrap());
    assert!(
        !s.shot_is_public(&b).unwrap(),
        "an unattached picture is public"
    );
    assert_eq!(s.public_shot_keys().unwrap().len(), 1);

    // Detached, and it is not reachable again.
    s.promote_npc(&serde_json::json!({
        "name": "Klok Rento",
        "zone": "New Sebilis Expedition",
        "role": "Smithing Supplies",
    }))
    .unwrap();
    assert!(
        !s.shot_is_public(&a).unwrap(),
        "a detached picture stayed public"
    );

    // Not a digest, and never a path. This value decides whether a file is
    // read off disk by a route anybody can reach.
    for bad in ["", "../../etc/passwd", "nothex", &"c".repeat(200)] {
        assert!(!s.shot_is_public(bad).unwrap(), "{bad:?}");
    }
}
