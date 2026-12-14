//! Finding words inside a book's pages.
//!
//! The name search in `search.rs` matches what a thing is called. A cookbook
//! names forty dishes on its pages and none of them in its title, so a reader
//! searching "Wolf Steaks" was told nothing on file mentions it while a page
//! on file says how to make it (EQLDB-183).
//!
//! Kept apart from the name search's union because it answers a different
//! question -- *where is this written* rather than *what is this called* --
//! and comes back as a page of a book with the words around the match.

use crate::db_params as params;
use anyhow::Result;

use super::{items::OVERLAY_CONTRIBUTOR, Store};

/// A page whose text holds the words searched for.
#[derive(Debug, Clone, PartialEq)]
pub struct PageHit {
    /// The book's name, which is also its item page.
    pub title: String,
    /// The number the client prints, or 0 for a page nobody numbered.
    pub page: i64,
    /// The words around the match, with the match itself split out so the
    /// page can mark it.
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// Shorter than this matches most of every page and finds nothing anybody
/// was looking for.
pub const PAGE_SEARCH_MIN: usize = 3;

/// How much text either side of the match a result shows, in characters.
const AROUND: usize = 60;

impl Store {
    /// Pages whose text contains `q`, ignoring case.
    ///
    /// Served the way the item page serves them: where an editor corrected a
    /// page, the correction is searched and the readings it replaced are not,
    /// so a search never finds words the book's own page no longer shows.
    pub fn search_book_pages(&self, q: &str, limit: usize) -> Result<Vec<PageHit>> {
        let needle = q.trim();
        if needle.chars().count() < PAGE_SEARCH_MIN {
            return Ok(Vec::new());
        }
        // POSITION rather than LIKE: a reader's `%` or `_` is a character
        // they typed, not a wildcard.
        let mut st = self.conn.prepare(
            "SELECT COALESCE((SELECT MIN(b.title) FROM books b WHERE b.book_key = p.book_key),
                             p.book_key),
                    p.page, p.text
               FROM book_pages p
              WHERE POSITION(LOWER($1) IN LOWER(p.text)) > 0
                AND (p.contributor = $2
                     OR NOT EXISTS (SELECT 1 FROM book_pages s
                                     WHERE s.book_key = p.book_key AND s.page = p.page
                                       AND s.page > 0 AND s.contributor = $2))
              ORDER BY 1, CASE WHEN p.page = 0 THEN 1 ELSE 0 END, p.page, p.contributor",
        )?;
        let rows = st.query_map(&params![needle, OVERLAY_CONTRIBUTOR], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out: Vec<PageHit> = Vec::new();
        for r in rows {
            let (title, page, text) = r?;
            // Two people's readings of one numbered page are one result: the
            // link goes to the page, and the page shows both.
            if page > 0 && out.iter().any(|h| h.title == title && h.page == page) {
                continue;
            }
            let Some((before, matched, after)) = around(&text, needle) else {
                continue;
            };
            out.push(PageHit {
                title,
                page,
                before,
                matched,
                after,
            });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }
}

/// Split `text` at the first case-insensitive match of `needle`, keeping
/// [`AROUND`] characters either side and marking a cut with an ellipsis.
///
/// Compared a character at a time, each lowered to its first lowercase form,
/// so the indices stay character indices of the original: lowering a whole
/// string can change its length, and slicing the original by the lowered
/// string's offsets would cut a character in half.
fn around(text: &str, needle: &str) -> Option<(String, String, String)> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let t: Vec<char> = text.chars().collect();
    let n: Vec<char> = needle.chars().map(low).collect();
    if n.is_empty() || n.len() > t.len() {
        return None;
    }
    let at = (0..=t.len() - n.len()).find(|&i| (0..n.len()).all(|j| low(t[i + j]) == n[j]))?;
    let end = at + n.len();
    let from = at.saturating_sub(AROUND);
    let to = (end + AROUND).min(t.len());
    let flat = |s: &[char]| {
        s.iter()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut before = flat(&t[from..at]);
    let mut after = flat(&t[end..to]);
    // Whitespace at the seam is a space, not nothing: `flat` trims it.
    if at > 0 && t[at - 1].is_whitespace() && !before.is_empty() {
        before.push(' ');
    }
    if end < t.len() && t[end].is_whitespace() && !after.is_empty() {
        after.insert(0, ' ');
    }
    if from > 0 {
        before.insert(0, '…');
    }
    if to < t.len() {
        after.push('…');
    }
    Some((before, t[at..end].iter().collect(), after))
}

#[cfg(test)]
#[path = "tests/book_search.rs"]
mod tests;
