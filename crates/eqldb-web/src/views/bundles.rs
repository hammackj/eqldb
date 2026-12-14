//! What arrived over `POST /api/bundle`, and what it would do.
//!
//! # Why this page exists
//!
//! A bundle is stored and stops. `worker.sh --bundles` folds it in, from a
//! shell, and until now there was nothing between arriving and being ingested
//! except an operator's willingness to read a `--dry-run`. Every submission is
//! meant to pass through review, and a review needs somewhere to happen.
//!
//! # Accepting does not ingest
//!
//! Pressing accept would have to reach an ingest, and this process cannot:
//! `eqldb_web` reads `game` and writes eight named tables in it, deliberately,
//! so that a form on a page cannot write what a bundle says. So accepting
//! records a decision in `site.bundle_decisions`, and
//! `worker.sh --bundles` folds in what is accepted and nothing else.
//!
//! Undecided is the third state and it is the default, because it is the
//! absence of a row. The importer refuses to act on it.

use eqldb_core::site::census::{Reading, ENOUGH, FLOOR};
use eqldb_core::site::decisions;
use eqldb_core::store::BundlePreview;
use eqldb_core::store::Section;
use maud::{html, Markup};

/// One stored bundle, as the list shows it.
pub struct Sent {
    /// What an editor decided, as a word --- empty for undecided, which is
    /// where every bundle starts and is what the importer will not act on.
    pub decision: String,
    pub who: String,
    pub id: String,
    pub received: String,
    pub generated: String,
    pub generator: String,
    pub size: String,
    /// Empty while it is still waiting. The column that makes the two-step
    /// design legible: a bundle on disk that has changed nothing.
    pub ingested: String,
    /// Whether the file behind the record is still there. A record without a
    /// file is not an error and needs a different fix, so it is said rather
    /// than hidden.
    pub on_disk: bool,
    /// Sections of this bundle that are unlike the sender's other bundles,
    /// already in words: `drops ×11`, `quests gone`.
    ///
    /// Read from the census rather than from the document, so a queue of
    /// twenty costs one query and no parsing. Empty is the ordinary case and
    /// the common one --- a mark on every row is a mark on none.
    pub odd: Vec<String>,
}

pub fn bundles(rows: &[Sent]) -> Markup {
    let pending = |r: &&Sent| r.ingested.is_empty();
    let undecided = rows
        .iter()
        .filter(pending)
        .filter(|r| r.decision.is_empty())
        .count();
    // Counted apart from the accepted ones rather than folded in with them.
    // "decided and not yet folded in" covered both and read as a queue the
    // worker was about to work through -- and a rejected bundle is the one
    // thing on this page that will never be folded in at all.
    let turned_away = rows
        .iter()
        .filter(pending)
        .filter(|r| r.decision == decisions::REJECTED)
        .count();
    let accepted = rows.iter().filter(pending).count() - undecided - turned_away;
    let done = rows.len() - rows.iter().filter(pending).count();
    html! {
        h1 { "Bundles" }
        p {
            "What contributors have sent to " code { "POST /api/bundle" } ". "
            "Arriving changes nothing: a bundle sits here until "
            code { "worker.sh --bundles" } " folds it in."
        }
        @if rows.is_empty() {
            p.note { "Nothing has been sent." }
        } @else {
            p.note {
                (undecided) " waiting for a decision, "
                (accepted) " accepted and not yet folded in, "
                (turned_away) " rejected, "
                (done) " already folded in."
            }
            @let marked = rows.iter().filter(pending).filter(|r| !r.odd.is_empty()).count();
            @if marked > 0 {
                p.note {
                    strong { (marked) }
                    @if marked == 1 { " of those carries a section " } @else {
                        " of those carry a section "
                    }
                    "unlike its sender's other bundles. That is where to look first; "
                    "it is a prompt, not a verdict, and the bundle's own page says "
                    "what the comparison was."
                }
            }
            table {
                thead {
                    tr {
                        th { "Contributor" } th { "Sent" } th { "Built" }
                        th { "By" } th { "Size" } th { "State" } th { "Unlike usual" }
                    }
                }
                tbody {
                    @for r in rows {
                        tr {
                            td {
                                @if r.on_disk {
                                    a href={ "/admin/bundles/" (r.who) "/" (r.id) } { (r.who) }
                                } @else {
                                    (r.who)
                                }
                            }
                            td { (r.received) }
                            td { (r.generated) }
                            td { (r.generator) }
                            td { (r.size) }
                            td {
                                @if !r.ingested.is_empty() {
                                    "folded in " (r.ingested)
                                } @else if !r.on_disk {
                                    span.problem { "recorded, not on disk" }
                                } @else if r.decision.is_empty() {
                                    "waiting for a decision"
                                } @else {
                                    (r.decision)
                                }
                            }
                            td {
                                @if r.odd.is_empty() {
                                    span.unknown { "·" }
                                } @else {
                                    span.problem { (r.odd.join(", ")) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One bundle, counted against what the site holds.
/// What has been decided about this one, if anything.
pub struct Decided<'a> {
    /// Empty for undecided.
    pub decision: &'a str,
    pub why: &'a str,
    pub when: &'a str,
    /// Whether the file has already been folded in, in which case a decision
    /// changes nothing and the form is not offered.
    pub ingested: bool,
}

pub fn bundle(
    who: &str,
    id: &str,
    p: &BundlePreview,
    // How each section reads against this sender's earlier bundles, in the
    // order the sections are in. Empty when there is no site schema to keep a
    // history in, which is a deployment without accounts --- and this page is
    // editor-gated, so that deployment never renders it.
    readings: &[Reading],
    d: &Decided<'_>,
    csrf: Option<&str>,
) -> Markup {
    // The findings, gathered before the table so the page can lead with them.
    // A reviewer who reads only the first screen has to see the one section
    // that is out of proportion; making them scan 29 rows for it is how a
    // check becomes a formality.
    let notable: Vec<(&Section, &Reading)> = p
        .sections
        .iter()
        .zip(readings.iter())
        .filter(|(_, r)| r.notable())
        .collect();
    // Whether there is a history at all. `TooEarly` on every section is a
    // sender's first few bundles, and saying "nothing unusual" there would be
    // a claim nothing checked.
    let no_history = !readings.is_empty()
        && readings
            .iter()
            .all(|r| matches!(r, Reading::TooEarly { .. }));
    html! {
        h1 { "Bundle from " (who) }
        p.note { code { (id) } }

        section.decision {
            @if d.ingested {
                p { "Folded in. A decision now changes nothing." }
                @if !d.decision.is_empty() {
                    p.note { (d.decision) " " (d.when) ". " (d.why) }
                }
            } @else {
                @if d.decision.is_empty() {
                    p { strong { "Waiting for a decision." } " The importer will not fold in a bundle nobody has accepted." }
                } @else {
                    p { strong { (d.decision) } " " (d.when) ". " (d.why) }
                    p.note { "Deciding again replaces this." }
                }
                form method="post" action={ "/admin/bundles/" (who) "/" (id) } .decideform {
                    @if let Some(t) = csrf { input type="hidden" name="csrf" value=(t); }
                    label for="why" { "Reason" }
                    input #why type="text" name="why" maxlength="600" autocomplete="off"
                          placeholder="required to reject; optional to accept";
                    button type="submit" name="action" value="accept" { "Accept" }
                    button type="submit" name="action" value="reject" { "Reject" }
                }
                p.note {
                    "Accepting records a decision; it does not write anything. "
                    code { "worker.sh --bundles" } " folds in what is accepted, "
                    "and nothing else."
                }
            }
        }

        @if p.complete {
            section.fresh {
                h2 { "This bundle is complete" }
                p {
                    "Its exporter read every input it knows about, so the ingest "
                    "will " strong { "replace" } " " (who) "'s rows with what is "
                    "here. A table listed below with nothing in it is a statement "
                    "that " (who) " has nothing in it."
                }
                p.note {
                    "So the " strong { "Change" } " column below can go either "
                    "way, and a red figure there is a row this ingest would "
                    "take away. The five item tables are the exception: they "
                    "are never cleared, by any bundle, so a reading accepted "
                    "on this site cannot be deleted by one."
                }
                p.note {
                    "The importer refuses one that would remove more than a tenth "
                    "of what they hold in any table, compared on keys rather than "
                    "counts. That check runs in the ingest, not here — this page "
                    "cannot reach the credential that can ask it."
                }
            }
        } @else {
            p {
                "This bundle is " strong { "not complete" } ", so the ingest "
                "merges it and " strong { "removes nothing" } ". A row it does "
                "not mention stays as it is."
            }
            p.note {
                "Which is why the " strong { "Change" } " column below has no "
                "red in it and cannot have any. A section where "
                (who) " holds more than this bundle carries has not lost "
                "anything — the bundle was silent about the rest. "
                code { "+N at most" } " is an upper bound rather than a count "
                "of new rows: some of the N overwrite rows already held, and "
                "which ones is a question only the ingest can answer, on keys."
            }
        }

        h2 { "New to the site" }
        p.note {
            "Keys nothing here has ever mentioned, from anybody — not just new "
            "to " (who) ". Every one of these is something the site would gain."
        }
        ul.newthings {
            // Green, because the whole list is additions --- these are keys no
            // contributor has ever sent. Nothing in this section can be a
            // removal, so nothing in it is ever red.
            li { span.delta.add { "+" (p.new_items.len()) } " items" (sample(&p.new_items)) }
            li {
                span.delta.add { "+" (p.new_creatures.len()) } " creatures"
                (sample(&p.new_creatures))
            }
            li { span.delta.add { "+" (p.new_zones.len()) } " zones" (sample(&p.new_zones)) }
        }

        // The zone roster is the site's one list of zones, and an ingest
        // replaces it whole (EQLDB-292). Shown only when the bundle carries
        // one; a removal here is refused at ingest without --allow-shrink.
        @if let Some(r) = &p.roster {
            h2 { "Zone roster" }
            p.note {
                "This bundle carries a roster of " (r.carried) " zones. It "
                "replaces the site's list for everybody, not just for " (who) "."
            }
            ul.newthings {
                li { span.delta.add { "+" (r.added.len()) } " zones" (sample(&r.added)) }
                li {
                    span.delta.(if r.removed.is_empty() { "same" } else { "gone" }) {
                        "−" (r.removed.len())
                    }
                    " zones" (sample(&r.removed))
                }
            }
        }

        // Only when there is something to say. An empty section headed
        // "logs somebody else holds" on every ordinary bundle would teach a
        // reviewer to scroll past the one that is not ordinary.
        @if !p.shared_logs.is_empty() {
            h2 { "Logs somebody else already holds" }
            p.note {
                "A log is one client's own file, so the same one under two "
                "names is usually one person with two machines — and the site "
                "sums loot counts across contributors, so every count these "
                "logs produced would be counted twice. Worth asking about "
                "before this is folded in; it is not by itself a reason to "
                "refuse."
            }
            ul.newthings {
                @for l in p.shared_logs.iter() {
                    li {
                        strong { (l.character) } " of " (l.server)
                        " — also held by " (l.held_by.join(", "))
                        " " code { (l.id) }
                    }
                }
            }
        }

        h2 { "Against " (who) "'s own bundles" }
        @if readings.is_empty() || no_history {
            p.note {
                "Nothing to compare against yet. A section is read against the "
                "middle value of " (who) "'s earlier bundles, and it takes "
                (ENOUGH) " of them before there is a middle. Until then this "
                "says so rather than calling a second bundle unusual for "
                "differing from the first."
            }
        } @else if notable.is_empty() {
            p { "Every section is within an order of magnitude of usual." }
        } @else {
            ul.newthings {
                @for (s, r) in notable.iter() {
                    li { strong { (s.label) } " — " (says(r, s.carried)) }
                }
            }
        }
        p.note {
            "The rule, in full: a section is compared with the "
            strong { "median" } " of what " (who) " sent in their other "
            "bundles — the middle one, not the average, so a single backfill "
            "does not raise the bar for everything after it. "
            strong { "Ten times or more" } " away in either direction is "
            "called out; below " (FLOOR) " rows nothing is, because twelve "
            "against a median of one is twelvefold and is also twelve rows. "
            "It is a prompt to look, not a verdict: a real evening in a new "
            "zone reads exactly like a parser fault from here."
        }

        h2 { "What it carries" }
        table {
            thead {
                // `.num` on the headers as well as the cells. `td.num` is
                // right-aligned and a bare `th` is not, so every heading here
                // sat at the left of a column whose figures sat at the right
                // --- which is what a reader means by the columns not lining
                // up.
                tr {
                    th { "Section" } th { "Table" } th.num { "In the bundle" }
                    th.num { (who) " holds" } th.num { "Change" }
                    th.num { "Against their history" }
                }
            }
            tbody {
                @for (i, s) in p.sections.iter().enumerate() {
                    tr.empty[s.carried == 0 && s.held == 0] {
                        td { (s.label) }
                        td { code { (s.table) } }
                        td.num { (s.carried) }
                        td.num { (s.held) }
                        td.num { (delta(s.carried, s.held, p.complete)) }
                        td.num { (reads(readings.get(i))) }
                    }
                }
            }
            tfoot {
                tr {
                    td colspan="2" { "total" }
                    td.num { (p.carried()) } td.num { (p.held()) }
                    td.num { (delta(p.carried(), p.held(), p.complete)) }
                    td {}
                }
            }
        }
        p.note {
            "Built by " code { (p.generator) } ". Counted from the document and "
            "from " code { "game" } ", independently of the importer — if these "
            "and the ingest disagree, one of them is wrong and this is where it "
            "shows before the write rather than after."
        }
    }
}

/// What this section's row would gain or lose, signed and coloured.
///
/// # The subtraction was the reader's to do
///
/// The table gave "in the bundle" and "they hold" as two unsigned counts in
/// adjacent columns and left the arithmetic to whoever was deciding. That is
/// the one question the page exists to answer --- a reviewer is agreeing to a
/// write --- and it was the only thing on the page not written down.
///
/// # Red only where a row can actually lose something
///
/// Which of the two counts is bigger is not the answer on its own, because
/// what an ingest does with them depends on the bundle:
///
/// * a **complete** bundle re-lays its contributor's rows, so the difference
///   is the change and it can be negative. That is the red case, and it is
///   real: `INGEST_CLEARS` is deleted `WHERE contributor = $1` before the new
///   rows go in.
/// * an **incomplete** bundle merges. Nothing is deleted, by any arithmetic,
///   so a row where they hold more than the bundle carries has not lost
///   anything --- the bundle simply did not mention the rest. Showing `-37`
///   there would be false, and it is exactly the case the operator asked
///   about: "nothing should be removed".
///
/// So an incomplete bundle gets `+N` for what it brings and a dot for a
/// section it is silent on, and never a minus. `+N` there is an upper bound
/// rather than a count of new rows --- some of the N overwrite rows already
/// held --- which is why it reads `+412 at most` and not `+412`.
///
/// The five item tables are the other half of this and are not special-cased
/// here: they are in `bundle::NEVER_CLEARED`, so even a complete bundle
/// cannot delete them. `p.complete` is what the ingest branches on, and this
/// says what that branch does.
fn delta(carried: usize, held: usize, complete: bool) -> Markup {
    if !complete {
        return html! {
            @if carried == 0 {
                span.delta.same { "·" }
            } @else {
                span.delta.add { "+" (carried) " at most" }
            }
        };
    }
    html! {
        @if carried > held {
            span.delta.add { "+" (carried - held) }
        } @else if carried < held {
            span.delta.gone { "\u{2212}" (held - carried) }
        } @else if carried == 0 {
            span.delta.same { "·" }
        } @else {
            span.delta.same { "0" }
        }
    }
}

/// A few of the names, so a count is recognisable.
///
/// Capped rather than complete: a thousand new items is a number to react to,
/// and the first handful is what says *which kind* of thousand it is.
fn sample(keys: &[String]) -> Markup {
    html! {
        @if !keys.is_empty() {
            // `.names`, not `.note`. `.note` is the panel style --- padding,
            // background, a left border and a vertical margin --- and on an
            // inline span the background paints over the lines either side
            // without moving them apart, so six item names ran through their
            // own neighbours.
            span.names {
                " — " (keys.iter().take(6).cloned().collect::<Vec<_>>().join(", "))
                @if keys.len() > 6 { ", …" }
            }
        }
    }
}

/// A section and its reading, in the few words a queue row has.
///
/// The table's reader-facing label where there is one, because the queue is
/// read by somebody deciding rather than somebody holding the schema in mind.
pub fn odd_says(table: &str, r: &Reading) -> String {
    let label = eqldb_core::store::label_for(table).unwrap_or(table);
    match r {
        Reading::Appeared => format!("{label} new"),
        Reading::Above { times, .. } => format!("{label} ×{times:.0}"),
        Reading::Below { times, .. } if *times == 0.0 => format!("{label} gone"),
        Reading::Below { times, .. } => format!("{label} 1/{:.0}", 1.0 / times),
        // Neither is notable, so neither reaches a queue row. Said rather
        // than unreachable!(), because a panic in a list page would take
        // every other row's answer with it.
        Reading::Ordinary { .. } | Reading::TooEarly { .. } => label.to_string(),
    }
}

/// One reading, in the narrow space a table cell has.
///
/// Dashes for the two that are not findings, rather than words: a column
/// repeating "usual" 29 times is a column a reader stops seeing, and the
/// findings have to survive being read at a glance.
fn reads(r: Option<&Reading>) -> String {
    match r {
        None | Some(Reading::TooEarly { .. }) => "—".to_string(),
        Some(Reading::Ordinary { .. }) => "·".to_string(),
        Some(Reading::Appeared) => "new".to_string(),
        Some(Reading::Above { times, .. }) => format!("×{times:.0}"),
        // A ratio below one reads badly as `×0`, so the small side is said
        // as the fraction it is.
        Some(Reading::Below { times, .. }) => {
            if *times == 0.0 {
                "gone".to_string()
            } else {
                format!("1/{:.0}", 1.0 / times)
            }
        }
    }
}

/// The same reading in a sentence, for the findings list.
fn says(r: &Reading, carried: usize) -> String {
    match r {
        Reading::Appeared => {
            format!("{carried} rows, and their other bundles carry none at all")
        }
        Reading::Above { median, times } => {
            format!("{carried} rows — {times:.0} times the usual {median}")
        }
        Reading::Below { median, times } if *times == 0.0 => {
            format!("nothing, where they usually send {median}")
        }
        Reading::Below { median, .. } => {
            format!("{carried} rows, where they usually send {median}")
        }
        // Not reachable from `notable`, and said plainly rather than
        // unreachable!() so a future caller gets a sentence and not a panic.
        Reading::Ordinary { median } => format!("{carried} rows, usually {median}"),
        Reading::TooEarly { seen } => format!("{carried} rows, with {seen} earlier to compare"),
    }
}

#[cfg(test)]
mod delta_tests {
    use super::delta;

    /// An incomplete bundle cannot show a removal, because it cannot make one.
    ///
    /// This is the whole reason the column is signed. An ingest branches on
    /// `bundle.complete` and nothing else --- `store::ingest` deletes
    /// `WHERE contributor = $1` across `INGEST_CLEARS` when it is true and
    /// takes a count when it is false --- so a merging bundle whose section
    /// carries fewer rows than the contributor holds has not lost anything.
    /// The bundle was silent about the rest.
    ///
    /// Rendering `-37` there would tell a reviewer they were about to delete
    /// 37 rows by agreeing to a merge.
    #[test]
    fn a_merging_bundle_never_shows_a_removal() {
        for (carried, held) in [(0usize, 900usize), (5, 900), (900, 5), (900, 900)] {
            let html = delta(carried, held, false).into_string();
            assert!(
                !html.contains("gone") && !html.contains('\u{2212}'),
                "carried {carried} held {held} rendered a removal: {html}"
            );
        }
        // And what it does say: an upper bound, marked as one.
        assert!(delta(412, 900, false)
            .into_string()
            .contains("+412 at most"));
        // A section it is silent on is a dot, not a zero --- nothing happens
        // to that table at all.
        let quiet = delta(0, 900, false).into_string();
        assert!(quiet.contains("·") && quiet.contains("same"), "{quiet}");
    }

    /// A complete bundle re-lays its contributor's rows, so the difference is
    /// the change and it goes both ways.
    #[test]
    fn a_complete_bundle_says_which_way_the_row_moves() {
        let up = delta(900, 488, true).into_string();
        assert!(up.contains("delta add") && up.contains("+412"), "{up}");

        let down = delta(488, 525, true).into_string();
        assert!(down.contains("delta gone"), "{down}");
        // The sign is in the text, not only in the colour: a monochrome
        // screen and a red-green reader both have to be able to read this.
        assert!(down.contains('\u{2212}') && down.contains("37"), "{down}");

        // Unchanged, and never sent at all, are different facts.
        assert!(delta(900, 900, true).into_string().contains(">0<"));
        assert!(delta(0, 0, true).into_string().contains("·"));
    }
}
