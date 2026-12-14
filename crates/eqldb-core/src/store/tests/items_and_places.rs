//! Grades, quests, page keys, places, games, and the spell lists by class and era.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

#[test]
fn grades_split_off_the_base_item() {
    assert_eq!(
        split_variant("Fine Steel Dagger"),
        ("Fine Steel Dagger".into(), 0)
    );
    assert_eq!(
        split_variant("Fine Steel Dagger +1"),
        ("Fine Steel Dagger".into(), 1)
    );
    assert_eq!(
        split_variant("Fine Steel Dagger +10"),
        ("Fine Steel Dagger".into(), 10)
    );
    assert_eq!(
        base_key("Fine Steel Dagger +2"),
        base_key("fine steel dagger")
    );
}

#[test]
fn a_name_that_merely_ends_in_a_number_is_left_alone() {
    // Above the grade cap, so not a grade.
    assert_eq!(
        split_variant("Mystery Box +11"),
        ("Mystery Box +11".into(), 0)
    );
    // No plus at all.
    assert_eq!(
        split_variant("Bag of Sewn Evil-Eye 2"),
        ("Bag of Sewn Evil-Eye 2".into(), 0)
    );
    // Plus without a number, and a number without an item.
    assert_eq!(split_variant("Something +"), ("Something +".into(), 0));
    assert_eq!(split_variant("+3"), ("+3".into(), 0));
    // A zero grade is not a grade; base items are not written "+0".
    assert_eq!(
        split_variant("Rusty Sword +0"),
        ("Rusty Sword +0".into(), 0)
    );
}

#[test]
fn every_grade_of_an_item_lands_on_one_page() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for (item, npc, looted) in [
        ("Fine Steel Dagger", "a skeleton", 4u64),
        ("Fine Steel Dagger +1", "a skeleton", 3),
        ("Fine Steel Dagger +2", "a ghoul", 2),
    ] {
        b.drops.push(DropRow {
            places: Vec::new(),
            server: "freeport".into(),
            ruleset: "legends".into(),
            item: item.into(),
            npc: npc.into(),
            zones: vec!["Befallen".into()],
            looted,
            quantity: looted,
            grades: vec![(0, looted)],
            first_seen: 1,
            last_seen: 2,
        });
    }
    s.ingest(&b, "b1", 10).unwrap();

    // Reached by any spelling, titled by the base.
    for asked in [
        "Fine Steel Dagger",
        "fine steel dagger +2",
        "Fine Steel Dagger +1",
    ] {
        let p = s.item(asked, None).unwrap().unwrap();
        assert_eq!(p.name, "Fine Steel Dagger", "asked for {asked}");
        assert_eq!(p.tiers, vec![0, 1, 2]);
        // One row per creature *and* grade: the skeleton drops two grades.
        assert_eq!(p.sources.len(), 3);
    }

    // And one search hit rather than three.
    let hits = s.search("fine steel dagger", 50, &[], 20).unwrap();
    let items: Vec<&str> = hits
        .iter()
        .filter(|h| h.kind == "item")
        .map(|h| h.name.as_str())
        .collect();
    assert_eq!(items, vec!["Fine Steel Dagger"]);
}

#[test]
fn an_unknown_component_list_is_not_an_empty_one() {
    use eqlparser_core::game::Game;
    let mut unknown = Recipe {
        product: "Bandage".into(),
        skill: "Tailoring".into(),
        game: Game::EverQuest,
        yields: None,
        trivial: None,
        containers: vec![],
        components: None,
        notes: vec![],
    };
    let empty = Recipe {
        components: Some(vec![]),
        ..unknown.clone()
    };
    assert_ne!(recipe_id(&unknown), recipe_id(&empty));

    // And the same recipe hashes the same however its inputs are ordered.
    unknown.components = Some(vec![
        Component {
            item: "Silk".into(),
            qty: 1,
            vendor: false,
        },
        Component {
            item: "Water Flask".into(),
            qty: 2,
            vendor: true,
        },
    ]);
    let reordered = Recipe {
        components: Some(vec![
            Component {
                item: "water flask".into(),
                qty: 2,
                vendor: true,
            },
            Component {
                item: "silk".into(),
                qty: 1,
                vendor: false,
            },
        ]),
        ..unknown.clone()
    };
    assert_eq!(recipe_id(&unknown), recipe_id(&reordered));
}

/// A spell page must not become a way around the catalogue gate.
///
/// "Items with this effect" reads the catalogue, which holds 144,615
/// items this site has not met and does not publish. Listing them by
/// spell would publish them by another door — the name is the whole of
/// what an item page shows above the fold, so a list of names is the
/// leak. Two items carry the same spell here and only one has been met.
#[test]
fn a_spell_lists_only_the_items_eqdb_has_met() {
    let dir = std::env::temp_dir().join(format!("eqldb-gate-{}-{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::scratch().unwrap();

    let carrying = |id: i64, name: &str| CatalogueItem {
        id,
        name: name.into(),
        effects: [("worn".to_string(), 42i64)].into_iter().collect(),
        ..Default::default()
    };
    store
        .load_item_catalogue(&ItemCatalogueFile {
            game: "everquest-legends".into(),
            source: "a catalogue".into(),
            items: vec![carrying(1, "Met Helm"), carrying(2, "Unmet Helm")],
        })
        .unwrap();

    // Nothing has been met yet, so the spell knows of nothing.
    let (rows, total) = store.items_with_effect(42, 40).unwrap();
    assert!(rows.is_empty(), "the gate let {rows:?} through");
    assert_eq!(total, 0);

    // Meet one of them, the way an inventory dump would.
    store
        .conn
        .execute(
            "INSERT INTO item_ids
             (contributor, item, base_key, item_id, grades_held)
             VALUES ('a player', 'Met Helm', $1, 1, '')",
            &params![base_key("Met Helm")],
        )
        .unwrap();

    let (rows, total) = store.items_with_effect(42, 40).unwrap();
    assert_eq!(rows, vec![("Met Helm".to_string(), "worn".to_string())]);
    assert_eq!(total, 1);

    // A recipe is not a sighting. EQTraders' published lists name 3,556
    // products in EverQuest against 1,367 items any inventory dump has
    // shown, so counting them as met would have one catalogue vouching
    // for another and publish stats for thousands of unseen items.
    store
        .conn
        .execute(
            "INSERT INTO recipes
             (contributor, id, product, product_key, skill, skill_key,
              containers, notes, has_components, product_base_key)
             VALUES ('hammackj', 'r1', 'Unmet Helm', $1,
                     'Smithing', 'smithing', '[]', '[]', 1, $1)",
            &params![base_key("Unmet Helm")],
        )
        .unwrap();

    let (rows, _) = store.items_with_effect(42, 40).unwrap();
    assert_eq!(
        rows,
        vec![("Met Helm".to_string(), "worn".to_string())],
        "a recipe published an item nobody has seen"
    );
    assert!(store.catalogue_entry("Unmet Helm").unwrap().is_none());
    assert!(store.catalogue_entry("Met Helm").unwrap().is_some());

    std::fs::remove_dir_all(&dir).ok();
}

/// A quest stays released when its bundle is sent again.
///
/// This is the whole reason the mark is not a column on the quest. Ingest
/// deletes everything a contributor previously asserted and reinserts it,
/// so a flag living on the row would come back as unpublished every time
/// A quest written on the site joins what a log said; it does not replace it.
///
/// `quests` is the only overlay table a bundle also writes, so this is the
/// one promoter where the question "what happens to the rows already there"
/// has an answer other than "there are none". The key is
/// `(contributor, name_key)` and the reader aggregates across contributors,
/// which means a builder that leaves the zone blank must not blank the zone a
/// log saw -- it must fall through to it.
#[test]
fn a_stated_quest_adds_a_voice_rather_than_silencing_one() {
    let dir = std::env::temp_dir().join(format!("eqldb-pq-{}-{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::scratch().unwrap();

    // What a log saw: a giver and a zone, and nothing else.
    let mut b = Bundle::new("a contributor", 1_000);
    b.quests.push(crate::bundle::Quest {
        name: "Test of Brass".into(),
        giver: "Guard Halfshield".into(),
        zone: "Freeport".into(),
        ..Default::default()
    });
    store.ingest(&b, "one", 1).unwrap();
    store.publish_quest("Test of Brass", true).unwrap();
    store.verify_quest("Test of Brass", true).unwrap();

    // What an editor typed: the walkthrough, and no zone at all.
    let stated = serde_json::json!({
        "name": "Test of Brass",
        "steps": ["Hail the guard", "Bring him the brass"],
        "items": ["Brass Ingot x4"],
        "reward": "A Brass Medallion",
    });
    store.promote_quest(&stated, true).unwrap();

    let q = store.quest("Test of Brass").unwrap().expect("released");
    assert_eq!(
        q.steps.len(),
        2,
        "the stated walkthrough is what the page shows"
    );
    assert_eq!(
        q.zone, "Freeport",
        "a field the builder left blank must fall through to what a log saw, \
         not blank it"
    );
    assert_eq!(q.giver, "Guard Halfshield");
    assert_eq!(q.contributors, 2, "both voices are on the quest");

    // The trailing count is stripped for the index and kept in the text, the
    // same two rules the ingest applies -- or the two rows would disagree
    // about what the quest wants.
    let wants = store.quests_for_item("Brass Ingot").unwrap();
    assert_eq!(
        wants.len(),
        1,
        "the stated item is indexed as the ingest would"
    );

    // Taking it out of the builder leaves the log's row and the marks. A
    // demote that unpublished the quest would make renaming one an act of
    // hiding it.
    store.demote_quest(&stated).unwrap();
    let q = store
        .quest("Test of Brass")
        .unwrap()
        .expect("still released");
    assert!(q.steps.is_empty(), "the stated walkthrough is gone");
    assert_eq!(q.zone, "Freeport", "and the log's row is untouched");
    assert_eq!(q.contributors, 1);
    assert!(
        store.quests_for_item("Brass Ingot").unwrap().is_empty(),
        "the stated quest's items went with it"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Promoting releases, because the gate wants two marks and a builder gives
/// one person's word for both.
///
/// The recipe builder shipped without this and a stated recipe was saved,
/// promoted and invisible. Asserted here rather than trusted, on the quest
/// gate's own terms: `quest` *and* `quest-verified`, and not `quest-draft`.
#[test]
fn a_quest_typed_into_the_builder_is_released_by_construction() {
    let dir = std::env::temp_dir().join(format!("eqldb-pq-{}-{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::scratch().unwrap();

    let stated = serde_json::json!({
        "name": "Test of Silver",
        "steps": ["Ask about the silver"],
    });
    // Marked a draft first, as a quest waiting to be written would be.
    store.promote_quest(&stated, false).unwrap();
    store.draft_quest("Test of Silver", true).unwrap();
    assert!(
        store.quest("Test of Silver").unwrap().is_none(),
        "promoting without release must leave the gate closed"
    );

    store.promote_quest(&stated, true).unwrap();
    let q = store.quest("Test of Silver").unwrap().expect("released");
    assert!(
        !q.draft,
        "the draft mark says this quest is waiting to be written, and it \
         has just been written"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// somebody corrected a typo — quietly pulling a released quest off the
/// site. Publishing is a decision about a quest, not a fact the
/// contributor reported.
#[test]
fn re_sending_a_bundle_does_not_unpublish_its_quest() {
    let dir = std::env::temp_dir().join(format!("eqldb-pub-{}-{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::scratch().unwrap();

    let bundle = || {
        let mut b = Bundle::new("a contributor", 1_000);
        b.quests.push(crate::bundle::Quest {
            name: "Test of Brass".into(),
            ..Default::default()
        });
        b
    };
    store.ingest(&bundle(), "one", 1).unwrap();

    // Held back until somebody says otherwise, so a quest that lands
    // while nobody is looking does not publish itself.
    assert!(store.quest("Test of Brass").unwrap().is_none());

    // Publishing alone is not enough. A walkthrough that is public and
    // unchecked reads exactly like one somebody stood behind, so the gate
    // wants both marks — see `published_only`.
    assert!(store.publish_quest("Test of Brass", true).unwrap());
    assert!(
        store.quest("Test of Brass").unwrap().is_none(),
        "published but unverified quests must stay held back"
    );
    assert!(store.verify_quest("Test of Brass", true).unwrap());
    assert!(store.quest("Test of Brass").unwrap().is_some());

    // The same contributor sends it again, as they would after a fix.
    store.ingest(&bundle(), "two", 2).unwrap();
    assert!(
        store.quest("Test of Brass").unwrap().is_some(),
        "re-sending the bundle pulled the quest off the site"
    );

    // And taking it back works.
    assert!(store.publish_quest("Test of Brass", false).unwrap());
    assert!(store.quest("Test of Brass").unwrap().is_none());

    // Dev mode sees it either way.
    store.show_unpublished(true);
    assert!(store.quest("Test of Brass").unwrap().is_some());

    std::fs::remove_dir_all(&dir).ok();
}

/// The page-key queries have to be valid SQL against the real schema.
///
/// `NPC_KEYS` and `ZONE_KEYS` restate the UNIONs that `creature()` and
/// `zone()` open with, and restating a query by hand is how you write
/// `name_key FROM turnins` for a table whose column is `npc_key`. That
/// mistake does not show until a quest page is asked for, and then it is
/// a 500 rather than a missing link. An empty store has every table, so
/// running them against one is enough to catch it.
#[test]
fn the_page_key_queries_run_against_the_schema() {
    let dir = std::env::temp_dir().join(format!("eqldb-keys-{}-{}", std::process::id(), line!()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::scratch().unwrap();
    assert!(store.npc_page_keys().unwrap().is_empty());
    assert!(store.zone_page_keys().unwrap().is_empty());
    assert!(store.item_page_keys().unwrap().is_empty());
    assert!(store
        .item_names_matching("anything", 10)
        .unwrap()
        .is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

/// The creature search has to reach every creature that has a page.
///
/// Same defect as the item one, found the same way: Animist Kratho has a
/// page, a link from every quest that names him and — until this — no
/// hover card, because `npc_names_matching` read `creatures` and `kills`
/// while `creature()` answers to six sources. He is a quest giver nobody
/// has ever killed, so the two tables that were searched are exactly the
/// two he is not in.
///
/// `NPC_KEYS` does not carry the `Hunter of %` arm — it is a folded
/// expression rather than a column, and `npc_page_keys` adds it
/// separately — so it is excluded here too, and the search legitimately
/// does not reach a creature known only from a Hunter achievement. That
/// is a gap, and it is named rather than hidden: those 240 creatures have
/// a page and no tooltip.
#[test]
fn npc_names_matching_covers_every_page() {
    fn tables(sql: &str) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut words = sql.split_whitespace().peekable();
        while let Some(w) = words.next() {
            if w == "--" {
                continue;
            }
            if w.eq_ignore_ascii_case("FROM") {
                if let Some(t) = words.peek() {
                    let t = t.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
                    if !t.is_empty() && t != "(" {
                        out.insert(t.to_ascii_lowercase());
                    }
                }
            }
        }
        out
    }
    assert_eq!(
        tables(&npc_keys()),
        tables(&npc_search()),
        "a creature source known to one of NPC_KEYS / NPC_SEARCH and not \
         the other"
    );
}

/// The tooltip search has to reach every item that has a page.
///
/// `ITEM_KEYS` says what has a page and `item_names_matching` is what the
/// hover card looks through, and they were written apart: the search knew
/// four sources and the page knew six. So an item known only from
/// `item_ids` or from a successful combine got a link on every quest that
/// named it and no tooltip behind it, silently, because an empty search
/// result and an item with nothing read about it look identical from the
/// browser. Twenty-two items were in that state; Ervaj's Flute of Flight
/// is how it was noticed.
///
/// Comparing the tables each statement reads is coarse — it would not
/// catch a differing WHERE clause — but it catches the way these two
/// actually drift, which is somebody adding a source to one of them.
#[test]
fn item_sources_agree() {
    fn tables(sql: &str) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut words = sql.split_whitespace().peekable();
        while let Some(w) = words.next() {
            // Comments run to end of line, which `split_whitespace` has
            // already thrown away, so a `FROM` inside one would be read
            // as real. None of these have that; a `--` word is skipped so
            // the prose after it cannot be mistaken for a table.
            if w == "--" {
                continue;
            }
            if w.eq_ignore_ascii_case("FROM") {
                if let Some(t) = words.peek() {
                    let t = t.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
                    if !t.is_empty() && t != "(" {
                        out.insert(t.to_ascii_lowercase());
                    }
                }
            }
        }
        out
    }
    let search = tables(ITEM_SEARCH);
    let pages = tables(ITEM_KEYS);
    assert_eq!(
        pages, search,
        "an item source known to one of ITEM_KEYS / item_names_matching \
         and not the other: pages see {pages:?}, the tooltip search sees \
         {search:?}"
    );
    // And the third of them, which decides what a page is *titled* with and
    // so, by returning nothing, whether it answers at all. It drifted the
    // way the other two did and for the same reason: books went into
    // `ITEM_KEYS`, `/books` listed one, linked to it, and the link 404'd,
    // because the query that finds the title had never heard of them.
    let titles = tables(crate::store::keys::ITEM_DISPLAY);
    assert_eq!(
        pages, titles,
        "an item source known to one of ITEM_KEYS / ITEM_DISPLAY and not \
         the other: pages see {pages:?}, the title lookup sees {titles:?}"
    );
}

/// A boundary notice is not a place.
///
/// "You have entered an area where Bind Affinity is allowed" reads like
/// "You have entered The Ruins of Old Guk" and is not: it announces an
/// invisible boundary inside a zone. Read as a zone it collected 57 drops
/// and 29 creatures, all Commonlands mobs filed away from where they were
/// actually killed.
#[test]
fn a_boundary_notice_is_not_a_zone() {
    for notice in [
        "an area where Bind Affinity is allowed",
        "an area where levitation effects do not function",
        "the area where Bind Affinity is allowed",
        "an Arena (PvP) area",
        "  ",
    ] {
        assert!(not_a_zone(notice), "{notice:?} was accepted as a zone");
    }
    // And real zones still are, including the ones whose names start
    // with a lowercase word and the instanced Legends variants.
    for zone in [
        "The Ruins of Old Guk",
        "East Commonlands",
        "Befallen 1 (Awakened)",
        "an area of the Plane of Sky",
    ] {
        assert!(!not_a_zone(zone), "{zone:?} was rejected");
    }
}

pub(crate) fn hit(
    creature: &str,
    zone: &str,
    faction: &str,
    amount: i64,
    kills: u64,
) -> FactionHit {
    FactionHit {
        creature: creature.into(),
        zone: zone.into(),
        faction: faction.into(),
        adjustments: vec![crate::bundle::FactionAmount {
            amount,
            times: kills,
        }],
        kills,
    }
}

#[test]
fn difficulty_tiers_are_one_place() {
    // The same dungeon at three difficulties is one faction table.
    let merged = merge_faction(&[
        hit("Gynok Moltor", "Befallen", "Bloodsabers", -30, 2),
        hit(
            "Gynok Moltor",
            "Befallen 1 (Awakened)",
            "Bloodsabers",
            -30,
            3,
        ),
        hit(
            "Gynok Moltor",
            "Befallen 4 (Refined)",
            "Bloodsabers",
            -30,
            1,
        ),
    ]);
    assert_eq!(merged.len(), 1, "one creature, one place, one faction");
    let row = merged.values().next().unwrap();
    assert_eq!(row.zone, "Befallen");
    assert_eq!(row.kills, 6, "kills add rather than the last write winning");
    assert_eq!(row.adjustments.len(), 1);
    assert_eq!(row.adjustments[0].times, 6);
}

#[test]
fn solo_and_group_instances_fold_into_the_place() {
    let merged = merge_faction(&[
        hit("fire giant warrior", "Nagafen's Lair", "Ogre", -5, 1),
        hit(
            "fire giant warrior",
            "Nagafen's Lair - Solo 3 (Fused)",
            "Ogre",
            -5,
            1,
        ),
    ]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged.values().next().unwrap().zone, "Nagafen's Lair");
}

#[test]
fn two_places_sharing_a_name_stay_apart() {
    // The case this key exists for: nothing in common but the creature.
    let merged = merge_faction(&[
        hit("orc centurion", "Clan Crushbone", "Crushbone Orcs", -3, 4),
        hit(
            "orc centurion",
            "West Commonlands",
            "Knights of Truth",
            5,
            7,
        ),
    ]);
    assert_eq!(merged.len(), 2, "Crushbone and Commonlands are not one orc");
    let zones: Vec<_> = merged.values().map(|h| h.zone.as_str()).collect();
    assert!(zones.contains(&"Clan Crushbone") && zones.contains(&"West Commonlands"));
}

#[test]
fn differing_amounts_are_kept_not_averaged() {
    let merged = merge_faction(&[
        hit("ice giant", "Permafrost Keep", "Vox", -19, 1),
        hit("ice giant", "Permafrost Keep 2 (Adaptive)", "Vox", -16, 2),
    ]);
    let row = merged.values().next().unwrap();
    let amounts: Vec<i64> = row.adjustments.iter().map(|a| a.amount).collect();
    assert_eq!(amounts, vec![-19, -16], "both awards survive, sorted");
    assert_eq!(row.kills, 3);
}

#[test]
fn an_unplaced_kill_keeps_its_blank_zone() {
    // Attributed before any zone line was seen. Not guessed at.
    let merged = merge_faction(&[hit("orc pawn", "", "Death Fist Orcs", -1, 1)]);
    assert_eq!(merged.values().next().unwrap().zone, "");
}

/// The nicknames all still resolve, at the one place that reads a game.
///
/// This used to be tested across every row in a bundle, because every row
/// carried a tag and "eql", "legends" and the slug were three games to a
/// `GROUP BY`. There is one tag now, so there is one place for a nickname
/// to be spelled a way nobody expected — and it still has to be forgiven,
/// because it is written by hand in a config file.
#[test]
fn a_games_nicknames_all_resolve_to_one_game() {
    for spelling in [
        "eql",
        "legends",
        "everquest-legends",
        "EverQuest Legends",
        " eql ",
    ] {
        let mut b = Bundle::new("test", 0);
        b.game = spelling.into();
        assert!(
            b.check_game().is_ok(),
            "{spelling:?} is EverQuest Legends and was refused"
        );
    }
}

/// A bundle from the other game is refused rather than merged.
///
/// The one check that replaced the game column, and the reason the column
/// could go. Ingesting an eqdb bundle here would file classic EverQuest's
/// drops as Legends' own, cleanly and permanently, with nothing left in
/// the data to tell them apart afterwards.
#[test]
fn a_bundle_from_the_other_game_is_refused() {
    let mut b = Bundle::new("test", 0);
    b.game = "everquest".into();
    let err = b.check_game().unwrap_err().to_string();
    assert!(
        err.contains("EverQuest Legends"),
        "says what this site holds: {err}"
    );
}

/// An unrecognised tag is refused, not invented.
#[test]
fn an_unrecognised_game_is_refused_not_invented() {
    let mut b = Bundle::new("test", 0);
    b.game = "everquest 2".into();
    let err = b.check_game().unwrap_err().to_string();
    assert!(err.contains("everquest 2"), "the bad tag is named: {err}");
}

/// A bundle that says nothing is refused rather than assumed.
///
/// Every version 1 bundle is one of these: they tagged each row instead of
/// the document, so there is no header to read. Defaulting them to this
/// site's game would be a guess made on behalf of somebody who never said,
/// which is the failure the field exists to prevent.
#[test]
fn a_bundle_that_names_no_game_is_refused() {
    let mut b = Bundle::new("test", 0);
    b.game = String::new();
    let err = b.check_game().unwrap_err().to_string();
    assert!(err.contains("does not say"), "says what is missing: {err}");
}

pub(crate) fn spell_named(id: u32, name: &str) -> SpellRecord {
    SpellRecord {
        id,
        name: name.to_string(),
        ..Default::default()
    }
}

/// A class list shows, sorts and filters on that class's own level.
///
/// From a real report against real data. A Cleric list sorted highest
/// first opened 43, 45, 48, 50, 49 — not a sort at all. Every one of the
/// first three is a spell a Cleric gets in the fifties that some other
/// class gets far earlier: Banish Summoned is Cleric 56, Druid 43,
/// Magician 48. `min_level` is the earliest level *anybody* reaches a
/// spell, so the page printed the Druid's 43 under the Cleric's name,
/// ordered on the Cleric's 56, and let a spell no Cleric can reach until
/// 56 through a level-50 era filter.
///
/// Three readers of one number, and the number meant something else for
/// all three. They read `c.level` now when a class is named.
#[test]
fn a_class_list_reads_that_classs_own_level() {
    let mut s = Store::scratch().unwrap();
    let mut banish = spell_named(1, "Banish Summoned");
    banish.classes = [
        ("Cleric".to_string(), 56i64),
        ("Druid".to_string(), 43),
        ("Magician".to_string(), 48),
    ]
    .into_iter()
    .collect();
    let mut ward = spell_named(2, "Ward of the Divine");
    ward.classes = [("Cleric".to_string(), 50i64)].into_iter().collect();

    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![banish, ward],
    })
    .unwrap();

    // In era for a Cleric at 50 means the Cleric can reach it by 50.
    let (rows, _) = s
        .spells(
            "",
            &["Cleric"],
            true,
            false,
            SpellSort::LevelDesc,
            &[],
            None,
            Some(50),
            50,
            0,
        )
        .unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        ["Ward of the Divine"],
        "a Cleric does not reach Banish Summoned until 56, whatever a Druid does"
    );

    // A Druid does reach it, at 43, and that is the level shown.
    let (druid, _) = s
        .spells(
            "",
            &["Druid"],
            true,
            false,
            SpellSort::LevelDesc,
            &[],
            None,
            Some(50),
            50,
            0,
        )
        .unwrap();
    assert_eq!(druid.len(), 1);
    assert_eq!(
        druid[0].min_level, 43,
        "the Druid's level, under the Druid's name"
    );

    // And with the cap lifted, the Cleric's number is the Cleric's.
    let (all, _) = s
        .spells(
            "",
            &["Cleric"],
            true,
            false,
            SpellSort::LevelDesc,
            &[],
            None,
            None,
            50,
            0,
        )
        .unwrap();
    let shown: Vec<(&str, i64)> = all.iter().map(|r| (r.name.as_str(), r.min_level)).collect();
    assert_eq!(
        shown,
        [("Banish Summoned", 56), ("Ward of the Divine", 50)],
        "highest first, and the numbers shown are the ones sorted on"
    );
}

/// Only the expansions the server runs, everywhere the same.
///
/// The client ships every expansion's spells and this game runs the base
/// game, so a list built from the file offers Omens of War content to a
/// server that has no Omens of War. The list, the search and the count
/// behind the front page card all read the same setting — the card said
/// 73,963 against a page of 1,448 once already, and this is the shape
/// that mistake takes next.
#[test]
fn only_the_expansions_the_server_runs() {
    let mut s = Store::scratch().unwrap();
    let at = |id: u32, name: &str, expansion: &str| {
        let mut r = spell_named(id, name);
        r.classes = [("Cleric".to_string(), 10i64)].into_iter().collect();
        r.expansion = expansion.to_string();
        r
    };
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            at(1, "Minor Healing", "EverQuest"),
            at(2, "Wuggan's Lesser Appraisal", "Lost Dungeons of Norrath"),
            // Untagged: the client says nothing, which is not the same as
            // saying base game. Item Benefit and Illusion entries look
            // like this and none are on the wiki.
            at(3, "Illusion: Gingerbread Man", ""),
        ],
    })
    .unwrap();

    let live = ["EverQuest"];
    let (rows, total) = s
        .spells(
            "",
            &[],
            true,
            false,
            SpellSort::Level,
            &live,
            None,
            Some(50),
            50,
            0,
        )
        .unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["Minor Healing"],
        "the base game's, and only it"
    );
    assert_eq!(total, 1);

    // The card reads the same setting as the page it opens.
    assert_eq!(s.sections(50, &live).unwrap().spells, total as i64);
    assert_eq!(s.spell_era_census(50, &live).unwrap().in_era, 1);

    // And the search cannot offer what the list will not show.
    assert!(s.search("wuggan", 50, &live, 20).unwrap().is_empty());
    assert_eq!(s.search("minor healing", 50, &live, 20).unwrap().len(), 1);

    // Their pages still answer — the server may run that expansion later.
    assert!(s.spell(2).unwrap().is_some());

    // Empty means no restriction, which is what the other tests rely on.
    let (all, _) = s
        .spells(
            "",
            &[],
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
    assert_eq!(all.len(), 3);
}

/// An unobtainable spell leaves the lists and keeps its page.
///
/// The client's file is not a list of what anybody can learn. Six Bard
/// level 1 "Chant of" entries were the reported case — Chant of Battle is
/// the real one, the other six are not songs any bard has — along with
/// Throw Stone, Elbow Strike, Provoke and two disciplines.
///
/// Hidden, not deleted: `/spell/{id}` keeps answering, because an id that
/// resolved should keep resolving and because a spell wired up in a later
/// patch needs a page to have existed at.
#[test]
fn an_unobtainable_spell_leaves_the_lists_and_keeps_its_page() {
    let mut s = Store::scratch().unwrap();
    let bard = |id: u32, name: &str| {
        let mut r = spell_named(id, name);
        r.classes = [("Bard".to_string(), 1i64)].into_iter().collect();
        r
    };
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![bard(700, "Chant of Battle"), bard(22491, "Chant of Chaos")],
    })
    .unwrap();

    let file = UnobtainableFile {
        game: "everquest-legends".into(),
        spells: vec![Unobtainable {
            id: 22491,
            name: "Chant of Chaos".into(),
            why: "not a song any bard has".into(),
        }],
        ..Default::default()
    };
    let (marked, absent) = s.mark_unobtainable(&file).unwrap();
    assert_eq!((marked, absent), (1, 0));

    let listed = |s: &Store| -> Vec<String> {
        s.spells(
            "",
            &[],
            true,
            false,
            SpellSort::Level,
            &[],
            None,
            Some(50),
            50,
            0,
        )
        .unwrap()
        .0
        .into_iter()
        .map(|r| r.name)
        .collect()
    };
    assert_eq!(listed(&s), ["Chant of Battle"], "the real one, and only it");
    assert!(
        s.search("chant of chaos", 50, &[], 20).unwrap().is_empty(),
        "and the search does not offer it either"
    );
    assert_eq!(
        s.spell_era_census(50, &[]).unwrap().in_era,
        1,
        "nor is it counted"
    );

    // But the page is still there, and says what it is.
    let page = s.spell(22491).unwrap().expect("the page still answers");
    assert!(!page.obtainable);
    assert!(s.spell(700).unwrap().unwrap().obtainable);

    // The list is the whole statement: drop an entry and it comes back,
    // rather than staying hidden by a decision nobody can see any more.
    let (marked, _) = s
        .mark_unobtainable(&UnobtainableFile {
            game: "everquest-legends".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(marked, 0);
    assert_eq!(listed(&s).len(), 2, "removing it from the file restores it");
}

/// A name that no longer matches its id is refused rather than guessed at.
///
/// The list is keyed on ids, which a client patch can move. Marking
/// whatever happens to sit at 22491 afterwards would hide one arbitrary
/// spell, and a single spell missing from a list of 1,448 is not a symptom
/// anybody traces back to a JSON file.
#[test]
fn a_moved_id_is_refused_not_guessed_at() {
    let mut s = Store::scratch().unwrap();
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![spell_named(22491, "Something Else Entirely")],
    })
    .unwrap();

    let err = s
        .mark_unobtainable(&UnobtainableFile {
            game: "everquest-legends".into(),
            spells: vec![Unobtainable {
                id: 22491,
                name: "Chant of Chaos".into(),
                why: String::new(),
            }],
            ..Default::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("Chant of Chaos"),
        "names what it expected: {err}"
    );
    assert!(
        err.contains("Something Else Entirely"),
        "and what it found: {err}"
    );
}

/// A spell release is one transaction: the table, the wiki tags and the
/// unobtainable marks land together or not at all (EQLDB-297).
///
/// Run as separate commands, a tag step that failed after the spell load left
/// the new table live with every tag and mark gone. Here the unobtainable
/// list names a spell under the wrong name, which that step refuses, and the
/// site must still show the previous release, marks and all.
#[test]
fn a_spell_release_lands_whole_or_not_at_all() {
    let mut s = Store::scratch().unwrap();
    let bard = |id: u32, name: &str| {
        let mut r = spell_named(id, name);
        r.classes = [("Bard".to_string(), 1i64)].into_iter().collect();
        r
    };
    let first = SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![bard(700, "Chant of Battle"), bard(22491, "Chant of Chaos")],
    };
    let hide = |id: u32, name: &str| UnobtainableFile {
        game: "everquest-legends".into(),
        spells: vec![Unobtainable {
            id,
            name: name.into(),
            why: "not a song any bard has".into(),
        }],
        ..Default::default()
    };
    let r = s
        .load_spell_release(&first, None, Some(&hide(22491, "Chant of Chaos")))
        .unwrap();
    assert_eq!((r.loaded, r.marked), (2, Some((1, 0))));
    assert!(!s.spell(22491).unwrap().unwrap().obtainable);

    // The next release renames 22491; the list was not updated with it.
    let second = SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            bard(700, "Chant of Battle"),
            bard(22491, "Chant of Discord"),
            bard(22492, "Chant of Flame"),
        ],
    };
    let err = s
        .load_spell_release(&second, None, Some(&hide(22491, "Chant of Chaos")))
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("Refusing to mark it"),
        "{err:#}"
    );

    // Nothing of the second release is visible, and the mark survived.
    assert!(
        s.spell(22492).unwrap().is_none(),
        "half a release went live"
    );
    let kept = s.spell(22491).unwrap().unwrap();
    assert_eq!(kept.name, "Chant of Chaos");
    assert!(!kept.obtainable, "the failed release took the mark with it");
}
