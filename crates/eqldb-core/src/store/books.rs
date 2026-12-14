//! Books, read page by page off the window that shows them.
//!
//! # A book is an item
//!
//! `Guide to Blacksmithing` is a thing in your bags with a tooltip, a weight
//! and a price, and it is also nine pages of prose. Those are two photographs
//! of the same object, so the pages live beside the tooltip rather than in a
//! section of their own: a reader who wants to know what the book says is
//! already looking at the item.
//!
//! That is also what gates them. Books are read through `items`, which is the
//! section the release list already knows about, rather than a fourteenth key
//! nothing else needs.
//!
//! # Why disagreement is kept
//!
//! `book_pages` is contributor-keyed like `item_facts`, so two people who
//! photograph the same page both keep their rows. Where they transcribed it
//! the same way that is one line here; where they did not, it is two, and the
//! page says who said which. Folding them to one would be picking a winner
//! without saying so -- and a page of prose is exactly where a single wrong
//! glyph hides.

use crate::db_params as params;
use anyhow::{Context, Result};

use super::{items::OVERLAY_CONTRIBUTOR, keys::base_key, Store};

/// An editor's correction to one page, as `site.content` stores it.
///
/// Keyed on the book and the page number, so a second correction to the same
/// page replaces the first rather than standing beside it. Only numbered
/// pages: an unnumbered one has nothing but its text to be addressed by, and
/// the text is what is being corrected.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BookPageEdit {
    /// The book's name as the item page prints it.
    pub book: String,
    pub page: i64,
    pub text: String,
    /// The editor could not settle the reading, and the page says so.
    #[serde(default)]
    pub uncertain: bool,
    /// The page is in a language the reader could not read, and stands as
    /// it was captured (EQLDB-183).
    #[serde(default)]
    pub untranslated: bool,
}

impl BookPageEdit {
    /// The `site.content` key: one row per page of one book.
    pub fn content_key(&self) -> String {
        format!("{}|{}", base_key(self.book.trim()), self.page)
    }
}

/// One book, as a list needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct BookRow {
    pub title: String,
    /// The item's slug, because the book's page *is* the item's page.
    pub slug: String,
    /// Distinct page numbers on file. Unnumbered pages count as one between
    /// them, which is honest: nobody knows how many distinct pages they are.
    pub pages: i64,
    pub contributors: i64,
    /// What an editor says the book is, `""` where nobody has said.
    pub kind: String,
    /// The tradeskill it teaches, `""` where it teaches none or nobody said.
    pub tradeskill: String,
}

/// One page, as one contributor transcribed it.
#[derive(Debug, Clone, PartialEq)]
pub struct BookPageView {
    /// The number the client prints, or 0 for a page nobody numbered.
    pub page: i64,
    pub text: String,
    pub contributor: String,
    pub evidence: String,
    /// An editor read this page and could not settle it.
    pub uncertain: bool,
    /// An editor says the page is in a language nobody here has read.
    pub untranslated: bool,
}

impl BookPageView {
    /// What to call this page in a heading.
    ///
    /// A page number nobody read is not page zero, and printing "Page 0"
    /// would be this end inventing one.
    pub fn label(&self) -> String {
        if self.page > 0 {
            format!("Page {}", self.page)
        } else {
            "Unnumbered page".to_string()
        }
    }
}

impl Store {
    /// Every book with a page on file, most pages first.
    ///
    /// Ordered by size rather than alphabetically because the list is a list
    /// of transcription work: a book with nine pages is finished and one with
    /// two is a job somebody stopped halfway through, and the second is what
    /// the list is for.
    pub fn books(&self) -> Result<Vec<BookRow>> {
        let mut q = self.conn.prepare(
            "SELECT b.book_key, MIN(b.title),
                    (SELECT COUNT(DISTINCT p.page) FROM book_pages p
                      WHERE p.book_key = b.book_key),
                    COUNT(DISTINCT b.contributor),
                    COALESCE(MIN(t.kind), ''), COALESCE(MIN(t.tradeskill), '')
               FROM books b
               LEFT JOIN book_tags t ON t.book_key = b.book_key AND t.contributor = $1
              WHERE EXISTS (SELECT 1 FROM book_pages p WHERE p.book_key = b.book_key)
              GROUP BY b.book_key",
        )?;
        let rows = q.query_map(&params![OVERLAY_CONTRIBUTOR], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (key, title, pages, contributors, kind, tradeskill) = r?;
            out.push(BookRow {
                slug: crate::slug::slug(&key),
                title,
                pages,
                contributors,
                kind,
                tradeskill,
            });
        }
        // Sorted here rather than in SQL: the count is a correlated subquery
        // and ordering on it makes the two backends disagree about whether
        // that is allowed. Twenty books is not a sort worth pushing down.
        out.sort_by(|a, b| {
            b.pages
                .cmp(&a.pages)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        Ok(out)
    }

    /// The pages of one book, in reading order.
    ///
    /// Numbered pages first and in order, then the unnumbered ones. Spelled
    /// as a `CASE` rather than `ORDER BY (page = 0)` because SQLite yields an
    /// integer there and PostgreSQL a boolean.
    ///
    /// Takes the item's name, not a key, because every caller has the name:
    /// this is reached from the item page.
    pub fn book_pages(&self, item: &str) -> Result<Vec<BookPageView>> {
        let key = base_key(item);
        if key.is_empty() {
            return Ok(Vec::new());
        }
        // A page an editor corrected is served as corrected, alone: the
        // readings it replaced are still in the table, under whoever sent
        // them, and come back if the correction is taken away.
        let mut q = self.conn.prepare(
            "SELECT page, text, contributor, evidence, uncertain, untranslated FROM book_pages p
              WHERE book_key = $1
                AND (contributor = $2
                     OR NOT EXISTS (SELECT 1 FROM book_pages s
                                     WHERE s.book_key = p.book_key AND s.page = p.page
                                       AND s.page > 0 AND s.contributor = $2))
              ORDER BY CASE WHEN page = 0 THEN 1 ELSE 0 END, page, text, contributor",
        )?;
        let rows = q.query_map(&params![&key, OVERLAY_CONTRIBUTOR], |r| {
            Ok(BookPageView {
                page: r.get(0)?,
                text: r.get(1)?,
                contributor: r.get(2)?,
                evidence: r.get(3)?,
                uncertain: r.get(4)?,
                untranslated: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Lay an editor's correction to one page into `game`.
    ///
    /// Written as the overlay contributor's row for that page number, which
    /// [`Store::book_pages`] serves in place of every contributor's reading
    /// of the page. Nobody's transcription is touched: the correction sits
    /// over them, and `demote_book_page` lifts it off again.
    pub fn promote_book_page(&self, payload: &serde_json::Value) -> Result<()> {
        let e: BookPageEdit = serde_json::from_value(payload.clone())
            .context("this is not a correction to a page of a book")?;
        let bk = base_key(e.book.trim());
        let text = e.text.trim();
        anyhow::ensure!(!bk.is_empty(), "a page belongs to a book");
        anyhow::ensure!(
            e.page > 0,
            "only a numbered page can be corrected; an unnumbered one has \
             nothing but its text to be found by"
        );
        anyhow::ensure!(!text.is_empty(), "a page with no text is not a page");
        self.conn.execute(
            "INSERT INTO book_pages (contributor, book_key, page, text, evidence, uncertain, untranslated)
             VALUES ($1, $2, $3, $4, '', $5, $6)
             ON CONFLICT (contributor, book_key, page) WHERE page > 0 DO UPDATE SET
                    text = excluded.text,
                    uncertain = excluded.uncertain,
                    untranslated = excluded.untranslated",
            &params![OVERLAY_CONTRIBUTOR, &bk, e.page, text, e.uncertain, e.untranslated],
        )?;
        Ok(())
    }

    /// Lift a correction, so the page reads as its transcribers had it.
    pub fn demote_book_page(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(e) = serde_json::from_value::<BookPageEdit>(payload.clone()) else {
            return Ok(());
        };
        self.conn.execute(
            "DELETE FROM book_pages WHERE contributor = $1 AND book_key = $2 AND page = $3",
            &params![OVERLAY_CONTRIBUTOR, base_key(e.book.trim()), e.page],
        )?;
        Ok(())
    }

    /// Whether this item has any pages, for the item page to decide on a
    /// heading without reading the prose.
    pub fn is_book(&self, item: &str) -> Result<bool> {
        let key = base_key(item);
        if key.is_empty() {
            return Ok(false);
        }
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM book_pages WHERE book_key = $1",
            &params![&key],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A fresh database per call, not per line.
    ///
    fn stocked() -> Store {
        let store = Store::scratch().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO books (contributor, title, book_key)
                   VALUES ('t','Guide to Blacksmithing','guide to blacksmithing'),
                          ('u','Guide to Blacksmithing','guide to blacksmithing'),
                          ('t','On Tailoring','on tailoring'),
                          ('t','Nothing In It','nothing in it');
                 INSERT INTO book_pages (contributor, book_key, page, text, evidence)
                   VALUES ('t','guide to blacksmithing',2,'Second page.','b2.png'),
                          ('t','guide to blacksmithing',1,'First page.','b1.png'),
                          ('u','guide to blacksmithing',1,'Flrst page.','u1.png'),
                          ('t','guide to blacksmithing',0,'A page nobody numbered.',''),
                          ('t','on tailoring',1,'TAILORING','t1.png');",
            )
            .unwrap();
        store
    }

    /// Numbered pages in order, then the ones nobody numbered.
    ///
    /// An unnumbered page is not page zero. Sorting on the raw number would
    /// put it first, which is where a reader will believe it belongs.
    #[test]
    fn unnumbered_pages_come_last_and_say_so() {
        let s = stocked();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        assert_eq!(
            pages.iter().map(|p| p.page).collect::<Vec<_>>(),
            vec![1, 1, 2, 0]
        );
        assert_eq!(pages[0].label(), "Page 1");
        assert_eq!(pages[3].label(), "Unnumbered page");
    }

    fn edit(page: i64, text: &str) -> serde_json::Value {
        serde_json::to_value(BookPageEdit {
            book: "Guide to Blacksmithing".into(),
            page,
            text: text.into(),
            uncertain: false,
            untranslated: false,
        })
        .unwrap()
    }

    /// An editor's correction is what the page serves, alone, and lifting
    /// it brings back every transcription it covered.
    #[test]
    fn a_correction_replaces_every_reading_of_its_page_and_only_that_page() {
        let s = stocked();
        s.promote_book_page(&edit(1, "  First page, corrected.  "))
            .unwrap();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        let one: Vec<_> = pages.iter().filter(|p| p.page == 1).collect();
        assert_eq!(one.len(), 1, "a transcription showed beside the correction");
        assert_eq!(one[0].text, "First page, corrected.");
        assert_eq!(one[0].contributor, OVERLAY_CONTRIBUTOR);
        // The pages it does not name are untouched, the unnumbered one too.
        assert_eq!(
            pages.iter().map(|p| p.page).collect::<Vec<_>>(),
            vec![1, 2, 0]
        );

        // A second correction to the page replaces the first.
        s.promote_book_page(&edit(1, "First page, again.")).unwrap();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        let one: Vec<_> = pages.iter().filter(|p| p.page == 1).collect();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].text, "First page, again.");

        s.demote_book_page(&edit(1, "")).unwrap();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        assert_eq!(
            pages.iter().filter(|p| p.page == 1).count(),
            2,
            "lifting the correction lost a transcription"
        );
    }

    /// A page nobody photographed can be added, and appears in its place.
    #[test]
    fn a_correction_can_add_a_page_nobody_photographed() {
        let s = stocked();
        s.promote_book_page(&edit(3, "Third page.")).unwrap();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        assert_eq!(
            pages.iter().map(|p| p.page).collect::<Vec<_>>(),
            vec![1, 1, 2, 3, 0]
        );
    }

    /// Nothing an editor can type reaches an unnumbered page or empties one.
    #[test]
    fn a_correction_refuses_an_unnumbered_page_and_an_empty_one() {
        let s = stocked();
        assert!(s.promote_book_page(&edit(0, "Text.")).is_err());
        assert!(s.promote_book_page(&edit(2, "   ")).is_err());
        assert_eq!(s.book_pages("Guide to Blacksmithing").unwrap().len(), 4);
    }

    /// And a publish's `clear_overlay` takes the correction out, so the
    /// promote that follows lays exactly what `site.content` holds.
    #[test]
    fn clearing_the_overlay_lifts_a_correction() {
        let s = stocked();
        s.promote_book_page(&edit(2, "Second, corrected.")).unwrap();
        s.clear_overlay().unwrap();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        assert_eq!(
            pages.iter().find(|p| p.page == 2).unwrap().text,
            "Second page."
        );
    }

    /// Two transcriptions of one page are two rows, not a coin toss.
    #[test]
    fn two_contributors_disagreeing_about_a_page_both_keep_their_row() {
        let s = stocked();
        let pages = s.book_pages("Guide to Blacksmithing").unwrap();
        let one: Vec<_> = pages.iter().filter(|p| p.page == 1).collect();
        assert_eq!(one.len(), 2, "a disagreement was folded away");
        assert_eq!(one[0].text, "First page.");
        assert_eq!(one[1].text, "Flrst page.");
        assert_eq!(one[1].contributor, "u");
    }

    /// The grade is not part of a book's identity, and the lookup is by name.
    #[test]
    fn a_book_is_found_by_the_item_name() {
        let s = stocked();
        assert!(s.is_book("Guide to Blacksmithing").unwrap());
        assert!(s.is_book("Guide to Blacksmithing +2").unwrap());
        assert!(!s.is_book("Rusty Dagger").unwrap());
        assert!(!s.is_book("").unwrap());
    }

    /// A book row with no pages is not a book anybody can read.
    ///
    /// It happens: the title is stated when the window is first seen and the
    /// pages arrive afterwards. Listing it would offer a page that is empty.
    #[test]
    fn the_list_is_books_that_have_pages_biggest_first() {
        let s = stocked();
        let all = s.books().unwrap();
        assert_eq!(
            all.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(),
            vec!["Guide to Blacksmithing", "On Tailoring"],
            "a book with no pages on file was offered"
        );
        // Distinct numbers: 1, 2 and the unnumbered one.
        assert_eq!(all[0].pages, 3);
        assert_eq!(all[0].contributors, 2);
        assert_eq!(all[0].slug, "guide_to_blacksmithing");
    }
}
