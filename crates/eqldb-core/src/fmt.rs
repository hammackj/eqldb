//! Turning stored numbers into the forms a player recognises.

use time::format_description::well_known::Iso8601;
use time::OffsetDateTime;

/// Coin, in the denominations the game uses.
///
/// Everything is stored in copper because that is the only unit that adds up;
/// it is only ever shown split.
pub fn copper(total: u64) -> String {
    if total == 0 {
        return "0c".to_string();
    }
    let (p, g, s, c) = (
        total / 1000,
        (total / 100) % 10,
        (total / 10) % 10,
        total % 10,
    );
    let mut out = Vec::new();
    if p > 0 {
        out.push(format!("{p}p"));
    }
    if g > 0 {
        out.push(format!("{g}g"));
    }
    if s > 0 {
        out.push(format!("{s}s"));
    }
    if c > 0 {
        out.push(format!("{c}c"));
    }
    out.join(" ")
}

/// A date, in UTC, because that is the domain the timestamps live in.
///
/// EverQuest writes local time with no offset, so the parser reads it as UTC
/// and every comparison stays inside that convention. Formatting it back the
/// same way recovers the wall clock the player actually saw; converting to a
/// "real" timezone here would shift it away from that.
pub fn date(unix: i64) -> String {
    match OffsetDateTime::from_unix_timestamp(unix) {
        Ok(t) => t
            .format(&Iso8601::DATE)
            .unwrap_or_else(|_| unix.to_string()),
        Err(_) => "—".to_string(),
    }
}

pub fn datetime(unix: i64) -> String {
    match OffsetDateTime::from_unix_timestamp(unix) {
        Ok(t) => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.year(),
            t.month() as u8,
            t.day(),
            t.hour(),
            t.minute()
        ),
        Err(_) => "—".to_string(),
    }
}

/// Thousands separators, so a six-digit kill count can be read at a glance.
pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A file size a person can read.
///
/// # Why the unit switches
///
/// One unit throughout is right for a *column* --- `uploads/admin.rs`'s log
/// listing and the worker's are both aligned KB, and two rows in the same
/// unit subtract at a glance. It is wrong for a single value: rendered in
/// megabytes, a stored bundle of 1,354 bytes printed `0.0 MB` on the dev box,
/// and that does not read as small, it reads as *empty*. Empty is the one
/// thing a stored bundle must never be mistaken for --- it is what a
/// hand-made deletion looks like, and one of those cleared 3,303 rows.
///
/// So: whole kilobytes below a megabyte, rounded up so that nothing with
/// bytes in it renders as zero, and one decimal of megabytes above.
pub fn bytes(n: u64) -> String {
    if n < 1024 * 1024 {
        format!("{:.0} KB", (n as f64 / 1024.0).ceil())
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}

/// A lower bound on a drop rate, phrased as one.
///
/// Kills are counted whether or not the corpse was looted, so sightings over
/// kills understates the truth by however many corpses were walked past. The
/// wording carries that: `≥` is the whole point, and a missing denominator
/// produces no number at all rather than a hopeful one.
/// A number with its sign kept, thousands separated.
///
/// A faction adjustment reads as a direction as much as a size, and "-1,100"
/// says which way at a glance where "1100" needs the column heading to
/// explain it.
pub fn signed(n: i64) -> String {
    let body = count(n.unsigned_abs());
    if n < 0 {
        format!("-{body}")
    } else {
        format!("+{body}")
    }
}

/// A number a person typed, written back the way they typed it.
///
/// For putting a filter's own figure into a URL and back into the box beside
/// it. `30` has to come back as `30` rather than `30.00`, or a form the reader
/// never touched looks like the site has changed their answer; `1.5` has to
/// keep its half.
///
/// Two decimals, because that is the precision the finest of these carries — a
/// ratio runs 0.05 to 1.66.
pub fn trim_float(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

pub fn drop_floor(looted: u64, kills: u64) -> String {
    if kills == 0 {
        return "no kills on file".to_string();
    }
    // More sightings than kills is not a rate above certainty, it is a kill
    // count that is missing some kills — loot from a corpse somebody else got
    // credit for, most often. "≥100%" is the true statement; the raw counts
    // sit beside it for anyone who wants to see the discrepancy.
    if looted >= kills {
        return "≥100%".to_string();
    }
    let pct = (looted as f64 / kills as f64) * 100.0;
    if pct >= 10.0 {
        format!("≥{pct:.0}%")
    } else if pct >= 1.0 {
        format!("≥{pct:.1}%")
    } else {
        format!("≥{pct:.2}%")
    }
}

/// The label for a zone variant: open world, or an instance at a tier.
pub fn place(zone: &str, mode: &str, difficulty: u8) -> String {
    match mode {
        "open" => zone.to_string(),
        // The tier and nothing else. The client stated the tier and did not
        // state the mode -- see `eqlparser_core::zone::Mode::Instance` -- so
        // printing "(instance T2)" would put a word on the page where the
        // honest answer is silence. A reader sees `Solusek's Eye (T2)` and is
        // told exactly what the log said.
        "instance" if difficulty > 0 => format!("{zone} (T{difficulty})"),
        "instance" => zone.to_string(),
        m if difficulty > 0 => format!("{zone} ({m} T{difficulty})"),
        m => format!("{zone} ({m})"),
    }
}

/// A list, in the words a sentence wants.
///
/// "Cleric", "Cleric and Druid", "Cleric, Druid and Shaman". The heading it
/// serves reads "1,203 spells a Cleric and Druid can cast", and a bare
/// comma-joined list reads as a machine talking.
pub fn list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

/// A span of seconds, said the way somebody waiting for it would say it.
///
/// Cooldowns run from one second to twenty minutes on the items on file, and
/// "1200 seconds" is a number a reader has to divide before it means
/// anything. Minutes are given with the remainder where there is one --- 90
/// seconds is "1m 30s", not "1.5 minutes" and not "2 minutes".
///
/// Only ever a whole number of seconds, because that is what the client
/// prints. Zero is "instant" rather than "0s": a zero-second cooldown is not
/// a short wait, it is no wait.
pub fn duration(secs: u64) -> String {
    match secs {
        0 => "instant".to_string(),
        s if s < 60 => format!("{s}s"),
        s if s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_reads_the_way_somebody_waiting_would_say_it() {
        assert_eq!(duration(0), "instant");
        assert_eq!(duration(1), "1s");
        assert_eq!(duration(59), "59s");
        assert_eq!(duration(60), "1m");
        assert_eq!(duration(90), "1m 30s");
        assert_eq!(duration(120), "2m");
        assert_eq!(duration(900), "15m");
        assert_eq!(duration(1200), "20m");
    }

    #[test]
    fn coin_splits_into_denominations() {
        assert_eq!(copper(0), "0c");
        assert_eq!(copper(1), "1c");
        assert_eq!(copper(1234), "1p 2g 3s 4c");
        assert_eq!(copper(1000), "1p");
        assert_eq!(copper(505), "5g 5c");
    }

    #[test]
    fn a_list_reads_as_a_sentence() {
        assert_eq!(list(&[]), "");
        assert_eq!(list(&["Cleric"]), "Cleric");
        assert_eq!(list(&["Cleric", "Druid"]), "Cleric and Druid");
        assert_eq!(
            list(&["Cleric", "Druid", "Shaman"]),
            "Cleric, Druid and Shaman"
        );
    }

    #[test]
    fn a_floor_says_it_is_a_floor() {
        assert_eq!(drop_floor(0, 0), "no kills on file");
        assert_eq!(drop_floor(1, 4), "≥25%");
        assert_eq!(drop_floor(3, 100), "≥3.0%");
        assert_eq!(drop_floor(1, 1000), "≥0.10%");
        // Certainty is the ceiling, however the counts came out.
        assert_eq!(drop_floor(15, 15), "≥100%");
        assert_eq!(drop_floor(2, 1), "≥100%");
    }

    #[test]
    fn counts_get_separators() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(1_234_567), "1,234,567");
    }

    /// A small file must not print as an empty one.
    ///
    /// `0.0 MB` for 1,354 bytes was on the dev box before this existed, on
    /// the bundle inspector and again in `--forget-bundle`. A stored bundle
    /// that reads as empty is the one misreading that matters: empty is what
    /// a hand-made deletion looks like, and one of those cleared 3,303 rows.
    #[test]
    fn a_small_file_does_not_read_as_nothing() {
        assert_eq!(bytes(1_354), "2 KB");
        assert_eq!(bytes(1), "1 KB");
        assert_eq!(bytes(0), "0 KB");
        // The boundary, from both sides.
        assert_eq!(bytes(1024 * 1024 - 1), "1024 KB");
        assert_eq!(bytes(1024 * 1024), "1.0 MB");
        assert_eq!(bytes(11_115_000), "10.6 MB");
        // The property, rather than the examples: nothing with bytes in it
        // renders as a leading zero.
        for n in [1u64, 500, 1_354, 100_000, 1_048_575] {
            assert!(
                !bytes(n).starts_with('0'),
                "{n} bytes reads as empty: {}",
                bytes(n)
            );
        }
    }
}

#[cfg(test)]
mod place_tests {
    use super::place;

    /// A tier the client stated with a mode it did not.
    ///
    /// `Mode::Instance` exists because the client writes `- Solo` and
    /// `- Group` only sometimes, so a bare tier says how hard and not how
    /// many. Printing the word would put "instance" on the page as though it
    /// were a third kind beside the two, when it is the absence of either.
    #[test]
    fn an_unstated_mode_prints_the_tier_and_nothing_else() {
        assert_eq!(place("Solusek's Eye", "instance", 2), "Solusek's Eye (T2)");
        assert_eq!(place("Solusek's Eye", "solo", 2), "Solusek's Eye (solo T2)");
        assert_eq!(
            place("Solusek's Eye", "group", 2),
            "Solusek's Eye (group T2)"
        );
        assert_eq!(place("Solusek's Eye", "open", 0), "Solusek's Eye");
    }
}
