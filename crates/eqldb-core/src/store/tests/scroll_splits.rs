use super::*;

/// A scroll's window, as the OCR pipeline sends it.
fn scroll(item: &str, level_needed: &str, evidence: &str) -> crate::bundle::ItemFacts {
    crate::bundle::ItemFacts {
        item: item.into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        tier: 0,
        source: "screenshot".into(),
        evidence: evidence.into(),
        size: "SMALL".into(),
        weight: Some(0.1),
        level_needed: level_needed.into(),
        ..Default::default()
    }
}

fn send(store: &mut Store, facts: Vec<crate::bundle::ItemFacts>) {
    let mut b = Bundle::new("hammackj", 100);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = facts;
    store.ingest(&b, "b1", 100).unwrap();
}

#[test]
fn a_one_class_scroll_is_named_for_its_class() {
    assert_eq!(
        scroll_class_name("Spell: Bounce", "WIZ(44)").as_deref(),
        Some("Spell: Bounce (WIZ)")
    );
    // The constant's spelling, whatever case the reader produced.
    assert_eq!(
        scroll_class_name("spell: bounce", " ENC(43) ").as_deref(),
        Some("Spell: Bounce (ENC)")
    );
    // Several classes is the shared scroll.
    assert_eq!(
        scroll_class_name("Spell: Gravity Flux", "WIZ(43) ENC(36)"),
        None
    );
    // A scroll with one id is one item, whatever its window says.
    assert_eq!(scroll_class_name("Spell: Minor Healing", "CLR(1)"), None);
    // Nothing a reader could mangle into a class.
    for bad in [
        "",
        "WIZ",
        "WIZ()",
        "WIZ(4a)",
        "Wiz(44)",
        "WIZARD(44)",
        "ALL",
    ] {
        assert_eq!(scroll_class_name("Spell: Bounce", bad), None, "{bad:?}");
    }
    assert_eq!(
        scroll_base_name("Spell: Bounce (WIZ)"),
        Some("Spell: Bounce")
    );
    assert_eq!(scroll_base_name("Spell: Bounce"), None);
    assert_eq!(scroll_base_name("Bixie Stinger (Sky)"), None);
}

/// Before the split the second reading took the first one's key and
/// replaced it: production showed Spell: Bounce as ENC(43) only.
#[test]
fn two_class_copies_of_one_scroll_keep_both_readings() {
    let mut s = Store::scratch().unwrap();
    send(
        &mut s,
        vec![
            scroll("Spell: Bounce", "ENC(43)", "EQ001044.jpg"),
            scroll("Spell: Bounce", "WIZ(44)", "EQ003079.jpg"),
            scroll("Spell: Gravity Flux", "WIZ(43) ENC(36)", "EQ001084.jpg"),
            scroll("Spell: Gravity Flux", "WIZ(43)", "EQ003057.jpg"),
        ],
    );

    for (page, level) in [
        ("Spell: Bounce (ENC)", "ENC(43)"),
        ("Spell: Bounce (WIZ)", "WIZ(44)"),
        ("Spell: Gravity Flux", "WIZ(43) ENC(36)"),
        ("Spell: Gravity Flux (WIZ)", "WIZ(43)"),
    ] {
        let p = s
            .item(page, None)
            .unwrap()
            .unwrap_or_else(|| panic!("{page}"));
        assert_eq!(p.name, page);
        let read: Vec<_> = p.facts.iter().map(|f| f.level_needed.as_str()).collect();
        assert_eq!(read, [level], "{page}");
    }

    let base = s.item("Spell: Gravity Flux", None).unwrap().unwrap();
    assert_eq!(base.scroll_copies, ["Spell: Gravity Flux (WIZ)"]);
    let wiz = s.item("Spell: Bounce (WIZ)", None).unwrap().unwrap();
    assert_eq!(wiz.scroll_copies, ["Spell: Bounce", "Spell: Bounce (ENC)"]);
    // An ordinary item has no copies to link.
    send(
        &mut s,
        vec![scroll("Spell: Minor Healing", "CLR(1)", "EQ1.jpg")],
    );
    let plain = s.item("Spell: Minor Healing", None).unwrap().unwrap();
    assert!(plain.scroll_copies.is_empty());
}

/// A retraction has to find the row under the name the write chose.
#[test]
fn a_class_copy_can_be_retracted() {
    let mut s = Store::scratch().unwrap();
    let wiz = scroll("Spell: Bounce", "WIZ(44)", "EQ003079.jpg");
    send(&mut s, vec![wiz.clone()]);
    assert_eq!(s.retract_item_reading(&wiz, "hammackj").unwrap(), 1);
    assert!(s.item("Spell: Bounce (WIZ)", None).unwrap().is_none());
}

/// No icon row can name a class copy, so it wears its scroll's icon, and
/// the wanted list does not ask anybody to photograph one for it.
#[test]
fn a_class_copy_wears_its_scrolls_icon() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 100);
    b.sources = Some(vec!["item_facts".into(), "item_icons".into()]);
    b.item_facts = vec![
        scroll("Spell: Bounce", "ENC(43)", "EQ001044.jpg"),
        scroll("Spell: Bounce", "WIZ(44)", "EQ003079.jpg"),
    ];
    b.item_icons = vec![crate::bundle::ItemIcon {
        item: "Spell: Bounce".into(),
        icon: 504,
        score: 1.0,
        ..Default::default()
    }];
    s.ingest(&b, "b1", 100).unwrap();

    let page = s.item("Spell: Bounce (WIZ)", None).unwrap().unwrap();
    assert_eq!(page.icon, Some(504));
    assert_eq!(page.facts[0].icon, Some(504));
    assert_eq!(s.item_icon("Spell: Bounce (WIZ)").unwrap(), Some(504));
    let wanted = s.items_wanted().unwrap();
    for w in wanted
        .iter()
        .filter(|w| w.name.starts_with("Spell: Bounce"))
    {
        assert!(!w.needs.contains(&"icon"), "{} wants {:?}", w.name, w.needs);
    }
    // Not every parenthetical borrows: an exaltation is its own item.
    assert_eq!(
        icon_key("Wine Thief (Exaltation)"),
        "wine thief (exaltation)"
    );
    assert_eq!(icon_key("Spell: Bounce (WIZ) +1"), "spell: bounce");
}
