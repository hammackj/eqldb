//! Books, vendors, the capture list, unconsidered zones, and the nav.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// A book does not link to a recipe the server will refuse to serve.
///
/// `Binelen's Succulence` states four recipes and they are drafts, because
/// nobody has made one yet. A released server hides a draft. The first
/// version of `recipes_stated_by` did not ask, so the book's page went out
/// with four links to pages that answered 404 — caught on the live site
/// rather than here, which is why this test exists.
///
/// Listing a product is the same claim as serving its page. If one is gated
/// the other has to be.
#[test]
fn a_book_lists_only_the_recipes_a_reader_can_reach() {
    use crate::bundle::Bundle;
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    // `Bundle::new` declares an empty source list, and an ingest refuses to
    // write a table no source claims. Without this the recipe is dropped in
    // silence and the test passes for the wrong reason.
    b.sources = Some(vec!["recipes".into()]);
    b.recipes.push(eqlparser_core::recipe::Recipe {
        product: "Wolf Steaks".into(),
        skill: "Baking".into(),
        game: Default::default(),
        yields: None,
        trivial: None,
        containers: Vec::new(),
        components: Some(vec![eqlparser_core::recipe::Component {
            item: "Wolf Meat".into(),
            qty: 1,
            vendor: false,
        }]),
        notes: vec!["Stated by Binelen's Succulence, page 1".into()],
    });
    store.ingest(&b, "bundle", 1_000).unwrap();

    // Dev: the draft is visible, so the link is honest.
    store.show_unpublished(true);
    let seen = store.recipes_stated_by("Binelen's Succulence").unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].product, "Wolf Steaks");
    assert_eq!(seen[0].page, "1", "the page is read out of the citation");

    // Released: the recipe is a draft and its page does not answer, so the
    // book must not name it.
    store.show_unpublished(false);
    assert!(
        store
            .recipes_stated_by("Binelen's Succulence")
            .unwrap()
            .is_empty(),
        "a released server hides the draft, so the book cannot link to it"
    );
}

/// A merchant stands in a zone, not in one copy of it.
///
/// The client writes the instance into the zone string, so `East Freeport 1
/// (Awakened)` arrives where `East Freeport` is meant. Left whole it became a
/// zone in its own right: the vendor block on an item page linked to
/// `/zone/east_freeport_1_awakened`, a page reachable from nowhere else,
/// headed with the instance's name and saying nobody had been there — about
/// East Freeport, where six contributors had shopped.
///
/// The same bug was found and fixed in `drop_zones` and this table was
/// missed, so the test asserts the rule rather than the one case: a marker
/// comes off, and a zone that never had one is left exactly alone.
#[test]
fn a_vendors_zone_is_the_place_and_not_the_instance() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.vendors = vec![
        crate::bundle::VendorRow {
            item: "Backpack".into(),
            merchant: "Gregor Nasin".into(),
            zone: "East Freeport 1 (Awakened)".into(),
            unit_copper: 505,
            bought: 1,
            quoted: 0,
            last_bought: 1_000,
        },
        crate::bundle::VendorRow {
            item: "Lute".into(),
            merchant: "Innkeep Troy".into(),
            zone: "The Rathe Mountains".into(),
            unit_copper: 120,
            bought: 1,
            quoted: 0,
            last_bought: 1_000,
        },
        // A mode marker as well as a tier, which is the other spelling the
        // client uses and the one a rule written against `" N ("` would miss.
        crate::bundle::VendorRow {
            item: "Frosting".into(),
            merchant: "Katha Firespinner".into(),
            zone: "The Plane of Hate - Solo 3 (Fused)".into(),
            unit_copper: 10,
            bought: 1,
            quoted: 0,
            last_bought: 1_000,
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let mut zones: Vec<String> = store
        .conn
        .prepare("SELECT zone FROM vendors ORDER BY zone")
        .unwrap()
        .query_map(&[], |r| r.get(0))
        .unwrap()
        .collect::<db::Result<Vec<_>>>()
        .unwrap();
    zones.sort();
    assert_eq!(
        zones,
        vec![
            "East Freeport".to_string(),
            "The Plane of Hate".to_string(),
            "The Rathe Mountains".to_string(),
        ],
        "the instance comes off, and a zone without one is untouched"
    );
}

/// A shared set names every class that wears it, in the stated order.
///
/// Sixteen of the eighteen sets hold one class and two do not: Midnight Clad
/// is worn by eight and Lustrous Russet by nine. The two existing class-armor
/// tests both use a single class, so the part that gathers several was
/// unchecked -- and it is the part that had to change, because it was
/// `group_concat` over a sorted subquery and that is SQLite's spelling.
///
/// The order is `sort_order`, not alphabetical, so a set reads the way it was
/// stated. Given deliberately out of alphabetical order here, because a test
/// where the two agree cannot tell which one is being honoured.
#[test]
fn a_shared_set_lists_its_classes_in_the_stated_order() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO class_armor_slots (contributor, slot, seq) VALUES ('t','Head',0);
             INSERT INTO class_armor
                (contributor, class, set_name, set_key, expansion, sort_order)
                VALUES ('t','ROG','Midnight','midnight','Classic',3),
                       ('t','BRD','Midnight','midnight','Classic',1),
                       ('t','MNK','Midnight','midnight','Classic',2);",
        )
        .unwrap();

    let sets = store.class_armor(None).unwrap();
    assert_eq!(sets.len(), 1, "three classes, one set");
    assert_eq!(
        sets[0].classes,
        vec!["BRD".to_string(), "MNK".to_string(), "ROG".to_string()],
        "in sort_order, which here is not alphabetical order"
    );

    // A shared set is offered to every class that wears it, so asking as one
    // of them still finds it.
    let rogue = store.class_armor(Some("ROG")).unwrap();
    assert_eq!(rogue.len(), 1, "a Rogue is offered the set they share");
    assert_eq!(
        rogue[0].classes.len(),
        3,
        "and still sees who else wears it"
    );
    assert!(
        store.class_armor(Some("WAR")).unwrap().is_empty(),
        "a class that does not wear it is not offered it"
    );
}

/// The capture list says which gap each item has, and leaves out the ones
/// that have neither.
///
/// Built for a parser that watches a log and wants to know whether the thing
/// it just saw drop has ever been photographed. The rule that could fail is
/// not "does it return rows" — it is that an item with a tooltip and no icon
/// is a different job from one with neither, and that an item with both is
/// absent rather than present-and-empty.
#[test]
fn the_capture_list_asks_for_lore_only_where_a_tab_was_recorded() {
    let store = Store::scratch().unwrap();
    // Four items, each with a full tooltip and an icon, so `lore` is the only
    // gap any of them can have and the assertions cannot pass by accident.
    // `has_lore_tab` is three-valued: 1 saw a tab, 0 saw none, NULL means the
    // reading predates anyone recording it — which is not the same as none.
    store
        .conn
        .execute_batch(
            "INSERT INTO item_facts (contributor, item, base_key, tier, source, evidence,
                                     flags, classes, races, slot, size, skill,
                                     effects, note, lore, has_lore_tab)
               VALUES ('t','Has Tab No Lore','has tab no lore',0,'shot','a.png',
                       '','','','','','','','','',TRUE),
                      ('t','Has Tab And Lore','has tab and lore',0,'shot','b.png',
                       '','','','','','','','','A hero carried this.',TRUE),
                      ('t','No Tab','no tab',0,'shot','c.png',
                       '','','','','','','','','',FALSE),
                      ('t','Unlooked At','unlooked at',0,'shot','d.png',
                       '','','','','','','','','',NULL);
             INSERT INTO item_icons (contributor, item, base_key, icon, evidence)
               VALUES ('t','Has Tab No Lore','has tab no lore',1,'a.png'),
                      ('t','Has Tab And Lore','has tab and lore',2,'b.png'),
                      ('t','No Tab','no tab',3,'c.png'),
                      ('t','Unlooked At','unlooked at',4,'d.png');",
        )
        .unwrap();

    let want = store.items_wanted().unwrap();
    let gap = |n: &str| {
        want.iter()
            .find(|w| w.name == n)
            .map(|w| w.needs.clone())
            .unwrap_or_default()
    };

    assert_eq!(
        gap("Has Tab No Lore"),
        vec!["lore"],
        "an item somebody recorded a Lore tab on, with no lore text, is the \
         one case this list can honestly ask for"
    );
    assert!(
        gap("Has Tab And Lore").is_empty(),
        "the lore is already on file and the item was asked for anyway"
    );
    assert!(
        gap("No Tab").is_empty(),
        "an item recorded as having no Lore tab has nothing to photograph"
    );
    // The one that matters most, because it is the whole catalogue today:
    // `has_lore_tab` is NULL on every row until a re-parse fills it, and
    // treating unknown as missing would put 2,170 items on this list.
    assert!(
        gap("Unlooked At").is_empty(),
        "nobody has recorded whether this item has a Lore tab, and an unknown \
         is not a gap -- it is a question this list cannot yet ask"
    );
}

#[test]
fn the_capture_list_says_which_gap_each_item_has() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO drops (contributor, server, ruleset, item, item_key, base_key,
                                tier, npc, npc_key, zones, looted, quantity,
                                first_seen, last_seen, grades)
               VALUES ('t','freeport','legends','Both Thing','both thing','both thing',0,
                       'a rat','rat','Befallen',5,5,1,1,''),
                      ('t','freeport','legends','Needs Icon','needs icon','needs icon',0,
                       'a rat','rat','Befallen',9,9,1,1,''),
                      ('t','freeport','legends','Needs Both','needs both','needs both',0,
                       'a rat','rat','Befallen',99,99,1,1,'');
             -- The place rows the ingest always writes beside a drop. Left
             -- out of the first version of this test, which made it assert
             -- that a looted item knows nowhere -- true of the fixture and
             -- true of no real database: every dropped item on file has one.
             INSERT INTO drop_places (contributor, server, item_key, base_key, npc_key,
                                      zone, zone_key, mode, difficulty, looted, quantity)
               VALUES ('t','freeport','both thing','both thing','rat','Befallen','befallen','',0,5,5),
                      ('t','freeport','needs icon','needs icon','rat','Befallen','befallen','',0,9,9),
                      ('t','freeport','needs both','needs both','rat','Befallen','befallen','',0,99,99);
             -- A tooltip for two of the three.
             INSERT INTO item_facts (contributor, item, base_key, slot, tier, source,
                                     evidence, flags, classes, races, size, skill,
                                     effects, note, lore, server, ruleset, level_needed,
                                     description, augment_slots, converts_to)
               VALUES ('t','Both Thing','both thing','','0','screenshot','','','','','','','','','','','legends',0,'','',''),
                      ('t','Needs Icon','needs icon','','0','screenshot','','','','','','','','','','','legends',0,'','','');
             -- An icon for one.
             INSERT INTO item_icons (contributor, item, base_key, icon)
               VALUES ('t','Both Thing','both thing',551);",
        )
        .unwrap();

    let want = store.items_wanted().unwrap();
    let by: std::collections::HashMap<&str, &crate::store::items::WantedItem> =
        want.iter().map(|w| (w.name.as_str(), w)).collect();

    assert!(
        !by.contains_key("Both Thing"),
        "an item with a tooltip and an icon has no reason to be photographed"
    );
    assert_eq!(
        by["Needs Icon"].needs,
        vec!["icon"],
        "photographed, but no icon picked from it — a different job"
    );
    assert_eq!(by["Needs Both"].needs, vec!["tooltip", "icon"]);

    // Ordered by how many have been looted, which is the whole point: a
    // capture pass has an hour and wants the common thing first.
    assert_eq!(
        want.first().map(|w| w.name.as_str()),
        Some("Needs Both"),
        "99 looted comes before 9"
    );

    // And it says where to go.
    assert_eq!(by["Needs Both"].zones, vec!["Befallen".to_string()]);
    assert_eq!(by["Needs Both"].sources, vec!["a rat".to_string()]);
    assert_eq!(by["Needs Both"].seen, 99);
}

/// A zone nobody has considered anything in is absent, not zero.
///
/// The distinction the caller needs to sort on. A zone reported as level 0
/// sorts to the top of "easiest first" and sends somebody to the one place
/// this data says nothing about; absent makes them decide where unknown
/// goes, which is the honest question. `ZoneSummary::levels` is already an
/// `Option` for the same reason and this must not quietly widen it.
#[test]
fn an_unconsidered_zone_has_no_levels_rather_than_level_zero() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO creatures (contributor, name, name_key, zone, zone_key, mode,
                                    difficulty, kills, deaths_to_it, health_samples,
                                    health_min, health_median, health_max, max_hit,
                                    first_seen, last_seen)
               VALUES ('t','a rat','rat','Befallen','befallen','',0,1,0,0,0,0,0,0,0,0),
                      ('t','a big rat','big rat','Befallen','befallen','',0,1,0,0,0,0,0,0,0,0),
                      ('t','a bat','bat','Oasis','oasis','',0,1,0,0,0,0,0,0,0,0);
             -- Considered in one zone and not the other. Two levels in
             -- Befallen so the mean is a mean and not a single value wearing
             -- one: 10 and 20 average to 15, which neither creature is.
             INSERT INTO consider_levels (contributor, creature_key, level, times)
               VALUES ('t','rat',10,1),
                      ('t','big rat',20,1);",
        )
        .unwrap();

    let levels = store.zone_levels().unwrap();
    let b = levels
        .get("Befallen")
        .expect("a zone with considered creatures has levels");
    assert_eq!((b.low, b.high), (10, 20));
    assert!((b.mean - 15.0).abs() < 1e-9, "got {}", b.mean);
    assert_eq!(b.creatures, 2);
    assert!(
        !levels.contains_key("Oasis"),
        "a zone nobody has considered anything in was given a level"
    );
    assert!(
        levels.values().all(|l| l.low > 0),
        "level 0 is not a level any creature in the game is"
    );
}

/// An item on file only at a grade still wants its base rung, and the list
/// says so.
///
/// The gap the zone cards on the board call "have +3, need base". It was
/// invisible to this list until 3 September: `facts` counts readings at any
/// grade, so `Leatherfoot Sandals` with +2, +4 and +6 on file and no base
/// looked photographed and dropped out entirely. 92 items were in that state,
/// and nine of the twelve capture cards were carrying some of them — so a
/// parser told "nothing here needs a picture" would have been wrong about
/// exactly the items somebody had already gone to the trouble of listing.
///
/// The rule that could fail is the exclusivity: an item nobody has shot at
/// all must say `tooltip` and *not* `base`, or a caller reading `base` would
/// go looking for a distinction between rungs of a thing that has no readings
/// at all.
#[test]
fn an_item_on_file_only_at_a_grade_still_wants_its_base() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO drops (contributor, server, ruleset, item, item_key, base_key,
                                tier, npc, npc_key, zones, looted, quantity,
                                first_seen, last_seen, grades)
               VALUES ('t','freeport','legends','Graded Only','graded only +3','graded only',3,
                       'a rat','rat','Befallen',20,20,1,1,''),
                      ('t','freeport','legends','Never Shot','never shot','never shot',0,
                       'a rat','rat','Befallen',10,10,1,1,''),
                      ('t','freeport','legends','Complete','complete','complete',0,
                       'a rat','rat','Befallen',5,5,1,1,''),
                      -- Spelled with its grade everywhere it appears, which is
                      -- how the five real ones look: nothing on file carries
                      -- the ungraded name, so that is the name the list shows.
                      ('t','freeport','legends','Graded Name +7','graded name +7','graded name',7,
                       'a rat','rat','Befallen',1,1,1,1,'');
             INSERT INTO drop_places (contributor, server, item_key, base_key, npc_key,
                                      zone, zone_key, mode, difficulty, looted, quantity)
               VALUES ('t','freeport','graded only +3','graded only','rat','Befallen','befallen','',0,20,20),
                      ('t','freeport','never shot','never shot','rat','Befallen','befallen','',0,10,10),
                      ('t','freeport','complete','complete','rat','Befallen','befallen','',0,5,5),
                      ('t','freeport','graded name +7','graded name','rat','Befallen','befallen','',0,1,1);
             -- `Graded Only` is photographed at +3 and nowhere else. `Complete`
             -- is photographed at the base rung, which is what closes it.
             INSERT INTO item_facts (contributor, item, base_key, slot, tier, source,
                                     evidence, flags, classes, races, size, skill,
                                     effects, note, lore, server, ruleset, level_needed,
                                     description, augment_slots, converts_to)
               VALUES ('t','Graded Only +3','graded only','','3','screenshot','','','','','','','','','','','legends',0,'','',''),
                      ('t','Graded Name +7','graded name','','7','screenshot','','','','','','','','','','','legends',0,'','',''),
                      ('t','Complete','complete','','0','screenshot','','','','','','','','','','','legends',0,'','','');
             INSERT INTO item_icons (contributor, item, base_key, icon)
               VALUES ('t','Graded Only','graded only',551),
                      ('t','Graded Name','graded name',553),
                      ('t','Complete','complete',552);",
        )
        .unwrap();

    let want = store.items_wanted().unwrap();
    let by: std::collections::HashMap<&str, &crate::store::items::WantedItem> =
        want.iter().map(|w| (w.name.as_str(), w)).collect();

    assert_eq!(
        by["Graded Only"].needs,
        vec!["base"],
        "on file at +3 and nowhere else: the ungraded rung is missing, \
                and it is the only reading that carries no within-grade progress"
    );
    assert_eq!(
        by["Never Shot"].needs,
        vec!["tooltip", "icon"],
        "nothing on file at all says tooltip, never base — there are no \
                rungs to distinguish yet"
    );
    assert!(
        !by.contains_key("Complete"),
        "a base reading and an icon is nothing left to want"
    );

    // The item it is easiest to get wrong: `Graded Only` has facts, so the
    // pre-3-September query dropped it. Its being here at all is the change.
    assert!(
        want.iter().any(|w| w.name == "Graded Only"),
        "an item with readings but none at the base rung must be on the list"
    );

    // And the slug is the page's address, not the display name's.
    //
    // These two are the same string for almost every row here, which is why
    // it went unnoticed: only an item whose *name* carries a grade tells
    // them apart, and that happens exactly on the rows this gap adds. Five
    // real ones did, and each handed the parser a 404 --
    // /item/blessed_champion_arrows_7 for a page that lives at
    // /item/blessed_champion_arrows.
    assert_eq!(
        by["Graded Name +7"].needs,
        vec!["base"],
        "photographed only at +7: the base rung is what is missing"
    );
    assert_eq!(
        by["Graded Name +7"].slug, "graded_name",
        "the grade is not part of an item's address, so the slug of a \
                graded name must still open the item's page"
    );
}

/// The narrowed page-key sets are the whole set, cut to what was asked.
///
/// `/quests` and a quest's own page used to be handed every item, creature
/// and zone key on the site so the view could ask a few hundred times whether
/// a name has a page --- three unions over the whole corpus for one
/// screenful. They now ask about the names they hold, and this is what says
/// the answer did not change: for every key the whole set contains, the
/// narrowed form agrees, and it invents nothing.
#[test]
fn a_narrowed_page_key_set_is_the_whole_one_cut_to_the_question() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&a_bundle_of_everything::everything("someone"), "one", 1_000)
        .unwrap();

    // A key nothing on the site has. It must come back in none of the three,
    // or a link would be drawn to a page that does not exist --- which is the
    // one failure these sets exist to prevent.
    let absent = "no such thing anywhere".to_string();

    // One key of each kind, plus the absent one. One rather than three: the
    // everything bundle carries three items, two creatures and two zones, so
    // asking for one is the only ask that still leaves something out.
    let cut = |whole: &std::collections::BTreeSet<String>, what: &str| {
        assert!(
            whole.len() > 1,
            "the fixture has {} {what}, so narrowing cannot leave anything out \
             and this proves nothing",
            whole.len()
        );
        let want: std::collections::BTreeSet<String> = whole.iter().take(1).cloned().collect();
        let mut ask = want.clone();
        ask.insert(absent.clone());
        (ask, want)
    };

    let whole = s.item_page_keys().unwrap();
    let (ask, want) = cut(&whole, "items");
    assert_eq!(
        s.item_pages_among(&ask).unwrap(),
        want,
        "the narrowed item keys are not the whole set cut to the question"
    );

    let whole = s.npc_page_keys().unwrap();
    let (ask, want) = cut(&whole, "creatures");
    assert_eq!(s.npc_pages_among(&ask).unwrap(), want);

    let whole = s.zone_page_keys().unwrap();
    let (ask, want) = cut(&whole, "zones");
    assert_eq!(s.zone_pages_among(&ask).unwrap(), want);

    // Nothing asked is nothing answered, and asked without a query: `IN ()`
    // is a syntax error on both engines, so an empty page must not reach one.
    let none: std::collections::BTreeSet<String> = Default::default();
    assert!(s.item_pages_among(&none).unwrap().is_empty());
    assert!(s.npc_pages_among(&none).unwrap().is_empty());
    assert!(s.zone_pages_among(&none).unwrap().is_empty());
}

/// Every arm of the three key sets survives the nav's `EXISTS` rewrite.
///
/// `keys::any_of` derives the cheap question from the constants rather than
/// keeping a fourth list, which is the point: there is no copy for somebody
/// to forget to add an arm to. What it does depend on is how the constants
/// are *written* — it matches `UNION SELECT` on one line, so an arm split
/// across a newline after `UNION` would keep its `UNION` and go on paying
/// for the deduplication.
///
/// That failure is silent and only costs milliseconds, which is exactly the
/// kind of thing nobody finds again. So it is measured here: every `UNION` in
/// each set is an arm the rewrite reached.
#[test]
fn the_nav_rewrites_every_arm_of_every_key_set() {
    let gate = keys::RecipeGate::new(true);
    for (what, sql) in [
        ("items", keys::item_keys(&gate)),
        ("creatures", keys::npc_keys()),
        ("zones", keys::zone_keys()),
    ] {
        let arms = sql.matches("UNION SELECT").count();
        assert!(
            arms > 0,
            "{what} has no union to rewrite, so this proves nothing"
        );
        assert_eq!(
            sql.matches("UNION").count(),
            arms,
            "{what} has an arm `any_of` cannot see -- a newline after UNION -- \
             so it still deduplicates the whole set to answer a yes/no question"
        );

        let asked = keys::any_of(&sql);
        assert_eq!(
            asked.matches("UNION ALL SELECT").count(),
            arms,
            "{what}: the rewrite reached {} of {arms} arms",
            asked.matches("UNION ALL SELECT").count()
        );
        assert!(
            asked.starts_with("SELECT EXISTS"),
            "{what}: the rewrite must stop at the first row, not count them"
        );
    }
}

/// The nav's answer, held against the counts, at both ends of the range.
///
/// The cheap question is only trustworthy while it agrees with the expensive
/// one, and it has to agree in both directions: an empty store must not offer
/// a section, and a full one must offer every section it has rows for.
/// `every_read_reaches_rows_behind_the_gate_and_in_front_of_it` holds the two
/// against each other on the full fixture; this holds the empty end, which no
/// fixture-based test can reach.
#[test]
fn the_nav_offers_a_section_exactly_when_the_count_does() {
    let mut s = Store::scratch().unwrap();

    let nothing = s.present(50, &[]).unwrap();
    assert!(
        nothing.is_empty(),
        "an empty store offers a section in the bar, and every link in it 404s"
    );
    assert_eq!(nothing, s.sections(50, &[]).unwrap().present());

    s.ingest(&a_bundle_of_everything::everything("someone"), "one", 1_000)
        .unwrap();

    let present = s.present(50, &[]).unwrap();
    assert_eq!(
        present,
        s.sections(50, &[]).unwrap().present(),
        "the EXISTS rewrite and the counts disagree about what the site holds"
    );
    // Named rather than left to the equality above: the three that were
    // rewritten are the three worth asserting reached rows, so this cannot
    // pass by both halves answering "nothing".
    for section in ["items", "npcs", "zones"] {
        assert!(
            present.has(section),
            "{section} is not offered on the everything bundle"
        );
    }
}
