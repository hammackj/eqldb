use super::*;

fn assets() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn an_abilitys_key_is_the_crops_spelling() {
    assert_eq!(ability_icon_key("Over Channel"), "over_channel");
    assert_eq!(ability_icon_key("Bind Wound"), "bind_wound");
    assert_eq!(ability_icon_key("  Heroic Leap "), "heroic_leap");
    assert_eq!(
        ability_icon_key("Spell-Blade  Stance"),
        "spell_blade_stance"
    );
    assert_eq!(ability_icon_key("Who"), "who");
}

/// Every icon in the file reaches a page and draws something.
///
/// A key no ability is called would be an icon that silently never
/// shows, and a number past the sheets would be a hole with nothing
/// behind it. Checked against the committed files, not a fixture,
/// because the failure is in the data.
#[test]
fn every_ability_icon_names_an_ability_and_a_sheet_that_exists() {
    let icons = ability_icons(&assets());
    assert!(icons.len() >= 39, "read {} icons", icons.len());
    let names: Vec<String> = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(assets().join("abilities.json")).unwrap(),
    )
    .unwrap()["abilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| ability_icon_key(a["name"].as_str().unwrap()))
        .collect();
    // The sheets are extracted from an installed client and not committed,
    // so a fresh clone has none; a set that is there must be whole.
    let sheets = assets().join(format!(
        "spells/{}/spells",
        eqldb_core::bundle::SITE_GAME.slug()
    ));
    for (k, n) in &icons {
        assert!(names.contains(k), "{k} is not an ability on file");
        let slot = eqldb_core::spells::IconSlot::of(*n);
        let sheet = sheets.join(format!("{:02}.png", slot.sheet));
        assert!(
            !sheets.is_dir() || sheet.exists(),
            "{k}: icon {n} is on {sheet:?}, which is missing"
        );
    }
    // The two refused by eye stay refused.
    assert!(!icons.contains_key("cleave"));
    assert!(!icons.contains_key("yell"));
}

/// The icon reaches both places an ability is drawn, and only when there
/// is one.
#[test]
fn an_ability_with_an_icon_draws_it() {
    let mut a = eqldb_core::store::AbilityView {
        name: "Bind Wound".into(),
        ..Default::default()
    };
    let none = views::ability(&a, false).into_string();
    assert!(!none.contains("/static/spells/"), "{none}");

    a.icon = Some(2252);
    let page = views::ability(&a, false).into_string();
    assert!(page.contains("/static/spells/spells/63.png"), "{page}");
    let list = views::abilities(std::slice::from_ref(&a), &[]).into_string();
    assert!(list.contains("/static/spells/spells/63.png"), "{list}");
}

/// Every figure in `reincarnation-ranks.json` reaches a row of /reincarnation,
/// and fills a placeholder that row's passive has.
///
/// The join is by the window's title, so a misspelt key is a figure that
/// silently never shows -- and a placeholder number the sentence does not
/// use is a misread one. Checked against the committed files, through the
/// handler's own join.
#[test]
fn every_reincarnation_figure_lands_on_a_placeholder() {
    let ranks = crate::spell_pages::reincarnation_ranks(&assets());
    assert!(ranks.len() >= 33, "read {} AAs", ranks.len());
    let mut r: crate::spell_pages::Reincarnation = serde_json::from_str(
        &std::fs::read_to_string(assets().join("reincarnation.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        r.attach_ranks(&ranks),
        ranks.len(),
        "a title matched no row"
    );
    let rows = r
        .classes
        .iter()
        .chain(&r.others)
        .map(|c| (&c.class, &c.passive, &c.ranks))
        .chain(r.races.iter().map(|x| (&x.race, &x.passive, &x.ranks)));
    for (name, passive, v) in rows {
        let Some(v) = v else { continue };
        assert!(v.max > 0, "{name}: no rank count");
        for (rank, vals) in &v.ranks {
            assert!(
                *rank >= 1 && *rank <= v.max,
                "{name}: rank {rank} of {}",
                v.max
            );
            for n in vals.keys() {
                assert!(
                    passive.contains(&format!("#{n}")),
                    "{name}: #{n} is not in {passive:?}"
                );
            }
        }
    }
}
