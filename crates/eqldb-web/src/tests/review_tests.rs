use eqldb_core::reading::Reading;
use std::collections::HashMap;

fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn reading() -> Reading {
    let mut r = Reading {
        crop: "ocr_004088_0.png".into(),
        record: serde_json::json!({
            "item": "Chensfa's Fangs",
            "classes": ["MNK", "BST"],
            "weight": 0.5,
            "skill": "Hand to Hand"
        }),
        fields: serde_json::json!({"item": {"score": 0.855, "raw": "Chensfa's Fangs"}}),
        needs_review: vec!["item".into()],
        ..Default::default()
    };
    r.check().unwrap();
    r
}

#[test]
fn a_correction_lands_and_is_recorded_as_one() {
    let mut r = reading();
    super::apply_edits(&mut r, &form(&[("f.item", "Cherista's Fangs")]));
    assert_eq!(r.record["item"], serde_json::json!("Cherista's Fangs"));
    assert_eq!(r.edited, vec!["item".to_string()]);
    // And the parser's answer is still there to compare against.
    assert_eq!(
        r.original.unwrap()["item"],
        serde_json::json!("Chensfa's Fangs")
    );
}

/// A box left exactly as it was is not an edit.
///
/// Every field on the page is submitted on every save, so without this
/// every accept would record every field as corrected -- and `edited` is
/// what the workstation writes into `ocr_accepted.jsonl`, where it is the
/// only record of what a person changed.
#[test]
fn submitting_a_field_unchanged_does_not_mark_it_edited() {
    let mut r = reading();
    super::apply_edits(
        &mut r,
        &form(&[
            ("f.item", "Chensfa's Fangs"),
            ("f.classes", "MNK, BST"),
            ("f.weight", "0.5"),
            ("f.skill", "Hand to Hand"),
        ]),
    );
    assert!(
        r.edited.is_empty(),
        "unchanged fields were recorded as edits: {:?}",
        r.edited
    );
}

#[test]
fn a_list_comes_back_a_list_and_a_number_a_number() {
    let mut r = reading();
    super::apply_edits(
        &mut r,
        &form(&[("f.classes", "MNK, BST, WAR"), ("f.weight", "4")]),
    );
    assert_eq!(
        r.record["classes"],
        serde_json::json!(["MNK", "BST", "WAR"])
    );
    assert_eq!(r.record["weight"], serde_json::json!(4));
}

/// An emptied box takes the field out rather than blanking it.
#[test]
fn clearing_a_field_removes_it() {
    let mut r = reading();
    super::apply_edits(&mut r, &form(&[("f.skill", "  ")]));
    assert!(r.record.get("skill").is_none(), "{}", r.record);
    assert_eq!(r.edited, vec!["skill".to_string()]);
}

/// The other half of what a person can see and the parser cannot.
#[test]
fn a_field_the_reader_missed_can_be_added() {
    let mut r = reading();
    super::apply_edits(
        &mut r,
        &form(&[("add.name", "lore"), ("add.value", "Bixie Stinger")]),
    );
    assert_eq!(r.record["lore"], serde_json::json!("Bixie Stinger"));
    assert!(r.edited.contains(&"lore".to_string()));

    // A JSON literal is read as one, which is what makes `stats` typeable.
    let mut r = reading();
    super::apply_edits(
        &mut r,
        &form(&[
            ("add.name", "stats"),
            ("add.value", r#"[{"name":"AC","value":8}]"#),
        ]),
    );
    assert_eq!(
        r.record["stats"],
        serde_json::json!([{"name": "AC", "value": 8}])
    );
}

/// A reading carrying the field this page draws as rows.
fn with_stats() -> Reading {
    let mut r = reading();
    r.record["stats"] = serde_json::json!([
        {"name": "HP", "value": 30},
        {"name": "Mana", "value": 30},
        {"name": "Strength", "value": 16}
    ]);
    r.original = None;
    r.check().unwrap();
    r
}

/// The rows a person did not touch come back byte-identical.
///
/// The same rule as `submitting_a_field_unchanged_does_not_mark_it_edited`
/// and it bites harder here: a window with twelve stats submits twelve
/// pairs on every save, so a round trip that is not exact would record
/// every accept as having corrected the whole stat list.
#[test]
fn submitting_stat_rows_unchanged_does_not_mark_them_edited() {
    let mut r = with_stats();
    let before = r.record["stats"].clone();
    super::apply_edits(
        &mut r,
        &form(&[
            ("s.stats.0.name", "HP"),
            ("s.stats.0.value", "30"),
            ("s.stats.1.name", "Mana"),
            ("s.stats.1.value", "30"),
            ("s.stats.2.name", "Strength"),
            ("s.stats.2.value", "16"),
            ("s.stats.3.name", ""),
            ("s.stats.3.value", ""),
        ]),
    );
    assert_eq!(r.record["stats"], before);
    assert!(
        r.edited.is_empty(),
        "unchanged stats were recorded as edits: {:?}",
        r.edited
    );
}

/// One digit, and the list keeps its order.
#[test]
fn a_stat_row_edit_lands_in_place() {
    let mut r = with_stats();
    super::apply_edits(
        &mut r,
        &form(&[
            ("s.stats.0.name", "HP"),
            ("s.stats.0.value", "35"),
            ("s.stats.1.name", "Mana"),
            ("s.stats.1.value", "30"),
            ("s.stats.2.name", "Strength"),
            ("s.stats.2.value", "16"),
        ]),
    );
    assert_eq!(
        r.record["stats"],
        serde_json::json!([
            {"name": "HP", "value": 35},
            {"name": "Mana", "value": 30},
            {"name": "Strength", "value": 16}
        ])
    );
    assert_eq!(r.edited, vec!["stats".to_string()]);
}

/// Emptying a row is how a stat the reader invented gets removed, and the
/// rows after it close up rather than leaving a hole.
#[test]
fn emptying_a_stat_row_deletes_that_stat() {
    let mut r = with_stats();
    super::apply_edits(
        &mut r,
        &form(&[
            ("s.stats.0.name", "HP"),
            ("s.stats.0.value", "30"),
            ("s.stats.1.name", ""),
            ("s.stats.1.value", ""),
            ("s.stats.2.name", "Strength"),
            ("s.stats.2.value", "16"),
        ]),
    );
    assert_eq!(
        r.record["stats"],
        serde_json::json!([
            {"name": "HP", "value": 30},
            {"name": "Strength", "value": 16}
        ])
    );
}

/// The blank row at the end is the only way to add a stat the reader
/// missed, which on an abstained field is the common case.
#[test]
fn the_blank_row_adds_a_stat() {
    let mut r = with_stats();
    super::apply_edits(
        &mut r,
        &form(&[
            ("s.stats.0.name", "HP"),
            ("s.stats.0.value", "30"),
            ("s.stats.1.name", "Mana"),
            ("s.stats.1.value", "30"),
            ("s.stats.2.name", "Strength"),
            ("s.stats.2.value", "16"),
            ("s.stats.3.name", "Agility"),
            ("s.stats.3.value", "9"),
        ]),
    );
    assert_eq!(
        r.record["stats"][3],
        serde_json::json!({"name": "Agility", "value": 9})
    );
    assert_eq!(r.edited, vec!["stats".to_string()]);
}

/// Every row emptied is the field being removed, which is what an emptied
/// text box means everywhere else on this page.
#[test]
fn clearing_every_stat_row_removes_the_field() {
    let mut r = with_stats();
    super::apply_edits(
        &mut r,
        &form(&[
            ("s.stats.0.name", ""),
            ("s.stats.0.value", ""),
            ("s.stats.1.name", ""),
            ("s.stats.1.value", ""),
            ("s.stats.2.name", ""),
            ("s.stats.2.value", ""),
        ]),
    );
    assert!(r.record.get("stats").is_none(), "{}", r.record);
    assert_eq!(r.edited, vec!["stats".to_string()]);
}

/// A value that is not a number stays what it was typed as, rather than
/// being dropped for not parsing.
#[test]
fn a_stat_value_that_is_not_a_number_survives() {
    let mut r = with_stats();
    super::apply_edits(
        &mut r,
        &form(&[("s.stats.0.name", "Haste"), ("s.stats.0.value", "36%")]),
    );
    assert_eq!(
        r.record["stats"][0],
        serde_json::json!({"name": "Haste", "value": "36%"})
    );
}

/// An empty add row adds nothing -- it is on every page and is usually
/// left alone.
#[test]
fn an_empty_add_row_adds_nothing() {
    let mut r = reading();
    let before = r.record.clone();
    super::apply_edits(&mut r, &form(&[("add.name", ""), ("add.value", "")]));
    assert_eq!(r.record, before);
    assert!(r.edited.is_empty());
}

/// Two sittings: the second must not erase what the first recorded.
#[test]
fn edits_accumulate_across_two_saves() {
    let mut r = reading();
    super::apply_edits(&mut r, &form(&[("f.item", "Cherista's Fangs")]));
    super::apply_edits(
        &mut r,
        &form(&[("f.item", "Cherista's Fangs"), ("f.weight", "4.5")]),
    );
    assert_eq!(r.edited, vec!["item".to_string(), "weight".to_string()]);
}

/// The fix-list has to name the window, the reason and the pixels --
/// those three are what make it actionable on the machine it is pasted
/// into, and a prompt missing any of them is a prompt asking somebody to
/// go and look the reading up.
#[test]
fn the_fix_list_carries_the_crop_the_reason_and_the_raw_text() {
    let mut r = reading();
    super::apply_edits(&mut r, &form(&[("f.item", "Cherista's Fangs")]));
    let row = eqldb_core::site::content::Content {
        id: "abcd".into(),
        kind: "item".into(),
        key: "cheristas_fangs".into(),
        state: eqldb_core::site::content::State::Rejected,
        payload: r.payload(),
        source: eqldb_core::site::content::Source::Ocr,
        author_id: String::new(),
        created: 0,
        updated: 0,
        decider_id: "editor".into(),
        decided: 1,
        note: "the tab is Description, not Lore".into(),
    };
    let text = crate::views::fix_prompt(&[(&row, r)]);
    assert!(text.contains("ocr_004088_0.png"), "{text}");
    assert!(text.contains("crops/ocr_004088_0.png"), "{text}");
    assert!(text.contains("the tab is Description, not Lore"), "{text}");
    assert!(
        text.contains("Chensfa's Fangs"),
        "the raw text is missing: {text}"
    );
    assert!(
        text.contains("Cherista's Fangs"),
        "the correction is missing: {text}"
    );
    // And it says what to do, not only what happened.
    assert!(text.contains("gold_eval.py"), "{text}");
}
