//! Reading a log into eqldb directly, with no parser process involved.
//!
//! eqldb has always read logs for the things eqlparser does not model —
//! faction, considers, the player roster, skill ceilings, the AA listing. This
//! is the same idea applied to the things it does, so that a rebuild needs a
//! file on disk and nothing else running.
//!
//! What is *not* happening here is a second log parser. `eqlparser-core` is a
//! path dependency in this workspace and its line grammar stays the one
//! source of truth for what a line means; using it as a crate couples nothing,
//! where depending on a running daemon and its schema coupled everything. See
//! the ingestion card for the argument.
//!
//! # Where the reading resumes from
//!
//! [`crate::uploads`] already answers this and answers it better than a byte
//! offset would. A log is identified by the SHA-256 of its first 64 KiB, which
//! never changes as it is appended to, and progress is the length plus a
//! digest of everything held — so a claim to extend it is *checked* rather
//! than believed. A rotated or truncated log has a different beginning, so it
//! is a different log rather than a reset. That module was written for
//! uploads arriving over HTTP; none of it is specific to that.
//!
//! # Why progress stops short of what was read
//!
//! A grant does not say which level it belongs to. The client prints the
//! grants first and the level that explains them afterwards:
//!
//! ```text
//! You have been granted the following spell: Gate.
//! You have been granted the following spell: Invisibility.
//! Your spellbook has been updated!
//! You have gained a level! Welcome to level 4!
//! ```
//!
//! So a grant is filed under the level announced *next*, and a reader that
//! stops between the two has facts in hand it cannot yet place. Advancing the
//! offset past them would file three spells under "level unknown" for ever,
//! because the line that would have settled it is now behind the mark.
//!
//! [`Scan::settled`] is therefore how far the reader may record, which is not
//! how far it read. It ends at the last point where nothing was pending. The
//! unsettled tail is read again next time, which costs a few lines and is the
//! difference between a fact and a shrug.
//!
//! # Not yet wired into the refresh, and why
//!
//! `spell_grants` is still carried by the bundle, and an ingest clears every
//! table its contributor owns before writing. So a bundle loaded after this
//! reader has run would empty the grants — while `log_progress` still said the
//! log had been read to the end, so the next read would find nothing new and
//! never put them back.
//!
//! That is the same shape of silent loss the source guard was built for, and
//! it is why this is opt-in rather than part of `tools/refresh.sh`. The two
//! must not both own a table. When the export stops emitting grants, this can
//! be wired in; until then it is a command somebody runs deliberately, against
//! a database the bundle is not also writing to.

use serde::{Deserialize, Serialize};

/// One spell the game gave away, and the level it gave it at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub spell: String,
    /// The level announced by the line after it, or 0 for a grant with no
    /// level line following — a login, or a span that ended first.
    ///
    /// Zero is "not known", not "level zero". The store already reads it that
    /// way and the page says so.
    pub level: i64,
}

/// What one pass over a span of log found.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub grants: Vec<Grant>,
    /// The character's level as of the end of the span, carried to the next
    /// run so a resumed read knows where it stands.
    pub level: i64,
    /// How far into the span the reader may record progress to.
    ///
    /// Not the length of the span: see the module docs. Bytes past this were
    /// read and understood, but describe something not yet placeable.
    pub settled: usize,
}

/// `You have been granted the following spell: Gate.`
const GRANTED: &str = "You have been granted the following spell: ";
/// `You have gained a level! Welcome to level 4!`
const LEVELLED: &str = "You have gained a level!";

/// How far after a grant a level line may still be claiming it.
///
/// Not every grant comes from levelling. Some arrive at login, or with a
/// class change, and no level line ever follows them — those are honestly
/// unknown. Without a limit, a block of them sits waiting and is swept up by
/// whatever level-up happens next, which may be hours later, and is then
/// published with a confident and wrong number.
///
/// That is not hypothetical: the first version had no limit and filed
/// thirty-one login grants under level 11, against a parser that had
/// correctly called them unknown.
///
/// Measured rather than picked. Across 22 grant blocks in a 129 MB log, the
/// level line follows one line later in 18 of them, two later in one, and
/// five later in one; four blocks have no level line at all. Eight is
/// comfortably clear of the observed spread and nowhere near an hour.
const LEVEL_WINDOW: usize = 8;

/// Strip the client's timestamp, which every line carries.
///
/// `[Tue Jul 28 15:03:13 2026] You have gained a level!` — the bracket is
/// fixed width, but matched rather than counted so a line without one is
/// returned whole instead of being sliced into nonsense.
fn body(line: &str) -> &str {
    match line.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((_, rest)) => rest,
        None => line,
    }
}

/// Read a span of log, given the level the character was last known to be.
///
/// `from_level` is what the previous run ended on, or 0 if this is the first.
/// It matters: a grant can only be filed under a level the reader has seen
/// announced, and the span may not contain the announcement.
///
/// Bytes, not a string (EQLDB-281). A log is not always UTF-8 -- a chat line
/// typed in a legacy encoding is not -- and every caller read it with
/// `read_to_string`, which refused the whole file over one such byte. Each
/// line is decoded lossily, as the feed decodes it, and `settled` counts the
/// *input's* bytes: a lossy decode turns one bad byte into three, so an
/// offset measured in the decoded text would point past where the next
/// read has to resume.
pub fn scan(span: impl AsRef<[u8]>, from_level: i64) -> Scan {
    let span = span.as_ref();
    let mut out = Scan {
        level: from_level,
        ..Default::default()
    };
    // Grants waiting for the level line that explains them.
    let mut pending: Vec<String> = Vec::new();
    // Lines seen since the last grant, so a level line arriving much later
    // does not claim them. See [`LEVEL_WINDOW`].
    let mut since = 0usize;
    // Where the last line ended with nothing pending.
    let mut settled = 0usize;
    let mut at = 0usize;

    for raw in span.split_inclusive(|b| *b == b'\n') {
        // A span read from a live log can end part-way through a line the
        // client is still writing (EQLDB-287). That fragment is not a line:
        // `You have been granted the follow` is neither a grant nor an
        // ordinary line, and reading it as the latter moved the mark past
        // the grant, so the next run resumed mid-line and never saw it. It is
        // left for the run that sees it whole.
        if !raw.ends_with(b"\n") {
            break;
        }
        at += raw.len();
        let line = String::from_utf8_lossy(raw);
        let text = body(line.trim_end_matches(['\r', '\n']));

        if let Some(spell) = text.strip_prefix(GRANTED) {
            let spell = spell.trim_end_matches('.').trim();
            if !spell.is_empty() {
                pending.push(spell.to_string());
            }
            since = 0;
            continue;
        }

        if text.starts_with(LEVELLED) {
            if let Some(level) = text
                .rsplit_once("level ")
                .and_then(|(_, n)| n.trim_end_matches('!').trim().parse::<i64>().ok())
            {
                out.level = level;
                // Everything still waiting belongs to the level just
                // announced. Anything older was flushed as unknown below.
                for spell in pending.drain(..) {
                    out.grants.push(Grant { spell, level });
                }
            }
            settled = at;
            continue;
        }

        since += 1;
        if !pending.is_empty() && since > LEVEL_WINDOW {
            // No level line is coming. These were granted at login or with a
            // class change, and the honest level is none.
            for spell in pending.drain(..) {
                out.grants.push(Grant { spell, level: 0 });
            }
        }
        // Any other line settles the mark, but only while nothing is waiting.
        // `Your spellbook has been updated!` falls here and sits between the
        // grants and their level, which is why the test is on `pending`
        // rather than on the line.
        if pending.is_empty() {
            settled = at;
        }
    }

    out.settled = settled;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EQLDB-281: a chat line in a legacy encoding (0xE9, a Latin-1 `é`)
    /// between a grant and its level line is read past, and the mark is in
    /// the input's bytes -- resuming from it lands exactly at the end, where
    /// an offset counted in the decoded text (one byte became three) would
    /// overshoot.
    #[test]
    fn a_byte_that_is_not_utf8_is_read_past_and_counted_as_one_byte() {
        let mut log: Vec<u8> = Vec::new();
        log.extend_from_slice(
            b"[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.\n",
        );
        log.extend_from_slice(b"[Tue Jul 28 15:03:13 2026] Blorgi says, 'caf\xe9'\n");
        log.extend_from_slice(
            b"[Tue Jul 28 15:03:13 2026] You have gained a level! Welcome to level 4!\n",
        );
        let s = scan(&log, 3);
        assert_eq!(s.grants.len(), 1);
        assert_eq!(s.grants[0].level, 4);
        assert_eq!(s.settled, log.len(), "settled must count input bytes");
    }

    const LEVEL_UP: &str = "\
[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.
[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Invisibility.
[Tue Jul 28 15:03:13 2026] Your spellbook has been updated!
[Tue Jul 28 15:03:13 2026] You have gained a level! Welcome to level 4!
[Tue Jul 28 15:03:13 2026] You gain experience! (4.619%)
";

    /// EQLDB-287: a live log is read in pieces, and a piece can end anywhere
    /// -- inside the grant, inside the level line. However it is split, a
    /// first run, then a second resuming from the first's mark with the
    /// first's level, must find exactly what one run over the whole finds.
    #[test]
    fn a_span_split_at_any_byte_resumes_to_the_one_pass_result() {
        let log = "\
[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.
[Tue Jul 28 15:03:13 2026] Your spellbook has been updated!
[Tue Jul 28 15:03:13 2026] You have gained a level! Welcome to level 4!
";
        let whole = scan(log, 3);
        assert_eq!(
            whole.grants,
            vec![Grant {
                spell: "Gate".into(),
                level: 4
            }]
        );
        for cut in 0..=log.len() {
            let first = scan(&log.as_bytes()[..cut], 3);
            let second = scan(&log.as_bytes()[first.settled..], first.level);
            let mut got = first.grants.clone();
            got.extend(second.grants.clone());
            assert_eq!(got, whole.grants, "split at byte {cut}: {:?}", &log[..cut]);
            assert_eq!(second.level, 4, "split at byte {cut}");
            assert_eq!(
                first.settled + second.settled,
                log.len(),
                "split at byte {cut}"
            );
        }
    }

    /// A grant belongs to the level announced after it, not before it.
    #[test]
    fn a_grant_takes_the_level_the_next_line_announces() {
        let s = scan(LEVEL_UP, 3);
        assert_eq!(s.grants.len(), 2);
        assert!(s.grants.iter().all(|g| g.level == 4), "{:?}", s.grants);
        assert_eq!(s.level, 4);
    }

    /// A span that stops between the grants and their level records neither.
    ///
    /// The property the whole resumption rests on. Filing them now would mean
    /// filing them under "unknown" permanently, because the line that settles
    /// it is behind the mark by the time it is read.
    #[test]
    fn a_span_ending_before_the_level_line_holds_the_grants_back() {
        let cut = LEVEL_UP.find("You have gained").unwrap();
        let s = scan(&LEVEL_UP[..cut], 3);
        assert!(s.grants.is_empty(), "nothing placeable yet: {:?}", s.grants);
        assert_eq!(s.level, 3, "and the level has not moved");
        // The mark sits before the first grant, so the next run sees them again.
        assert!(
            s.settled < LEVEL_UP.find("granted the following").unwrap(),
            "settled at {} must precede the first grant",
            s.settled
        );
    }

    /// Reading the held-back span again, with the level line this time, places them.
    #[test]
    fn the_next_run_places_what_the_last_one_held_back() {
        let cut = LEVEL_UP.find("You have gained").unwrap();
        let first = scan(&LEVEL_UP[..cut], 3);
        let second = scan(&LEVEL_UP[first.settled..], first.level);
        assert_eq!(second.grants.len(), 2);
        assert!(second.grants.iter().all(|g| g.level == 4));
    }

    /// A grant with no level line after it is filed as unknown, not held.
    ///
    /// Granted at login or with a class change rather than at a level-up.
    /// Zero means "not known" and the store already reads it that way.
    #[test]
    fn a_grant_with_no_level_line_is_filed_as_unknown() {
        let mut text = String::from(
            "[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.\n\
             [Tue Jul 28 15:03:13 2026] Your spellbook has been updated!\n",
        );
        for _ in 0..LEVEL_WINDOW + 2 {
            text.push_str("[Tue Jul 28 15:04:00 2026] A rat hits YOU for 1 point of damage.\n");
        }
        let s = scan(&text, 0);
        assert_eq!(s.grants.len(), 1);
        assert_eq!(
            s.grants[0].level, 0,
            "unknown, not the next level-up's number"
        );
        assert_eq!(s.settled, text.len(), "and the reader moves past them");
    }

    /// A level-up long after a grant does not get to claim it.
    ///
    /// The bug this constant exists for. Without the window, a block of login
    /// grants waits until whatever level-up happens next -- possibly hours --
    /// and is published with that number. Measured against the real log, this
    /// filed 31 grants under level 11 that the parser had correctly left
    /// unknown.
    #[test]
    fn a_distant_level_up_does_not_claim_an_older_grant() {
        let mut text = String::from(
            "[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.\n",
        );
        for _ in 0..LEVEL_WINDOW + 5 {
            text.push_str("[Tue Jul 28 16:00:00 2026] You crush a rat for 10 points of damage.\n");
        }
        text.push_str("[Tue Jul 28 17:00:00 2026] You have gained a level! Welcome to level 11!\n");
        let s = scan(&text, 10);
        assert_eq!(s.grants.len(), 1);
        assert_eq!(s.grants[0].level, 0, "not 11");
        assert_eq!(s.level, 11, "though the character did reach 11");
    }

    /// A line with no timestamp is read whole rather than sliced.
    #[test]
    fn a_line_without_a_timestamp_survives() {
        assert_eq!(body("You have gained a level!"), "You have gained a level!");
        assert_eq!(body("[Tue Jul 28 15:03:13 2026] Hello"), "Hello");
    }

    /// Ordinary lines move the mark; the span need not end on anything special.
    #[test]
    fn an_ordinary_span_settles_to_its_end() {
        let text = "\
[Tue Jul 28 15:03:10 2026] A giant fire beetle bashes YOU for 1 point of damage.
[Tue Jul 28 15:03:11 2026] You crush a giant fire beetle for 10 points of damage.
";
        let s = scan(text, 7);
        assert_eq!(s.settled, text.len());
        assert_eq!(s.level, 7);
        assert!(s.grants.is_empty());
    }
}
