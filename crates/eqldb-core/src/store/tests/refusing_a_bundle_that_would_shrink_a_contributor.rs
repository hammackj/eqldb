use super::*;

/// Two drops in, one drop back, complete: half the table gone.
fn two_drops(who: &str) -> Bundle {
    let mut b = bundle_with(who, 4, 40);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Cloth Shawl".into(),
        npc: "a decaying skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    });
    b
}

#[test]
fn it_refuses_and_names_the_rows() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&two_drops("hammackj"), "b1", 1_000).unwrap();
    assert_eq!(rows(&s, "drops"), 2);

    let mut shorter = bundle_with("hammackj", 4, 40);
    shorter.complete = true;
    let said = format!("{:#}", s.ingest(&shorter, "b2", 2_000).unwrap_err());

    assert!(said.contains("`drops`"), "it must name the table: {said}");
    assert!(said.contains("cloth shawl"), "it must name the row: {said}");
    assert!(
        said.contains("--allow-shrink"),
        "it must say the way past it: {said}"
    );
}

/// Refused means nothing happened, not "happened and complained".
#[test]
fn a_refusal_leaves_the_contributor_exactly_as_they_were() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&two_drops("hammackj"), "b1", 1_000).unwrap();

    let mut shorter = bundle_with("hammackj", 9, 90);
    shorter.complete = true;
    assert!(s.ingest(&shorter, "b2", 2_000).is_err());

    assert_eq!(rows(&s, "drops"), 2, "the refused ingest wrote anyway");
    let page = s.item("rusty dagger", None).unwrap().unwrap();
    assert_eq!(
        page.sources[0].looted, 4,
        "the refused ingest updated the rows it did carry --- a refusal has to \
             undo the whole of itself, not only the deletions"
    );
}

/// The 5 Sep shape: the table grows, and rows go away inside the growth.
///
/// This is the case a size check cannot see, and the reason the guard
/// snapshots keys instead of counting.
#[test]
fn it_sees_a_removal_hidden_inside_an_increase() {
    let mut s = Store::scratch().unwrap();

    // Four drops held.
    let mut first = Bundle::new("hammackj", 1_000);
    for item in [
        "Rusty Dagger",
        "Cloth Shawl",
        "Rusty Spear",
        "Rusty Bastard Sword",
    ] {
        first.drops.push(a_drop(item));
    }
    s.ingest(&first, "b1", 1_000).unwrap();
    assert_eq!(rows(&s, "drops"), 4);

    // Three of those, plus six new ones. Net +5 rows, one key gone.
    let mut grown = Bundle::new("hammackj", 2_000);
    grown.complete = true;
    for item in ["Rusty Dagger", "Rusty Spear", "Rusty Bastard Sword"] {
        grown.drops.push(a_drop(item));
    }
    for n in 0..6 {
        grown.drops.push(a_drop(&format!("Shiny Thing {n}")));
    }

    let said = format!("{:#}", s.ingest(&grown, "b2", 2_000).unwrap_err());
    assert!(
        said.contains("cloth shawl"),
        "a removal inside an increase went unseen --- exactly the 5 Sep shape: {said}"
    );
    assert_eq!(rows(&s, "drops"), 4, "and it did not happen");
}

/// Three of 5,623 is noise; the threshold is a share for that reason.
#[test]
fn a_small_share_goes_through_without_being_asked_about() {
    let mut s = Store::scratch().unwrap();
    let mut first = Bundle::new("hammackj", 1_000);
    for n in 0..40 {
        first.drops.push(a_drop(&format!("Thing {n}")));
    }
    s.ingest(&first, "b1", 1_000).unwrap();

    // 39 of 40 back: one removed, 2.5%.
    let mut nearly = Bundle::new("hammackj", 2_000);
    nearly.complete = true;
    for n in 1..40 {
        nearly.drops.push(a_drop(&format!("Thing {n}")));
    }
    let did = s
        .ingest(&nearly, "b2", 2_000)
        .expect("2.5% is under the threshold");
    assert_eq!(rows(&s, "drops"), 39);

    // Allowed, and still reported. Silence would make the next one a
    // surprise.
    assert!(
        did.shrank
            .iter()
            .any(|x| x.table == "drops" && x.removed == 1),
        "a permitted shrink still has to be said: {:?}",
        did.shrank
    );
}

/// An incomplete bundle removes nothing, so there is nothing to guard.
#[test]
fn an_incomplete_bundle_is_never_a_shrink() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&two_drops("hammackj"), "b1", 1_000).unwrap();

    let empty = Bundle::new("hammackj", 2_000);
    let did = s
        .ingest(&empty, "b2", 2_000)
        .expect("an incomplete bundle deletes nothing");
    assert!(did.shrank.is_empty(), "{:?}", did.shrank);
    assert_eq!(rows(&s, "drops"), 2);
}

/// The same complete bundle twice: idempotent, and not a shrink.
///
/// The property the whole contract rests on. If a re-ingest tripped the
/// guard, `--allow-shrink` would become the way everybody runs it.
#[test]
fn re_ingesting_the_same_complete_bundle_is_not_a_shrink() {
    let mut s = Store::scratch().unwrap();
    let mut b = two_drops("hammackj");
    b.complete = true;
    s.ingest(&b, "b1", 1_000).unwrap();
    let again = s
        .ingest(&b, "b2", 2_000)
        .expect("a re-ingest must not trip the guard");
    assert!(again.shrank.is_empty(), "{:?}", again.shrank);
    assert_eq!(rows(&s, "drops"), 2);
}

/// A contributor's first bundle holds nothing to remove.
#[test]
fn a_first_bundle_has_nothing_to_shrink() {
    let mut s = Store::scratch().unwrap();
    let mut b = two_drops("a stranger");
    b.complete = true;
    let did = s
        .ingest(&b, "b1", 1_000)
        .expect("a first bundle cannot shrink anybody");
    assert!(did.shrank.is_empty(), "{:?}", did.shrank);
}

/// One contributor's shrink is not another's.
#[test]
fn it_looks_only_at_the_bundles_own_contributor() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&two_drops("hammackj"), "b1", 1_000).unwrap();
    s.ingest(&two_drops("Rowan"), "b2", 1_000).unwrap();

    // Rowan states one drop, completely. hammackj still holds two, and
    // that is not Rowan's business.
    let mut shorter = bundle_with("Rowan", 4, 40);
    shorter.complete = true;
    assert!(s.ingest(&shorter, "b3", 2_000).is_err());

    let mut ok = two_drops("Rowan");
    ok.complete = true;
    let did = s
        .ingest(&ok, "b4", 2_000)
        .expect("Rowan re-stating everything is fine");
    assert!(did.shrank.is_empty(), "{:?}", did.shrank);
    assert_eq!(rows(&s, "drops"), 4);
}

/// Nothing in the document can turn the guard off.
///
/// The override is `--allow-shrink` on a person's own command and it is
/// the only way through. That distinction is the whole lesson of
/// `sources` and `may_replace`: those *were* fields on the bundle, they
/// authorised the deletions, and they are behind three data-loss
/// incidents on this board. A bundle asking to be allowed to delete more
/// is asking the wrong party.
#[test]
fn a_bundle_cannot_authorise_its_own_shrink() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&two_drops("hammackj"), "b1", 1_000).unwrap();

    let mut shorter = bundle_with("hammackj", 4, 40);
    shorter.complete = true;
    let mut wire = serde_json::to_value(&shorter).unwrap();
    for asking in ["allow_shrink", "allowShrink", "shrink_ok", "force"] {
        wire[asking] = serde_json::Value::Bool(true);
    }
    let asked: Bundle = serde_json::from_value(wire).expect("the extra fields are ignored");

    assert!(
        s.ingest(&asked, "b2", 2_000).is_err(),
        "a bundle talked its way past the guard"
    );
    assert_eq!(rows(&s, "drops"), 2);
}

pub(super) fn a_drop(item: &str) -> DropRow {
    DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: item.into(),
        npc: "a decaying skeleton".into(),
        zones: vec!["Befallen".into()],
        looted: 1,
        quantity: 1,
        grades: vec![(0, 1)],
        first_seen: 1,
        last_seen: 2,
    }
}
