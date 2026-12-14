//! The raid leaderboard, and one attempt at a boss.
//!
//! # What the page is a leaderboard *of*
//!
//! One person's builds against each other, not one person against the world.
//! Nothing here is a claim about the game — it is a record of what a
//! particular character running a particular class loadout managed against a
//! particular boss at a particular tier — and the page says so rather than
//! dressing a personal log up as a ranking.
//!
//! # The one thing this page must not do
//!
//! Print a best time that is not one. The parser's own `boss_kills.duration`
//! is a snapshot taken while the fight was still running on 23 of the 152
//! kills on file, and the shortest figure for *every* boss was one of them —
//! a five-second Lady Vox against a real seventy. Every time shown here is
//! `at - enc_start`, the span from the fight beginning to the boss dying, and
//! where the parser's own figure disagrees the row says so out loud instead of
//! quietly showing the better-looking number.

use super::*;
use eqldb_core::store::{Leaderboard, RaidKill, RaidRecord};

/// The address one attempt lives at.
///
/// Built from character, server and the moment of the kill, because that is
/// re-derivable from the record itself, so it survives the database being
/// rebuilt from scratch and a link written down anywhere keeps working.
fn kill_link(k: &RaidKill) -> String {
    format!(
        "/raid-kill/{}/{}/{}",
        enc(&k.server),
        enc(&k.character),
        k.at
    )
}

/// `2m 14s`, or a dash where nothing can say.
///
/// A dash rather than `0s`, because those are different facts: a kill with no
/// encounter behind it has no clock, and printing zero would put it top of
/// every ranking on the page.
fn secs(s: i64) -> Markup {
    html! {
        @if s > 0 { (fmt::duration(s as u64)) } @else { span.unknown { "—" } }
    }
}

/// The whole grid.
pub fn leaderboard(board: &Leaderboard, kills: &[RaidKill], all_servers: bool) -> Markup {
    let bosses = board.bosses.len();
    let builds = board.builds.len();
    html! {
        h1 { "Raid leaderboard" }

        // The total first, the way every other list page on the site states
        // one: a card on the front page counts this, and `check-counts` opens
        // the card onto the page to see whether the two agree.
        p.sub {
            (fmt::count(board.total as u64))
            @if board.total == 1 { " kill" } @else { " kills" }
            " · " (fmt::count(bosses as u64))
            @if bosses == 1 { " boss" } @else { " bosses" }
            " · " (fmt::count(builds as u64))
            @if builds == 1 { " build" } @else { " builds" }
            @if let (Some(first), Some(last)) =
                (kills.iter().map(|k| k.at).min(), kills.iter().map(|k| k.at).max())
            {
                " · " (fmt::date(first)) " to " (fmt::date(last))
            }
        }

        p.note {
            "These are one player's kills, not a server ranking. A time is the "
            "span from the fight starting to the boss dying, and it is only "
            "comparable within a boss and a tier — the instance tier changes "
            "the fight and not the reward, so a tier 0 kill and a tier 4 kill "
            "are never ranked against each other."
        }

        // What the scope is holding back, said before the grid rather than
        // under it. `exclude_servers` is a site-wide rule and it is right;
        // what would be wrong is a page that silently drops four of nine
        // builds and presents the remainder as the whole record.
        @if board.excluded_kills > 0 && !all_servers {
            p.sub.dim {
                (fmt::count(board.excluded_kills as u64))
                @if board.excluded_kills == 1 { " kill is" } @else { " kills are" }
                " on a server this site does not show"
                @if !board.excluded_builds.is_empty() {
                    ", and "
                    (fmt::count(board.excluded_builds.len() as u64))
                    @if board.excluded_builds.len() == 1 { " build" } @else { " builds" }
                    " appear nowhere else: " (board.excluded_builds.join(", "))
                }
                ". " a href="/raids/leaderboard?all=1" { "Show them anyway" } "."
            }
        } @else if all_servers {
            p.sub.dim {
                "Showing every server, including ones the rest of the site "
                "excludes. " a href="/raids/leaderboard" { "Back to the usual scope" } "."
            }
        }

        @if board.records.is_empty() {
            (empty("No raid kills on file. `eqldb-ingest --raid-kills` loads them
                    from the parser's own history."))
        }

        (by_build(board))

        @for boss in &board.bosses {
            (boss_grid(board, boss, kills))
        }
    }
}

/// One row per build: what it has actually cleared.
///
/// First on the page because it answers the question the page is for — which
/// of these loadouts is the one that kills things — before descending into any
/// particular boss.
fn by_build(board: &Leaderboard) -> Markup {
    html! {
        h2 { "By build" }
        .wrap {
            table {
                thead { tr {
                    th { "Build" }
                    th.num { "Kills" }
                    th.num { "Bosses" }
                    th.num { "Tiers" }
                    th { "Best clear at the hardest tier it has cleared" }
                } }
                tbody {
                    @for build in &board.builds {
                        @let mine: Vec<&RaidRecord> =
                            board.records.iter().filter(|r| &r.build == build).collect();
                        @let kills: usize = mine.iter().map(|r| r.kills).sum();
                        @let bosses = {
                            let mut v: Vec<&str> =
                                mine.iter().map(|r| r.boss.as_str()).collect();
                            v.sort_unstable();
                            v.dedup();
                            v.len()
                        };
                        @let top = mine.iter().map(|r| r.difficulty).max().unwrap_or(0);
                        @let tiers = {
                            let mut v: Vec<i64> = mine.iter().map(|r| r.difficulty).collect();
                            v.sort_unstable();
                            v.dedup();
                            v.len()
                        };
                        tr {
                            td { strong { (build) } }
                            td.num { (fmt::count(kills as u64)) }
                            td.num { (bosses) }
                            td.num { (tiers) }
                            td {
                                // The hardest tier it has cleared, and what it
                                // did there. "Best time" across every tier
                                // would reward the build that only ever fought
                                // the easy version.
                                span.tag { "T" (top) }
                                " "
                                @let at_top: Vec<&&RaidRecord> =
                                    mine.iter().filter(|r| r.difficulty == top).collect();
                                (fmt::count(at_top.len() as u64))
                                @if at_top.len() == 1 { " boss" } @else { " bosses" }
                                @if let Some(fastest) =
                                    at_top.iter().filter(|r| r.best_seconds > 0)
                                          .min_by_key(|r| r.best_seconds)
                                {
                                    ", fastest " (fmt::duration(fastest.best_seconds as u64))
                                    " on " (fastest.boss)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Best time against tier, one line per build.
///
/// # What the chart is for, given the table is right there
///
/// The table answers "what was the best time"; this answers "what does the
/// tier cost". They are different questions and the second one is invisible in
/// a grid of numbers: a build whose line climbs gently is one the difficulty
/// barely touches, and a build whose line goes near-vertical between T2 and T3
/// has hit something it cannot handle. That shape is what a reader takes from
/// a chart and would have to do arithmetic to take from the table.
///
/// # Down is better, and the chart says so
///
/// Every other chart on the site plots more-is-more. This one plots seconds,
/// where less is better, so the axis carries the word rather than trusting a
/// reader to infer it from the numbers.
///
/// # Where a build has no kill at a tier
///
/// The line stops. It does not bridge the gap: a segment drawn from T1 to T3
/// passes through a T2 the build never fought, and a reader reads a line as a
/// claim about every point it crosses. Each unbroken run of tiers is its own
/// polyline, and a run of one is a marker with no line at all.
fn tier_chart(board: &Leaderboard, boss: &str, builds: &[&String]) -> Markup {
    // The tiers this boss has actually been fought at, in order. Positions on
    // the axis, not values: T0 to T4 is a sequence of five settings, and
    // spacing them by their numbers would be arithmetic on a label.
    let tiers: Vec<i64> = board
        .difficulties
        .iter()
        .copied()
        .filter(|d| {
            board
                .records
                .iter()
                .any(|r| r.boss == boss && r.difficulty == *d && r.best_seconds > 0)
        })
        .collect();

    // One timed point is not a shape. Two tiers is the least that can slope,
    // and below that the table already says everything the chart could.
    let timed = |build: &str, d: i64| -> Option<&RaidRecord> {
        board
            .records
            .iter()
            .find(|r| r.boss == boss && r.difficulty == d && r.build == build && r.best_seconds > 0)
    };
    let drawn: Vec<&&String> = builds
        .iter()
        .filter(|b| tiers.iter().filter(|d| timed(b, **d).is_some()).count() > 1)
        .collect();
    if tiers.len() < 2 || drawn.is_empty() {
        return html! {};
    }

    let (w, h) = (1200.0_f64, 200.0_f64);
    let pad = 76.0_f64; // the value axis, in seconds
    let sky = 12.0_f64;
    // Deep enough that the tier labels clear the "0s" on the value axis. At
    // 22 the two sat ten pixels apart and the leftmost pair -- "0s" ending at
    // x=70, "T0" centred on x=76 -- overlapped outright.
    let floor = 30.0_f64;
    let plot = w - pad - 14.0; // and a little room for the last tier's label
    let top = board
        .records
        .iter()
        .filter(|r| r.boss == boss && drawn.iter().any(|b| &r.build == **b))
        .map(|r| r.best_seconds)
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    // The x of a tier is its index, so the gap between T0 and T1 is the gap
    // between T3 and T4 whatever the numbers are.
    let x = |i: usize| -> f64 {
        if tiers.len() == 1 {
            pad + plot / 2.0
        } else {
            pad + (i as f64 / (tiers.len() - 1) as f64) * plot
        }
    };
    let y = |v: i64| sky + h - (v as f64 / top) * h;

    html! {
        .legend {
            @for (n, b) in drawn.iter().enumerate() {
                span class=(format!("key s{}", n % 5 + 1)) {
                    span.sw {} span { (b) }
                }
            }
        }
        .chart {
            svg viewBox={"0 0 " (w) " " (sky + h + floor)} role="img"
                aria-label=(format!(
                    "Best kill time on {} at each instance tier, one line per build",
                    boss)) {
                @for n in 0..=2 {
                    @let v = top * (n as f64) / 2.0;
                    line.grid x1=(pad) y1=(format!("{:.1}", y(v as i64)))
                              x2=(format!("{:.1}", w)) y2=(format!("{:.1}", y(v as i64))) {}
                    text.axis.right x=(format!("{:.1}", pad - 6.0))
                                    y=(format!("{:.1}", y(v as i64) + 4.0)) {
                        @if v < 1.0 { "0s" } @else { (fmt::duration(v as u64)) }
                    }
                }

                @for (n, b) in drawn.iter().enumerate() {
                    @let slot = format!("s{}", n % 5 + 1);
                    // Contiguous runs, so a tier the build never fought
                    // breaks the line instead of being drawn through.
                    @let runs = {
                        let mut runs: Vec<Vec<(usize, i64)>> = Vec::new();
                        let mut run: Vec<(usize, i64)> = Vec::new();
                        for (i, d) in tiers.iter().enumerate() {
                            match timed(b, *d) {
                                Some(r) => run.push((i, r.best_seconds)),
                                None => {
                                    if run.len() > 1 { runs.push(std::mem::take(&mut run)); }
                                    run.clear();
                                }
                            }
                        }
                        if run.len() > 1 { runs.push(run); }
                        runs
                    };
                    @for run in &runs {
                        polyline class=(format!("line {slot}")) points=(
                            run.iter()
                               .map(|(i, v)| format!("{:.1},{:.1}", x(*i), y(*v)))
                               .collect::<Vec<_>>()
                               .join(" ")) {}
                    }
                    // Every point gets a marker, including the ones no line
                    // reaches -- a build with one timed tier is on the chart
                    // as a dot rather than missing from it.
                    @for (i, d) in tiers.iter().enumerate() {
                        @if let Some(r) = timed(b, *d) {
                            circle class=(format!("dot {slot}")) cx=(format!("{:.1}", x(i)))
                                   cy=(format!("{:.1}", y(r.best_seconds))) r="4" {
                                title {
                                    (b) " · T" (d) " · "
                                    (fmt::duration(r.best_seconds as u64))
                                    " best of " (fmt::count(r.kills as u64))
                                }
                            }
                        }
                    }
                }

                @for (i, d) in tiers.iter().enumerate() {
                    text.axis.mid x=(format!("{:.1}", x(i)))
                                  y=(format!("{:.1}", sky + h + 20.0)) { "T" (d) }
                }
            }
        }
        p.sub.dim {
            "Best time at each tier, so lower is faster. A line stops where its
             build has never killed this boss at that tier rather than carrying
             on through it, and a tier nobody has a timed kill at is not on the
             axis at all."
        }
    }
}

/// One boss: tiers down the side, builds across the top.
fn boss_grid(board: &Leaderboard, boss: &str, kills: &[RaidKill]) -> Markup {
    // Only the builds that have actually fought this boss get a column. The
    // full set would make six tables mostly of dashes, and a column of dashes
    // reads as "this build failed" rather than "this build never went".
    let builds: Vec<&String> = board
        .builds
        .iter()
        .filter(|b| {
            board
                .records
                .iter()
                .any(|r| r.boss == boss && r.build == **b)
        })
        .collect();
    let mine: Vec<&RaidKill> = kills.iter().filter(|k| k.boss == boss).collect();

    html! {
        h2 { (npc_link(boss)) }
        p.sub {
            (fmt::count(mine.len() as u64))
            @if mine.len() == 1 { " kill" } @else { " kills" }
            // The base zone, through `Zone::parse` — the one implementation
            // the rest of the site uses to strip an instance marker.
            //
            // The raw string cannot go here. `The Permafrost Caverns - Solo 4
            // (Refined)` is the *newest* kill's zone, and printing it beside a
            // count of 26 spread over five tiers labels every row on the table
            // with the tier of one of them.
            @let zones = {
                let mut v: Vec<String> = mine
                    .iter()
                    .filter(|k| !k.zone_base.is_empty())
                    .map(|k| k.zone_base.clone())
                    .collect();
                v.sort();
                v.dedup();
                v
            };
            @for z in &zones {
                " · " (zone_link(z))
            }
        }
        (tier_chart(board, boss, &builds))
        .wrap {
            table {
                thead { tr {
                    th { "Tier" }
                    @for b in &builds { th.num { (b) } }
                } }
                tbody {
                    @for &d in &board.difficulties {
                        @if board.records.iter().any(|r| r.boss == boss && r.difficulty == d) {
                            tr {
                                td { span.tag { "T" (d) } }
                                @for b in &builds {
                                    td.num {
                                        @if let Some(r) = board.records.iter().find(|r| {
                                            r.boss == boss && r.difficulty == d && &&r.build == b
                                        }) {
                                            (cell(r, &mine))
                                        } @else {
                                            span.unknown title="never fought at this tier" { "—" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One cell: the best time, linked to the attempt that set it.
///
/// The attempt count rides along because a best of one and a best of twelve
/// are different claims, and a cell that prints only the number makes the
/// louder of the two.
fn cell(r: &RaidRecord, kills: &[&RaidKill]) -> Markup {
    let best = kills
        .iter()
        .find(|k| k.at == r.best_at && k.difficulty == r.difficulty);
    // A cell whose fastest attempt may not set a record, but *was* measured.
    // It shows the time, struck through rather than replaced by a dash: the
    // dash means "nothing can say", and here something can. The fastest T4
    // Innoruuk kill on file is one of these — 2m 17s, quicker than all six
    // ranked ones — and printing it as "—" read as a missing kill rather than
    // a withheld ranking.
    let withheld = r.best_seconds == 0 && r.best_measured > 0;
    let why = "Measured, but it sets no record: the zone line for this kill \
               never said solo or group, so there is no cohort it can honestly \
               be ranked in. The time is on the kill's own page.";
    html! {
        @if let Some(k) = best {
            a href=(kill_link(k)) {
                @if withheld {
                    span.unranked title=(why) { (fmt::duration(r.best_measured as u64)) }
                } @else {
                    (secs(r.best_seconds))
                }
            }
        } @else if withheld {
            span.unranked title=(why) { (fmt::duration(r.best_measured as u64)) }
        } @else {
            (secs(r.best_seconds))
        }
        " "
        span.dim.small {
            "×" (r.kills)
            @if r.median_seconds > 0 && r.kills - r.unranked > 1 {
                // The median beside the best, so a cell cannot claim a build
                // is fast on the strength of one good night.
                " · " (fmt::duration(r.median_seconds as u64)) " typical"
            }
            @if r.unranked > 0 {
                " · "
                // Named for what it is rather than offered as a choice of two
                // things. "Either nothing can say how long it took, or the
                // client never wrote whether it was solo" made the reader
                // guess which, when the row knows which.
                //
                // And counted only where the count adds something. A cell
                // holding one kill that does not rank was printing
                // "×1 · 1 unranked" -- the same fact twice, in two different
                // number formats, next to a time it was also showing.
                @let word = if r.untimed == r.unranked { "untimed" } else { "unranked" };
                @let reason = if r.untimed == r.unranked {
                    "No clock on this one: nothing on file can say when the fight \
                     it was killed in began, so there is no span to measure."
                } else {
                    why
                };
                span.unknown title=(reason) {
                    @if r.unranked == r.kills {
                        (word)
                    } @else {
                        (r.unranked) " of " (r.kills) " " (word)
                    }
                }
            }
        }
    }
}

/// One attempt at one boss, from what the parser's durable history keeps.
pub fn raid_kill(k: &RaidKill, siblings: &[RaidKill]) -> Markup {
    let elapsed = k.seconds();
    // The same boss, the same tier, the same solo-or-not: the only cohort this
    // attempt can honestly be measured against.
    let cohort: Vec<&RaidKill> = siblings
        .iter()
        .filter(|s| s.difficulty == k.difficulty && s.mode == k.mode)
        .collect();
    // And how many are at this tier at all, which is a different number.
    // The page used to print the cohort's size and describe it as "at this
    // tier": for the T4 Innoruuk kill whose zone line never said solo, that
    // was a cohort of one against six other kills at the same tier, and the
    // page said "the only time this build or any other has killed it at this
    // tier" — which was simply false.
    let at_tier = siblings
        .iter()
        .filter(|s| s.difficulty == k.difficulty)
        .count();

    html! {
        h1 { (k.boss) }
        p.sub {
            span.tag { "T" (k.difficulty) }
            " "
            (mode_tag(&k.mode))
            " · " (fmt::datetime(k.at))
            " · " span.tag.mark { (if k.build.is_empty() { "build unknown" } else { &k.build }) }
            " · " (k.character) " of " (k.server)
        }
        @if !k.zone.is_empty() {
            p.sub.dim { (k.zone) }
        }

        h2 { "How it went" }
        .cards {
            .card {
                h3 { "Time to kill" }
                .stat {
                    (secs(elapsed))
                    // Said on the figure itself, not only in a paragraph
                    // further down. The leaderboard withholds this time, and
                    // a card that shows it with no mark is the same kill
                    // reading two different ways on two pages.
                    @if elapsed > 0 && !k.ranks() {
                        span { "measured, but sets no record" }
                    }
                }
            }
            .card { h3 { "Your damage" } .stat { (fmt::count(k.your_damage.max(0) as u64)) } }
            .card {
                h3 { "Your DPS" }
                .stat { (fmt::trim_float(k.your_dps)) }
            }
            .card {
                h3 { "Both sides" }
                .stat { (fmt::count(k.total_damage.max(0) as u64)) }
            }
            @if k.deaths > 0 {
                .card { h3 { "Deaths" } .stat { (k.deaths) } }
            }
        }

        // Said plainly, where it applies, rather than silently preferring the
        // nicer number. A row whose recorded figure was captured mid-fight is
        // a row whose record is partial, and that is worth knowing about the
        // record even though the time above is right.
        @if k.parser_disagrees() {
            p.sub.dim {
                "The parser recorded this fight as "
                (fmt::duration(k.parser_seconds.max(0) as u64))
                ", which is the length it had reached when the figure was "
                "written down rather than the length it finished at. The time "
                "above is measured from the fight starting to the boss dying."
            }
        }

        @if !k.enc_title.is_empty() && k.enc_title != k.boss {
            p.sub.dim {
                "The boss did not fight alone: this was logged as "
                strong { (k.enc_title) }
                @if k.enc_kills > 1 {
                    ", with " (k.enc_kills) " creatures killed in it"
                }
                ". The time above is to the boss dying, not to the pull ending."
            }
        }

        h2 { "Against your other attempts" }
        @if cohort.len() <= 1 {
            @if at_tier > cohort.len() {
                // There are others at this tier; this kill just cannot be
                // ranked against them. Say which of those two it is.
                (empty(&format!(
                    "Nothing to compare this with. There are {} other kills of \
                     this boss at this tier, and none of them can be ranked \
                     against this one: the zone line here never said solo or \
                     group, and a time is only comparable within one mode.",
                    at_tier - 1
                )))
            } @else {
                (empty("This is the only time this build or any other has killed it
                        at this tier, so there is nothing to compare it with yet."))
            }
        } @else {
            p.sub {
                @if k.rank > 0 {
                    "Your " (ordinal(k.rank)) " fastest of "
                    (fmt::count(k.of as u64)) " at this tier"
                    @if k.mode == "solo" { ", solo" }
                    "."
                } @else if elapsed > 0 {
                    "Unranked. The time above is measured, but the zone line for
                     this kill never said solo or group, so there is no cohort it
                     can honestly be ranked in."
                } @else {
                    "Unranked: nothing on file can say how long this one took."
                }
            }
            .wrap {
                table {
                    thead { tr {
                        th { "When" } th { "Build" }
                        th.num { "Time" } th.num { "Your DPS" } th { "" }
                    } }
                    tbody {
                        @for s in &cohort {
                            tr {
                                td {
                                    @if s.at == k.at { strong { (fmt::date(s.at)) } }
                                    @else { a href=(kill_link(s)) { (fmt::date(s.at)) } }
                                }
                                td { (if s.build.is_empty() { "—" } else { &s.build }) }
                                td.num { (secs(s.seconds())) }
                                td.num { (fmt::trim_float(s.your_dps)) }
                                td {
                                    @if s.at == k.at { span.dim { "this one" } }
                                    @else if s.rank == 1 { span.tag { "best" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How the fight was instanced, as a tag.
///
/// `instance` is rendered as what it is — a tier the client stated with a mode
/// it did not — and never as "group". The site has already paid once for
/// reading an absent marker as a positive fact: see the note on `Mode::Instance`,
/// and the 31,179 kills it mislabelled.
fn mode_tag(mode: &str) -> Markup {
    html! {
        @match mode {
            "solo" => span.tag { "solo" },
            "group" => span.tag { "group" },
            "open" => span.tag { "open world" },
            _ => span.unknown title="The client wrote the tier without a mode marker, \
                                    so whether this was solo or a group is not \
                                    recoverable from the log" { "mode not stated" },
        }
    }
}

/// `1st`, `2nd`, `3rd`, `4th`.
///
/// The teens are the exception every naive version gets wrong: 11, 12 and 13
/// take `th` despite ending in 1, 2 and 3.
fn ordinal(n: usize) -> String {
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_teens_take_th() {
        assert_eq!(ordinal(1), "1st");
        assert_eq!(ordinal(2), "2nd");
        assert_eq!(ordinal(3), "3rd");
        assert_eq!(ordinal(4), "4th");
        assert_eq!(ordinal(11), "11th");
        assert_eq!(ordinal(12), "12th");
        assert_eq!(ordinal(13), "13th");
        assert_eq!(ordinal(21), "21st");
        assert_eq!(ordinal(111), "111th");
    }
}
