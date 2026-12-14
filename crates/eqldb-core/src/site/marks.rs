//! Editorial marks: what an editor has released, verified, held back,
//! tagged or flagged.
//!
//! # Why these moved
//!
//! They lived in `game.published` and `game.item_flags`, and `game` is the
//! schema a publish replaces. So a mark made on the live site survived until
//! the next deploy and no longer: the snapshot from the workstation carried
//! that machine's marks, the rename put them in front of the site, and
//! whatever had been decided on the server in between was gone.
//!
//! That was invisible while the workstation was the only place anybody
//! edited, because the workstation's copy was always the newer one. It stopped
//! being invisible on 4 September 2026, when `eqldb_web` was first granted
//! write on `game` and the first mark was made through the site --- 31 recipe
//! marks on the server against 30 in the snapshot, one of them an hour old and
//! due to be deleted by the next publish.
//!
//! # The model
//!
//! `site.marks` is the source. `game.published` is a **copy**, laid down again
//! by `--promote-content` after every publish, exactly as the stated-recipe
//! overlay is --- and for the same reason: a mark is read by a dozen gate
//! subqueries spread across the store, and teaching each of them to look
//! somewhere else is a dozen chances to miss one.
//!
//! The copy is *replaced*, not merged. That is the part worth being careful
//! about and it is what makes an un-mark work: if the two were unioned, taking
//! a recipe down on the site would leave the snapshot's row standing and the
//! recipe would come back at the next publish, which is the bug this module
//! exists to remove rather than a smaller version of it.
//!
//! Replacing means the first run has to happen *after* the marks that are
//! already in `game` have been carried across, or it deletes every one of
//! them. `--import-marks` does that, once, and records that it did in
//! `site_meta` --- because "no marks in `site`" and "marks in `site`, all of
//! them deliberately removed" are different states and only a record can tell
//! them apart. See [`Site::marks_imported`].

use crate::db_params as params;
use crate::store::db::Optional as _;
use anyhow::Result;

use super::{now, Site};

/// One mark: a kind, the key it hangs on, when, and who decided.
///
/// `decider_id` is the column [EQLDB-190] asked for --- `published` recorded
/// what was decided and never who, which was unanswerable before there were
/// accounts and is a join now. Empty for the 376 rows carried across from
/// `game`, because nothing recorded who made them and inventing an answer
/// would be worse than admitting there isn't one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub kind: String,
    pub key: String,
    pub marked: i64,
    pub decider_id: String,
}

/// An item somebody has said is wrong, and what they said about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub base_key: String,
    pub note: String,
    pub flagged_at: i64,
    pub decider_id: String,
}

/// The `site_meta` key that records the one-time carry-across.
pub const IMPORTED: &str = "marks_imported";

impl Site {
    /// Set a mark. Idempotent: marking twice is one mark, and the first
    /// decision keeps its timestamp and its decider.
    ///
    /// Written as select-then-insert rather than an upsert for the reason
    /// `set_version` gives: this is not a hot path, and the two engines'
    /// upsert syntax is a thing not to depend on.
    pub fn mark(&self, kind: &str, key: &str, decider_id: &str) -> Result<bool> {
        anyhow::ensure!(!kind.trim().is_empty(), "a mark needs a kind");
        anyhow::ensure!(!key.trim().is_empty(), "a mark needs a key");
        if self.is_marked(kind, key)? {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO marks (kind, key, marked, decider_id) VALUES ($1, $2, $3, $4)",
            &params![kind, key, now(), decider_id],
        )?;
        Ok(true)
    }

    /// Take a mark back. Idempotent the other way.
    pub fn unmark(&self, kind: &str, key: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM marks WHERE kind = $1 AND key = $2",
            &params![kind, key],
        )?;
        Ok(n > 0)
    }

    pub fn is_marked(&self, kind: &str, key: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM marks WHERE kind = $1 AND key = $2",
                &params![kind, key],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    }

    /// Every mark, in a stable order so a diff of two runs is a diff of the
    /// marks rather than of whatever order the engine felt like.
    pub fn marks(&self) -> Result<Vec<Mark>> {
        let mut st = self
            .conn
            .prepare("SELECT kind, key, marked, decider_id FROM marks ORDER BY kind, key")?;
        let rows = st.query_map(&[], |r| {
            Ok(Mark {
                kind: r.get(0)?,
                key: r.get(1)?,
                marked: r.get(2)?,
                decider_id: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// How many of each kind, for `--marks` and for the guard that refuses to
    /// replace a schema's marks with nothing.
    pub fn mark_counts(&self) -> Result<Vec<(String, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT kind, COUNT(*) FROM marks GROUP BY kind ORDER BY kind")?;
        let rows = st.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Flag an item as wrong, or replace the note on one already flagged.
    ///
    /// Unlike a mark, a second flag on the same item is a *correction* of the
    /// note rather than a repeat, so this one really does overwrite --- and
    /// then it is the new note's time and the new person's name.
    pub fn flag(&self, base_key: &str, note: &str, decider_id: &str) -> Result<()> {
        anyhow::ensure!(!base_key.trim().is_empty(), "a flag needs an item");
        self.conn
            .execute("DELETE FROM flags WHERE base_key = $1", &params![base_key])?;
        self.conn.execute(
            "INSERT INTO flags (base_key, note, flagged_at, decider_id) VALUES ($1, $2, $3, $4)",
            &params![base_key, note, now(), decider_id],
        )?;
        Ok(())
    }

    pub fn unflag(&self, base_key: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM flags WHERE base_key = $1", &params![base_key])?;
        Ok(n > 0)
    }

    pub fn flags(&self) -> Result<Vec<Flag>> {
        let mut st = self.conn.prepare(
            "SELECT base_key, note, flagged_at, decider_id FROM flags ORDER BY flagged_at DESC",
        )?;
        let rows = st.query_map(&[], |r| {
            Ok(Flag {
                base_key: r.get(0)?,
                note: r.get(1)?,
                flagged_at: r.get(2)?,
                decider_id: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// When the one-time carry-across from `game` happened, if it has.
    ///
    /// Recorded rather than inferred from `marks` being non-empty, because an
    /// editor who un-marked everything would look identical to a schema that
    /// had never been imported --- and the two want opposite treatment. One
    /// should be replaced into `game`; the other must refuse and say so.
    pub fn marks_imported(&self) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM site_meta WHERE key = $1",
                &params![IMPORTED],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|v| v.parse().ok()))
    }

    pub(crate) fn set_marks_imported(&self, at: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM site_meta WHERE key = $1", &params![IMPORTED])?;
        self.conn.execute(
            "INSERT INTO site_meta (key, value) VALUES ($1, $2)",
            &params![IMPORTED, at.to_string()],
        )?;
        Ok(())
    }

    /// Carry the marks already in a game schema across into `site`, once.
    ///
    /// Additive and idempotent: a mark `site` already knows about is left
    /// alone, so running this twice does not rewrite a decider or a
    /// timestamp. Returns what it added.
    ///
    /// The 376 rows this moves on production carry no decider, because
    /// nothing recorded one. They arrive with an empty `decider_id` and stay
    /// that way, which is the honest answer.
    pub fn import_marks(
        &self,
        marks: &[(String, String, i64)],
        flags: &[(String, String, i64)],
    ) -> Result<(usize, usize)> {
        let mut n = 0;
        for (kind, key, marked) in marks {
            if self.is_marked(kind, key)? {
                continue;
            }
            self.conn.execute(
                "INSERT INTO marks (kind, key, marked, decider_id) VALUES ($1, $2, $3, '')",
                &params![kind, key, *marked],
            )?;
            n += 1;
        }
        let mut f = 0;
        let have: std::collections::HashSet<String> =
            self.flags()?.into_iter().map(|x| x.base_key).collect();
        for (base_key, note, at) in flags {
            if have.contains(base_key) {
                continue;
            }
            self.conn.execute(
                "INSERT INTO flags (base_key, note, flagged_at, decider_id) VALUES ($1,$2,$3,'')",
                &params![base_key, note, *at],
            )?;
            f += 1;
        }
        self.set_marks_imported(now())?;
        Ok((n, f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site::scratch().unwrap()
    }

    /// A fresh schema is at the newest step, whatever number that is.
    ///
    /// Named for the property rather than for the number: it was
    /// `..._reaches_step_three` and went on passing when a fourth step was
    /// added, so the name said something false about a test that was fine.
    #[test]
    fn a_fresh_schema_is_at_the_last_step() {
        assert_eq!(site().schema_version().unwrap(), super::super::STEPS);
    }

    #[test]
    fn a_mark_is_idempotent_and_keeps_who_decided_it() {
        let s = site();
        assert!(s.mark("recipe", "bread/baking", "ed").unwrap());
        let first = s.marks().unwrap()[0].clone();
        assert_eq!(first.decider_id, "ed");

        // A second press is not a second mark, and does not reassign it.
        assert!(!s.mark("recipe", "bread/baking", "someone-else").unwrap());
        assert_eq!(s.marks().unwrap(), vec![first]);

        assert!(s.unmark("recipe", "bread/baking").unwrap());
        assert!(
            !s.unmark("recipe", "bread/baking").unwrap(),
            "twice is once"
        );
        assert!(s.marks().unwrap().is_empty());
    }

    #[test]
    fn a_flag_replaces_its_note_rather_than_repeating_it() {
        let s = site();
        s.flag("bread", "the icon is wrong", "ed").unwrap();
        s.flag("bread", "no, the name is wrong", "sam").unwrap();
        let f = s.flags().unwrap();
        assert_eq!(f.len(), 1, "a correction made a second flag");
        assert_eq!(f[0].note, "no, the name is wrong");
        assert_eq!(f[0].decider_id, "sam");
        assert!(s.unflag("bread").unwrap());
        assert!(s.flags().unwrap().is_empty());
    }

    /// The distinction the whole replace step rests on.
    #[test]
    fn an_empty_site_and_an_emptied_one_are_told_apart() {
        let s = site();
        assert!(
            s.marks_imported().unwrap().is_none(),
            "nothing has been imported"
        );

        s.import_marks(&[("recipe".into(), "bread/baking".into(), 100)], &[])
            .unwrap();
        assert!(s.marks_imported().unwrap().is_some());
        assert_eq!(s.marks().unwrap().len(), 1);

        // Emptied on purpose. It must not read as "never imported", or the
        // replace would refuse forever and the un-mark would never land.
        s.unmark("recipe", "bread/baking").unwrap();
        assert!(s.marks().unwrap().is_empty());
        assert!(
            s.marks_imported().unwrap().is_some(),
            "an un-mark erased the record"
        );
    }

    #[test]
    fn importing_twice_does_not_rewrite_a_decision() {
        let s = site();
        s.mark("recipe", "bread/baking", "ed").unwrap();
        let (n, _) = s
            .import_marks(&[("recipe".into(), "bread/baking".into(), 1)], &[])
            .unwrap();
        assert_eq!(n, 0, "the import overwrote a mark site already had");
        let m = &s.marks().unwrap()[0];
        assert_eq!(m.decider_id, "ed", "the import took the decider away");
        assert_ne!(m.marked, 1, "the import took the timestamp back");
    }

    #[test]
    fn a_mark_needs_a_kind_and_a_key() {
        let s = site();
        assert!(s.mark("", "bread", "ed").is_err());
        assert!(s.mark("recipe", "  ", "ed").is_err());
        assert!(s.flag("", "note", "ed").is_err());
    }
}
