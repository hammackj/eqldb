//! The recipe list and edit page (EQLDB-182): returning to where you were,
//! the filters, a list with no edit forms on it, and the form's new boxes.

use eqldb_core::store::RecipeMarks;

fn marks(product: &str, skill: &str, published: bool, verified: bool, draft: bool) -> RecipeMarks {
    RecipeMarks {
        key: format!("{product}/{skill}"),
        product: product.into(),
        skill: skill.into(),
        published,
        verified,
        draft,
        stated: true,
        combines: 0,
    }
}

/// A save or a mark goes back to the list it came from, filters and all, at
/// its row -- and nowhere else, whatever the form says.
#[test]
fn a_save_returns_to_the_filtered_list_at_its_row() {
    use super::recipe_back;
    assert_eq!(
        recipe_back(
            "/admin/recipes?skill=Baking&state=waiting",
            "Rat Ears",
            "Baking"
        ),
        "/admin/recipes?skill=Baking&state=waiting#r-rat_ears-baking"
    );
    // An anchor the form carried is replaced, not doubled.
    assert_eq!(
        recipe_back("/admin/recipes?skill=Baking#r-old", "Rat Ears", "Baking"),
        "/admin/recipes?skill=Baking#r-rat_ears-baking"
    );
    for bad in [
        "//evil.example/admin/recipes",
        "https://evil.example/admin/recipes",
        "/admin/recipesX",
        "/admin/recipe-builder",
        "/items",
        "/admin/recipes\nLocation: x",
        "",
    ] {
        assert_eq!(
            recipe_back(bad, "", ""),
            "/admin/recipes",
            "{bad:?} was believed"
        );
    }
}

/// The filters keep what they say and round-trip through the list's URL.
#[test]
fn the_filters_keep_what_they_name() {
    use crate::views::RecipeFilter;
    let rows = [
        marks("Rat Ears", "Baking", true, true, false),
        marks("Wolf Steaks", "Baking", false, false, true),
        marks("Adrenaline Tap", "Alchemy", true, false, false),
    ];
    let pick = |f: &RecipeFilter| {
        rows.iter()
            .filter(|m| f.keeps(m))
            .map(|m| m.product.as_str())
            .collect::<Vec<_>>()
    };
    let f = |skill: &str, state: &str, q: &str| RecipeFilter {
        skill: skill.into(),
        state: state.into(),
        q: q.into(),
    };
    assert_eq!(pick(&f("", "", "")).len(), 3);
    assert_eq!(pick(&f("baking", "", "")), ["Rat Ears", "Wolf Steaks"]);
    assert_eq!(
        pick(&f("", "waiting", "")),
        ["Wolf Steaks", "Adrenaline Tap"]
    );
    assert_eq!(pick(&f("", "released", "")), ["Rat Ears"]);
    assert_eq!(pick(&f("", "draft", "")), ["Wolf Steaks"]);
    assert_eq!(pick(&f("", "", "STEAK")), ["Wolf Steaks"]);

    assert_eq!(f("", "", "").url(), "/admin/recipes");
    assert_eq!(
        f("Baking", "waiting", "rat ears").url(),
        "/admin/recipes?skill=Baking&state=waiting&q=rat%20ears"
    );
}

/// The list draws no edit form: editing has its own page. Each row has an
/// anchor, and every mark and edit link carries the filtered list's URL.
#[test]
fn the_list_is_light_and_every_form_knows_its_way_back() {
    use crate::views::{recipe_review, Csrf, RecipeFilter};
    let rows = [
        marks("Rat Ears", "Baking", true, true, false),
        marks("Adrenaline Tap", "Alchemy", false, false, false),
    ];
    let filter = RecipeFilter {
        skill: "Baking".into(),
        ..Default::default()
    };
    let html =
        recipe_review(&Csrf(Some("t")), &rows, &["Alchemy", "Baking"], &filter).into_string();
    assert!(
        !html.contains("action=\"/admin/recipe-builder\""),
        "an edit form is back on the list"
    );
    assert!(
        !html.contains("<datalist"),
        "the item datalist is back on the list"
    );
    assert!(html.contains("id=\"r-rat_ears-baking\""), "{html}");
    assert!(
        !html.contains("Adrenaline Tap"),
        "the skill filter did not apply"
    );
    assert!(
        html.contains("name=\"back\" value=\"/admin/recipes?skill=Baking\""),
        "{html}"
    );
    assert!(
        html.contains("/admin/recipe-builder?product=Rat%20Ears&amp;skill=Baking&amp;back=%2Fadmin%2Frecipes%3Fskill%3DBaking"),
        "{html}"
    );
}

/// The edit page's new boxes reach the recipe: containers by comma or line,
/// notes by line, blanks dropped; and `full` is what says so.
#[test]
fn the_form_reads_every_box() {
    let body = "product=Rat+Ears&skill=Baking&trivial=20&yields=2&full=1\
                &containers=Mixing+Bowl%2C+Oven%0AStove&source=a+book\
                &notes=first%0A%0A+second+&item1=Rat+Ear&qty1=2&item3=Spices";
    let form: super::RecipeForm = serde_urlencoded::from_str(body).expect("parses");
    assert!(form.full.is_some());
    let r = form.into_recipe();
    assert_eq!(r.yields, Some(2));
    assert_eq!(r.containers, ["Mixing Bowl", "Oven", "Stove"]);
    assert_eq!(r.source, "a book");
    assert_eq!(r.notes, ["first", "second"]);
    assert_eq!(r.components.len(), 2);
    assert_eq!(r.components[0].qty, 2);
}

/// The edit page shows every recipe for the product as its own keyed form,
/// a blank one to add another, the datalists, and the way back.
#[test]
fn the_edit_page_draws_each_recipe_and_a_blank_one() {
    use crate::views::{recipe_edit, Csrf, RecipeEdit, Stated};
    use eqldb_core::store::{StatedComponent, StatedRecipe};
    let r = |item: &str| StatedRecipe {
        product: "Small Brick of High Quality Ore".into(),
        skill: "Blacksmithing".into(),
        components: vec![StatedComponent {
            item: item.into(),
            qty: 1,
        }],
        containers: vec!["Forge".into()],
        notes: vec!["one".into(), "two".into()],
        ..Default::default()
    };
    let stated = [r("Large Brick of High Quality Ore"), r("Rusty Sword")];
    let html = recipe_edit(&RecipeEdit {
        csrf: &Csrf(Some("t")),
        store: &Stated::Database,
        skills: &["Blacksmithing"],
        item_names: &["Rusty Sword".into()],
        containers: &["Forge".into()],
        product: "Small Brick of High Quality Ore",
        skill: "Blacksmithing",
        stated: &stated,
        fresh: None,
        fresh_key: "",
        refused: "",
        unmatched: &[],
        back: "/admin/recipes?skill=Blacksmithing#r-x",
    })
    .into_string();
    assert_eq!(
        html.matches("action=\"/admin/recipe-builder\"").count(),
        3,
        "{html}"
    );
    for s in &stated {
        let key = maud::html! { (s.key()) }.into_string();
        assert!(
            html.contains(&format!("name=\"was\" value=\"{key}\"")),
            "{key} has no form"
        );
    }
    assert!(
        html.contains("name=\"was\" value=\"\""),
        "no blank form to add another"
    );
    assert!(html.contains("Recipe 2 of 2"));
    assert!(html.contains("value=\"Forge\""), "containers not shown");
    assert!(
        html.contains(">one\ntwo</textarea>"),
        "notes not shown one per line: {html}"
    );
    assert!(html.contains("<datalist id=\"item-names\">"));
    assert!(html.contains("<datalist id=\"container-names\">"));
    assert!(html.contains("href=\"/admin/recipes?skill=Blacksmithing#r-x\""));
}
