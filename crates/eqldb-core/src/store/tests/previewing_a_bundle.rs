use super::*;

#[test]
fn it_counts_the_document_against_what_the_contributor_holds() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&bundle_with("hammackj", 3, 40), "b1", 1_000)
        .unwrap();

    let next = bundle_with("hammackj", 5, 60);
    let p = s.preview_bundle(&next).unwrap();

    assert_eq!(p.contributor, "hammackj");
    assert!(!p.complete, "an ordinary bundle is not complete");
    let drops = p.sections.iter().find(|x| x.table == "drops").unwrap();
    assert_eq!(drops.carried, 1);
    assert_eq!(
        drops.held, 1,
        "what they already hold is the other half of the answer"
    );
}

fn a_log(id: &str, character: &str) -> crate::LogSource {
    crate::LogSource {
        id: id.into(),
        character: character.into(),
        server: "freeport".into(),
        bytes: 1_000,
        last_seen: 2,
    }
}

/// One person, two machines, two names, the same log on both.
///
/// The failure `EQLDB-215` is about, and the only place it is visible
/// before it lands: the site sums `looted` across contributors, so the
/// same log arriving twice under two names doubles every count it
/// produced. Nothing else on this page can see it --- the census reads
/// "1 drop carried, 0 held", which is true of the sender and says
/// nothing about the person.
///
/// Worth noting what this does *not* depend on: the replace scope. Two
/// machines double-count whether the key is the contributor or a
/// contributor-and-install pair, because both machines really did state
/// the same evidence. Keying the ingest differently would not fix it.
#[test]
fn a_log_two_contributors_both_hold_is_named() {
    let mut s = Store::scratch().unwrap();
    let mut desktop = bundle_with("Corwin", 3, 40);
    desktop.logs.push(a_log("fp-9a3c", "Corwin"));
    s.ingest(&desktop, "b1", 1_000).unwrap();

    // The same person's laptop, sending under its own name because that
    // is what a second token gets you today.
    let mut laptop = bundle_with("Corwin-laptop", 3, 40);
    laptop.logs.push(a_log("fp-9a3c", "Corwin"));
    laptop.logs.push(a_log("fp-0001", "Corwin"));

    let p = s.preview_bundle(&laptop).unwrap();
    assert_eq!(
        p.shared_logs.len(),
        1,
        "the shared log was not spotted: {:?}",
        p.shared_logs
    );
    assert_eq!(p.shared_logs[0].id, "fp-9a3c");
    assert_eq!(p.shared_logs[0].character, "Corwin");
    assert_eq!(p.shared_logs[0].held_by, vec!["Corwin".to_string()]);
}

/// A contributor re-sending their own logs is the ordinary case.
///
/// Every complete bundle after the first carries every log that
/// contributor has ever parsed. Reporting those would put a warning on
/// every routine submission, which is how a warning stops being read.
#[test]
fn a_contributor_holding_their_own_log_is_not_shared() {
    let mut s = Store::scratch().unwrap();
    let mut first = bundle_with("Corwin", 3, 40);
    first.logs.push(a_log("fp-9a3c", "Corwin"));
    s.ingest(&first, "b1", 1_000).unwrap();

    let mut again = bundle_with("Corwin", 5, 60);
    again.logs.push(a_log("fp-9a3c", "Corwin"));
    assert!(
        s.preview_bundle(&again).unwrap().shared_logs.is_empty(),
        "a contributor re-sending their own log was reported as a clash"
    );

    // And a bundle with no logs at all asks nothing --- the OCR path
    // sends one of those on every released reading.
    let mut none = bundle_with("Corwin", 5, 60);
    none.logs.clear();
    assert!(s.preview_bundle(&none).unwrap().shared_logs.is_empty());
}

/// An empty section in a complete bundle is a statement, so it is shown.
#[test]
fn every_section_is_listed_even_the_empty_ones() {
    let s = Store::scratch().unwrap();
    let mut empty = Bundle::new("somebody", 1_000);
    empty.complete = true;
    let p = s.preview_bundle(&empty).unwrap();

    assert!(p.sections.len() >= 20, "only {} sections", p.sections.len());
    assert_eq!(p.carried(), 0);
    assert!(
        p.sections
            .iter()
            .any(|x| x.table == "drops" && x.carried == 0),
        "the section that says the drops are empty is missing"
    );
}

#[test]
fn a_bundle_with_no_contributor_is_refused() {
    let s = Store::scratch().unwrap();
    assert!(s.preview_bundle(&Bundle::new("  ", 1_000)).is_err());
}

/// New means new to the site, from anybody --- not new to this
/// contributor.
#[test]
fn new_counts_what_nobody_has_mentioned() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&bundle_with("hammackj", 3, 40), "b1", 1_000)
        .unwrap();

    // Somebody else, sending the same drop plus one nobody has seen.
    let mut theirs = bundle_with("a stranger", 1, 1);
    theirs
        .drops
        .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
            "Cloak Of Flames",
        ));
    let p = s.preview_bundle(&theirs).unwrap();

    assert!(
        p.new_items.contains(&"cloak of flames".to_string()),
        "the item nobody has seen is not listed as new: {:?}",
        p.new_items
    );
    assert!(
        !p.new_items.contains(&"rusty dagger".to_string()),
        "an item hammackj already sent is being called new: {:?}",
        p.new_items
    );
}

/// Base keys, so a grade is not an arrival --- and the newbie asterisk is.
///
/// Two rules that look alike and are opposites. `Rusty Dagger +1` is the
/// same item at a higher grade and `base_key` folds the tier away, so a
/// bundle full of graded drops does not report an item family as new
/// once per tier. `Backpack*` is a *different item*, id 32601, and the
/// asterisk must never be folded: reporting it as already known would
/// hide the arrival of an item the site has never held.
#[test]
fn a_grade_is_not_new_and_the_newbie_asterisk_is() {
    let mut s = Store::scratch().unwrap();
    let mut first = Bundle::new("hammackj", 1_000);
    for item in ["Rusty Dagger", "Backpack"] {
        first
            .drops
            .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
                item,
            ));
    }
    s.ingest(&first, "b1", 1_000).unwrap();

    let mut next = Bundle::new("hammackj", 2_000);
    for item in ["Rusty Dagger +1", "Backpack*"] {
        next.drops
            .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
                item,
            ));
    }
    let p = s.preview_bundle(&next).unwrap();

    assert!(
        !p.new_items.iter().any(|k| k.starts_with("rusty dagger")),
        "a grade of a known item read as an arrival: {:?}",
        p.new_items
    );
    assert!(
        p.new_items.contains(&"backpack*".to_string()),
        "the newbie item was folded into the ordinary one: {:?}",
        p.new_items
    );
}

/// The page and the ingest have to agree about what is in the document.
///
/// Two implementations of the same count, in two credentials, and this is
/// the only thing holding them together. Checked on the sections where
/// the ingest reports a number of its own.
#[test]
fn the_preview_and_the_ingest_agree_on_what_arrived() {
    let mut s = Store::scratch().unwrap();
    let b = a_bundle_of_everything::everything("someone");

    let p = s.preview_bundle(&b).unwrap();
    let did = s.ingest(&b, "one", 1_000).unwrap();

    let carried = |table: &str| {
        p.sections
            .iter()
            .find(|x| x.table == table)
            .unwrap()
            .carried
    };
    assert_eq!(carried("drops"), did.drops, "drops");
    assert_eq!(carried("kills"), did.kills, "kills");
    assert_eq!(carried("vendors"), did.vendors, "vendors");
    assert_eq!(carried("creatures"), did.creatures, "creatures");
    assert_eq!(carried("recipes"), did.recipes, "recipes");
    assert_eq!(carried("quests"), did.quests, "quests");
    assert_eq!(carried("achievements"), did.achievements, "achievements");
    assert_eq!(carried("item_facts"), did.item_facts, "item_facts");
    assert_eq!(carried("markers"), did.markers, "markers");
    assert_eq!(carried("faction_hits"), did.faction_hits, "faction_hits");
    assert_eq!(carried("turnins"), did.turnins, "turnins");
    assert_eq!(carried("considers"), did.considers, "considers");
    assert_eq!(carried("spawn_rules"), did.spawn_rules, "spawn_rules");
    assert_eq!(carried("item_icons"), did.item_icons, "item_icons");
    assert_eq!(carried("book_pages"), did.book_pages, "book_pages");
}

/// And the preview taken *after* an ingest reports it as already held.
#[test]
fn what_is_held_is_read_back_after_the_ingest() {
    let mut s = Store::scratch().unwrap();
    let b = a_bundle_of_everything::everything("someone");
    s.ingest(&b, "one", 1_000).unwrap();

    let p = s.preview_bundle(&b).unwrap();
    for x in p.filled() {
        if x.carried > 0 {
            assert!(
                x.held > 0,
                "{} carries {} and the site reports holding none of it",
                x.table,
                x.carried
            );
        }
    }
}

/// Every table an ingest can write has a section, or is exempt on purpose.
///
/// The first field bundle this page was shown carried 40,449 rows and the
/// page's own total said 23,222 --- 42% short, because `creature_melee`,
/// `item_ids` and `zone_shortnames` had no section. That is worse than
/// printing nothing: a reader checking a suspicious bundle against the
/// sender's own count finds two numbers and no reason for the gap.
///
/// So the list is pinned. A table added to `INGEST_CLEARS` and not to the
/// preview fails here, and the only way past is to name it below with a
/// reason --- which is the point, since every name below is a judgement
/// somebody made rather than an oversight.
#[test]
fn every_table_an_ingest_writes_is_counted_or_deliberately_not() {
    let src = include_str!("../preview.rs");
    let (_, rest) = src
        .split_once("let carried: &[(&'static str, &'static str, usize)] = &[")
        .expect("the section table");
    // The end of the literal, found by the bracket rather than by the
    // bracket at a particular indentation: the list moved out of
    // `preview_bundle` into a free function, lost four spaces, and this
    // test failed for the one reason a source-reading test must not ---
    // the source being formatted differently.
    let table = &rest[..rest.find("];").expect("the section table's end")];

    // Child tables. Each is rows nested inside a parent the page already
    // counts -- a recipe's components, a book's pages, an item's stats
    // -- so a section for one would count the same document twice and
    // read as a second thing having arrived.
    //
    // `book_pages` is the exception that proves it is a judgement: pages
    // are counted, because a book with no pages and a book with forty are
    // different submissions and the parent count cannot say which.
    const NESTED: &[&str] = &[
        "raid_encounters",
        "class_armor",
        "class_armor_slots",
        "recipe_components",
        "recipe_tools",
        "quest_items",
        "spawn_defaults",
        "observed_components",
        "item_facts_stats",
        "item_augments",
        "item_effects",
    ];
    // Not evidence. `standard` is the reference data an export carries and
    // `bundles` is the ingest's own record of itself; neither is something
    // a reader decides about.
    const NOT_EVIDENCE: &[&str] = &["standard", "bundles"];

    let mut missing = Vec::new();
    for t in crate::store::ingest::INGEST_CLEARS
        .iter()
        .chain(eqldb_core_never_cleared())
    {
        if NESTED.contains(t) || NOT_EVIDENCE.contains(t) {
            continue;
        }
        if !table.contains(&format!("\"{t}\"")) {
            missing.push(*t);
        }
    }
    assert!(
        missing.is_empty(),
        "these tables an ingest writes have no section on the bundle page, \
             so a bundle carrying only them reads as empty: {missing:?}"
    );

    // `item_ids` is append-only, so it is in neither list above and the
    // loop cannot reach it -- and it was one of the three the field
    // bundle's total was short by. Named here for that reason: the rule
    // above covers what an ingest *clears*, and this covers what it
    // writes without clearing.
    for t in ["item_ids", "creature_melee", "zone_shortnames"] {
        assert!(
            table.contains(&format!("\"{t}\"")),
            "{t} has no section, and a field bundle is mostly {t}"
        );
    }
}

fn eqldb_core_never_cleared() -> impl Iterator<Item = &'static &'static str> {
    crate::bundle::NEVER_CLEARED.iter()
}
