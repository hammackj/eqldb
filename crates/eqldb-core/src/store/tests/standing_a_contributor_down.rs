use crate::site::content;

fn seed(site: &mut crate::site::Site, who: &str, item: &str) {
    let reading = serde_json::json!({
        "crop": format!("{item}.png"),
        "shot_key": item,
        "contributor": who,
        "record": { "item": item, "slot": "NECK" },
    });
    site.state_content(
        content::ITEM,
        item,
        &reading,
        content::Source::Ocr,
        "",
        None,
    )
    .unwrap();
}

fn seeded() -> crate::site::Site {
    let mut site = crate::site::Site::scratch().unwrap();
    seed(&mut site, "someone", "Abalone Gorget");
    seed(&mut site, "someone else", "Rusty Dagger");
    site
}

#[test]
fn takes_down_that_persons_readings_and_nobody_elses() {
    let site = seeded();
    assert_eq!(site.live_of_kind(content::ITEM).unwrap().len(), 2);

    assert_eq!(
        site.stand_down_contributor("someone", "withdrawal", false)
            .unwrap(),
        1
    );

    let left = site.live_of_kind(content::ITEM).unwrap();
    assert_eq!(left.len(), 1);
    let r = crate::reading::Reading::from_payload(&left[0].payload).unwrap();
    assert_eq!(r.contributor, "someone else");
}

/// Down, not deleted. They are somebody's photographs, and an editor who
/// withdraws the wrong person wants them back rather than re-photographed.
#[test]
fn the_readings_become_drafts_rather_than_disappearing() {
    let site = seeded();
    site.stand_down_contributor("someone", "withdrawal", false)
        .unwrap();
    let versions = site.versions(content::ITEM, "Abalone Gorget").unwrap();
    assert_eq!(
        versions.len(),
        1,
        "the withdrawn reading is gone rather than stood down"
    );
    assert_eq!(versions[0].state, content::State::Draft);
    let r = crate::reading::Reading::from_payload(&versions[0].payload).unwrap();
    assert_eq!(
        r.contributor, "someone",
        "the payload survived the stand-down"
    );
}

#[test]
fn a_dry_run_counts_and_changes_nothing() {
    let site = seeded();
    assert_eq!(
        site.stand_down_contributor("someone", "withdrawal", true)
            .unwrap(),
        1
    );
    assert_eq!(site.live_of_kind(content::ITEM).unwrap().len(), 2);
}

/// Matched on the reading's own contributor, not on the payload text.
///
/// There is no `contributor` column --- `content` is keyed on the thing
/// being said, not on who saw it --- so the obvious implementation is a
/// `LIKE` against the JSON. That also matches an item whose *name*
/// contains the contributor's, and withdrawing somebody called "Rusty"
/// would take the Rusty Dagger reading with it.
#[test]
fn an_item_named_after_the_contributor_is_not_theirs() {
    let mut site = crate::site::Site::scratch().unwrap();
    seed(&mut site, "someone else", "Rusty Dagger");

    assert_eq!(
        site.stand_down_contributor("Rusty", "withdrawal", false)
            .unwrap(),
        0
    );
    assert_eq!(site.live_of_kind(content::ITEM).unwrap().len(), 1);
}

#[test]
fn an_empty_name_is_refused() {
    assert!(seeded()
        .stand_down_contributor("  ", "withdrawal", false)
        .is_err());
}
