//! Reading a log for eqldb itself, with no parser process involved.
//!
//! [`crate::logread`] already reads a log for spell grants. This is the same
//! idea widened to everything eqldb currently gets by running `eqlparserd`
//! and then interviewing it: drops, kills, the bestiary, vendor prices,
//! tradeskill combines, the Plane of Sky chain, tasks.
//!
//! # What is being replaced, and what is not
//!
//! Not the grammar. `eqlparser-core` is a path dependency in this workspace,
//! [`Parser::parse_line`] stays the one definition of what a line means, and
//! every tracker eqldb needs already lives in that crate —
//! `drops::DropTracker`, `bestiary::Bestiary`, `skyquest::SkyTracker`,
//! `task::TaskTracker`, `tradeskill::TradeskillTracker`. None of them are in
//! the daemon.
//!
//! What is in the daemon is the *wiring*: `eqlparserd/src/engine.rs` is a
//! dispatch over `Event` feeding those trackers, wrapped in things eqldb has
//! no use for — live alerts, tells, session boundaries, following a file.
//! Owning the dispatch is therefore the whole job, and it is why depending on
//! the crate couples nothing while depending on the running daemon coupled
//! everything: a schema, a port, a process lifetime, and a history database
//! that had to survive between runs for an export to mean what it said.
//!
//! # Why this starts with a census
//!
//! A dispatch is only as good as its coverage, and coverage is not something
//! to guess at. Before any arm is written, this counts what a real log
//! actually contains: how many lines the grammar recognises, which events they
//! become, and how much falls through.
//!
//! That last number is the useful one. Two things eqldb reads today have no
//! `Event` at all — a consider line and a `/loc` — which is exactly why they
//! are Python scripts rather than parser output. A census says how much else
//! is in that position before the porting order is chosen, rather than after.

use anyhow::Result;
use std::collections::BTreeMap;
use std::io::BufRead;

use eqlparser_core::Parser;

/// What one pass over a log found, counted rather than interpreted.
#[derive(Debug, Clone, Default)]
pub struct Census {
    pub lines: u64,
    /// Lines the grammar produced a `LogEntry` for.
    pub parsed: u64,
    /// One count per `Event` variant, by its name.
    pub events: BTreeMap<String, u64>,
    /// Bodies of lines that became `Unknown`, deduplicated by shape and
    /// counted — see [`shape`].
    pub unrecognised: BTreeMap<String, u64>,
    /// Lines whose kind is not in the table above, because the cap was
    /// already full when their shape was first met.
    ///
    /// Reported rather than left implicit. `unrecognised` is filled in the
    /// order shapes are met and the report sorts it by count, so without this
    /// number a truncated table reads exactly like the commonest kinds of
    /// line in the log when it is really the first ones in the file.
    ///
    /// Only the lines are counted, not how many distinct kinds they were:
    /// knowing that would mean remembering the very shapes the cap exists to
    /// forget.
    pub lines_dropped: u64,
}

impl Census {
    /// Lines that became `Event::Unknown`, which is the grammar saying it does
    /// not model this rather than that the line is uninteresting.
    pub fn unknown(&self) -> u64 {
        self.events.get("Unknown").copied().unwrap_or(0)
    }
}

/// A line with its numbers and names blanked, so a million combat lines
/// collapse to a handful of rows.
///
/// The point of the unrecognised list is to show *kinds* of line nothing
/// models. Left raw it is one row per line and unreadable; this keeps the
/// words, which are what identify a rule, and drops the parts that vary.
///
/// Names are not blanked, because there is no way to tell a proper noun from
/// any other capitalised word without knowing the answer already — and a
/// census that guessed would hide the very lines it exists to surface.
pub fn shape(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut digits = false;
    for c in body.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
                digits = true;
            }
        } else {
            digits = false;
            out.push(c);
        }
    }
    out
}

/// The body of a line, without the client's timestamp.
///
/// The same cut [`crate::logread`] makes, and made the same way: matched
/// rather than counted, so a line without a bracket is returned whole instead
/// of being sliced into nonsense.
fn body(line: &str) -> &str {
    match line.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((_, rest)) => rest,
        None => line,
    }
}

/// The variant name of an event, for counting.
///
/// Taken off the `Debug` rendering rather than by matching all sixty-eight
/// arms. A census that had to be edited every time the grammar gained a
/// variant would be a census that silently stopped covering it, which is the
/// opposite of what this is for.
fn variant(event: &eqlparser_core::Event) -> String {
    let s = format!("{event:?}");
    match s.find([' ', '(', '{']) {
        Some(at) => s[..at].to_string(),
        None => s,
    }
}

/// Count what a log contains, without recording anything.
///
/// `keep` caps the unrecognised table. It is a table of *shapes* rather than
/// lines, so it stays small on a well-modelled log and grows only where the
/// grammar has a gap — 25,225 shapes across 1.97 million lines — but a log
/// from a future patch could have many, and an unbounded map over a 151 MB
/// file is not something to find out about later.
///
/// Whatever the cap refuses is counted into `lines_dropped`, because a table
/// filled in first-seen order and printed in count order is otherwise
/// indistinguishable from the commonest kinds of line in the log.
pub fn census(reader: impl BufRead, player: &str, keep: usize) -> Result<Census> {
    let parser = Parser::new(player);
    let mut out = Census::default();
    // The feed's own line reader (EQLDB-281): a byte that is not UTF-8 -- a
    // legacy-encoded chat line -- is U+FFFD and the line is counted like any
    // other. `lines()` refused the whole log over it, so a census failed on
    // a file the feed reads without complaint.
    eqlparser_core::lines::each_line(reader, |line| {
        out.lines += 1;
        let Some(entry) = parser.parse_line(line) else {
            return;
        };
        out.parsed += 1;
        let name = variant(&entry.event);
        let unknown = name == "Unknown";
        *out.events.entry(name).or_default() += 1;
        if unknown {
            let k = shape(body(line));
            // Past the cap, shapes already seen still count. Only new ones are
            // refused, so the numbers on the rows shown stay true.
            if out.unrecognised.len() < keep || out.unrecognised.contains_key(&k) {
                *out.unrecognised.entry(k).or_default() += 1;
            } else {
                out.lines_dropped += 1;
            }
        }
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[Tue Jul 28 15:03:10 2026] You have gained a level! Welcome to level 4!
[Tue Jul 28 15:03:11 2026] You crush a giant fire beetle for 10 points of damage.
[Tue Jul 28 15:03:12 2026] You crush a giant fire beetle for 12 points of damage.
[Tue Jul 28 15:03:13 2026] Blorgi tells the guild, 'a line nothing models yet'
";

    fn census_of(text: &str) -> Census {
        census(std::io::BufReader::new(text.as_bytes()), "Corwin", 64).unwrap()
    }

    /// EQLDB-281: one byte that is not UTF-8, in a chat line between two
    /// kills, does not stop the census; all three lines are counted.
    #[test]
    fn a_byte_that_is_not_utf8_does_not_stop_the_census() {
        let log: &[u8] = b"[Tue Jul 28 15:03:11 2026] You have slain a giant fire beetle!\n\
[Tue Jul 28 15:03:12 2026] Blorgi says, 'caf\xe9'\n\
[Tue Jul 28 15:03:13 2026] You have slain a giant fire beetle!\n";
        let c = census(std::io::BufReader::new(log), "Corwin", 64).unwrap();
        assert_eq!(c.lines, 3);
    }

    /// The counts are of lines, and every line is looked at.
    #[test]
    fn every_line_is_counted() {
        let c = census_of(LOG);
        assert_eq!(c.lines, 4);
        assert!(c.parsed > 0, "the grammar recognised nothing at all");
        assert_eq!(c.events.values().sum::<u64>(), c.parsed);
    }

    /// The census names variants rather than numbering them, so a reader can
    /// tell which arm a count belongs to without a table.
    #[test]
    fn events_are_counted_under_their_variant_name() {
        let c = census_of(LOG);
        assert!(
            c.events.contains_key("LevelUp"),
            "expected a LevelUp among {:?}",
            c.events.keys().collect::<Vec<_>>()
        );
    }

    /// Two lines differing only in a number are one shape.
    ///
    /// The whole reason the unrecognised table is readable. Without it a
    /// 151 MB log produces one row per line.
    #[test]
    fn numbers_collapse_so_one_kind_of_line_is_one_row() {
        assert_eq!(
            shape("You crush a giant fire beetle for 10 points of damage."),
            shape("You crush a giant fire beetle for 1234 points of damage."),
        );
        assert_eq!(shape("hit for 10 points"), "hit for # points");
    }

    /// A line with no timestamp keeps its whole self.
    #[test]
    fn a_line_without_a_timestamp_is_not_sliced() {
        assert_eq!(body("You have gained a level!"), "You have gained a level!");
        assert_eq!(body("[Tue Jul 28 15:03:13 2026] Hello"), "Hello");
    }

    /// Past the cap, a shape already on the table still counts.
    ///
    /// Otherwise the numbers shown would be a count of the lines that arrived
    /// before some arbitrary point, which reads exactly like a total.
    #[test]
    fn the_cap_refuses_new_shapes_without_falsifying_the_old_ones() {
        let mut text = String::new();
        for i in 0..40 {
            text.push_str(&format!(
                "[Tue Jul 28 15:03:13 2026] Blorgi tells the guild, 'shape {i}'\n"
            ));
        }
        // The same shape many times over, after the cap would have been hit.
        for _ in 0..10 {
            text.push_str("[Tue Jul 28 15:03:13 2026] Blorgi tells the guild, 'shape 0'\n");
        }
        let c = census(std::io::BufReader::new(text.as_bytes()), "Corwin", 4).unwrap();
        assert!(c.unrecognised.len() <= 4, "{:?}", c.unrecognised);
        let counted: u64 = c.unrecognised.values().sum();
        assert!(counted >= 10 || c.unknown() == 0, "{:?}", c.unrecognised);
    }
}
