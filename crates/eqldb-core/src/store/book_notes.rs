//! What an editor says about a book: what kind it is, and which recipes it
//! teaches on which page (EQLDB-249).
//!
//! Neither is anything a photograph states. A transcription says what is
//! printed; whether that makes the book a recipe book, which tradeskill it
//! belongs to, and which product a "Tastes great with:" block is about are
//! judgements, and the pipeline guessed the last one wrong from the second
//! recipe of each book onward. So both are authored on the site, stored in
//! `site.content`, and laid into `game` as `OVERLAY_CONTRIBUTOR` rows the way
//! a page correction is.

use crate::db_params as params;
use anyhow::{Context, Result};

use super::{items::OVERLAY_CONTRIBUTOR, keys::base_key, Store};

/// The kinds a book can be said to be. A closed list, so the books list can
/// be filtered and sorted by it rather than by whatever was typed.
pub const BOOK_KINDS: [(&str, &str); 4] = [
    ("recipe", "Recipe book"),
    ("guide", "Guide"),
    ("lore", "Lore"),
    ("other", "Other"),
];

/// The label for a stored kind, or the kind itself where it is not one of
/// [`BOOK_KINDS`].
pub fn book_kind_label(kind: &str) -> &str {
    BOOK_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, l)| *l)
        .unwrap_or(kind)
}

/// What an editor says a book is. Every field may be empty: an editor who
/// knows the tradeskill and not the expansion says only what they know.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BookTags {
    /// The book's name as the item page prints it.
    pub book: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub tradeskill: String,
    #[serde(default)]
    pub expansion: String,
    /// `yes`, `no`, or empty for not known.
    #[serde(default)]
    pub obtainable: String,
}

impl BookTags {
    /// The `site.content` key: one row per book.
    pub fn content_key(&self) -> String {
        base_key(self.book.trim())
    }

    /// Nothing said at all, which is a removal rather than a row.
    /// Whether these tags can be laid (EQLDB-271).
    ///
    /// One check, asked by the form before anything is saved and by
    /// [`Store::promote_book_tags`] before anything is written. The form used
    /// to check the kind and only trim `obtainable`, so `maybe` was saved as
    /// the live statement, the old tags were lifted, and only then did the
    /// promote refuse it -- leaving the book with no tags and a source that
    /// every later replay would refuse again.
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            !base_key(self.book.trim()).is_empty(),
            "tags belong to a book"
        );
        let kind = self.kind.trim();
        anyhow::ensure!(
            kind.is_empty() || BOOK_KINDS.iter().any(|(k, _)| *k == kind),
            "{kind:?} is not one of the kinds of book the form offers"
        );
        let obtainable = self.obtainable.trim();
        anyhow::ensure!(
            matches!(obtainable, "" | "yes" | "no"),
            "obtainable is yes, no, or not known; {obtainable:?} is none of them"
        );
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        [
            &self.kind,
            &self.tradeskill,
            &self.expansion,
            &self.obtainable,
        ]
        .iter()
        .all(|f| f.trim().is_empty())
    }
}

/// A recipe a book teaches, as an editor attributed it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BookRecipeEdit {
    pub book: String,
    pub product: String,
    #[serde(default)]
    pub skill: String,
    /// The page it is on; 0 where the editor did not say.
    #[serde(default)]
    pub page: i64,
}

impl BookRecipeEdit {
    /// The `site.content` key: one row per product per book.
    pub fn content_key(&self) -> String {
        format!(
            "{}|{}",
            base_key(self.book.trim()),
            base_key(self.product.trim())
        )
    }
}

/// A book that teaches a recipe, for the recipe's side of the join.
#[derive(Debug, Clone, PartialEq)]
pub struct BookCitation {
    pub title: String,
    pub page: i64,
}

impl Store {
    /// Lay an editor's tags for a book into `game`.
    pub fn promote_book_tags(&self, payload: &serde_json::Value) -> Result<()> {
        let t: BookTags =
            serde_json::from_value(payload.clone()).context("these are not a book's tags")?;
        t.validate()?;
        let bk = base_key(t.book.trim());
        let obtainable = t.obtainable.trim();
        self.conn.execute(
            "INSERT INTO book_tags (contributor, book_key, kind, tradeskill, expansion, obtainable)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (contributor, book_key) DO UPDATE SET
                    kind = excluded.kind,
                    tradeskill = excluded.tradeskill,
                    expansion = excluded.expansion,
                    obtainable = excluded.obtainable",
            &params![
                OVERLAY_CONTRIBUTOR,
                &bk,
                t.kind.trim(),
                t.tradeskill.trim(),
                t.expansion.trim(),
                obtainable
            ],
        )?;
        Ok(())
    }

    /// Lift a book's tags.
    pub fn demote_book_tags(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(t) = serde_json::from_value::<BookTags>(payload.clone()) else {
            return Ok(());
        };
        self.conn.execute(
            "DELETE FROM book_tags WHERE contributor = $1 AND book_key = $2",
            &params![OVERLAY_CONTRIBUTOR, base_key(t.book.trim())],
        )?;
        Ok(())
    }

    /// What an editor has said a book is, if anything.
    pub fn book_tags(&self, item: &str) -> Result<Option<BookTags>> {
        let bk = base_key(item);
        if bk.is_empty() {
            return Ok(None);
        }
        let mut q = self.conn.prepare(
            "SELECT kind, tradeskill, expansion, obtainable FROM book_tags
              WHERE contributor = $1 AND book_key = $2",
        )?;
        let rows = q.query_map(&params![OVERLAY_CONTRIBUTOR, &bk], |r| {
            Ok(BookTags {
                book: item.to_string(),
                kind: r.get(0)?,
                tradeskill: r.get(1)?,
                expansion: r.get(2)?,
                obtainable: r.get(3)?,
            })
        })?;
        let mut out = None;
        for r in rows {
            out = Some(r?);
        }
        Ok(out)
    }

    /// Lay an editor's attribution of a recipe to a book into `game`.
    pub fn promote_book_recipe(&self, payload: &serde_json::Value) -> Result<()> {
        let e: BookRecipeEdit = serde_json::from_value(payload.clone())
            .context("this is not a recipe attributed to a book")?;
        let bk = base_key(e.book.trim());
        let product = e.product.trim();
        let pk = base_key(product);
        anyhow::ensure!(!bk.is_empty(), "an attribution names a book");
        anyhow::ensure!(!pk.is_empty(), "an attribution names what the recipe makes");
        anyhow::ensure!(e.page >= 0, "a page number is not negative");
        self.conn.execute(
            "INSERT INTO book_recipes (contributor, book_key, product, product_key, skill, page)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (contributor, book_key, product_key) DO UPDATE SET
                    product = excluded.product,
                    skill = excluded.skill,
                    page = excluded.page",
            &params![
                OVERLAY_CONTRIBUTOR,
                &bk,
                product,
                &pk,
                e.skill.trim(),
                e.page
            ],
        )?;
        Ok(())
    }

    /// Lift an attribution.
    pub fn demote_book_recipe(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(e) = serde_json::from_value::<BookRecipeEdit>(payload.clone()) else {
            return Ok(());
        };
        self.conn.execute(
            "DELETE FROM book_recipes
              WHERE contributor = $1 AND book_key = $2 AND product_key = $3",
            &params![
                OVERLAY_CONTRIBUTOR,
                base_key(e.book.trim()),
                base_key(e.product.trim())
            ],
        )?;
        Ok(())
    }

    /// The recipes an editor has attributed to this book, by page.
    pub fn book_recipes(&self, item: &str) -> Result<Vec<BookRecipeEdit>> {
        let bk = base_key(item);
        if bk.is_empty() {
            return Ok(Vec::new());
        }
        let mut q = self.conn.prepare(
            "SELECT product, skill, page FROM book_recipes
              WHERE contributor = $1 AND book_key = $2
              ORDER BY CASE WHEN page = 0 THEN 1 ELSE 0 END, page, product_key",
        )?;
        let rows = q.query_map(&params![OVERLAY_CONTRIBUTOR, &bk], |r| {
            Ok(BookRecipeEdit {
                book: item.to_string(),
                product: r.get(0)?,
                skill: r.get(1)?,
                page: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The books an editor has said teach the recipe for this product.
    ///
    /// The title is the one the book's transcriber gave it; a book nobody
    /// transcribed falls back to its key, which is still the item's name.
    pub fn books_teaching(&self, product: &str) -> Result<Vec<BookCitation>> {
        let pk = base_key(product);
        if pk.is_empty() {
            return Ok(Vec::new());
        }
        let mut q = self.conn.prepare(
            "SELECT COALESCE((SELECT MIN(b.title) FROM books b WHERE b.book_key = r.book_key),
                             r.book_key),
                    r.page
               FROM book_recipes r
              WHERE r.contributor = $1 AND r.product_key = $2
              ORDER BY 1",
        )?;
        let rows = q.query_map(&params![OVERLAY_CONTRIBUTOR, &pk], |r| {
            Ok(BookCitation {
                title: r.get(0)?,
                page: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "tests/book_notes.rs"]
mod tests;
