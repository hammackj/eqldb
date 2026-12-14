//! Search, keys, gates, the counts every page agrees on, and zone and creature
//! pages, forage among them.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// The search finds spells, links them by id, and respects the cap.
///
/// It did not find them at all: `search()` covered items, creatures and
/// zones, and `searchable()` did not count spells either — so a site
/// releasing spells and nothing else rendered no search box and answered
/// 404 on the one section it published. Somebody looking for Ward of the
/// Divine typed it into the box and concluded the spell was missing.
#[test]
fn the_search_finds_a_spell_and_can_open_it() {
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
            at(6902, "Ward of the Divine", 50),
            at(700, "Complete Heal", 51),
            spell_named(9, "Ward of Nothing"),
        ],
    })
    .unwrap();

    let hits = s.search("ward of the divine", 50, &[], 20).unwrap();
    assert_eq!(hits.len(), 1, "found: {hits:?}");
    assert_eq!(hits[0].kind, "spell");
    assert_eq!(hits[0].name, "Ward of the Divine");
    assert_eq!(
        hits[0].id,
        Some(6902),
        "a spell is opened by id, not by name"
    );

    // Above the cap is left out, for the same reason the list leaves it
    // out: nothing says it will ever exist here.
    assert!(
        s.search("complete heal", 50, &[], 20).unwrap().is_empty(),
        "level 51 is past a cap of 50"
    );
    assert_eq!(
        s.search("complete heal", 60, &[], 20).unwrap().len(),
        1,
        "and within 60"
    );

    // No class can cast it, so no page lists it and the search does not
    // offer it either.
    assert!(s.search("ward of nothing", 50, &[], 20).unwrap().is_empty());

    // Under three characters there are no trigrams, so this is the LIKE
    // fallback rather than the index — it still has to answer.
    assert_eq!(
        s.search("wa", 50, &[], 20).unwrap().len(),
        1,
        "the short-needle path"
    );

    // And a site holding only spells is searchable, which is what was
    // wrong: this was false, so the box was never drawn.
    assert!(s.sections(50, &[]).unwrap().searchable());
}

/// `key` and `sql_key` are one rule written twice, and must agree.
///
/// They did not, for about an hour. `key` learned to fold the backtick
/// into the ordinary apostrophe; the SQL that computes a key inside a
/// query did not learn it. So `Kerran Sha`rr` — a creature that exists
/// only in a Hunter achievement's requirement list, where the key is
/// folded by the query rather than stored — keyed one way in Rust and
/// another in SQLite. Every link on the site pointed at the Rust answer
/// and the page answered to the SQL one, so the creature 404'd from the
/// achievement that names it.
///
/// Checked against SQLite itself rather than by reading the two and
/// agreeing they look similar, which is what a comment would be.
#[test]
fn a_key_is_the_same_rule_in_both_languages() {
    let s = Store::scratch().unwrap();
    for name in [
        "Kerran Sha`rr",
        "Al`Kabor's Cap of Binding",
        "Brell's Girdle +5",
        "  Mixed CASE and space  ",
        "Backpack*",
        "a froglok priest",
        "Song: Cassindra's Chorus of Clarity",
        "",
    ] {
        let in_sql: String = s
            .conn
            .query_row(&format!("SELECT {}", sql_key("$1")), &params![name], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(key(name), in_sql, "the two keys of {name:?}");
    }
}

/// `creature_key` and `CREATURE_FOLD` are one rule written twice.
///
/// The same shape as `a_key_is_the_same_rule_in_both_languages`, and the
/// same reason: the SQL side folded the article and the Rust side did
/// not, so a name handed in with its article found nothing.
#[test]
fn a_creature_key_is_the_same_rule_in_both_languages() {
    let s = Store::scratch().unwrap();
    for name in [
        "An undead knight",
        "a froglok priest",
        "The Ancient One",
        "Priest Amiaz",
        // Not an article, and must not be treated as one.
        "Andrea the Wanderer",
        "Theodore",
        "  A Guard  ",
        "",
    ] {
        let in_sql: String = s
            .conn
            .query_row(
                &format!("SELECT {}", creature_fold(&sql_key("$1"))),
                &params![name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(creature_key(name), in_sql, "the two keys of {name:?}");
    }
}

/// Every gated section has to be one `has` can answer.
///
/// "Gated" is wider than "in the bar": `patches` is gated and is not in
/// the bar at all — it is a list at the foot of the game's own page, and
/// `characters` is not released anywhere. Anything that asks the question
/// needs an answer, wherever it asks from.
///
/// `patches` shipped with a count, a gate in `hide_unreleased`, a key in
/// `SECTION_KEYS` and an entry in the bar's own list — and no arm in
/// `has`, whose `_ => false` kept it out of the bar on a site where the
/// section was open and full. Four of the five places agreed, which is
/// why nobody looked at the fifth.
///
/// So this asks the question from the list rather than one key at a
/// time: fill every count, and every gated key must say it has
/// something. `servers` is the one section that is not simply "> 0" —
/// one server is no choice to explain — so it gets two.
#[test]
fn every_gated_section_is_one_the_bar_can_ask_about() {
    let full = Sections {
        servers: 2,
        expansions: 1,
        items: 1,
        creatures: 1,
        zones: 1,
        recipes: 1,
        quests: 1,
        aa: 1,
        achievements: 1,
        factions: 1,
        spells: 1,
        characters: 1,
        skills: 1,
        patches: 1,
        raids: 1,
    };
    for key in SECTION_KEYS {
        assert!(
            full.has(key),
            "{key} is gated but the bar cannot ask about it"
        );
    }

    // And the gate still shuts: zeroing a section closes it.
    for key in SECTION_KEYS {
        let mut one = full.clone();
        one.hide_unreleased(|k| k != key);
        assert!(!one.has(key), "{key} survived being held back");
    }

    // One server is not a section. The count is a choice, not a total.
    let mut lone = full.clone();
    lone.servers = 1;
    assert!(!lone.has("servers"), "a single server is nothing to browse");
}

/// An item nobody looted is still an item, and search has to find it.
///
/// The item legs used to be drops, vendors and recipes only, so an item
/// known from a transcribed tooltip or an inventory dump was addressable
/// at `/item/`, listed on `/items`, and answered "Nothing on file by that
/// name" when searched for. 84 items were in that state, and they are the
/// expensive ones: a tooltip is a screenshot and somebody reading it.
/// Fangol, Guise of the Deceiver and Bladestopper were all unfindable.
#[test]
fn the_search_finds_an_item_that_was_only_photographed() {
    use crate::bundle::{DropRow, ItemFacts, ItemId};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Fine Steel Rapier".into(),
        npc: "a guard".into(),
        zones: vec!["Befallen".into()],
        looted: 4,
        quantity: 4,
        grades: vec![(0, 4)],
        first_seen: 1,
        last_seen: 2,
    });
    // Photographed, never looted.
    b.item_facts.push(ItemFacts {
        item: "Fangol +10".into(),
        tier: 10,
        ..Default::default()
    });
    // Carried, never photographed and never looted.
    b.item_ids.push(ItemId {
        item: "Kitchen Toolbelt".into(),
        item_id: 17901,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    for (needle, want) in [
        ("fine steel rapier", "Fine Steel Rapier"),
        // The grade is stripped for display: a hit offers the base item.
        ("fangol", "Fangol"),
        ("kitchen toolbelt", "Kitchen Toolbelt"),
        // ...and stripped from the *query* too, which is the obvious thing
        // to type: a reader pastes the name out of their own inventory,
        // grade and all. The item arms match on `base_key`, which has the
        // grade folded off, so a needle that still carries one matched
        // nothing at all -- `adamantite epaulets +4` against a stored
        // `adamantite epaulets`. Every item anybody had photographed at a
        // grade was unfindable by its own full name.
        ("Fangol +10", "Fangol"),
        ("fine steel rapier +3", "Fine Steel Rapier"),
    ] {
        let hits = s.search(needle, 50, &[], 20).unwrap();
        let items: Vec<&str> = hits
            .iter()
            .filter(|h| h.kind == "item")
            .map(|h| h.name.as_str())
            .collect();
        assert_eq!(items, [want], "searching {needle:?}");
    }
}

/// "Recently filled in" is about the day the page stopped being empty.
///
/// The two lists answer two questions with two clocks and an item can
/// honestly be on both: named in August off a loot log, read in September off
/// a screenshot. What must not happen is the second event being invisible,
/// which is what sent a contributor looking for their evening's work on a
/// front page that could not have shown it.
#[test]
fn an_item_that_gets_its_facts_says_so_without_moving_when_it_arrived() {
    use crate::bundle::{DropRow, ItemFacts};
    let history = || Some(vec!["history".to_string()]);
    let drop = |name: &str| DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: name.into(),
        npc: "a guard".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    };

    let mut s = Store::scratch().unwrap();

    // Day one: the key arrives off a loot log. A name on an empty page.
    let mut b = Bundle::new("hammackj", 1_000);
    b.sources = history();
    b.drops.push(drop("Ringmail Mantle"));
    s.ingest(&b, "bundle", 1_000).unwrap();
    assert_eq!(
        s.recent_items(10).unwrap(),
        vec![("Ringmail Mantle".to_string(), 1_000)]
    );
    assert!(
        s.recently_filled(10).unwrap().is_empty(),
        "a key with no facts is not filled in"
    );

    // Day two: somebody photographs the window.
    let mut b2 = Bundle::new("hammackj", 2_000);
    b2.sources = history();
    b2.drops.push(drop("Ringmail Mantle"));
    b2.item_facts.push(ItemFacts {
        item: "Ringmail Mantle".into(),
        ..Default::default()
    });
    s.ingest(&b2, "bundle", 2_000).unwrap();

    assert_eq!(
        s.recently_filled(10).unwrap(),
        vec![("Ringmail Mantle".to_string(), 2_000)],
        "the day the facts arrived"
    );
    assert_eq!(
        s.recent_items(10).unwrap(),
        vec![("Ringmail Mantle".to_string(), 1_000)],
        "and the day the key arrived did not move with it"
    );

    // Day three: the same facts again, as every later bundle carries them.
    // The stamp is when they *first* arrived, or the list would say
    // "everything, today" after any ingest -- the same failure the test
    // below guards for `recent_items`.
    let mut b3 = Bundle::new("hammackj", 3_000);
    b3.sources = history();
    b3.drops.push(drop("Ringmail Mantle"));
    b3.item_facts.push(ItemFacts {
        item: "Ringmail Mantle".into(),
        ..Default::default()
    });
    s.ingest(&b3, "bundle", 3_000).unwrap();
    assert_eq!(
        s.recently_filled(10).unwrap(),
        vec![("Ringmail Mantle".to_string(), 2_000)],
        "a re-ingest moved the stamp"
    );
}

/// "Recently added" is about the site, not about the game.
///
/// The stamp has to survive a re-ingest, or every item on file would
/// look new every time a bundle is loaded and the list would say nothing
/// but "everything, today". And a key whose sources have all gone has no
/// name left to print, so it drops out rather than rendering blank —
/// `item_expansion` is deliberately never cleaned, so it outlives them.
#[test]
fn recently_added_means_new_here_and_survives_a_re_ingest() {
    use crate::bundle::DropRow;
    let drop = |item: &str| DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: item.into(),
        npc: "a guard".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    };

    // Each of these stands in for a bundle `eqldb-export` wrote, so each
    // says it read the parse history — which is what entitles it to replace
    // the drops. Without that they are partial submissions and the ingest
    // rightly keeps what it is not being told about.
    let history = || Some(vec!["history".to_string()]);

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.sources = history();
    b.drops.push(drop("Rusty Dagger"));
    s.ingest(&b, "bundle", 1_000).unwrap();

    // A later ingest that still carries the first item. The bundle is
    // replaced wholesale, so it has to be in here to keep its sources.
    let mut b2 = Bundle::new("hammackj", 2_000);
    b2.complete = true;
    b2.drops.push(drop("Rusty Dagger"));
    b2.drops.push(drop("Shiny Sword"));
    s.ingest(&b2, "bundle", 2_000).unwrap();

    assert_eq!(
        s.recent_items(10).unwrap(),
        vec![
            ("Shiny Sword".to_string(), 2_000),
            ("Rusty Dagger".to_string(), 1_000)
        ],
        "newest first, and the older item kept the stamp it arrived with"
    );

    assert_eq!(s.recent_items(1).unwrap().len(), 1, "the limit is honoured");

    // Now drop the first item's only source. Its `item_expansion` row
    // stays — nothing ever deletes one — but there is no name to show.
    let mut b3 = Bundle::new("hammackj", 3_000);
    b3.complete = true;
    b3.drops.push(drop("Shiny Sword"));
    s.ingest_allowing_shrink(&b3, "bundle", 3_000).unwrap();

    let names: Vec<String> = s
        .recent_items(10)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        names,
        ["Shiny Sword"],
        "a key with no name left is not a row"
    );
}

/// A page past the end of the creature list is an empty page, not a 500.
///
/// The list reads its total off a `COUNT(*) OVER ()` window that arrives on
/// the rows. A page with no rows therefore has no window to read, so there is
/// a fallback that asks the same statement for the first row and takes the
/// total from that -- written so that `?page=999` says "1,335 creatures, you
/// are past the end" rather than "this site holds nothing".
///
/// The fallback read column 7. The rows path reads column 8. Column 7 is
/// `z`, the zone -- a string -- so the fallback failed on a type mismatch and
/// every page past the end answered **500**, which is the one outcome it was
/// written to prevent. Measured on the test box before the fix: `/npcs`
/// answered 200 through page 17 and 500 from page 18 on, no large number
/// involved.
///
/// It survived because every other caller of `creature_list` passes offset 0.
#[test]
fn a_page_past_the_end_of_the_creature_list_still_knows_the_total() {
    use crate::bundle::DropRow;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for n in 0..7 {
        b.drops.push(DropRow {
            places: Vec::new(),
            server: "freeport".into(),
            ruleset: "legends".into(),
            item: "Rusty Dagger".into(),
            npc: format!("a skeleton {n}"),
            zones: vec!["Befallen".into()],
            looted: 1,
            quantity: 1,
            grades: vec![(0, 1)],
            first_seen: 1,
            last_seen: 2,
        });
    }
    b.sources = Some(vec!["history".into()]);
    s.ingest(&b, "bundle", 1_000).unwrap();

    let first = s.creature_list("", "", &[], 3, 0).unwrap();
    assert_eq!(first.rows.len(), 3);
    assert_eq!(first.total, 7, "the window total is wrong on a full page");

    // One page past the last: no rows, and the total still has to be right.
    let past = s
        .creature_list("", "", &[], 3, 9)
        .expect("a page past the end is an empty page, not an error");
    assert!(
        past.rows.is_empty(),
        "offset 9 of 7 rows should hold nothing"
    );
    assert_eq!(
        past.total, 7,
        "an empty page reported {} creatures instead of 7, so the header tells \
         a reader who is past the end that the site holds nothing",
        past.total
    );

    // And far past it, which is what a clamped `?page=100000` becomes.
    let far = s
        .creature_list("", "", &[], 3, 10_000_000)
        .expect("a far page is still an empty page");
    assert!(far.rows.is_empty());
    assert_eq!(far.total, 7);
}

/// The Creatures count is the length of the list it links to.
///
/// The same defect the item version of this catches, found the same way:
/// the card got a link. `Census::creatures` counted `kills UNION
/// creatures` — two tables — while `/npc/` served `NPC_KEYS` plus the
/// Hunter arm, five sources and a folded expression. 571 against 899, and
/// nobody could see it while the card was a box that led nowhere.
///
/// Every source below is one a creature can be known from and no other,
/// so each would have been missed by the old count.
#[test]
fn every_count_of_a_creature_is_the_same_count() {
    use crate::bundle::{DropRow, TurnIn};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    // Known only from dropping something — never killed in front of a
    // parser that kept a bestiary.
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Rusty Dagger".into(),
        npc: "a skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    });
    // Known only from taking a hand-in. Never killed and never will be.
    b.turnins.push(TurnIn {
        npc: "Crusader Iktra".into(),
        item: "Metal Bits".into(),
        faction: "New Sebilis Expedition".into(),
        offered: 1,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let pages = s.npc_page_keys().unwrap();
    // No zone filter: this test is about the census agreeing with the list.
    let listed = s.creature_list("", "", &[], 1_000, 0).unwrap();
    let census = s.census().unwrap();

    assert_eq!(
        census.creatures as usize,
        pages.len(),
        "the count on the card is not the number of pages"
    );
    assert_eq!(
        listed.total as usize,
        pages.len(),
        "the list is not the pages the router serves"
    );
    assert_eq!(
        listed.rows.len(),
        pages.len(),
        "a page with no name to show"
    );
    // And both sources are actually in it, or the test would pass on an
    // empty set.
    let names: Vec<&str> = listed.rows.iter().map(|r| r.name.as_str()).collect();
    assert!(names.iter().any(|n| n.contains("skeleton")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("Iktra")), "{names:?}");
}

/// The count on the front page is the count on the list it links to.
///
/// There were three definitions of "an item": the census counted drops,
/// vendors and recipes, the list added tooltip readings, and the search
/// added inventory ids. The front page therefore linked to a list whose
/// own heading contradicted the tile that sent you there — 1,586 against
/// 1,653. They read `ITEM_KEYS` now, and this is what keeps them doing so.
#[test]
fn every_count_of_an_item_is_the_same_count() {
    use crate::bundle::{DropRow, ItemFacts, ItemId, VendorRow};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Rusty Dagger".into(),
        npc: "a skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 0)],
        first_seen: 1,
        last_seen: 2,
    });
    b.vendors.push(VendorRow {
        item: "Water Flask".into(),
        merchant: "a merchant".into(),
        zone: "Befallen".into(),
        unit_copper: 5,
        bought: 1,
        quoted: 0,
        last_bought: 2,
    });
    // Photographed but never looted, and carried but never photographed:
    // the two kinds the narrower counts used to miss.
    b.item_facts.push(ItemFacts {
        item: "Fangol +10".into(),
        tier: 10,
        ..Default::default()
    });
    b.item_ids.push(ItemId {
        item: "Kitchen Toolbelt".into(),
        item_id: 17901,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let census = s.census().unwrap().items;
    let list = s.items("", "", 100, 0).unwrap().total;
    assert_eq!(census, 4, "every item with a page is counted");
    assert_eq!(list, census, "the list and the tile must agree");
}

/// A creature is a creature in a zone, and its page carries only that zone.
///
/// `a tentacle terror` is the case this was built for: the one in Najena
/// casts spells the one in The Estate of Unrest never casts, and their health
/// does not overlap. Pooling them gave a page whose loot was the union of
/// both and whose drop rates divided one zone's loot by both zones' kills.
///
/// Three things are checked because all three failed silently in the first
/// cut: the kills, which come from a table that has no zone column; the loot,
/// which had to move from `drops` to `drop_places` to be per-zone at all; and
/// the health, which is the evidence that they are two creatures.
/// A zone-scoped page with nothing on file names no zone at all.
///
/// The header renders `In <zone>` as a link, so the name it is given becomes
/// an address. Asking for a creature in a zone it has no rows in used to
/// build that name with `unwrap_or_default`, which is `Some("")` rather than
/// `None` -- and the header linked `/zone/`, the one address in the zone
/// section that cannot resolve.
///
/// Found by crawling the site rather than by any test here:
/// `/npc/the_steamfont_mountains/giant_rat` was the single 404 among 10,560
/// linked addresses, and it 404'd because a page two clicks away pointed at
/// it. Nothing about the creature page itself looked wrong.
#[test]
fn a_zone_page_with_no_rows_names_no_zone() {
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(NpcProfile {
        key: "giant rat".into(),
        name: "a giant rat".into(),
        zone: "Najena".into(),
        mode: Default::default(),
        kind: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 4,
        deaths_to_it: 0,
        health_samples: 1,
        health_min: 10,
        health_median: 10,
        health_max: 10,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    // The zone it is actually in still names itself.
    let named = s.creature("giant rat", Some("Najena"), None, None).unwrap();
    assert_eq!(
        named.expect("the Najena one").zone.as_deref(),
        Some("Najena")
    );

    // A zone it has no rows in names nothing -- and in particular is not
    // `Some("")`, which is what built the dead link.
    // `expect`, not `if let`: the page has to be built for the assertion
    // below to be capable of failing, and this is the shape the site serves
    // -- the zone list linked a creature into a zone whose rows it has none
    // of, and the page answered 200.
    let elsewhere = s
        .creature("giant rat", Some("The Steamfont Mountains"), None, None)
        .unwrap()
        .expect("the page is served, which is why the dead link reached a reader");
    assert_ne!(
        elsewhere.zone.as_deref(),
        Some(""),
        "an empty zone name links /zone/"
    );
    assert_eq!(
        elsewhere.zone, None,
        "no rows to spell the zone from, so no zone"
    );
}

#[test]
fn a_creatures_page_carries_only_the_zone_it_is_about() {
    use crate::bundle::DropRow;
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let mut here = |zone: &str, kills: u64, lo: u64, hi: u64| {
        b.creatures.push(NpcProfile {
            key: "tentacle terror".into(),
            name: "a tentacle terror".into(),
            zone: zone.into(),
            mode: Default::default(),
            kind: Default::default(),
            difficulty: 0,
            game: Game::EverQuestLegends,
            kills,
            deaths_to_it: 0,
            health_samples: 2,
            health_min: lo,
            health_median: lo,
            health_max: hi,
            max_hit: 0,
            melee: Vec::new(),
            casts: Vec::new(),
            considered: Vec::new(),
            rare: false,
            first_seen: 1,
            last_seen: 2,
        });
    };
    here("Najena", 2, 638, 816);
    here("The Estate of Unrest", 11, 1344, 3068);
    // Looted in Unrest and nowhere else, which is what the real data says.
    b.drops.push(DropRow {
        // `places` is what carries the per-zone count -- `zones` only says
        // which zones were involved, and a page that read it could tell you
        // *that* a thing dropped there and never how often.
        places: vec![crate::bundle::DropPlaceRow {
            zone: "The Estate of Unrest".into(),
            mode: "open".into(),
            difficulty: 0,
            looted: 3,
            quantity: 3,
        }],
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Bloodstone Ring".into(),
        npc: "a tentacle terror".into(),
        zones: vec!["The Estate of Unrest".into()],
        looted: 3,
        quantity: 3,
        grades: vec![(0, 3)],
        first_seen: 1,
        last_seen: 2,
    });
    // The parser's own tally, which is what a pooled page counts from --
    // `kills` has no zone column, so a zoned page counts from `creatures`
    // instead and the two have to be fed for both paths to be exercised.
    b.kills.push(KillRow {
        npc: "a tentacle terror".into(),
        kills: 13,
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let najena = s
        .creature("tentacle terror", Some("Najena"), None, None)
        .unwrap()
        .expect("the Najena one");
    let unrest = s
        .creature("tentacle terror", Some("The Estate of Unrest"), None, None)
        .unwrap()
        .expect("the Unrest one");

    // Kills come from `kills`, which has no zone, so a zone page counts from
    // `creatures` instead. Pooled, both would read 13.
    assert_eq!(najena.kills, 2, "Najena's kills, not both zones'");
    assert_eq!(unrest.kills, 11);

    // One place each, and the health that proves they are two creatures.
    assert_eq!(najena.places.len(), 1);
    assert_eq!(unrest.places.len(), 1);
    assert_eq!(
        (najena.places[0].health_min, najena.places[0].health_max),
        (638, 816)
    );
    assert_eq!(
        (unrest.places[0].health_min, unrest.places[0].health_max),
        (1344, 3068)
    );

    // The loot fell in Unrest. Najena's page said it dropped a Bloodstone
    // Ring for as long as the drops came from `drops`, which has no zone.
    assert!(
        najena.drops.is_empty(),
        "nothing was looted in Najena: {:?}",
        najena.drops.iter().map(|d| &d.item).collect::<Vec<_>>()
    );
    assert_eq!(unrest.drops.len(), 1);

    // And the pooled page still answers, for every link that has no zone in
    // hand — a walkthrough naming a giver, an achievement naming a hunt.
    let both = s
        .creature("tentacle terror", None, None, None)
        .unwrap()
        .expect("pooled");
    assert_eq!(both.kills, 13);
    assert_eq!(both.places.len(), 2);

    // Which is what the bare URL uses to decide whether it is a page or a
    // question.
    let zones = s.creature_zones("tentacle terror").unwrap();
    assert_eq!(zones.len(), 2, "two zones means the reader is asked which");
    assert_eq!(
        zones[0],
        ("The Estate of Unrest".to_string(), 11),
        "most killed first"
    );
}

/// The article names a creature and never identifies one.
///
/// The game calls it "a fire goblin" and for a long time every page here said
/// "fire goblin" — a name the client does not print. The article was folded
/// off on the way in, by the parser and by two of eqldb's own importers, all
/// three to keep "a fire goblin" and "fire goblin" from becoming two
/// creatures.
///
/// Both halves are checked here, because fixing one without the other is how
/// this breaks: the name has to carry the article, and the key has to not.
/// A key that grew an article would file one creature twice, give it a URL of
/// `/npc/a_fire_goblin`, and quietly match none of the drops, kills or
/// faction rows already filed against the bare key.
#[test]
fn a_creature_is_named_with_its_article_and_keyed_without_it() {
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let profile = |name: &str, key: &str| NpcProfile {
        key: key.into(),
        name: name.into(),
        zone: "Innothule Swamp".into(),
        mode: Default::default(),
        kind: Default::default(),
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
    };
    b.creatures.push(profile("a fire goblin", "fire goblin"));
    b.creatures.push(profile("Lord Nagafen", "Lord Nagafen"));
    s.ingest(&b, "bundle", 1_000).unwrap();

    // Found under the identity, which is the address every other table uses.
    let goblin = s
        .creature("fire goblin", None, None, None)
        .unwrap()
        .expect("the goblin");
    assert_eq!(
        goblin.name, "a fire goblin",
        "shown the way the game says it"
    );

    // And the article is not a second creature. Asking with it finds the same
    // one rather than a second page or a 404.
    let same = s.creature("a fire goblin", None, None, None).unwrap();
    assert!(same.is_some(), "the article must not lose the creature");

    // A proper name gains nothing: the article is read from the log, never
    // worked out from the name.
    let lord = s
        .creature("Lord Nagafen", None, None, None)
        .unwrap()
        .expect("the dragon");
    assert_eq!(lord.name, "Lord Nagafen");

    // One row per creature, not two.
    let n: i64 = s
        .conn
        .query_row("SELECT COUNT(DISTINCT name_key) FROM creatures", &[], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 2, "two creatures, not four");
}

/// A zone's level range is read from what stands in it, and nothing else.
///
/// Two ways the aggregate can be wrong and both are checked here. The union
/// that carries the levels also carries padding rows for the creature, item
/// and roster branches, and a padding *zero* rather than NULL would put every
/// zone's floor at level 0 — a level nothing in the game is, printed on every
/// row of the list. And the mean is computed from a sum and a count carried
/// separately, because `zone_fold` can merge two spellings of one place into
/// one row and the mean of two means is not the mean.
///
/// The average is unweighted: a creature considered forty times counts once
/// against one considered once, because the question the column answers is
/// what stands in the zone rather than what somebody chose to click on.
#[test]
fn a_zones_levels_come_from_its_creatures_and_not_from_the_padding() {
    use crate::bundle::{Consider, ConsiderLevel};
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    // `key` is the identity and `name` is what the client wrote, so a
    // fixture that hands over "a sailfin" has to say so in both terms — the
    // same split the parser makes.
    let creature = |name: &str, zone: &str| NpcProfile {
        key: eqlparser_core::drops::canonical_npc(name).to_string(),
        name: name.into(),
        zone: zone.into(),
        mode: Default::default(),
        kind: Default::default(),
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
    };
    b.creatures.push(creature("a sailfin", "Kedge Keep"));
    b.creatures.push(creature("a seahorse", "Kedge Keep"));
    // Considered but never placed in a zone by a profile, and considered
    // hundreds of times: neither fact may reach Kedge Keep's numbers.
    b.considers.push(Consider {
        creature: "a bat".into(),
        levels: vec![ConsiderLevel {
            level: 60,
            times: 400,
        }],
        ..Default::default()
    });
    b.considers.push(Consider {
        creature: "a sailfin".into(),
        levels: vec![ConsiderLevel { level: 1, times: 1 }],
        ..Default::default()
    });
    // One name, two spawns. Both are levels a hunter can walk into, so both
    // count.
    b.considers.push(Consider {
        creature: "a seahorse".into(),
        levels: vec![
            ConsiderLevel {
                level: 40,
                times: 1,
            },
            ConsiderLevel {
                level: 46,
                times: 300,
            },
        ],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let zones = s.zones().unwrap();
    let kedge = zones
        .iter()
        .find(|z| z.name == "Kedge Keep")
        .expect("the zone");
    let l = kedge.levels.as_ref().expect("levels");
    assert_eq!((l.low, l.high), (1, 46), "the ends of what stands there");
    // (1 + 40 + 46) / 3. Weighted by `times` it would be 45.9, which is the
    // level of the spawn somebody kept considering rather than of the zone.
    assert!(
        (l.mean - 29.0).abs() < 0.01,
        "unweighted mean, got {}",
        l.mean
    );
    assert_eq!(l.creatures, 2, "read from two creatures");

    // A zone with a creature nobody has considered says nothing rather than
    // saying zero.
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(creature("a rat", "Befallen"));
    s.ingest(&b, "bundle", 1_000).unwrap();
    let zones = s.zones().unwrap();
    let befallen = zones
        .iter()
        .find(|z| z.name == "Befallen")
        .expect("the zone");
    assert!(befallen.levels.is_none(), "no consider, no range");
}

/// A zone's tiers are one place, not four zones.
///
/// The client writes the tier into the zone string, so a drop looted in
/// `Befallen 2 (Adaptive)` used to file a zone of that name. It appeared
/// on /zones beside Befallen and its page said "No creatures filed here"
/// while holding the loot, because creatures were already filed under the
/// place and only the loot was not.
///
/// The fold now happens before the bundle: `places` carries the zone, the
/// mode and the tier in three fields, already parsed by the history. This
/// asserts the property that used to belong to `drop_zones` -- one place,
/// tiers still distinguishable -- on the table that carries it now.
#[test]
fn a_zones_tiers_are_one_place() {
    use crate::bundle::{DropPlaceRow, DropRow};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let place = |difficulty: u8, looted: u64| DropPlaceRow {
        zone: "Befallen".into(),
        mode: "solo".into(),
        difficulty,
        looted,
        quantity: looted,
    };
    // One pairing, seen across three tiers of one place.
    b.drops.push(DropRow {
        places: vec![place(0, 5), place(1, 5), place(2, 5)],
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Rusty Dagger".into(),
        npc: "a decaying skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 15,
        quantity: 15,
        grades: vec![(0, 15)],
        first_seen: 1,
        last_seen: 2,
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let zones = s.zones().unwrap();
    let named: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
    assert_eq!(named, ["Befallen"], "one place, not three");

    let page = s.zone("Befallen").unwrap().expect("a page");
    assert_eq!(page.drops.len(), 1, "one item");
    assert_eq!(page.drops[0].looted, 15);

    // The tiered spellings must not answer as zones of their own.
    assert!(s.zone("Befallen 1 (Awakened)").unwrap().is_none());

    // And the tier survives the fold, which is what the per-tier loot filter
    // on a creature page reads. It was `drop_zones.difficulty`, which was 0
    // in all 19,913 rows on file, so that filter never rendered.
    let tiers: Vec<i64> = s
        .conn
        .prepare("SELECT DISTINCT difficulty FROM drop_places ORDER BY difficulty")
        .unwrap()
        .query_map(&[], |r| r.get(0))
        .unwrap()
        .collect::<db::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(tiers, [0, 1, 2], "one row per tier of the one place");
}

/// A bundle exported from a history with no `drop_places` is counted, not
/// silently half-loaded.
///
/// `eqldb-export` reads `drop_places` only `if has_table`, so a history
/// written before that table existed yields drops with `zones` and an empty
/// `places`. `drop_zones` used to catch those. Nothing stores them now, so
/// the ingest says how many there were -- it is zero for every contributor on
/// file, and a non-zero count means re-parse rather than re-export.
#[test]
fn a_drop_with_no_places_is_reported() {
    use crate::bundle::DropRow;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Rusty Dagger".into(),
        npc: "a decaying skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 15,
        quantity: 15,
        grades: vec![(0, 15)],
        first_seen: 1,
        last_seen: 2,
    });
    let stats = s.ingest(&b, "bundle", 1_000).unwrap();
    assert_eq!(stats.drops_without_places, 1, "the old shape is counted");
    assert_eq!(stats.drops, 1, "and the drop itself is still stored");
}

/// A creature in a zone, so `zone()` can find the zone's display name: a zone
/// page exists because something has been seen there.
pub(crate) fn forage_zone_creature(zone: &str) -> eqlparser_core::bestiary::NpcProfile {
    eqlparser_core::bestiary::NpcProfile {
        key: "decaying skeleton".into(),
        name: "a decaying skeleton".into(),
        zone: zone.into(),
        mode: Default::default(),
        kind: Default::default(),
        difficulty: 0,
        game: eqlparser_core::game::Game::EverQuestLegends,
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
    }
}

/// Forage reaches a zone page.
///
/// The zone page's forage query was new SQL, and a green SQLite suite had
/// said nothing about production before. `rowid` passed 420 tests here and failed
/// on eqldb-dev; the fix then was to test the *read*, not just the write, and
/// this is that.
#[test]
fn forage_reaches_a_zone_page_commonest_first() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    // A creature, so the zone exists as a page at all: `zone()` finds its
    // display name from what has been seen there.
    b.creatures.push(forage_zone_creature("Befallen"));
    b.forage = vec![crate::bundle::ZoneForaged {
        zone: "Befallen".into(),
        items: vec![
            crate::bundle::ForagedItem {
                item: "Berries".into(),
                times: 3,
            },
            crate::bundle::ForagedItem {
                item: "Roots".into(),
                times: 1,
            },
        ],
        empty: 2,
        first_seen: 1_000,
        last_seen: 2_000,
    }];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let page = store.zone("Befallen").unwrap().expect("the zone");
    assert_eq!(page.forage.hits, 4, "three berries and one root");
    assert_eq!(page.forage.empty, 2);
    assert_eq!(page.forage.attempts(), 6);
    // Commonest first, which is the order the page renders in.
    let names: Vec<&str> = page.forage.items.iter().map(|i| i.item.as_str()).collect();
    assert_eq!(
        names,
        ["Berries", "Roots"],
        "ordered by how often, not by name"
    );
}

/// A zone foraged in that gave up nothing still answers.
///
/// The whole reason the failures are rows: without this the page cannot tell
/// "nobody has foraged here" from "four people have and got nothing", and
/// those are opposite pieces of advice.
#[test]
fn a_zone_that_gave_nothing_still_says_how_often_it_was_tried() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(forage_zone_creature("Befallen"));
    b.forage = vec![crate::bundle::ZoneForaged {
        zone: "Befallen".into(),
        items: Vec::new(),
        empty: 4,
        first_seen: 1_000,
        last_seen: 2_000,
    }];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let page = store.zone("Befallen").unwrap().expect("the zone");
    assert!(page.forage.items.is_empty());
    assert_eq!(
        (page.forage.hits, page.forage.empty, page.forage.attempts()),
        (0, 4, 4)
    );
}

/// Two contributors' forage in one zone adds up rather than replacing.
#[test]
fn two_contributors_pool_into_one_zone() {
    let mut store = Store::scratch().unwrap();
    for who in ["hammackj", "someone"] {
        let mut b = Bundle::new(who, 1_000);
        b.creatures.push(forage_zone_creature("Befallen"));
        b.forage = vec![crate::bundle::ZoneForaged {
            zone: "Befallen".into(),
            items: vec![crate::bundle::ForagedItem {
                item: "Berries".into(),
                times: 2,
            }],
            empty: 1,
            first_seen: 1_000,
            last_seen: 2_000,
        }];
        store.ingest(&b, &format!("bundle-{who}"), 1_000).unwrap();
    }
    let page = store.zone("Befallen").unwrap().expect("the zone");
    assert_eq!(
        page.forage.items.len(),
        1,
        "one item, not one per contributor"
    );
    assert_eq!(page.forage.items[0].times, 4);
    assert_eq!(page.forage.attempts(), 6);
}

/// What a creature cast reaches its page (EQLDB-197): pooled across
/// contributors, three counts kept apart, the damage floor only over rows
/// that saw a hit, and every spell by that name carried so the page can link
/// one or say the name is several. A raid encounter is flagged so the page
/// can say "no casts recorded" for one with none.
#[test]
fn what_a_creature_cast_reaches_its_page() {
    use eqlparser_core::bestiary::{NpcCast, NpcProfile};
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    s.conn
        .execute_batch(
            "INSERT INTO spells
                 (id, name, name_key, mana, range_, aoe_range, cast_ms, recovery_ms,
                  recast_ms, duration_formula, duration_ticks, resist, target, skill,
                  icon, gem_icon, description, effects, reagents, messages,
                  min_level, class_count)
             VALUES (10,'Lava Breath','lava breath',0,0,0,0,0,0,0,0,0,0,0,0,0,'','[]','[]','[]',1,0),
                    (20,'Harm Touch','harm touch',0,0,0,0,0,0,0,0,0,0,0,0,0,'','[]','[]','[]',1,0),
                    (21,'Harm Touch','harm touch',0,0,0,0,0,0,0,0,0,0,0,0,0,'','[]','[]','[]',1,0);
             INSERT INTO raid_encounters (contributor, raid_key, creature, creature_key, seq)
                 VALUES ('site', 'nagafen''s lair', 'Lord Nagafen', 'lord nagafen', 1),
                        ('site', 'plane of hate', 'Innoruuk', 'innoruuk', 1);",
        )
        .unwrap();
    let naggy = |casts: Vec<NpcCast>| NpcProfile {
        key: "lord nagafen".into(),
        name: "Lord Nagafen".into(),
        zone: "Nagafen's Lair".into(),
        mode: Default::default(),
        kind: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 3,
        deaths_to_it: 1,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 600,
        melee: Vec::new(),
        casts,
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
    };
    let breath = |hits, lo, hi, casts| NpcCast {
        spell: "Lava Breath".into(),
        casts,
        hits,
        damage_total: hits * hi,
        damage_min: lo,
        damage_max: hi,
        element: Some("fire".into()),
        ..Default::default()
    };
    let mut a = Bundle::new("a", 1_000);
    a.creatures.push(naggy(vec![
        breath(2, 400, 600, 0),
        NpcCast {
            spell: "Harm Touch".into(),
            casts: 1,
            ..Default::default()
        },
    ]));
    s.ingest(&a, "a", 1_000).unwrap();
    let mut b = Bundle::new("b", 1_000);
    b.creatures.push(naggy(vec![breath(1, 300, 300, 0)]));
    s.ingest(&b, "b", 1_000).unwrap();
    // A row that saw no hit states a floor of 0 and must not drag it down.
    let mut c = Bundle::new("c", 1_000);
    c.creatures.push(naggy(vec![breath(0, 0, 0, 1)]));
    s.ingest(&c, "c", 1_000).unwrap();

    let p = s
        .creature("lord nagafen", None, None, None)
        .unwrap()
        .expect("the page");
    assert!(p.encounter, "a stated encounter was not flagged");
    let lava = p
        .casts
        .iter()
        .find(|c| c.spell == "Lava Breath")
        .expect("lava breath");
    assert_eq!((lava.casts, lava.hits, lava.ticks), (1, 3, 0));
    assert_eq!((lava.damage_min, lava.damage_max), (300, 600));
    assert_eq!(lava.element, "fire");
    assert_eq!(lava.spell_ids, [10]);
    let harm = p
        .casts
        .iter()
        .find(|c| c.spell == "Harm Touch")
        .expect("harm touch");
    assert_eq!(
        harm.spell_ids,
        [20, 21],
        "a shared name was resolved to one spell"
    );
    assert_eq!(p.casts[0].spell, "Lava Breath", "busiest first");

    // A complete re-send replaces what that contributor said.
    let mut a2 = Bundle::new("a", 2_000);
    a2.complete = true;
    a2.creatures.push(naggy(Vec::new()));
    s.ingest_allowing_shrink(&a2, "a2", 2_000).unwrap();
    let p = s
        .creature("lord nagafen", None, None, None)
        .unwrap()
        .unwrap();
    assert!(
        p.casts.iter().all(|c| c.spell != "Harm Touch"),
        "a's casts outlived its re-send"
    );
}
