//! Whether a bundle that arrived over the API may be folded in.
//!
//! # Why a bundle needs a decision at all
//!
//! Decided 8 Sep 2026: *"everything goes into review so if i give someone
//! else the app it will work the same i will have to review their
//! submissions"* --- including the operator's own. The argument is about
//! testedness rather than trust: the path used every day is the path a future
//! contributor gets, so it stays exercised. A bypass for a trusted sender is
//! a second route nobody runs, discovered to be broken on the day the app is
//! handed to somebody else. That is why `EQLDB-210`'s trust ladder was closed
//! rather than built.
//!
//! # The three states, and which one is the default
//!
//! Accepted, rejected, and **undecided** --- which is the absence of a row,
//! is where every bundle starts, and is the one the importer refuses to act
//! on. There is no default to get wrong, for the same reason
//! `Bundle::complete` has none: the two defaults in `may_replace` both
//! answered *yes* and are behind three data-loss incidents on this board.
//!
//! # Why the record is here
//!
//! The upload record in `state.sqlite` says only that a bundle arrived and
//! was ingested, and `game` is rebuilt by a publish; a decision a publish
//! can reset is a decision that has to be made twice. `site` is what survives
//! one. Sibling of [`super::ingest`], which is here for the same reason and
//! says so at length.
//!
//! # Unlike the ingest log, this one guards something
//!
//! `super::ingest` is careful to state that it guards nothing --- it is
//! written after the fact and its absence proves nothing. This is the
//! opposite: it is read *before* an ingest, its absence is meaningful, and a
//! worker that cannot reach it refuses to ingest rather than proceeding.
//! Those are the two shapes a record can have and it is worth saying which
//! this is.

use anyhow::Result;

use crate::db_params as params;
use crate::store::db::Optional as _;

use super::Site;

/// Accepted, or rejected with a reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub contributor: String,
    pub bundle_id: String,
    /// [`ACCEPTED`] or [`REJECTED`].
    pub decision: String,
    pub why: String,
    pub decider_id: String,
    pub decided: i64,
}

pub const ACCEPTED: &str = "accepted";
pub const REJECTED: &str = "rejected";

/// An accepted bundle's verdict, held still while it is ingested. See
/// `Site::claim_bundle`; dropping it releases the lock.
pub struct BundleClaim<'a> {
    _tx: crate::store::db::Tx<'a>,
}

impl Decision {
    pub fn accepted(&self) -> bool {
        self.decision == ACCEPTED
    }
}

impl Site {
    /// Accept or reject one bundle.
    ///
    /// Replaces any earlier decision about the same bundle: an editor who
    /// rejects and then reconsiders is doing an ordinary thing, and a second
    /// row would leave "which one counts" to an ordering nobody stated.
    pub fn decide_bundle(
        &self,
        contributor: &str,
        bundle_id: &str,
        decision: &str,
        why: &str,
        decider_id: &str,
        now: i64,
    ) -> Result<()> {
        let (contributor, bundle_id) = (contributor.trim(), bundle_id.trim());
        anyhow::ensure!(!contributor.is_empty(), "a decision needs a contributor");
        anyhow::ensure!(!bundle_id.is_empty(), "a decision needs a bundle");
        anyhow::ensure!(
            decision == ACCEPTED || decision == REJECTED,
            "{decision:?} is not a decision; it is {ACCEPTED} or {REJECTED}"
        );
        let why = why.trim();
        // Insisted on here rather than only in the form, for the reason
        // `/reviews` gives: the reason is the deliverable. It becomes the line
        // the sender is given to work from, and a rejection without one is a
        // submission nobody can act on and nobody will look at again.
        anyhow::ensure!(
            decision != REJECTED || !why.is_empty(),
            "a rejection needs a reason -- it is what the sender is given to fix"
        );
        // Cheaper than an upsert spelled twice: this runs once when somebody
        // presses a button, and `ON CONFLICT ... DO UPDATE` is the shape that
        // has to be checked against both engines. Same choice `set_version`
        // makes, for the same reason.
        //
        // In one transaction (EQLDB-299): a failure between the two left the
        // bundle with no verdict at all, which the worker reads as undecided.
        // The DELETE also waits on a worker's claim -- see `claim_bundle`.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM bundle_decisions WHERE contributor = $1 AND bundle_id = $2",
            &params![contributor, bundle_id],
        )?;
        tx.execute(
            "INSERT INTO bundle_decisions
                 (contributor, bundle_id, decision, why, decider_id, decided)
             VALUES ($1,$2,$3,$4,$5,$6)",
            &params![contributor, bundle_id, decision, why, decider_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Claim an accepted bundle for ingest, re-reading its verdict now
    /// (EQLDB-299).
    ///
    /// The worker read every decision once, at the start of a run, so a
    /// rejection made while it worked through the list still reached the
    /// ingest. This is asked immediately before each one, and the verdict
    /// row stays locked `FOR SHARE` while the claim is held: a rejection
    /// committed first means `None` and no ingest, and one pressed during
    /// the ingest waits for it and lands afterwards, on a bundle that was
    /// accepted when it went in. Drop the claim when the ingest ends.
    pub fn claim_bundle(
        &self,
        contributor: &str,
        bundle_id: &str,
    ) -> Result<Option<BundleClaim<'_>>> {
        let tx = self.conn.unchecked_transaction()?;
        let verdict = tx
            .query_row(
                "SELECT decision FROM bundle_decisions
                  WHERE contributor = $1 AND bundle_id = $2
                    FOR SHARE",
                &params![contributor.trim(), bundle_id.trim()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok((verdict.as_deref() == Some(ACCEPTED)).then_some(BundleClaim { _tx: tx }))
    }

    /// What was decided about one bundle, if anything.
    ///
    /// `None` is undecided and is not an error: it is the state every bundle
    /// arrives in.
    pub fn bundle_decision(&self, contributor: &str, bundle_id: &str) -> Result<Option<Decision>> {
        Ok(self
            .conn
            .query_row(
                "SELECT contributor, bundle_id, decision, why, decider_id, decided
                   FROM bundle_decisions WHERE contributor = $1 AND bundle_id = $2",
                &params![contributor.trim(), bundle_id.trim()],
                row,
            )
            .optional()?)
    }

    /// Every decision, newest first.
    ///
    /// Read whole rather than one bundle at a time: the worker asks about
    /// each bundle in a run and there are tens of them, which on PostgreSQL
    /// is tens of round trips to answer a question one query settles.
    pub fn bundle_decisions(&self) -> Result<Vec<Decision>> {
        let mut stmt = self.conn.prepare(
            "SELECT contributor, bundle_id, decision, why, decider_id, decided
               FROM bundle_decisions ORDER BY decided DESC",
        )?;
        let v = stmt
            .query_map(&[], row)?
            .collect::<crate::store::db::Result<Vec<_>>>()?;
        Ok(v)
    }
}

fn row(r: &crate::store::db::DbRow<'_>) -> crate::store::db::Result<Decision> {
    Ok(Decision {
        contributor: r.get(0)?,
        bundle_id: r.get(1)?,
        decision: r.get(2)?,
        why: r.get(3)?,
        decider_id: r.get(4)?,
        decided: r.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site::scratch().unwrap()
    }

    /// Undecided is the absence of a row, and asking about one is not an error.
    ///
    /// This is the state every bundle that has ever arrived is in, so the
    /// question gets asked far more often about nothing than about something.
    #[test]
    fn a_bundle_nobody_looked_at_has_no_decision() {
        let s = site();
        assert_eq!(s.bundle_decision("Rowan", "abc").unwrap(), None);
        assert!(s.bundle_decisions().unwrap().is_empty());
    }

    #[test]
    fn accepting_and_rejecting_read_back() {
        let s = site();
        s.decide_bundle("Rowan", "abc", ACCEPTED, "", "editor-1", 100)
            .unwrap();
        s.decide_bundle("Rowan", "def", REJECTED, "a partial log", "editor-1", 200)
            .unwrap();

        let yes = s.bundle_decision("Rowan", "abc").unwrap().unwrap();
        assert!(yes.accepted());
        assert_eq!((yes.decider_id.as_str(), yes.decided), ("editor-1", 100));

        let no = s.bundle_decision("Rowan", "def").unwrap().unwrap();
        assert!(!no.accepted());
        assert_eq!(no.why, "a partial log");
    }

    /// Two contributors can send bundles with the same id and not collide.
    ///
    /// They can: the id is a content hash, and two people exporting the same
    /// unchanged log produce the same one. The primary key is the pair for
    /// that reason, and a decision about one sender's copy must not silently
    /// decide the other's.
    #[test]
    fn the_same_bundle_id_from_two_senders_is_two_decisions() {
        let s = site();
        s.decide_bundle("Rowan", "abc", ACCEPTED, "", "editor-1", 100)
            .unwrap();
        s.decide_bundle(
            "Cherista",
            "abc",
            REJECTED,
            "not theirs to send",
            "editor-1",
            110,
        )
        .unwrap();

        assert!(s
            .bundle_decision("Rowan", "abc")
            .unwrap()
            .unwrap()
            .accepted());
        assert!(!s
            .bundle_decision("Cherista", "abc")
            .unwrap()
            .unwrap()
            .accepted());
        assert_eq!(s.bundle_decisions().unwrap().len(), 2);
    }

    /// Reconsidering replaces, and the replacement is what the worker reads.
    ///
    /// The failure this rules out is the quiet one: two rows, the older of
    /// them a rejection, and an importer that happens to read the first it is
    /// handed. There is no ordering that makes that safe, so there is only
    /// ever one row.
    #[test]
    fn reconsidering_replaces_the_earlier_decision() {
        let s = site();
        s.decide_bundle("Rowan", "abc", REJECTED, "looks short", "editor-1", 100)
            .unwrap();
        s.decide_bundle("Rowan", "abc", ACCEPTED, "it was not", "editor-1", 200)
            .unwrap();

        let all = s.bundle_decisions().unwrap();
        assert_eq!(
            all.len(),
            1,
            "the reconsideration joined the rejection instead of replacing it"
        );
        assert!(all[0].accepted());
        assert_eq!(all[0].why, "it was not");
        assert_eq!(all[0].decided, 200);
    }

    /// A rejection carries the reason or it does not happen.
    ///
    /// Same rule `/reviews` already enforces on a reading, and for the same
    /// reason: the reason is the whole deliverable to the sender. An
    /// acceptance needs none -- "yes" says everything it has to.
    #[test]
    fn a_rejection_without_a_reason_is_refused() {
        let s = site();
        assert!(s
            .decide_bundle("Rowan", "abc", REJECTED, "   ", "editor-1", 100)
            .is_err());
        assert_eq!(s.bundle_decision("Rowan", "abc").unwrap(), None);

        s.decide_bundle("Rowan", "abc", ACCEPTED, "", "editor-1", 100)
            .unwrap();
        assert!(s
            .bundle_decision("Rowan", "abc")
            .unwrap()
            .unwrap()
            .accepted());
    }

    /// Anything that is not one of the two words is not a decision.
    ///
    /// The form posts `accept` and `reject` and the store holds `accepted`
    /// and `rejected`; a mapping that drifted would otherwise write a third
    /// word that `accepted()` reads as "no" and the queue page renders as
    /// itself. Cheaper to refuse it here than to find it on the page.
    #[test]
    fn a_word_that_is_not_a_decision_is_refused() {
        let s = site();
        for word in ["accept", "reject", "Accepted", "", "maybe"] {
            assert!(
                s.decide_bundle("Rowan", "abc", word, "because", "editor-1", 100)
                    .is_err(),
                "{word:?} was taken as a decision"
            );
        }
        assert!(s.bundle_decisions().unwrap().is_empty());
    }

    #[test]
    fn a_decision_needs_something_to_be_about() {
        let s = site();
        assert!(s
            .decide_bundle("  ", "abc", ACCEPTED, "", "editor-1", 100)
            .is_err());
        assert!(s
            .decide_bundle("Rowan", " ", ACCEPTED, "", "editor-1", 100)
            .is_err());
    }
}
