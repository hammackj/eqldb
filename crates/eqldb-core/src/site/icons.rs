//! Icons chosen by a person looking at the window, rather than matched.
//!
//! # Why these live here
//!
//! `game.item_icons` is what the reader looks at, and a publish replaces the
//! whole of `game`. So a pick made through the site and written only there
//! survives until the next publish and no longer --- the same trap `marks`
//! was moved out of on 4 September 2026, and this is the same answer: the
//! site holds the source, and `--promote-content` lays the copy down again
//! afterwards.
//!
//! # A pick is not a contribution
//!
//! The copy is keyed on `(contributor, base_key)`, because a contributed icon
//! is *evidence*: two people photographing the same item and matching
//! different icons is a disagreement, and keeping both rows is what makes it
//! visible. A pick is a *decision*, so it is keyed on `base_key` alone and a
//! second decision replaces the first.
//!
//! That difference is why the promote does not simply replace the whole
//! table. Every pick lands under one reserved contributor, [`PICKED_BY`], and
//! only that contributor's rows are replaced --- contributed icons are left
//! exactly where they are, because a person choosing an icon on the site is
//! not a reason to forget what somebody photographed.
//!
//! # Zero score means no score
//!
//! `score` and `gap` are the matcher's numbers, carried through when the pick
//! came from a ranked candidate and left at zero when somebody chose by eye.
//! Zero is the *absence* of a score rather than a bad one, and the two are
//! worth telling apart when a pick is later questioned.

use crate::db_params as params;
use crate::store::db::Optional as _;
use anyhow::Result;

use super::{now, Site};

/// The contributor every site-made pick is filed under in `game.item_icons`.
///
/// Reserved: a bundle arriving under this name would have its icons replaced
/// by the next promote, so [`crate::store::Store::replace_icon_picks`] is the
/// only thing that may write it. Hyphenated because a contributor name comes
/// from a person's account and cannot contain one.
pub const PICKED_BY: &str = "site-pick";

/// What the matcher thinks an item's icon is, before anybody has decided.
///
/// The shape `views::review::icon_picker` already draws for a reading in the
/// queue: a best answer with its score and margin, and the runners-up behind
/// it. Carried in from `pipeline/rank_icons.py`, which is where the crops and
/// the client's atlases are.
///
/// Whether it is good enough to use is not recorded, because it is not a
/// property of the row: `Reading::ICON_MIN_SCORE` and `ICON_MIN_GAP` are the
/// site's bar and the site applies them. Storing a `certain` flag would let a
/// stale import outvote a bar that has since moved.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub item: String,
    pub icon: i64,
    pub score: f64,
    pub gap: f64,
    /// The runners-up, best first, as `(icon, score)`.
    pub candidates: Vec<(i64, f64)>,
    /// The crop it was ranked off.
    pub evidence: String,
}

impl Suggestion {
    /// Whether this can stand without somebody looking at it.
    ///
    /// The same two numbers `Reading::icon_is_certain` uses, deliberately:
    /// a match good enough to write from a window arriving in the queue is
    /// good enough to write from the same window ranked later, and a match
    /// the queue would have refused must not become an icon by taking the
    /// other road.
    pub fn is_certain(&self) -> bool {
        self.icon > 0
            && self.score >= crate::reading::ICON_MIN_SCORE
            && self.gap >= crate::reading::ICON_MIN_GAP
    }
}

/// One person's decision about which icon an item shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub base_key: String,
    pub item: String,
    pub icon: i64,
    /// The matcher's score and margin, or 0.0 for a pick made by eye.
    pub score: f64,
    pub gap: f64,
    /// The crop it was picked off, so it can be re-examined against the same
    /// pixels.
    pub evidence: String,
    pub picked: i64,
    pub decider_id: String,
}

impl Site {
    /// Record that `item` shows `icon`. Replaces any earlier decision.
    ///
    /// `icon` must be positive: `game.item_icons` reads `icon > 0`, so a zero
    /// would be stored, promoted, and then invisible --- which looks exactly
    /// like the pick not having been saved. Refused here instead.
    #[allow(clippy::too_many_arguments)]
    pub fn pick_icon(
        &self,
        item: &str,
        icon: i64,
        score: f64,
        gap: f64,
        evidence: &str,
        decider_id: &str,
    ) -> Result<()> {
        anyhow::ensure!(!item.trim().is_empty(), "a pick needs an item");
        anyhow::ensure!(icon > 0, "an icon number must be positive, not {icon}");
        let key = crate::store::base_key(item);
        anyhow::ensure!(
            !key.is_empty(),
            "{item:?} has no base key to hang a pick on"
        );
        // Written as delete-then-insert rather than an upsert: the two
        // backends spell `ON CONFLICT ... DO UPDATE` differently enough that
        // this has been a source of bugs, and a pick is one row.
        self.conn
            .execute("DELETE FROM icon_picks WHERE base_key = $1", &params![&key])?;
        self.conn.execute(
            "INSERT INTO icon_picks
                 (base_key, item, icon, score, gap, evidence, picked, decider_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            &params![
                &key,
                item.trim(),
                icon,
                score,
                gap,
                evidence,
                now(),
                decider_id
            ],
        )?;
        Ok(())
    }

    /// Take a pick back. Idempotent the other way.
    ///
    /// This does *not* remove the promoted copy on its own --- the next
    /// `--promote-content` does, by replacing every `PICKED_BY` row with
    /// whatever is left here. An un-pick that only deleted the source would
    /// leave the copy standing and the icon would come back, which is the bug
    /// `marks` documents at length.
    pub fn unpick_icon(&self, item: &str) -> Result<bool> {
        let key = crate::store::base_key(item);
        let n = self
            .conn
            .execute("DELETE FROM icon_picks WHERE base_key = $1", &params![&key])?;
        Ok(n > 0)
    }

    /// What has been decided about one item, if anything.
    pub fn icon_pick(&self, item: &str) -> Result<Option<Pick>> {
        let key = crate::store::base_key(item);
        Ok(self
            .conn
            .query_row(
                "SELECT base_key, item, icon, score, gap, evidence, picked, decider_id
                   FROM icon_picks WHERE base_key = $1",
                &params![&key],
                row_to_pick,
            )
            .optional()?)
    }

    /// Take in a batch of rankings, replacing what each item had.
    ///
    /// One transaction, because a half-imported ranking is worse than none:
    /// the picker would offer a shortlist for some items and a number box for
    /// others with nothing to say which is which.
    ///
    /// Replaces per item rather than emptying the table first. A re-run over
    /// a better crop should improve that item and leave every other ranking
    /// alone --- and the crops are ranked in batches, so a run that covers
    /// twenty items must not delete the answer for the other fourteen
    /// hundred.
    pub fn suggest_icons(&self, rows: &[Suggestion]) -> Result<usize> {
        // Unchecked because this takes `&self`, like every other write here:
        // the picker's handlers reach a `Site` through a shared reference and
        // an exclusive one would have to be threaded through all of them for
        // this one method. The safety it gives up is the nested-transaction
        // check, and nothing below opens one.
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for r in rows {
            let key = crate::store::base_key(&r.item);
            if key.is_empty() || r.icon <= 0 {
                continue;
            }
            let candidates = serde_json::to_string(&r.candidates)?;
            tx.execute(
                "DELETE FROM icon_suggestions WHERE base_key = $1",
                &params![&key],
            )?;
            tx.execute(
                "INSERT INTO icon_suggestions
                     (base_key, item, icon, score, gap, candidates, evidence, ranked_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                &params![
                    &key,
                    r.item.trim(),
                    r.icon,
                    r.score,
                    r.gap,
                    &candidates,
                    &r.evidence,
                    now()
                ],
            )?;
            n += 1;
        }
        tx.commit()?;
        Ok(n)
    }

    /// What the matcher made of one item, if anything has ranked it.
    pub fn icon_suggestion(&self, item: &str) -> Result<Option<Suggestion>> {
        let key = crate::store::base_key(item);
        if key.is_empty() {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT item, icon, score, gap, candidates, evidence
                   FROM icon_suggestions WHERE base_key = $1",
                &params![&key],
                row_to_suggestion,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Every ranking, best score first --- which is the order a worklist
    /// wants: the ones a person can settle at a glance come before the ones
    /// they will have to think about.
    pub fn icon_suggestions(&self) -> Result<Vec<Suggestion>> {
        let mut q = self.conn.prepare(
            "SELECT item, icon, score, gap, candidates, evidence
               FROM icon_suggestions ORDER BY score DESC, base_key",
        )?;
        let rows = q.query_map(&[], row_to_suggestion)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Every pick, oldest first, which is the order they were decided in.
    pub fn icon_picks(&self) -> Result<Vec<Pick>> {
        let mut q = self.conn.prepare(
            "SELECT base_key, item, icon, score, gap, evidence, picked, decider_id
               FROM icon_picks ORDER BY picked, base_key",
        )?;
        let rows = q.query_map(&[], row_to_pick)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn row_to_suggestion(r: &crate::store::db::DbRow<'_>) -> crate::store::db::Result<Suggestion> {
    let raw: String = r.get(4)?;
    Ok(Suggestion {
        item: r.get(0)?,
        icon: r.get(1)?,
        score: r.get(2)?,
        gap: r.get(3)?,
        // A ranking whose shortlist will not parse still has a top answer
        // worth showing. Falling back to empty loses the runners-up and
        // nothing else; refusing the row would lose the suggestion too.
        candidates: serde_json::from_str(&raw).unwrap_or_default(),
        evidence: r.get(5)?,
    })
}

fn row_to_pick(r: &crate::store::db::DbRow<'_>) -> crate::store::db::Result<Pick> {
    Ok(Pick {
        base_key: r.get(0)?,
        item: r.get(1)?,
        icon: r.get(2)?,
        score: r.get(3)?,
        gap: r.get(4)?,
        evidence: r.get(5)?,
        picked: r.get(6)?,
        decider_id: r.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site::scratch().unwrap()
    }

    fn ranked(item: &str, icon: i64, score: f64, gap: f64) -> Suggestion {
        Suggestion {
            item: item.into(),
            icon,
            score,
            gap,
            candidates: vec![(icon, score), (icon + 1, score - gap)],
            evidence: format!("eql_{}.png", item.to_lowercase().replace(' ', "_")),
        }
    }

    /// A ranking is offered, never applied.
    ///
    /// The whole reason it is a second table. If a suggestion could reach
    /// `game.item_icons` it would put the matcher's guess on a page with
    /// nobody having looked at it, and a confident wrong sprite is worse than
    /// none because nobody re-checks it.
    #[test]
    fn a_suggestion_is_not_a_pick() {
        let s = site();
        s.suggest_icons(&[ranked("Fishing Grubs", 926, 0.9207, 0.2771)])
            .unwrap();
        assert_eq!(s.icon_suggestions().unwrap().len(), 1);
        assert!(
            s.icon_picks().unwrap().is_empty(),
            "a ranking decided something"
        );
    }

    /// And a pick made from one leaves it standing, so the decision can be
    /// re-examined against the ranking it came from.
    #[test]
    fn picking_from_a_suggestion_keeps_the_suggestion() {
        let s = site();
        s.suggest_icons(&[ranked("Fishing Grubs", 926, 0.9207, 0.2771)])
            .unwrap();
        s.pick_icon(
            "Fishing Grubs",
            926,
            0.9207,
            0.2771,
            "eql_fishing_grubs.png",
            "ed",
        )
        .unwrap();
        assert_eq!(s.icon_picks().unwrap().len(), 1);
        assert!(
            s.icon_suggestion("Fishing Grubs").unwrap().is_some(),
            "deciding threw away what the decision was made from"
        );
    }

    /// One item re-ranked replaces its own row and nothing else.
    ///
    /// The crops are ranked in batches --- twenty at a time is a minute of
    /// numpy --- so a run that covers a handful must not empty the table for
    /// the fourteen hundred it did not look at.
    #[test]
    fn a_re_rank_replaces_one_item_and_leaves_the_rest() {
        let s = site();
        s.suggest_icons(&[
            ranked("Fishing Grubs", 926, 0.92, 0.27),
            ranked("Halas 10lb Meat Pie", 1107, 0.86, 0.12),
        ])
        .unwrap();
        s.suggest_icons(&[ranked("Fishing Grubs", 930, 0.97, 0.40)])
            .unwrap();

        let all = s.icon_suggestions().unwrap();
        assert_eq!(all.len(), 2, "a partial run emptied the table: {all:?}");
        let grubs = s.icon_suggestion("Fishing Grubs").unwrap().unwrap();
        assert_eq!(
            (grubs.icon, grubs.score),
            (930, 0.97),
            "the better ranking did not win"
        );
        assert!(s.icon_suggestion("Halas 10lb Meat Pie").unwrap().is_some());
    }

    /// The bar is the site's, applied at read time.
    ///
    /// The same two numbers a reading is judged by. `Weapon Ornamentation
    /// Token` is the case worth pinning: it scored 0.8097 against its crop
    /// and the runner-up was 0.0148 behind, so the top answer was right and
    /// the margin says nothing --- exactly the shape `ICON_MIN_GAP` exists to
    /// refuse.
    #[test]
    fn the_bar_is_score_and_margin_together() {
        assert!(ranked("Fishing Grubs", 926, 0.9207, 0.2771).is_certain());
        assert!(!ranked("Weapon Ornamentation Token", 5864, 0.8097, 0.0148).is_certain());
        assert!(!ranked("Bristly Boar Reins", 1634, 0.7907, 0.2046).is_certain());
        assert!(
            !ranked("Nothing", 0, 0.99, 0.99).is_certain(),
            "icon 0 is not an icon"
        );
    }

    /// The shortlist survives being written down and read back.
    #[test]
    fn the_runners_up_come_back_in_order() {
        let s = site();
        s.suggest_icons(&[Suggestion {
            item: "Fruit".into(),
            icon: 1037,
            score: 0.8278,
            gap: 0.2418,
            candidates: vec![(1037, 0.8278), (1040, 0.586), (939, 0.5731)],
            evidence: "eql_fruit.png".into(),
        }])
        .unwrap();
        let got = s.icon_suggestion("Fruit").unwrap().unwrap();
        assert_eq!(
            got.candidates,
            vec![(1037, 0.8278), (1040, 0.586), (939, 0.5731)]
        );
        assert_eq!(got.evidence, "eql_fruit.png");
    }

    #[test]
    fn a_pick_replaces_the_one_before_it() {
        let s = site();
        s.pick_icon("Damask Robe", 7703, 0.86, 0.07, "eql_damask_robe.png", "ed")
            .unwrap();
        s.pick_icon("Damask Robe", 838, 0.0, 0.0, "eql_damask_robe.png", "ed")
            .unwrap();
        let all = s.icon_picks().unwrap();
        assert_eq!(all.len(), 1, "two decisions about one item were both kept");
        assert_eq!(all[0].icon, 838);
        // A pick made by eye carries no score, and that is not the same as a
        // score of zero from the matcher.
        assert_eq!(all[0].score, 0.0);
    }

    /// The grade is not part of the identity: `+2` is a roll of the same item
    /// and shows the same icon.
    #[test]
    fn a_pick_is_keyed_on_the_base_item() {
        let s = site();
        s.pick_icon("Damask Robe +2", 838, 0.0, 0.0, "c.png", "ed")
            .unwrap();
        let got = s.icon_pick("Damask Robe").unwrap().expect("the base item");
        assert_eq!(got.icon, 838);
        assert!(
            s.unpick_icon("Damask Robe +5").unwrap(),
            "the grade blocked the un-pick"
        );
        assert!(s.icon_pick("Damask Robe").unwrap().is_none());
    }

    /// Zero would be stored, promoted, and then invisible to a reader that
    /// asks for `icon > 0` -- indistinguishable from the pick never saving.
    #[test]
    fn an_icon_number_must_be_positive() {
        let s = site();
        assert!(s.pick_icon("Damask Robe", 0, 0.0, 0.0, "", "ed").is_err());
        assert!(s.pick_icon("Damask Robe", -1, 0.0, 0.0, "", "ed").is_err());
        assert!(s.pick_icon("   ", 838, 0.0, 0.0, "", "ed").is_err());
    }
}
