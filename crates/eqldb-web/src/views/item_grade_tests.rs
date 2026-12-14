use super::{grade_slider, item_tooltip};

fn sword(tier: u8, stats: &[(&str, i64)]) -> eqldb_core::store::ItemFactsView {
    eqldb_core::store::ItemFactsView {
        item: "Test Sword".into(),
        tier,
        slot: "Primary".into(),
        base_dmg: Some(10),
        weight: Some(8.0),
        stats: stats
            .iter()
            .map(|(n, v)| (n.to_string(), *v, None))
            .collect(),
        ..Default::default()
    }
}

/// A base item carries the SV Void row hidden, for the slider to show
/// from +1; it has none of its own until it is graded.
#[test]
fn a_base_item_carries_a_hidden_sv_void_row_and_a_movable_weight() {
    let html = item_tooltip(&sword(0, &[("Strength", 5)]), &[]).into_string();
    assert!(html.contains(r#"data-kind="void""#), "{html}");
    assert!(
        html.contains(r#"class="l grade-only" data-grade-row="void" hidden"#),
        "{html}"
    );
    assert!(
        html.contains(r#"data-kind="weight" data-base="8""#),
        "{html}"
    );
    // Even with no stats at all, a weapon gets the grid for it.
    let bare = item_tooltip(&sword(0, &[]), &[]).into_string();
    assert!(bare.contains(r#"data-kind="void""#), "{bare}");
}

/// A graded reading is what one copy read; the slider does not run from
/// it, so nothing hidden rides along. Nor where the base has SV Void.
#[test]
fn no_hidden_row_on_a_graded_reading_or_one_that_has_sv_void() {
    let graded = item_tooltip(&sword(3, &[("SV Void", 3)]), &[]).into_string();
    assert!(!graded.contains("grade-only"), "{graded}");
    let has = item_tooltip(&sword(0, &[("SV Void", 2)]), &[]).into_string();
    assert!(!has.contains("grade-only"), "{has}");
}

/// The scale reaches +11.
#[test]
fn the_slider_runs_to_plus_eleven() {
    let html = grade_slider().into_string();
    assert!(html.contains(r#"max="110""#), "{html}");
    assert!(html.contains(r#"label="+11""#), "{html}");
}

/// What the slider needs for the client's rules: how many stats let SV Void
/// grow, a fifth of the base for the stats Exaltation adds to, and a hidden
/// heroic number beside each attribute for +11 to fill.
#[test]
fn a_base_item_carries_what_plus_eleven_needs() {
    let html = item_tooltip(
        &sword(
            0,
            &[("Strength", 12), ("AC", 5), ("Attack", 10), ("HP Regen", 2)],
        ),
        &[],
    )
    .into_string();
    // Strength and HP Regen count; AC and Attack do not.
    assert!(
        html.contains(r#"data-kind="void" data-base="0" data-q="2""#),
        "{html}"
    );
    assert!(
        html.contains(r#"data-kind="stat" data-base="5" data-ex="5""#),
        "{html}"
    );
    assert!(
        html.contains(r#"data-kind="heroic" data-base="0" data-ex="12""#),
        "{html}"
    );
    assert!(
        html.contains(r#"data-kind="fixed" data-base="10""#),
        "{html}"
    );
    assert!(
        html.contains(r#"data-kind="regen" data-base="2""#),
        "{html}"
    );
    // Strength's own number takes no fifth: that goes to its heroic.
    assert!(
        html.contains(r#"data-kind="stat" data-base="12">"#),
        "{html}"
    );
}

/// A graded reading has no slider, so it carries no hidden heroic.
#[test]
fn a_graded_reading_has_no_hidden_heroic() {
    let html = item_tooltip(&sword(3, &[("Strength", 15)]), &[]).into_string();
    assert!(!html.contains("data-grade-row"), "{html}");
}
