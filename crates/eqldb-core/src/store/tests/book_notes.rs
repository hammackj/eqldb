//! Tests for `store::book_notes`: tags and the recipes a book teaches.

use super::*;

fn store() -> Store {
    let s = Store::scratch().unwrap();
    s.conn
        .execute_batch(
            "INSERT INTO books (contributor, title, book_key)
               VALUES ('t', 'Mixxy''s Delicacies Vol 1', 'mixxy''s delicacies vol 1');
             INSERT INTO book_pages (contributor, book_key, page, text)
               VALUES ('t', 'mixxy''s delicacies vol 1', 1, 'Rat Ears');",
        )
        .unwrap();
    s
}

fn tags(kind: &str, skill: &str, obtainable: &str) -> serde_json::Value {
    serde_json::to_value(BookTags {
        book: "Mixxy's Delicacies Vol 1".into(),
        kind: kind.into(),
        tradeskill: skill.into(),
        expansion: "Legends".into(),
        obtainable: obtainable.into(),
    })
    .unwrap()
}

fn taught(product: &str, page: i64) -> serde_json::Value {
    serde_json::to_value(BookRecipeEdit {
        book: "Mixxy's Delicacies Vol 1".into(),
        product: product.into(),
        skill: "Baking".into(),
        page,
    })
    .unwrap()
}

/// Tags land, replace, list, and lift.
#[test]
fn a_books_tags_are_laid_replaced_and_lifted() {
    let s = store();
    assert_eq!(s.book_tags("Mixxy's Delicacies Vol 1").unwrap(), None);
    s.promote_book_tags(&tags("recipe", "Baking", "yes"))
        .unwrap();
    s.promote_book_tags(&tags("recipe", "Cooking", "yes"))
        .unwrap();
    let t = s.book_tags("Mixxy's Delicacies Vol 1").unwrap().unwrap();
    assert_eq!(t.tradeskill, "Cooking", "a second save did not replace");
    assert_eq!(t.expansion, "Legends");

    let list = s.books().unwrap();
    assert_eq!(list[0].kind, "recipe");
    assert_eq!(list[0].tradeskill, "Cooking");

    s.demote_book_tags(&tags("", "", "")).unwrap();
    assert_eq!(s.book_tags("Mixxy's Delicacies Vol 1").unwrap(), None);
    assert_eq!(s.books().unwrap()[0].kind, "");
}

/// `obtainable` is three answers, not free text.
#[test]
fn obtainable_is_yes_no_or_unknown() {
    let s = store();
    assert!(s.promote_book_tags(&tags("recipe", "", "maybe")).is_err());
    assert!(s.promote_book_tags(&tags("recipe", "", "")).is_ok());
}

/// An attribution reads from both ends, and lifting it takes both away.
#[test]
fn a_recipe_attributed_to_a_book_is_on_both_pages() {
    let s = store();
    s.promote_book_recipe(&taught("Rat Ear Pie", 3)).unwrap();
    s.promote_book_recipe(&taught("Unpaged Stew", 0)).unwrap();
    // Again, with a corrected page: replaces rather than adds.
    s.promote_book_recipe(&taught("Rat Ear Pie", 2)).unwrap();

    let book = s.book_recipes("Mixxy's Delicacies Vol 1").unwrap();
    assert_eq!(
        book.iter()
            .map(|r| (r.product.as_str(), r.page))
            .collect::<Vec<_>>(),
        vec![("Rat Ear Pie", 2), ("Unpaged Stew", 0)]
    );
    let cites = s.books_teaching("Rat Ear Pie").unwrap();
    assert_eq!(
        cites,
        vec![BookCitation {
            title: "Mixxy's Delicacies Vol 1".into(),
            page: 2
        }]
    );
    assert!(s.books_teaching("Something Else").unwrap().is_empty());

    s.demote_book_recipe(&taught("Rat Ear Pie", 0)).unwrap();
    assert!(s.books_teaching("Rat Ear Pie").unwrap().is_empty());
    assert_eq!(s.book_recipes("Mixxy's Delicacies Vol 1").unwrap().len(), 1);
}

/// A publish clears both, so the promote after it lays only what `site`
/// holds.
#[test]
fn clearing_the_overlay_lifts_tags_and_attributions() {
    let s = store();
    s.promote_book_tags(&tags("recipe", "Baking", "")).unwrap();
    s.promote_book_recipe(&taught("Rat Ear Pie", 3)).unwrap();
    s.clear_overlay().unwrap();
    assert_eq!(s.book_tags("Mixxy's Delicacies Vol 1").unwrap(), None);
    assert!(s.books_teaching("Rat Ear Pie").unwrap().is_empty());
}

/// An editor's uncertain flag rides on the page correction and is served.
#[test]
fn a_page_marked_uncertain_says_so() {
    let s = store();
    let edit = |uncertain| {
        serde_json::to_value(crate::store::BookPageEdit {
            book: "Mixxy's Delicacies Vol 1".into(),
            page: 1,
            text: "Rat Ears".into(),
            uncertain,
            untranslated: false,
        })
        .unwrap()
    };
    assert!(!s.book_pages("Mixxy's Delicacies Vol 1").unwrap()[0].uncertain);
    s.promote_book_page(&edit(true)).unwrap();
    let pages = s.book_pages("Mixxy's Delicacies Vol 1").unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].uncertain, "the flag did not reach the page");
    s.promote_book_page(&edit(false)).unwrap();
    assert!(!s.book_pages("Mixxy's Delicacies Vol 1").unwrap()[0].uncertain);
}

/// A page in a language nobody here reads keeps its text as captured and is
/// served marked untranslated; taking the mark off takes it off (EQLDB-183).
#[test]
fn a_page_marked_untranslated_keeps_its_text_and_says_so() {
    let s = store();
    let edit = |untranslated| {
        serde_json::to_value(crate::store::BookPageEdit {
            book: "Mixxy's Delicacies Vol 1".into(),
            page: 1,
            text: "Ghalr vok tessh".into(),
            uncertain: false,
            untranslated,
        })
        .unwrap()
    };
    s.promote_book_page(&edit(true)).unwrap();
    let pages = s.book_pages("Mixxy's Delicacies Vol 1").unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].untranslated, "the mark did not reach the page");
    assert!(!pages[0].uncertain, "untranslated leaked into uncertain");
    assert_eq!(pages[0].text, "Ghalr vok tessh");
    s.promote_book_page(&edit(false)).unwrap();
    assert!(!s.book_pages("Mixxy's Delicacies Vol 1").unwrap()[0].untranslated);
}

/// The book page's recipe list carries the attributions, and an editor's
/// page number wins over the note convention's for the same product.
#[test]
fn the_books_recipe_list_includes_attributions_and_prefers_them() {
    let s = store();
    s.conn
        .execute_batch(
            "INSERT INTO recipes (contributor, id, product, product_key, skill, skill_key,
                                  containers, notes, has_components)
               VALUES ('t', 'r1', 'Rat Ear Pie', 'rat ear pie', 'Baking', 'baking', '',
                       'Stated by Mixxy''s Delicacies Vol 1, page 4', 0);",
        )
        .unwrap();
    s.promote_book_recipe(&taught("Rat Ear Pie", 3)).unwrap();
    s.promote_book_recipe(&taught("Unpaged Stew", 0)).unwrap();
    let mut s = s;
    s.show_unpublished = true;
    let list = s.recipes_stated_by("Mixxy's Delicacies Vol 1").unwrap();
    assert_eq!(
        list.iter()
            .map(|r| (r.product.as_str(), r.page.as_str()))
            .collect::<Vec<_>>(),
        vec![("Rat Ear Pie", "3"), ("Unpaged Stew", "")]
    );
}
