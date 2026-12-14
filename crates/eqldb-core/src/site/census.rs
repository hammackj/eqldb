//! What each stored bundle carried, per table, and what that says about the
//! next one.
//!
//! # The question this exists to answer
//!
//! From the card that asked for the inspector: *"a drop count an order of
//! magnitude off their median, a creature killed more times than the log has
//! hours"*. The page could already say a bundle carries 1,673 drops. It could
//! not say whether that is a good evening or a parser fault, because it had
//! nothing to compare against --- every bundle was the first one anybody had
//! counted.
//!
//! So each bundle's section counts are kept when it arrives, and a later one
//! is read against them.
//!
//! # Median, not mean
//!
//! One 40,000-row backfill in a contributor's history drags a mean far enough
//! that nothing after it ever looks unusual --- which is precisely backwards,
//! since the backfill is the thing that should have been looked at. A median
//! is unmoved by it.
//!
//! # Where the rule can fail
//!
//! Two bundles are not a history. With fewer than [`ENOUGH`] earlier bundles
//! the answer is [`Reading::TooEarly`] and the page says so, rather than
//! calling the second bundle an outlier for differing from the first.
//!
//! A median of zero is the other end of it: a section that has always been
//! empty and now carries rows is *interesting*, but every multiple of zero is
//! infinite, so it cannot be expressed as a ratio and is reported as
//! [`Reading::Appeared`] --- a different sentence, because it is a different
//! observation.

use anyhow::Result;

use crate::db_params as params;

use super::Site;

/// How many earlier bundles it takes before a median is worth quoting.
///
/// Three, which is the smallest number with a middle. Two would make every
/// second bundle an outlier for not resembling the first, and one is not a
/// comparison at all.
pub const ENOUGH: usize = 3;

/// How far from the median counts as far. An order of magnitude, in the
/// card's own words, in both directions.
pub const FAR: f64 = 10.0;

/// A section's count is not worth flagging below this however the ratio
/// reads. Twelve against a median of one is a tenfold jump and is also
/// twelve rows; the page would cry outlier over a rounding difference in
/// somebody's evening.
pub const FLOOR: i64 = 50;

/// What one section of an arriving bundle looks like against its sender's
/// own history.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// Fewer than [`ENOUGH`] earlier bundles carry this table.
    TooEarly { seen: usize },
    /// Within an order of magnitude of the median, or under [`FLOOR`].
    Ordinary { median: i64 },
    /// The median is zero and this one is not: a section that has never
    /// carried anything from this sender before.
    Appeared,
    /// Far above the median.
    Above { median: i64, times: f64 },
    /// Far below it, which is the shape a truncated or half-parsed log has.
    Below { median: i64, times: f64 },
}

impl Reading {
    /// Whether this is worth a reader's attention. `TooEarly` is not: it is
    /// the honest absence of an answer, not a finding.
    pub fn notable(&self) -> bool {
        matches!(
            self,
            Self::Appeared | Self::Above { .. } | Self::Below { .. }
        )
    }
}

/// One table's count in one bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    pub table_name: String,
    pub rows: i64,
}

impl Site {
    /// Record what a bundle carried. Idempotent: the same bundle counted
    /// twice replaces its own row rather than accumulating, because a bundle
    /// id is the digest of its bytes and there is only one answer.
    ///
    /// Written when the bundle is received, and again when the inspector
    /// renders one --- which is what backfills the bundles that arrived
    /// before this table existed. Both callers already hold the parsed
    /// document, so neither pays to read it again.
    pub fn record_census(
        &self,
        contributor: &str,
        bundle_id: &str,
        generated_at: i64,
        counted: &[Counted],
        at: i64,
    ) -> Result<()> {
        anyhow::ensure!(
            !contributor.trim().is_empty() && !bundle_id.trim().is_empty(),
            "a census has to be about some bundle of somebody's"
        );
        for c in counted {
            self.conn.execute(
                "INSERT INTO bundle_census
                        (contributor, bundle_id, table_name, rows, generated_at, recorded)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (contributor, bundle_id, table_name) DO UPDATE SET
                     rows         = excluded.rows,
                     generated_at = excluded.generated_at,
                     recorded     = excluded.recorded",
                &params![
                    contributor,
                    bundle_id,
                    c.table_name,
                    c.rows,
                    generated_at,
                    at
                ],
            )?;
        }
        Ok(())
    }

    /// Whether this bundle has already been counted.
    ///
    /// One round trip, asked before the write, because the write is 29 of
    /// them --- one per section --- and the inspector page records the census
    /// every time it renders. On a local socket that is cheap and on a remote
    /// one it is 8ms each, which would have put a quarter of a second onto a
    /// page that takes 287. The recording is idempotent either way; this is
    /// about what it costs, not what it means.
    pub fn census_recorded(&self, contributor: &str, bundle_id: &str) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM bundle_census
              WHERE contributor = $1 AND bundle_id = $2",
            &params![contributor, bundle_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Every count this contributor has on file for one table, excluding one
    /// bundle --- the one being read, which must not be part of the history
    /// it is read against.
    pub fn census_history(
        &self,
        contributor: &str,
        table_name: &str,
        except: &str,
    ) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT rows FROM bundle_census
              WHERE contributor = $1 AND table_name = $2 AND bundle_id <> $3
              ORDER BY generated_at, bundle_id",
        )?;
        let v = stmt
            .query_map(&params![contributor, table_name, except], |r| {
                r.get::<_, i64>(0)
            })?
            .collect::<crate::store::db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Every count this contributor has on file, by table, excluding one
    /// bundle.
    ///
    /// One round trip for the whole page. The per-table form below is the
    /// readable one and is what the tests use; a page asking it 29 times
    /// would be 29 queries for a few hundred rows that arrive together.
    pub fn census_by_table(
        &self,
        contributor: &str,
        except: &str,
    ) -> Result<std::collections::HashMap<String, Vec<i64>>> {
        let mut stmt = self.conn.prepare(
            "SELECT table_name, rows FROM bundle_census
              WHERE contributor = $1 AND bundle_id <> $2
              ORDER BY table_name, generated_at, bundle_id",
        )?;
        let mut out: std::collections::HashMap<String, Vec<i64>> = Default::default();
        for row in stmt.query_map(&params![contributor, except], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (table, rows) = row?;
            out.entry(table).or_default().push(rows);
        }
        Ok(out)
    }

    /// Forget what a bundle carried, because the bundle itself is being
    /// forgotten.
    ///
    /// Returns how many rows went, so the caller can say so: "forgot the
    /// bundle" and "forgot the bundle and its counts" are different claims
    /// and the second one is the one being made.
    pub fn forget_census(&self, contributor: &str, bundle_id: &str) -> Result<usize> {
        anyhow::ensure!(
            !bundle_id.trim().is_empty(),
            "forgetting every bundle a contributor ever sent is not what \
             --forget-bundle does; name one"
        );
        Ok(self.conn.execute(
            "DELETE FROM bundle_census WHERE contributor = $1 AND bundle_id = $2",
            &params![contributor, bundle_id],
        )?)
    }

    /// Every count on file, for the queue.
    ///
    /// One query for the whole page, because the queue asks the same question
    /// of every row and the alternative is a query per bundle per section.
    /// The data is small --- one row per section per bundle --- and the
    /// judging is done by [`stand_out`], which is a pure function of it.
    pub fn census_all(&self) -> Result<Vec<Counted3>> {
        let mut stmt = self.conn.prepare(
            "SELECT contributor, bundle_id, table_name, rows FROM bundle_census
              ORDER BY contributor, table_name, generated_at, bundle_id",
        )?;
        let v = stmt
            .query_map(&[], |r| {
                Ok(Counted3 {
                    contributor: r.get(0)?,
                    bundle_id: r.get(1)?,
                    table_name: r.get(2)?,
                    rows: r.get(3)?,
                })
            })?
            .collect::<crate::store::db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// How one section of one bundle reads against the sender's history.
    pub fn how_it_reads(
        &self,
        contributor: &str,
        bundle_id: &str,
        table_name: &str,
        rows: i64,
    ) -> Result<Reading> {
        let history = self.census_history(contributor, table_name, bundle_id)?;
        Ok(against(&history, rows))
    }
}

/// One table's count in one bundle, with the bundle named.
///
/// The queue's shape rather than the page's: the page already knows whose
/// bundle it is looking at, and the queue is looking at everybody's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted3 {
    pub contributor: String,
    pub bundle_id: String,
    pub table_name: String,
    pub rows: i64,
}

/// Which sections of which bundles stand out, judged against the other
/// bundles of the same contributor.
///
/// Keyed `(contributor, bundle_id)`, and only bundles with something to say
/// appear --- a queue where every row carries a mark is a queue with no
/// marks. Each bundle is judged against its sender's *other* bundles, so a
/// backfill does not excuse itself.
///
/// A pure function over what `census_all` returned, so the queue and the
/// detail page apply one rule and the tests can put a history in front of it
/// without a database.
pub fn stand_out(
    all: &[Counted3],
) -> std::collections::HashMap<(String, String), Vec<(String, Reading)>> {
    // Every count per (contributor, table), each still knowing which bundle
    // it came from: the history a bundle is judged against is everybody
    // else's, and the exclusion is by bundle rather than by value. Two
    // bundles that happened to carry the same number are two observations,
    // and dropping "a 100" instead of "this bundle's 100" would be right by
    // arithmetic and wrong by accident.
    let mut history: std::collections::HashMap<(&str, &str), Vec<(&str, i64)>> = Default::default();
    for c in all {
        history
            .entry((c.contributor.as_str(), c.table_name.as_str()))
            .or_default()
            .push((c.bundle_id.as_str(), c.rows));
    }

    let mut out: std::collections::HashMap<(String, String), Vec<(String, Reading)>> =
        Default::default();
    for c in all {
        let Some(rows) = history.get(&(c.contributor.as_str(), c.table_name.as_str())) else {
            continue;
        };
        let others: Vec<i64> = rows
            .iter()
            .filter(|(id, _)| *id != c.bundle_id)
            .map(|(_, n)| *n)
            .collect();
        let reading = against(&others, c.rows);
        if reading.notable() {
            out.entry((c.contributor.clone(), c.bundle_id.clone()))
                .or_default()
                .push((c.table_name.clone(), reading));
        }
    }
    out
}

/// The rule itself, as a plain function of the numbers.
///
/// Separated from the query so it can be tested on the cases that matter ---
/// an empty history, a median of zero, a section that vanished --- without
/// building a database for each one, and so the page and the tests are
/// reading the same rule rather than two statements of it.
pub fn against(history: &[i64], rows: i64) -> Reading {
    if history.len() < ENOUGH {
        return Reading::TooEarly {
            seen: history.len(),
        };
    }
    let mut sorted = history.to_vec();
    sorted.sort_unstable();
    // The lower of the two middles on an even count, rather than their mean.
    // A mean of two middles is a number nobody sent, and the whole point of
    // the median here is that every value quoted was really observed.
    let median = sorted[(sorted.len() - 1) / 2];

    if median == 0 {
        return if rows > 0 {
            Reading::Appeared
        } else {
            Reading::Ordinary { median }
        };
    }
    // Under the floor nothing is remarkable, whichever way the ratio points.
    if rows < FLOOR && median < FLOOR {
        return Reading::Ordinary { median };
    }
    let times = rows as f64 / median as f64;
    if times >= FAR {
        Reading::Above { median, times }
    } else if times <= 1.0 / FAR {
        Reading::Below { median, times }
    } else {
        Reading::Ordinary { median }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::Site;

    #[test]
    fn two_bundles_are_not_a_history() {
        assert_eq!(against(&[], 900), Reading::TooEarly { seen: 0 });
        assert_eq!(against(&[10], 900), Reading::TooEarly { seen: 1 });
        assert_eq!(against(&[10, 12], 900), Reading::TooEarly { seen: 2 });
        // And three is, even when they disagree with each other.
        assert!(matches!(
            against(&[10, 12, 11], 9_000),
            Reading::Above { .. }
        ));
    }

    #[test]
    fn the_median_is_a_number_somebody_actually_sent() {
        // Mean 2,527; median 100. A single backfill must not raise the bar
        // for everything after it, which is the whole reason this is a
        // median.
        let history = [90, 100, 110, 9_810];
        let Reading::Ordinary { median } = against(&history, 120) else {
            panic!("120 against a median of 100 is ordinary")
        };
        assert_eq!(median, 100);
        assert!(
            history.contains(&median),
            "the median quoted was never sent"
        );
    }

    #[test]
    fn an_order_of_magnitude_either_way_is_the_line() {
        let h = [100, 100, 100];
        assert!(
            matches!(against(&h, 999), Reading::Ordinary { .. }),
            "just under"
        );
        assert!(
            matches!(against(&h, 1_000), Reading::Above { .. }),
            "exactly ten times"
        );
        assert!(
            matches!(against(&h, 11), Reading::Ordinary { .. }),
            "just over a tenth"
        );
        assert!(
            matches!(against(&h, 10), Reading::Below { .. }),
            "exactly a tenth"
        );
    }

    #[test]
    fn a_section_that_stops_arriving_is_as_visible_as_one_that_grows() {
        // The truncated-log shape: everything else normal, this one gone.
        // It reads as `Below` rather than as nothing, which is the point of
        // storing zeroes rather than omitting empty sections.
        let Reading::Below { median, .. } = against(&[900, 1_000, 1_100], 0) else {
            panic!("a section that vanished is a finding")
        };
        assert_eq!(median, 1_000);
    }

    #[test]
    fn a_section_never_seen_before_is_said_differently() {
        // Every multiple of zero is infinite, so this cannot be a ratio.
        assert_eq!(against(&[0, 0, 0], 40), Reading::Appeared);
        assert_eq!(against(&[0, 0, 0], 0), Reading::Ordinary { median: 0 });
    }

    #[test]
    fn small_numbers_do_not_shout() {
        // 12 against a median of 1 is twelve-fold and is also twelve rows.
        assert!(matches!(against(&[1, 1, 1], 12), Reading::Ordinary { .. }));
        // But the same ratio at scale is the thing being looked for.
        assert!(matches!(
            against(&[100, 100, 100], 1_200),
            Reading::Above { .. }
        ));
    }

    #[test]
    fn the_queue_marks_the_odd_bundle_and_leaves_the_rest_unmarked() {
        let c = |bundle: &str, table: &str, rows: i64| Counted3 {
            contributor: "who".into(),
            bundle_id: bundle.into(),
            table_name: table.into(),
            rows,
        };
        let all = vec![
            c("b0", "drops", 90),
            c("b1", "drops", 100),
            c("b2", "drops", 110),
            c("big", "drops", 1_100),
            // A second table, ordinary throughout, so a marked bundle is
            // marked for a reason rather than for existing.
            c("b0", "kills", 40),
            c("b1", "kills", 41),
            c("b2", "kills", 39),
            c("big", "kills", 40),
        ];
        let marks = stand_out(&all);
        assert_eq!(
            marks.len(),
            1,
            "more than the odd one was marked: {marks:?}"
        );
        let (table, reading) = &marks[&("who".to_string(), "big".to_string())][0];
        assert_eq!(table, "drops");
        assert!(
            matches!(reading, Reading::Above { median: 100, .. }),
            "{reading:?}"
        );
    }

    #[test]
    fn a_bundle_is_not_judged_against_itself() {
        // Four identical bundles: nothing stands out, and the one being
        // judged is not sitting in its own history making itself look
        // normal. The identical counts are the point --- excluding by value
        // rather than by bundle would take somebody else's row here.
        let c = |bundle: &str, rows: i64| Counted3 {
            contributor: "who".into(),
            bundle_id: bundle.into(),
            table_name: "drops".into(),
            rows,
        };
        let all = vec![c("a", 100), c("b", 100), c("c", 100), c("d", 100)];
        assert!(stand_out(&all).is_empty());

        // And the same four with one outlier: removing *one* matching value
        // leaves three to take a median of, so it is still judged.
        let mut with_odd = all;
        with_odd.push(c("odd", 5_000));
        let marks = stand_out(&with_odd);
        assert_eq!(marks.len(), 1);
        assert!(marks.contains_key(&("who".to_string(), "odd".to_string())));
    }

    #[test]
    fn one_contributors_history_does_not_judge_another() {
        let c = |who: &str, bundle: &str, rows: i64| Counted3 {
            contributor: who.into(),
            bundle_id: bundle.into(),
            table_name: "drops".into(),
            rows,
        };
        let all = vec![
            c("steady", "s0", 100),
            c("steady", "s1", 100),
            c("steady", "s2", 100),
            // A second person whose first bundle is large. Against the other
            // person's history it is an outlier; against their own there is
            // no history at all, and that is the answer.
            c("newcomer", "n0", 5_000),
        ];
        assert!(
            stand_out(&all).is_empty(),
            "a newcomer was judged against somebody else's evenings"
        );
    }

    #[test]
    fn forgetting_a_bundle_takes_its_counts_out_of_the_history() {
        let site = Site::scratch().unwrap();
        let one = |n: i64| {
            vec![Counted {
                table_name: "drops".into(),
                rows: n,
            }]
        };
        for (i, n) in [90i64, 100, 110, 5_000].into_iter().enumerate() {
            site.record_census("who", &format!("b{i}"), 1_000 + i as i64, &one(n), 1_000)
                .unwrap();
        }
        // The 5,000-row bundle turns out to be a mis-parse and is forgotten.
        // Until it is, it sits in the history that judges the next one.
        assert_eq!(site.forget_census("who", "b3").unwrap(), 1);
        assert_eq!(
            site.census_history("who", "drops", "new").unwrap(),
            vec![90, 100, 110]
        );
        // Forgetting it twice is not an error, and forgetting one nobody
        // sent is not either: both mean the same thing afterwards.
        assert_eq!(site.forget_census("who", "b3").unwrap(), 0);
        assert!(
            site.forget_census("who", "  ").is_err(),
            "an empty id would have taken every bundle they ever sent"
        );
    }

    #[test]
    fn notable_is_the_findings_and_not_the_silences() {
        assert!(!Reading::TooEarly { seen: 1 }.notable());
        assert!(!Reading::Ordinary { median: 3 }.notable());
        assert!(Reading::Appeared.notable());
        assert!(Reading::Above {
            median: 1,
            times: 10.0
        }
        .notable());
        assert!(Reading::Below {
            median: 1,
            times: 0.1
        }
        .notable());
    }
}
