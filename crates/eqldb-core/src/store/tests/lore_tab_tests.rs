use super::*;

/// A Description-tab reading, as the item arrives on the site.
fn stats(evidence: &str) -> crate::bundle::ItemFacts {
    crate::bundle::ItemFacts {
        item: "Abalone Gorget".into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        tier: 0,
        source: "screenshot".into(),
        evidence: evidence.into(),
        slot: "Neck".into(),
        size: "SMALL".into(),
        weight: Some(0.5),
        flags: vec!["Lore".into(), "No Trade".into()],
        classes: vec!["ALL".into()],
        ..Default::default()
    }
}

/// The Lore tab of the same item, photographed a few seconds later and
/// arriving in a batch of its own -- which is what a window accepted from
/// the review queue always is.
fn lore(item: &str, text: &str, evidence: &str) -> crate::bundle::ItemFacts {
    crate::bundle::ItemFacts {
        item: item.into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        tier: 0,
        source: "screenshot".into(),
        evidence: evidence.into(),
        lore: text.into(),
        ..Default::default()
    }
}

/// A bundle that read the tooltips and is replacing them wholesale.
fn send(store: &mut Store, id: &str, at: i64, facts: Vec<crate::bundle::ItemFacts>) {
    let mut b = Bundle::new("someone", at);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = facts;
    store.ingest(&b, id, at).unwrap();
}

/// A bundle carrying tooltip rows that does *not* declare the source.
///
/// Which is the shape that reaches the merge at all. A bundle declaring
/// `item_facts` is saying "I read them and these are all of them", so the
/// ingest empties the contributor's rows before writing -- there is
/// nothing left to add lore to, and that is the declared meaning rather
/// than a bug. `POST /api/bundle` takes a bundle from anyone holding a
/// token, and one carrying rows for a source it does not declare skips
/// the clear and lands on the `ON CONFLICT` instead. That is the path the
/// two incidents in `TABLE_SOURCES`'s comment came down, and it is the
/// one a Lore tab does damage on.
fn send_undeclared(store: &mut Store, id: &str, at: i64, facts: Vec<crate::bundle::ItemFacts>) {
    let mut b = Bundle::new("someone", at);
    b.sources = Some(vec!["history".into()]);
    b.item_facts = facts;
    store.ingest(&b, id, at).unwrap();
}

/// The incident, reproduced. Before this, the second bundle left the row
/// carrying its lore and nothing else: slot, size, flags and classes all
/// blanked by the `ON CONFLICT` setting every column from a row that
/// stated none of them.
#[test]
fn a_lore_reading_does_not_blank_the_stats_already_on_file() {
    let mut store = Store::scratch().unwrap();
    send(&mut store, "bundle-1", 1_000, vec![stats("EQ002238.jpg")]);
    send_undeclared(
        &mut store,
        "bundle-2",
        2_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );

    let facts = store.item_facts("Abalone Gorget").unwrap();
    assert_eq!(facts.len(), 1, "one item, one reading of it");
    let f = &facts[0];
    assert_eq!(f.lore, "A gorget of abalone shell", "the lore arrived");
    assert_eq!(f.slot, "Neck", "and the slot survived it");
    assert_eq!(f.size, "SMALL");
    assert_eq!(f.flags, vec!["Lore".to_string(), "No Trade".to_string()]);
    assert_eq!(f.classes, vec!["ALL".to_string()]);
}

/// Both screenshots, because they check different halves of the row.
#[test]
fn the_lore_tab_is_added_to_the_evidence_rather_than_replacing_it() {
    let mut store = Store::scratch().unwrap();
    send(&mut store, "bundle-1", 1_000, vec![stats("EQ002238.jpg")]);
    send_undeclared(
        &mut store,
        "bundle-2",
        2_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );
    assert_eq!(
        store.item_facts("Abalone Gorget").unwrap()[0].evidence,
        "EQ002238.jpg, EQ002239.jpg"
    );
}

/// Re-sending the same Lore tab must not stack its name up.
#[test]
fn the_same_lore_tab_twice_names_its_screenshot_once() {
    let mut store = Store::scratch().unwrap();
    send(&mut store, "bundle-1", 1_000, vec![stats("EQ002238.jpg")]);
    let l = lore(
        "Abalone Gorget",
        "A gorget of abalone shell",
        "EQ002239.jpg",
    );
    send_undeclared(&mut store, "bundle-2", 2_000, vec![l.clone()]);
    send_undeclared(&mut store, "bundle-3", 3_000, vec![l]);
    assert_eq!(
        store.item_facts("Abalone Gorget").unwrap()[0].evidence,
        "EQ002238.jpg, EQ002239.jpg"
    );
}

/// The seven items whose only reading is a Lore tab -- the motes and the
/// unlock tokens, which print no stats at all. Nothing is on file to
/// apply the lore to, so the reading is stored as it stands.
#[test]
fn a_lore_reading_for_an_item_with_nothing_on_file_is_stored_whole() {
    let mut store = Store::scratch().unwrap();
    send(
        &mut store,
        "bundle-1",
        1_000,
        vec![lore(
            "Mote of Potential",
            "Strengthens the potential of an item",
            "EQ003000.jpg",
        )],
    );
    let facts = store.item_facts("Mote of Potential").unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].lore, "Strengthens the potential of an item");
    assert_eq!(facts[0].evidence, "EQ003000.jpg");
}

/// The other half, and the reason the `ON CONFLICT` was left alone: a
/// re-reading of the *window* still replaces, so a person correcting a
/// field the reader wrongly filled can still empty it. A blanket merge
/// would have made every wrong value permanent.
#[test]
fn a_full_reading_still_replaces_the_one_before_it() {
    let mut store = Store::scratch().unwrap();
    send(&mut store, "bundle-1", 1_000, vec![stats("EQ002238.jpg")]);
    let mut corrected = stats("EQ002238.jpg");
    corrected.flags = vec![]; // the reader saw a flag that is not there
    corrected.size = String::new();
    // Undeclared, so this lands on the `ON CONFLICT` rather than on the
    // clear -- the same path the lore rows above take, which is the one
    // where a `continue` past the insert could have broken it.
    send_undeclared(&mut store, "bundle-2", 2_000, vec![corrected]);

    let f = &store.item_facts("Abalone Gorget").unwrap()[0];
    assert!(f.flags.is_empty(), "a correction can still clear a field");
    assert_eq!(f.size, "");
    assert_eq!(f.slot, "Neck", "and leaves the rest as it was");
}

/// A Lore tab applied to one grade is not applied to another. `tier` is
/// part of the row's key and the item at `+4` is a different row.
#[test]
fn a_lore_reading_does_not_reach_another_grade() {
    let mut store = Store::scratch().unwrap();
    let mut graded = stats("EQ002240.jpg");
    graded.item = "Abalone Gorget +4".into();
    graded.tier = 4;
    send(
        &mut store,
        "bundle-1",
        1_000,
        vec![stats("EQ002238.jpg"), graded],
    );
    send_undeclared(
        &mut store,
        "bundle-2",
        2_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );

    let facts = store.item_facts("Abalone Gorget").unwrap();
    let base = facts.iter().find(|f| f.tier == 0).expect("the base rung");
    let plus = facts.iter().find(|f| f.tier == 4).expect("the +4 rung");
    assert_eq!(base.lore, "A gorget of abalone shell");
    assert_eq!(
        base.slot, "Neck",
        "and the base rung kept its own reading too"
    );
    assert_eq!(
        plus.lore, "",
        "the grade was not photographed and claims nothing"
    );
    assert_eq!(plus.slot, "Neck", "and keeps its own reading");
}

/// `lore_only` decides all of this, so what it answers is the whole rule.
#[test]
fn what_counts_as_a_reading_of_the_lore_tab_alone() {
    let l = lore(
        "Abalone Gorget",
        "A gorget of abalone shell",
        "EQ002239.jpg",
    );
    assert!(l.lore_only());

    let mut with_a_stat = l.clone();
    with_a_stat.slot = "Neck".into();
    assert!(
        !with_a_stat.lore_only(),
        "a slot makes it a reading of the item"
    );

    let mut with_a_flag = l.clone();
    with_a_flag.flags = vec!["No Trade".into()];
    assert!(!with_a_flag.lore_only(), "so does a flag");

    // A note is the Description tab's body text. Same shape as lore, and
    // emphatically not the same field.
    let mut with_a_note = l.clone();
    with_a_note.note = "Made by a jeweller".into();
    assert!(!with_a_note.lore_only());

    let mut no_lore = l.clone();
    no_lore.lore = String::new();
    assert!(!no_lore.lore_only(), "nothing to apply");

    let mut blank_lore = l.clone();
    blank_lore.lore = "   \n ".into();
    assert!(!blank_lore.lore_only(), "whitespace is not lore");
}

/// The comparison is against the struct, so a field added tomorrow makes
/// a reading carrying it a reading of the item -- without anybody
/// remembering to add it to a list. This is the property that a list of
/// field names would not have, and it fails *safe*: the worst a new field
/// can do is send a lore window down the ordinary insert.
#[test]
fn any_other_field_set_makes_it_a_reading_of_the_item() {
    let l = lore(
        "Abalone Gorget",
        "A gorget of abalone shell",
        "EQ002239.jpg",
    );
    let mut one_off = l.clone();
    one_off.socket_note = "anything at all".into();
    assert!(!one_off.lore_only());
    let mut numeric = l.clone();
    numeric.capacity = Some(1);
    assert!(!numeric.lore_only());
}

/// Not every item has a Lore tab, and the column that says so is what
/// stops an item with no lore looking like a gap.
///
/// Three states, and the third is the one that matters: `Some(true)` the
/// window showed two tabs, `Some(false)` it showed one, `None` no tab row
/// was read. Every reading taken before 5 September is `None`.
#[test]
fn whether_an_item_has_a_lore_tab_survives_the_round_trip() {
    let mut store = Store::scratch().unwrap();
    let mut has = stats("EQ002238.jpg");
    has.has_lore_tab = Some(true);
    let mut hasnt = stats("EQ004000.jpg");
    hasnt.item = "Bone Chips".into();
    hasnt.has_lore_tab = Some(false);
    let unknown = stats("EQ005000.jpg"); // an older reading: states nothing
    let mut unknown = unknown;
    unknown.item = "Chunk of Meat".into();

    send(&mut store, "b1", 1_000, vec![has, hasnt, unknown]);
    let g = |n: &str| store.item_facts(n).unwrap()[0].has_lore_tab;
    assert_eq!(g("Abalone Gorget"), Some(true));
    assert_eq!(
        g("Bone Chips"),
        Some(false),
        "one tab: there is no lore to shoot"
    );
    assert_eq!(g("Chunk of Meat"), None, "not false -- nobody looked");
}

/// A Lore window states that the tab exists, because it is looking at it.
/// It must still count as a reading of the lore alone, or `lore_only`
/// sends it down the ordinary insert and it blanks the item's stats --
/// the exact wipe this pair of methods exists to prevent.
#[test]
fn a_lore_window_stating_its_own_tab_is_still_lore_only() {
    let mut l = lore(
        "Abalone Gorget",
        "A gorget of abalone shell",
        "EQ002239.jpg",
    );
    l.has_lore_tab = Some(true);
    assert!(l.lore_only());

    let mut store = Store::scratch().unwrap();
    send(&mut store, "b1", 1_000, vec![stats("EQ002238.jpg")]);
    send_undeclared(&mut store, "b2", 2_000, vec![l]);
    let f = &store.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(f.slot, "Neck", "the stats survived it");
    assert_eq!(f.lore, "A gorget of abalone shell");
    assert_eq!(f.has_lore_tab, Some(true), "and the tab is now on file");
}

/// A reading that states nothing must not unsay one that did. The merge
/// uses COALESCE for this: an older Lore window carrying no tab count
/// would otherwise erase what the Description window established.
#[test]
fn a_lore_window_that_states_no_tab_count_does_not_erase_one() {
    let mut store = Store::scratch().unwrap();
    let mut first = stats("EQ002238.jpg");
    first.has_lore_tab = Some(true);
    send(&mut store, "b1", 1_000, vec![first]);
    // States no tab count at all -- the shape every pre-existing reading has.
    send_undeclared(
        &mut store,
        "b2",
        2_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );
    assert_eq!(
        store.item_facts("Abalone Gorget").unwrap()[0].has_lore_tab,
        Some(true),
        "silence is not a retraction"
    );
}

/// The merge and its read, on PostgreSQL.
///
/// The merge was new SQL, and new SQL is SQLite-only until something runs
/// it against PostgreSQL: `rowid` passed the whole suite here and failed
/// on eqldb-dev. Both statements are exercised, the read as well as the
/// write -- `COUNT(*)` is `bigint`, and `MAX(evidence)` over no rows is
/// the case the `COALESCE` exists for.
#[test]
fn a_lore_tab_merges_into_the_reading_and_reads_back() {
    let mut store = Store::scratch().unwrap();

    // Carries the tab count, so the BOOLEAN column is exercised.
    let mut first = stats("EQ002238.jpg");
    first.has_lore_tab = Some(true);
    send(&mut store, "b1", 1_000, vec![first]);
    // The item with nothing on file, so the miss branch -- the one
    // reading `MAX(evidence)` over no rows -- runs too.
    send_undeclared(
        &mut store,
        "b2",
        2_000,
        vec![lore(
            "Mote of Potential",
            "Strengthens an item",
            "EQ003000.jpg",
        )],
    );
    send_undeclared(
        &mut store,
        "b3",
        3_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );

    for item in ["Abalone Gorget", "Mote of Potential"] {
        assert_eq!(
            store.item_facts(item).unwrap().len(),
            1,
            "{item}: one reading"
        );
    }
    // And the merge really happened, rather than having done nothing.
    let g = &store.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(g.lore, "A gorget of abalone shell");
    assert_eq!(g.slot, "Neck");
    assert_eq!(g.evidence, "EQ002238.jpg, EQ002239.jpg");
    // A BOOLEAN column reaching an Option<bool> is new SQL on the read
    // side too, and the COALESCE in the merge above is where it would
    // fail.
    assert_eq!(g.has_lore_tab, Some(true));
    let mote = &store.item_facts("Mote of Potential").unwrap()[0];
    assert_eq!(mote.lore, "Strengthens an item");
    assert_eq!(
        mote.has_lore_tab, None,
        "a reading that stated nothing reads back as nothing, not false"
    );
}

/// EQLDB-291: the other order. A Description reading carries no lore -- the
/// lore is on the other tab -- so its empty field is "not read here", and
/// laying it after the Lore tab must not blank what that tab put there.
/// Kilij Plans and Lock of Hair lost their lore on production this way.
#[test]
fn a_description_reading_after_the_lore_tab_keeps_the_lore() {
    let mut store = Store::scratch().unwrap();
    send(&mut store, "bundle-1", 1_000, vec![stats("EQ002238.jpg")]);
    send_undeclared(
        &mut store,
        "bundle-2",
        2_000,
        vec![lore(
            "Abalone Gorget",
            "A gorget of abalone shell",
            "EQ002239.jpg",
        )],
    );
    let mut again = stats("EQ002240.jpg");
    again.size = "MEDIUM".into();
    send_undeclared(&mut store, "bundle-3", 3_000, vec![again]);

    let f = &store.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(f.size, "MEDIUM", "the Description reading was laid");
    assert_eq!(f.lore, "A gorget of abalone shell", "and the lore stayed");
}
