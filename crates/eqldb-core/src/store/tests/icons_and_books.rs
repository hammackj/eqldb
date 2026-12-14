//! Chosen icons over photographed ones, the wanted list's shops, and books.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// A person's choice outranks a matcher's guess, at every place an icon is read.
///
/// `item_icons` is keyed on `(contributor, base_key)`, so both rows exist at
/// once and every read asks for `LIMIT 1`. Until `ICON_PICK_FIRST` there was
/// no `ORDER BY`, so which one came back was the engine's business -- and the
/// picker would have looked broken exactly on the items that already had a
/// contributed icon, which is every item worth correcting.
#[test]
fn a_chosen_icon_beats_a_photographed_one() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO item_facts (contributor, item, base_key, slot, tier, source,
                                     evidence, flags, classes, races, size, skill,
                                     effects, note, lore, server, ruleset, level_needed,
                                     description, augment_slots, converts_to)
               VALUES ('t','Damask Robe','damask robe','','0','screenshot','','','','','','','','','','','legends',0,'','','');
             INSERT INTO item_icons (contributor, item, base_key, icon, score, gap)
               VALUES ('t','Damask Robe','damask robe',7703,0.61,0.01);",
        )
        .unwrap();

    assert_eq!(
        store.item_icon("Damask Robe").unwrap(),
        Some(7703),
        "the only row on file is the photographed one"
    );

    store
        .conn
        .execute_batch(
            "INSERT INTO item_icons (contributor, item, base_key, icon, score, gap)
               VALUES ('site-pick','Damask Robe','damask robe',838,0,0);",
        )
        .unwrap();

    assert_eq!(
        store.item_icon("Damask Robe").unwrap(),
        Some(838),
        "somebody looked at the window and chose 838; the match is what they were correcting"
    );
    // The same question, asked through the two queries that ask it as a
    // correlated subquery rather than on their own.
    let facts = store.item_facts("Damask Robe").unwrap();
    assert_eq!(facts.first().and_then(|f| f.icon), Some(838));
}

/// Laying the site's picks does not delete what anybody photographed.
#[test]
fn relaying_the_picks_leaves_contributed_icons_alone() {
    let mut store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO item_icons (contributor, item, base_key, icon)
               VALUES ('t','Damask Robe','damask robe',7703),
                      ('t','Iron Ration','iron ration',900);
             INSERT INTO item_icons (contributor, item, base_key, icon)
               VALUES ('site-pick','Damask Robe','damask robe',111),
                      ('site-pick','Iron Ration','iron ration',222);",
        )
        .unwrap();

    // The site now holds one pick, the other having been taken back.
    let picks = vec![(
        "damask robe".to_string(),
        "Damask Robe".to_string(),
        838i64,
        0.0f64,
        0.0f64,
        "eql_damask_robe.png".to_string(),
    )];
    let (gone, put) = store.replace_icon_picks(&picks).unwrap();
    assert_eq!((gone, put), (2, 1), "both old picks lifted, one laid");

    assert_eq!(store.item_icon("Damask Robe").unwrap(), Some(838));
    assert_eq!(
        store.item_icon("Iron Ration").unwrap(),
        Some(900),
        "un-picking fell back to what was photographed, rather than to nothing"
    );
    let n: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM item_icons WHERE contributor = 't'",
            &[],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2, "a promote deleted somebody's photographed icons");
}

/// The reserved name is spelled in two places and they have to agree.
///
/// `site::icons::PICKED_BY` is what the writer files a pick under and
/// `ICON_PICK_FIRST` is the `ORDER BY` that makes it win. The second is a SQL
/// literal, so the compiler cannot see the connection: if they drift, picks
/// are written and silently never preferred.
#[test]
fn the_reserved_contributor_is_spelled_the_same_in_the_order_by() {
    assert!(
        crate::store::items::ICON_PICK_FIRST
            .contains(&format!("'{}'", crate::site::icons::PICKED_BY)),
        "ICON_PICK_FIRST does not name {}",
        crate::site::icons::PICKED_BY
    );
}

/// A shop and a mob are different errands, and the list now says which.
///
/// `sources` merged them into one array of names with nothing to tell them
/// apart, so "who sells this" was a question the payload could be read as
/// answering and could not actually answer. A merchant has the item on the
/// counter at a known spot and will still have it tomorrow; a mob is a fight
/// somewhere, for whatever it happens to drop. For a pass that wants
/// pictures rather than loot that is the whole difference.
#[test]
fn a_wanted_item_says_which_of_its_sources_is_a_shop() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO drops (contributor, server, item, item_key, base_key, npc, npc_key,
                                zones, looted, quantity, first_seen, last_seen)
               VALUES ('t','freeport','Iron Ration','iron ration','iron ration',
                       'a rat','a rat','Befallen',5,5,0,0);
             INSERT INTO drop_places (contributor, server, item_key, base_key, npc_key,
                                      zone, zone_key, mode, difficulty, looted, quantity)
               VALUES ('t','freeport','iron ration','iron ration','a rat',
                       'Befallen','befallen','',0,5,5);
             INSERT INTO vendors (contributor, item, item_key, base_key, merchant, merchant_key,
                                  zone, unit_copper, bought, last_bought)
               VALUES ('t','Iron Ration','iron ration','iron ration',
                       'Klok Nylsi','klok nylsi','Freeport',9,1,0);
             -- And one nobody sells, so the empty case is checked too.
             INSERT INTO drops (contributor, server, item, item_key, base_key, npc, npc_key,
                                zones, looted, quantity, first_seen, last_seen)
               VALUES ('t','freeport','Rusty Dagger','rusty dagger','rusty dagger',
                       'a rat','a rat','Befallen',1,1,0,0);
             INSERT INTO drop_places (contributor, server, item_key, base_key, npc_key,
                                      zone, zone_key, mode, difficulty, looted, quantity)
               VALUES ('t','freeport','rusty dagger','rusty dagger','a rat',
                       'Befallen','befallen','',0,1,1);",
        )
        .unwrap();

    let want = store.items_wanted().unwrap();
    let by: std::collections::HashMap<&str, &crate::store::items::WantedItem> =
        want.iter().map(|w| (w.name.as_str(), w)).collect();

    let ration = by["Iron Ration"];
    assert_eq!(ration.sold_by, vec!["Klok Nylsi".to_string()]);
    // Still in `sources` as well: that array is every place the item comes
    // from and a caller reading it must keep seeing all of them.
    assert!(ration.sources.contains(&"Klok Nylsi".to_string()));
    assert!(ration.sources.contains(&"a rat".to_string()));

    assert!(
        by["Rusty Dagger"].sold_by.is_empty(),
        "a mob was reported as a shop"
    );
    assert_eq!(by["Rusty Dagger"].sources, vec!["a rat".to_string()]);
}

/// A book's pages land under the book, and blank ones do not land at all.
///
/// The nesting in `bundle::Book` is what makes a page's key the book's own
/// rather than a second folding of a name typed again, and this is where that
/// stops being a claim: two spellings of one title in one bundle are one book
/// here, because the title is spelt once per book and the pages reference it.
#[test]
fn a_books_pages_land_under_it_and_blank_pages_do_not() {
    use crate::bundle::{Book, BookPage};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.books.push(Book {
        name: "Guide to Blacksmithing".into(),
        pages: vec![
            BookPage {
                page: 1,
                text: "Blacksmithing is the art of".into(),
                evidence: "book_004337_00.png".into(),
            },
            BookPage {
                page: 2,
                text: "Talented blacksmiths can".into(),
                evidence: "book_004337_01.png".into(),
            },
            // The blank right-hand side of a book that ends on the left. A
            // real thing to photograph and nothing to record: stored, it
            // would be an empty page in the middle of the reading.
            BookPage {
                page: 3,
                text: "   ".into(),
                evidence: "".into(),
            },
            // And one whose number the reader could not make out. Not page
            // zero -- see `bundle::BookPage::page`.
            BookPage {
                page: 0,
                text: "Fire.".into(),
                evidence: "".into(),
            },
        ],
    });
    let stats = s.ingest(&b, "bundle", 1_000).unwrap();
    assert_eq!(stats.book_pages, 3, "the blank page was recorded");

    let pages = s.book_pages("Guide to Blacksmithing").unwrap();
    assert_eq!(
        pages.iter().map(|p| p.page).collect::<Vec<_>>(),
        vec![1, 2, 0],
        "unnumbered pages must not sort as page zero"
    );
    assert_eq!(pages[0].evidence, "book_004337_00.png");
    assert!(s.is_book("Guide to Blacksmithing").unwrap());

    // The book is one book however the title is cased, because the pages hang
    // off the key computed from the name the book states once.
    let list = s.books().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Guide to Blacksmithing");
    assert_eq!(list[0].pages, 3);
}

/// An ingest that never read a book does not delete the books.
///
/// The shape `TABLE_SOURCES` exists for, asked of the new tables. Without the
/// two entries a bundle of item tooltips -- which is what the OCR reader
/// sends -- would reach `may_replace`'s default of true and empty them.
#[test]
fn a_bundle_that_read_no_books_leaves_them_alone() {
    use crate::bundle::{Book, BookPage};
    let mut s = Store::scratch().unwrap();
    let mut first = Bundle::new("hammackj", 1_000);
    first.sources = Some(vec!["books".into()]);
    first.books.push(Book {
        name: "On Tailoring".into(),
        pages: vec![BookPage {
            page: 1,
            text: "TAILORING".into(),
            evidence: "".into(),
        }],
    });
    s.ingest(&first, "one", 1_000).unwrap();
    assert_eq!(s.books().unwrap().len(), 1);

    let mut second = Bundle::new("hammackj", 2_000);
    second.sources = Some(vec!["item_facts".into()]);
    s.ingest(&second, "two", 2_000).unwrap();
    assert_eq!(
        s.books().unwrap().len(),
        1,
        "a bundle that read no books deleted them"
    );

    // And one that did read books and found none no longer clears them
    // either. "I opened no book this session" is not a statement that the
    // library is empty, and it never was -- it was only ever readable as one
    // because the ingest had already deleted the shelf before asking.
    let mut third = Bundle::new("hammackj", 3_000);
    third.sources = Some(vec!["books".into()]);
    s.ingest(&third, "three", 3_000).unwrap();
    assert_eq!(s.books().unwrap().len(), 1, "a re-read emptied the shelf");
}

/// A numbered page sent again with different text replaces it.
///
/// The text was part of the key until EQLDB-249, so a corrected
/// transcription landed beside the one it corrected and the item page
/// printed the two as one person disagreeing with themself. Unnumbered pages
/// keep the text in their identity: two of them in one book are told apart
/// by nothing else.
#[test]
fn a_page_sent_again_replaces_what_its_sender_said_it_read() {
    use crate::bundle::{Book, BookPage};
    let mut s = Store::scratch().unwrap();
    let send = |s: &mut Store, at: i64, one: &str, loose: &str| {
        let mut b = Bundle::new("hammackj", at);
        b.books.push(Book {
            name: "Mixxy's Recipes".into(),
            pages: vec![
                BookPage {
                    page: 1,
                    text: one.into(),
                    evidence: format!("p1-{at}.png"),
                },
                BookPage {
                    page: 0,
                    text: loose.into(),
                    evidence: "".into(),
                },
            ],
        });
        s.ingest(&b, &format!("b{at}"), at).unwrap();
    };
    send(&mut s, 1_000, "Fat Ears", "Somewhere.");
    send(&mut s, 2_000, "Rat Ears", "Elsewhere.");

    let pages = s.book_pages("Mixxy's Recipes").unwrap();
    let one: Vec<_> = pages.iter().filter(|p| p.page == 1).collect();
    assert_eq!(one.len(), 1, "the corrected page landed beside the old one");
    assert_eq!(one[0].text, "Rat Ears");
    assert_eq!(one[0].evidence, "p1-2000.png");
    let loose: Vec<_> = pages.iter().filter(|p| p.page == 0).collect();
    assert_eq!(loose.len(), 2, "two unnumbered pages were folded into one");
}
