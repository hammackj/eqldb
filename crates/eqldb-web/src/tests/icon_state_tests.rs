/// A wanted row says whether a screenshot would help: nothing ranked, a
/// clear ranking waiting for approval, or an unclear one.
#[test]
fn icon_state_names_what_the_icon_waits_on() {
    assert_eq!(super::icon_state(None), "none");
    assert_eq!(super::icon_state(Some(true)), "ranked");
    assert_eq!(super::icon_state(Some(false)), "below_bar");
}

/// The field is on a row that needs an icon and absent from one that
/// does not, rather than `null` on every row.
#[test]
fn icon_state_is_absent_where_no_icon_is_needed() {
    let mut w = eqldb_core::store::WantedItem {
        name: "Bloodstained Key".into(),
        slug: "bloodstained_key".into(),
        needs: vec!["icon"],
        seen: 1,
        zones: vec![],
        sources: vec![],
        sold_by: vec![],
        icon_state: Some("ranked"),
        key: "bloodstained key".into(),
    };
    let v = serde_json::to_value(&w).unwrap();
    assert_eq!(v["icon_state"], "ranked");
    assert!(
        v.get("key").is_none(),
        "the join key leaked into the answer: {v}"
    );
    w.icon_state = None;
    assert!(serde_json::to_value(&w)
        .unwrap()
        .get("icon_state")
        .is_none());
}

/// An icon riding on a queued reading is in review, not missing: the
/// parser sends the matcher's answer with every window, and an item it
/// just sent must not read `none` and be asked for again.
#[test]
fn a_queued_readings_icon_counts_as_in_review() {
    let reading = |item: &str, icon: Option<i64>, score: f64, gap: f64| {
        eqldb_core::reading::Reading::from_payload(&serde_json::json!({
            "crop": format!("{item}.png"), "record": {"item": item},
            "icon": icon, "icon_score": score, "icon_gap": gap,
        }))
        .unwrap()
    };
    let queued = [
        reading("Drake Lava Powder", Some(1121), 0.93, 0.21),
        reading("Putrid Bile", Some(733), 0.71, 0.01),
        reading("Plate Belt Mold", None, 0.0, 0.0),
        // Unclear here, clear in the import: the clear one stands.
        reading("Fishing Grubs", Some(926), 0.70, 0.01),
    ];
    let mut ranked: std::collections::BTreeMap<String, bool> =
        [("fishing grubs".to_string(), true)].into();
    super::fold_queued_icons(&mut ranked, &queued);
    let state = |k: &str| super::icon_state(ranked.get(k).copied());
    assert_eq!(state("drake lava powder"), "ranked");
    assert_eq!(state("putrid bile"), "below_bar");
    assert_eq!(state("plate belt mold"), "none");
    assert_eq!(state("fishing grubs"), "ranked");
}
