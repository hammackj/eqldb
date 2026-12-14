//! Tests for `store::book_search`: finding words inside a book's pages.

use super::*;
use crate::store::BookPageEdit;

fn store() -> Store {
    let s = Store::scratch().unwrap();
    s.conn
        .execute_batch(
            "INSERT INTO books (contributor, title, book_key)
               VALUES ('t', 'Mixxy''s Delicacies Vol 1', 'mixxy''s delicacies vol 1');
             INSERT INTO book_pages (contributor, book_key, page, text) VALUES
               ('t', 'mixxy''s delicacies vol 1', 1, 'Rat Ears
                 Combine a Rat Ear with spices.'),
               ('u', 'mixxy''s delicacies vol 1', 1, 'Rat Ears
                 Combine a Rat Ear with spices.'),
               ('t', 'mixxy''s delicacies vol 1', 2, 'Wolf Steaks: a Wolf Meat, salt, in an oven.'),
               ('t', 'mixxy''s delicacies vol 1', 0, 'A loose page about 100% wolf.');",
        )
        .unwrap();
    s
}

/// Case is ignored, the match is split out, and the title is the book's.
#[test]
fn a_word_on_a_page_finds_that_page() {
    let s = store();
    let hits = s.search_book_pages("wolf steaks", 10).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].title, "Mixxy's Delicacies Vol 1");
    assert_eq!(hits[0].page, 2);
    assert_eq!(hits[0].matched, "Wolf Steaks");
    assert_eq!(hits[0].before, "");
    assert_eq!(hits[0].after, ": a Wolf Meat, salt, in an oven.");
}

/// Two readings of one numbered page are one result, and an unnumbered page
/// is still found.
#[test]
fn one_page_read_twice_is_one_result() {
    let s = store();
    let hits = s.search_book_pages("rat ear", 10).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    // The line break inside the page reads as a space in the snippet.
    assert_eq!(hits[0].after, "s Combine a Rat Ear with spices.");

    let hits = s.search_book_pages("wolf", 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.page).collect::<Vec<_>>(), [2, 0]);
}

/// A reader's `%` is a character, not a wildcard; and too short finds nothing.
#[test]
fn a_percent_sign_is_literal_and_short_queries_find_nothing() {
    let s = store();
    let hits = s.search_book_pages("0% w", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].page, 0);
    assert!(s.search_book_pages("t%s", 10).unwrap().is_empty());
    assert!(s.search_book_pages("ra", 10).unwrap().is_empty());
}

/// An editor's correction is what is searched; the reading it replaced is not.
#[test]
fn a_corrected_page_is_searched_as_corrected() {
    let s = store();
    let fix = serde_json::to_value(BookPageEdit {
        book: "Mixxy's Delicacies Vol 1".into(),
        page: 2,
        text: "Wolf Ribs: a Wolf Meat, salt, in an oven.".into(),
        uncertain: false,
        untranslated: false,
    })
    .unwrap();
    s.promote_book_page(&fix).unwrap();
    assert!(s.search_book_pages("wolf steaks", 10).unwrap().is_empty());
    assert_eq!(s.search_book_pages("wolf ribs", 10).unwrap().len(), 1);
}

/// A long page is cut either side of the match, and says so.
#[test]
fn a_long_page_is_cut_around_the_match() {
    let text = format!("{} needle {}", "a".repeat(100), "b".repeat(100));
    let (before, m, after) = around(&text, "NEEDLE").unwrap();
    assert_eq!(m, "needle");
    assert!(
        before.starts_with('…') && before.ends_with(' '),
        "{before:?}"
    );
    assert!(after.starts_with(' ') && after.ends_with('…'), "{after:?}");
    assert_eq!(before.chars().count(), 1 + 60);
    // A character whose lowercase is longer does not shift the cut.
    assert_eq!(around("İstanbul wolf", "wolf").unwrap().1, "wolf");
}
