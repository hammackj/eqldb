//! An item's base stats, worked back from a graded reading.
//!
//! The server sends every copy of an item with its base stats and the client
//! adds the grade's bonus (EQL_PARSER, read from eqgame.exe on 10 Dec 2026;
//! `crates/eqldb-web/js/grade.js` applies the same rules forwards). Every rule
//! is strictly increasing in the base value, so a value read at a known grade
//! came from one base -- and where the grade is only known to lie in
//! [N, N+1), from a short run of them. Intersecting every graded reading of
//! an item usually narrows each run to one.
//!
//! 41 items on file had only graded readings on 10 Dec. This pins every
//! stat of 34 of them. The other 7 keep showing their lowest graded reading:
//! a base that might be off by one is not shown as the base.
//!
//! One known blind spot: at exactly 2^N experience the client's G seems to
//! land a hair under N, so a percentage-sized stat on a whole-grade copy
//! reads one short (six such values on file, all on items that also have a
//! base). Inverted, such a reading gives a base one low.

use super::ItemFactsView;

/// How a stat moves with the grade. The same split as the web crate's
/// `scale_kind`; kept beside the inverse so the two rules are read together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scale {
    /// At least G, else ten per cent of itself; a penalty shrinks the same
    /// way and stops at zero.
    Stat,
    /// Haste: +G when there is some.
    Haste,
    /// Regens: +G when there is any.
    Regen,
    /// SV Void: +G when the item has two positive stats.
    Void,
    /// Does not move.
    Fixed,
}

pub fn scale(name: &str) -> Scale {
    let l = name.to_lowercase();
    if l.contains("backstab")
        || l.contains("capacity")
        || l.contains("weight")
        || l.contains("attack")
        || l.contains("heal")
        || l.contains("spell dmg")
        || l.contains("clairvoyance")
    {
        Scale::Fixed
    } else if l.contains("haste") {
        Scale::Haste
    } else if l.contains("regen") {
        Scale::Regen
    } else if l == "sv void" || l == "corrupt" {
        Scale::Void
    } else {
        Scale::Stat
    }
}

fn up(kind: Scale, v: i64, g: f64, qualifies: bool) -> i64 {
    let t = |x: f64| x.trunc() as i64;
    match kind {
        Scale::Stat if v > 0 => v + t(g.max(0.1 * g * v as f64)),
        Scale::Stat if v < 0 => v + t((-v as f64).min(g.max(-0.1 * g * v as f64))),
        Scale::Haste if v > 0 => v + t(g),
        Scale::Regen if v != 0 => v + t(g),
        Scale::Void if qualifies => v + t(g),
        _ => v,
    }
}

fn dmg_up(v: i64, g: f64) -> i64 {
    v + (0.1 * g * v as f64).trunc() as i64
}

/// Weight in tenths: falls by 9% of itself a grade, the fall truncated.
fn weight_up(tenths: i64, g: f64) -> i64 {
    tenths - (0.09 * g * tenths as f64 + 1e-9).trunc() as i64
}

/// The grade a reading was taken at, as the lowest and highest G it allows.
/// The window's `p / 2^N` counter fixes it exactly; without one it is
/// anywhere in [N, N+1).
fn grade_range(f: &ItemFactsView) -> (f64, f64) {
    let n = f.tier as u32;
    let exact = f.tier_progress.split_once(" / ").and_then(|(p, d)| {
        let (p, d) = (p.trim().parse::<u64>().ok()?, d.trim().parse::<u64>().ok()?);
        (d == 1u64 << n).then(|| ((d + p) as f64).log2())
    });
    match exact {
        Some(g) => (g, g),
        None => (n as f64, n as f64 + 0.999_999),
    }
}

/// Every base that reads as `shown` somewhere in the grade range. Each rule
/// moves by at most one as G does -- up for stats and damage, down for
/// weight -- so a base whose range of readings spans `shown` reaches it
/// exactly. Weight at +10 is a tenth of its base, hence the reach.
fn bases(shown: i64, lo: f64, hi: f64, f: impl Fn(i64, f64) -> i64) -> Vec<i64> {
    let reach = shown.abs() * 12 + 50;
    (-reach..=reach)
        .filter(|&v| {
            let (a, b) = (f(v, lo), f(v, hi));
            a.min(b) <= shown && shown <= a.max(b)
        })
        .collect()
}

fn narrow(into: &mut Option<Vec<i64>>, found: Vec<i64>) {
    *into = Some(match into.take() {
        None => found,
        Some(had) => had.into_iter().filter(|v| found.contains(v)).collect(),
    });
}

fn one(c: &Option<Vec<i64>>) -> Option<Option<i64>> {
    match c {
        None => Some(None),
        Some(v) if v.len() == 1 => Some(Some(v[0])),
        _ => None,
    }
}

/// The item's base reading, worked back from every graded reading of it, or
/// `None` if any value is not pinned to a single base.
///
/// Everything the grade does not touch -- flags, slot, effects, lore -- is
/// the lowest graded reading's. The result is tier 0, with `source` "grade
/// rule" so a page can say where its numbers came from.
pub fn base_from_grades(facts: &[ItemFactsView]) -> Option<ItemFactsView> {
    let graded: Vec<&ItemFactsView> = facts.iter().filter(|f| f.tier > 0).collect();
    let first = *graded.iter().min_by_key(|f| f.tier)?;
    if !super::has_grades() || first.stats.is_empty() && first.base_dmg.is_none() {
        return None;
    }

    // Stat names in the order the lowest reading printed them, then any
    // only a higher reading printed.
    let mut names: Vec<String> = Vec::new();
    for f in &graded {
        for (n, _, _) in &f.stats {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
    }

    let mut out = (*first).clone();
    let mut stats = Vec::new();
    for name in &names {
        let kind = scale(name);
        let (mut value, mut heroic) = (None, None);
        for f in &graded {
            let Some((_, v, h)) = f.stats.iter().find(|(n, _, _)| n == name) else {
                continue;
            };
            let (lo, hi) = grade_range(f);
            // Positives stay positive under the grade, so the count that lets
            // SV Void grow is the same on the base as on this reading.
            let q = f
                .stats
                .iter()
                .filter(|(n, v, _)| {
                    *v > 0 && !matches!(scale(n), Scale::Void | Scale::Fixed) && n != "AC"
                })
                .count()
                >= 2;
            narrow(&mut value, bases(*v, lo, hi, |b, g| up(kind, b, g, q)));
            if let Some(h) = h {
                narrow(
                    &mut heroic,
                    bases(*h, lo, hi, |b, g| up(Scale::Stat, b, g, q)),
                );
            }
        }
        let value = one(&value)??;
        let heroic = one(&heroic)?;
        // A base item prints no SV Void of nothing.
        if !(kind == Scale::Void && value == 0) {
            stats.push((name.clone(), value, heroic));
        }
    }
    out.stats = stats;

    if first.base_dmg.is_some() {
        let mut c = None;
        for f in graded.iter().filter(|f| f.base_dmg.is_some()) {
            let (lo, hi) = grade_range(f);
            narrow(&mut c, bases(f.base_dmg? as i64, lo, hi, dmg_up));
        }
        out.base_dmg = Some(u32::try_from(one(&c)??).ok()?);
        out.ratio = match (out.base_dmg, out.delay) {
            (Some(d), Some(dl)) if dl > 0 => Some((d as f64 / dl as f64 * 1000.0).round() / 1000.0),
            _ => out.ratio,
        };
    }
    if first.weight.is_some() {
        let mut c = None;
        for f in graded.iter().filter(|f| f.weight.is_some()) {
            let (lo, hi) = grade_range(f);
            let tenths = (f.weight? * 10.0).round() as i64;
            narrow(
                &mut c,
                bases(tenths, lo, hi, weight_up)
                    .into_iter()
                    .filter(|&b| b >= 0)
                    .collect(),
            );
        }
        // Weight is the one value worth losing rather than the whole base: the
        // grade shrinks it toward nothing, so a light item at +4 can come
        // from two or three bases. Left off rather than guessed.
        out.weight = one(&c).flatten().map(|t| t as f64 / 10.0);
    }

    out.tier = 0;
    out.tier_progress.clear();
    out.tier_observed = None;
    out.source = "grade rule".into();
    Some(out)
}

/// The reading an item's page and card show: the base where one was read,
/// the base worked back from the grades where that is certain, and the
/// lowest grade otherwise.
pub fn shown_reading(facts: &[ItemFactsView]) -> Option<ItemFactsView> {
    if let Some(f) = facts.iter().find(|f| f.tier == 0) {
        return Some(f.clone());
    }
    base_from_grades(facts).or_else(|| facts.iter().min_by_key(|f| f.tier).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(tier: u8, stats: &[(&str, i64)]) -> ItemFactsView {
        ItemFactsView {
            item: format!("Test +{tier}"),
            tier,
            slot: "Waist".into(),
            stats: stats
                .iter()
                .map(|(n, v)| (n.to_string(), *v, None))
                .collect(),
            ..Default::default()
        }
    }

    /// Silver Plated War Sword, read at +2 to +5 and never at base (the
    /// readings on file): together they pin HP 15, STR 5, CHA -5, damage 15
    /// and weight 4.0, where +3 alone leaves HP at 14 or 15.
    #[test]
    fn four_graded_readings_pin_the_base() {
        let sword = |tier, progress: &str, stats: &[(&str, i64)], dmg, weight| ItemFactsView {
            base_dmg: Some(dmg),
            weight: Some(weight),
            tier_progress: progress.into(),
            ..reading(tier, stats)
        };
        let facts = [
            sword(
                2,
                "0 / 4",
                &[
                    ("HP", 18),
                    ("Strength", 7),
                    ("Charisma", -3),
                    ("SV Void", 2),
                ],
                18,
                3.3,
            ),
            sword(
                3,
                "",
                &[
                    ("HP", 19),
                    ("Strength", 8),
                    ("Charisma", -2),
                    ("SV Void", 3),
                ],
                19,
                3.0,
            ),
            sword(
                4,
                "",
                &[
                    ("HP", 21),
                    ("Strength", 9),
                    ("Charisma", -1),
                    ("SV Void", 4),
                ],
                21,
                2.6,
            ),
            sword(
                5,
                "",
                &[("HP", 22), ("Strength", 10), ("SV Void", 5)],
                22,
                2.1,
            ),
        ];
        let b = base_from_grades(&facts).expect("pinned");
        assert_eq!(b.tier, 0);
        assert_eq!(b.source, "grade rule");
        let s: Vec<_> = b.stats.iter().map(|(n, v, _)| (n.as_str(), *v)).collect();
        assert_eq!(s, [("HP", 15), ("Strength", 5), ("Charisma", -5)]);
        assert_eq!((b.base_dmg, b.weight), (Some(15), Some(4.0)));
        // +3 alone cannot say which.
        assert!(base_from_grades(&facts[1..2]).is_none());
    }

    /// The window's `p / 2^N` counter fixes G, which pins what the grade's
    /// range alone would not: Blackened Alloy Mail's AC 22 at +4 is 15 or 16.
    #[test]
    fn the_upgrade_counter_fixes_the_grade() {
        let mut f = reading(4, &[("AC", 22)]);
        assert!(base_from_grades(std::slice::from_ref(&f)).is_none());
        f.tier_progress = "0 / 16".into();
        assert_eq!(base_from_grades(&[f]).expect("pinned").stats[0].1, 16);
    }

    /// SV Void that the grade grew is not on the base; regens come back by G.
    #[test]
    fn grown_sv_void_goes_and_regens_come_back() {
        let mut f = reading(6, &[("HP Regen", 8), ("Mana Regen", 8), ("SV Void", 6)]);
        f.tier_progress = "0 / 64".into();
        let b = base_from_grades(&[f]).expect("pinned");
        let s: Vec<_> = b.stats.iter().map(|(n, v, _)| (n.as_str(), *v)).collect();
        assert_eq!(s, [("HP Regen", 2), ("Mana Regen", 2)]);
    }

    /// A base reading wins; with none and nothing certain, the lowest grade.
    #[test]
    fn a_read_base_wins_and_an_uncertain_one_is_not_shown() {
        let base = reading(0, &[("AC", 7)]);
        let graded = reading(4, &[("AC", 22)]);
        assert_eq!(
            shown_reading(&[graded.clone(), base]).unwrap().stats[0].1,
            7
        );
        assert_eq!(shown_reading(&[graded]).unwrap().tier, 4);
    }
}
