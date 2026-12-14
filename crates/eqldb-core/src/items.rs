//! Checking a tooltip reading before it becomes a fact.
//!
//! Item stats are transcribed by a person or a model looking at a screenshot,
//! which is the least reliable evidence in the database — a `3` read as an
//! `8` is a plausible-looking number that nothing downstream would question.
//!
//! Weapons come with a free defence against exactly that. The tooltip prints
//! damage, delay *and* their ratio, so the three numbers over-determine each
//! other: read any one wrong and the identity breaks. Enforcing it at import
//! turns a silent corruption into a rejected record.
//!
//! Fangol +10 reads 58 damage, 35 delay, ratio 1.657 — and 58/35 is 1.6571,
//! so the reading is self-consistent. Had the damage come out as 53 the ratio
//! would have implied 1.514 and the mismatch would have been caught here.

use crate::bundle::ItemFacts;

/// The tolerance a printed ratio is allowed to differ by.
///
/// The client shows three decimal places, so the printed value is the true
/// quotient rounded. Half a unit in the last place is the honest bound; a
/// little slack past that absorbs a tooltip that rounds rather than truncates.
const RATIO_EPSILON: f64 = 0.002;

/// Why a reading was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Damage, delay and ratio do not agree with each other.
    RatioMismatch {
        base_dmg: u32,
        delay: u32,
        printed: String,
        implied: String,
    },
    /// A delay of zero would make the ratio meaningless rather than wrong.
    ZeroDelay,
    /// No item name to file it under.
    Nameless,
    /// A grade outside the range the game defines.
    ImpossibleTier(u8),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::RatioMismatch {
                base_dmg,
                delay,
                printed,
                implied,
            } => write!(
                f,
                "ratio {printed} does not match {base_dmg}/{delay} = {implied}; \
                 one of the three was misread"
            ),
            Problem::ZeroDelay => write!(f, "delay is zero, so the ratio cannot be checked"),
            Problem::Nameless => write!(f, "no item name"),
            Problem::ImpossibleTier(t) => {
                write!(f, "tier {t} is outside the 0..=10 the game defines")
            }
        }
    }
}

/// Check a reading for the mistakes a transcription makes.
///
/// Returns every problem found rather than the first, so a bad screenshot can
/// be fixed in one pass.
pub fn check(facts: &ItemFacts) -> Vec<Problem> {
    let mut out = Vec::new();

    if facts.item.trim().is_empty() {
        out.push(Problem::Nameless);
    }
    if facts.tier > crate::store::MAX_VARIANT_TIER {
        out.push(Problem::ImpossibleTier(facts.tier));
    }
    if let Some(p) = check_ratio(facts) {
        out.push(p);
    }
    out
}

/// The damage/delay/ratio identity, when all three are present.
///
/// Absent numbers are not a problem: plenty of items are not weapons, and a
/// reading that simply did not capture the ratio is incomplete rather than
/// wrong.
pub fn check_ratio(facts: &ItemFacts) -> Option<Problem> {
    let (Some(dmg), Some(delay), Some(ratio)) = (facts.base_dmg, facts.delay, facts.ratio) else {
        return None;
    };
    if delay == 0 {
        return Some(Problem::ZeroDelay);
    }
    let implied = dmg as f64 / delay as f64;
    if (implied - ratio).abs() <= RATIO_EPSILON {
        return None;
    }
    Some(Problem::RatioMismatch {
        base_dmg: dmg,
        delay,
        printed: format!("{ratio:.3}"),
        implied: format!("{implied:.3}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weapon(dmg: u32, delay: u32, ratio: f64) -> ItemFacts {
        ItemFacts {
            item: "Fangol".into(),
            base_dmg: Some(dmg),
            delay: Some(delay),
            ratio: Some(ratio),
            ..Default::default()
        }
    }

    #[test]
    fn a_real_reading_passes() {
        // Fangol +10, exactly as the tooltip printed it.
        assert_eq!(check_ratio(&weapon(58, 35, 1.657)), None);
    }

    #[test]
    fn a_misread_digit_is_caught() {
        // 58 misread as 53: the printed ratio no longer follows.
        let p = check_ratio(&weapon(53, 35, 1.657)).expect("should be caught");
        assert!(matches!(p, Problem::RatioMismatch { .. }));
        // And the message says what it should have been.
        assert!(p.to_string().contains("1.514"), "{p}");
    }

    #[test]
    fn a_non_weapon_is_not_a_problem() {
        // Third Riddle for the Troll has no damage at all.
        let note = ItemFacts {
            item: "Third Riddle for the Troll".into(),
            ..Default::default()
        };
        assert_eq!(check(&note), vec![]);
    }

    #[test]
    fn a_grade_past_ten_is_refused() {
        let f = ItemFacts {
            item: "Fangol".into(),
            tier: 11,
            ..Default::default()
        };
        assert_eq!(check(&f), vec![Problem::ImpossibleTier(11)]);
    }

    #[test]
    fn every_problem_is_reported_not_just_the_first() {
        let f = ItemFacts {
            item: "  ".into(),
            tier: 12,
            ..weapon(58, 0, 1.657)
        };
        let ps = check(&f);
        assert_eq!(ps.len(), 3, "{ps:?}");
    }
}

/// Item icons are laid out like the spell ones — a 6×6 grid of 40×40 icons in
/// a 256×256 sheet — with two differences that matter and one that does not.
///
/// The one that does not: the sheets are DDS rather than TGA, which is the
/// extractor's problem and not this module's.
///
/// The two that do:
///
///   * **An item's icon number starts at 500.** `dragitem1` holds 500 to 535.
///   * **The grid fills top-to-bottom.** The client says so itself, in
///     `EQUI_DragItems.xml`: `<Grid>true</Grid>` with `<Vertical>true</Vertical>`.
///     Spells fill left-to-right, so the same arithmetic gives a plausible
///     wrong answer here rather than an obviously wrong one — read row-major,
///     a Cloth Cap comes out a skull on a chain, and nothing about the page
///     looks broken.
pub const ICON_PIXELS: u32 = 40;
pub const ICONS_PER_COLUMN: u32 = 6;
pub const ICONS_PER_SHEET: u32 = ICONS_PER_COLUMN * ICONS_PER_COLUMN;
/// The number the client gives the first icon of `dragitem1`.
pub const FIRST_ICON: u32 = 500;

/// Where an item's icon lives: which sheet, and where on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSlot {
    /// 1-based, matching the file names the extractor writes.
    pub sheet: u32,
    pub row: u32,
    pub col: u32,
}

impl IconSlot {
    /// `None` for an icon below the first sheet — the catalogue carries a few
    /// zeroes, and zero is not icon 500.
    pub fn of(icon: u32) -> Option<IconSlot> {
        let index = icon.checked_sub(FIRST_ICON)?;
        let slot = index % ICONS_PER_SHEET;
        Some(IconSlot {
            sheet: index / ICONS_PER_SHEET + 1,
            col: slot / ICONS_PER_COLUMN,
            row: slot % ICONS_PER_COLUMN,
        })
    }

    /// The CSS offset that puts this icon in a 40×40 window.
    pub fn offset(&self) -> (i32, i32) {
        (
            -((self.col * ICON_PIXELS) as i32),
            -((self.row * ICON_PIXELS) as i32),
        )
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    /// Checked against the pixels, not against the arithmetic.
    ///
    /// Cloth Cap is icon 639 and the sheet shows a cloth cap at column 5,
    /// row 1 of `dragitem4`; Cloth Cord is 572 and sits at the very start of
    /// `dragitem3`. Read left-to-right instead, 639 lands on a skull.
    #[test]
    fn an_item_icon_lands_where_the_client_puts_it() {
        let cap = IconSlot::of(639).unwrap();
        assert_eq!((cap.sheet, cap.col, cap.row), (4, 5, 1));
        assert_eq!(cap.offset(), (-200, -40));

        let cord = IconSlot::of(572).unwrap();
        assert_eq!((cord.sheet, cord.col, cord.row), (3, 0, 0));

        // The first icon of the first sheet, and the last of it.
        assert_eq!(IconSlot::of(500).unwrap().sheet, 1);
        assert_eq!(IconSlot::of(535).unwrap().sheet, 1);
        assert_eq!(IconSlot::of(536).unwrap().sheet, 2);

        // Not an icon.
        assert!(IconSlot::of(0).is_none());
        assert!(IconSlot::of(499).is_none());
    }
}

/// The sentences the *client* prints in a tooltip, pulled out of a reading's
/// note.
///
/// # Why this is an allow-list and not a parser
///
/// `note` holds two unrelated kinds of text and nothing in the field
/// distinguishes them. Some of it is the game's own wording, copied off the
/// window:
///
/// > This item can be used in tradeskills.
///
/// and some of it is the transcriber writing about the *screenshot*:
///
/// > Ratio 0.2 is drawn in red.
/// > HP is -80. First negative stat on file: the window prints it with the
/// > minus sign in the same column an ordinary value starts in.
/// > The window is clipped at the right edge.
///
/// The second kind is a remark about the evidence, not a fact about the item,
/// and 82 of the 201 notes on file contain some. Rendering the field would
/// publish "first negative stat on file" on an item page as though the game
/// had said it. So this recognises specific sentences the client is known to
/// print and ignores everything else — the failure mode is a client sentence
/// nobody has listed yet, which shows nothing, rather than a transcriber's
/// aside shown as game data.
///
/// # What is deliberately not here
///
/// Two sentences the client does print are left out because the reading
/// already carries them somewhere better, and saying a thing twice from two
/// sources is how the two come to disagree:
///
///   * **"This item is placeable in yards, guild yards, houses and guild
///     halls."** — `Placeable` is a flag, on 351 readings across 202 items.
///     The note has it on 107 readings across 78, and every one of those 78
///     also carries the flag: it adds no item and misses 124. The flag is the
///     record.
///   * **"This Augmentation fits in slot types: (...)"** — that is
///     `augment_slots`, read properly in 0.4.
pub fn client_notes(note: &str) -> Vec<&'static str> {
    /// Matched on the client's own wording. A sentence that appears here
    /// appears exactly as the game writes it, so a change in the game's
    /// wording stops matching rather than matching something else.
    const SAID_BY_THE_CLIENT: &[(&str, &str)] = &[
        (
            "This item can be used in tradeskills.",
            "This item can be used in tradeskills.",
        ),
        ("This is a hearty meal.", "This is a hearty meal."),
        ("This is a refreshing drink.", "This is a refreshing drink."),
    ];

    SAID_BY_THE_CLIENT
        .iter()
        .filter(|(needle, _)| note.contains(needle))
        .map(|(_, shown)| *shown)
        .collect()
}

#[cfg(test)]
mod client_note_tests {
    use super::client_notes;

    #[test]
    fn the_clients_own_sentences_come_back() {
        assert_eq!(
            client_notes("This item can be used in tradeskills."),
            vec!["This item can be used in tradeskills."]
        );
        assert_eq!(
            client_notes("This is a hearty meal."),
            vec!["This is a hearty meal."]
        );
    }

    /// The one that matters. Every string here is real text from the note
    /// field, and none of it is something the game said.
    #[test]
    fn a_transcribers_remark_is_never_published() {
        for aside in [
            "Ratio 0.2 is drawn in red.",
            "HP is -80. First negative stat on file: the window prints it with \
             the minus sign in the same column an ordinary value starts in.",
            "The window is clipped at the right edge.",
            "Named a mask but the slot line reads Back, not Face.",
            "A fresh capture of one of the twelve readings whose value_copper \
             had drifted to ten times the printed line.",
            "First partially-filled progress bar on file: 6 of 8, denominator 2^3.",
            "No AC line: the stat block opens straight at SV Magic.",
            "Ring slot: one Focus Exaltation at tier 1 and no Ornamentation.",
            "",
        ] {
            assert!(
                client_notes(aside).is_empty(),
                "published a remark about the screenshot: {aside:?}"
            );
        }
    }

    /// Both kinds in one note, which is how they actually arrive.
    #[test]
    fn a_mixed_note_yields_only_the_game_half() {
        let mixed = "Ratio 0.44 is drawn in red rather than white. \
                     This item can be used in tradeskills. \
                     The window is clipped at the right edge.";
        assert_eq!(
            client_notes(mixed),
            vec!["This item can be used in tradeskills."]
        );
    }

    /// What the flag and `augment_slots` already carry stays with them.
    #[test]
    fn what_is_recorded_elsewhere_is_not_repeated_here() {
        for elsewhere in [
            "This item is placeable in yards, guild yards, houses and guild halls.",
            "This Augmentation fits in slot types: (Focus Exaltation)",
        ] {
            assert!(
                client_notes(elsewhere).is_empty(),
                "{elsewhere:?} is already carried as a flag or as augment_slots, \
                 and a fact with two sources is a fact that can disagree with itself"
            );
        }
    }
}
