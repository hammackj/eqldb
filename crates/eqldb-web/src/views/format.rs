//! Small renderers shared by many pages: linked names, quantities, durations, grades.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// The item's tooltip, redrawn in the site's own style.
///
/// Recognisably the client's window — title bar, name, two columns of numbers
/// — without pretending to be a screenshot of one. Everything else on an item
/// page came out of a log; this came from somebody looking at the game, and
/// the block below it says so.
/// Wrap a spell's name inside the client's own sentence with a link to it.
///
/// The reading says "Effect: Wurmslayer's Guard (Worn)" and the catalogue
/// says that effect is spell 47969. Rather than print the sentence and then
/// repeat the name underneath as a link — which was two of the same thing,
/// one of them hoverable — the name is linked where it already sits.
///
/// Matched on the longest spell name that occurs in the line, so "Illusion:
/// Greater Jann" wins over a shorter name that happens to be inside it. A
/// line naming no known spell is printed unchanged.
/// Link the first thing in a sentence that the site has a page for.
///
/// Achievement components are prose the client wrote — "Get maximum faction
/// with New Sebilisian Expedition", "bypassed using a Race Unlock Token" —
/// with no field saying which faction or which item. The names are in the
/// text and nowhere else, so they are found in the text.
///
/// Longest match wins, as in `link_effect` and for the same reason: a
/// faction called "Guards" and one called "Guards of Qeynos" both occur in
/// the second, and linking the shorter one sends the reader somewhere real
/// but wrong.
///
/// `candidates` is only what the reader can actually reach — a section that
/// is held back contributes nothing, so this never renders a link into a 404.
pub(crate) fn link_named(text: &str, candidates: &[(String, String)]) -> Markup {
    let hit = candidates
        .iter()
        .filter(|(name, _)| !name.is_empty() && text.contains(name.as_str()))
        .max_by_key(|(name, _)| name.len());
    match hit {
        Some((name, url)) => {
            let at = text.find(name.as_str()).unwrap_or(0);
            html! {
                (text[..at])
                a href=(url) { (name) }
                (text[at + name.len()..])
            }
        }
        None => html! { (text) },
    }
}

pub(crate) fn link_effect(text: &str, known: &[(String, i64, String)]) -> Markup {
    let hit = known
        .iter()
        .filter(|(_, _, spell)| !spell.is_empty() && text.contains(spell.as_str()))
        .max_by_key(|(_, _, spell)| spell.len());
    match hit {
        Some((_, id, spell)) => {
            let at = text.find(spell.as_str()).unwrap_or(0);
            html! {
                (text[..at])
                (spell_link(*id as u32, spell))
                (text[at + spell.len()..])
            }
        }
        None => html! { (text) },
    }
}

/// How a stat moves when an item is graded, decided by its name.
///
/// The rules are the client's own (EQL_PARSER read them from eqgame.exe on
/// 10 Dec 2026); `js/grade.js` applies them and says what each one is.
///
/// * `stat` — the attributes, resists, HP, mana, endurance and AC: at least
///   +1 a grade, else ten per cent of itself.
/// * `flat` — haste: +1 a grade, and +5 at +11. Monsoon reads 36, 39, 40 at
///   base, +3, +4, where ten per cent would have said 46 and 50.
/// * `regen` — HP, mana and endurance regeneration: +1 a grade.
/// * `void` — SV Void: +1 a grade, only on an item with two positive stats
///   (see [`void_qualifiers`]).
/// * `fixed` — does not move. Attack, heal amount, spell damage and
///   clairvoyance by the client's rule; backstab damage because no reading
///   shows it moving, though the client has a rule for it (a stiletto reads
///   10 at base, +3 and +4); capacity and weight reduction because nothing
///   has ever been seen to move them.
///
/// Matched loosely because the client writes both `Haste` and `Haste %`. A
/// stat this does not recognise is treated as ordinary.
pub(crate) fn scale_kind(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("backstab")
        || l.contains("capacity")
        || l.contains("weight")
        || l.contains("attack")
        || l.contains("heal")
        || l.contains("spell dmg")
        || l.contains("clairvoyance")
    {
        "fixed"
    } else if l.contains("haste") {
        "flat"
    } else if l.contains("regen") {
        "regen"
    } else if l == "sv void" || l == "corrupt" {
        "void"
    } else {
        "stat"
    }
}

/// The seven attributes, whose +11 bonus goes to the heroic number beside
/// them rather than to themselves.
pub(crate) const ATTRIBUTES: [&str; 7] = [
    "Strength",
    "Stamina",
    "Agility",
    "Dexterity",
    "Charisma",
    "Intelligence",
    "Wisdom",
];

/// Whether a stat takes a fifth of its own base on top at +11: the resists,
/// HP, mana, endurance and AC.
pub(crate) fn exalts_itself(name: &str) -> bool {
    matches!(
        name,
        "SV Magic"
            | "SV Fire"
            | "SV Cold"
            | "SV Poison"
            | "SV Disease"
            | "Magic"
            | "Fire"
            | "Cold"
            | "Poison"
            | "Disease"
            | "HP"
            | "Mana"
            | "End"
            | "Endurance"
            | "AC"
    )
}

/// How many of an item's stats count toward SV Void: the attributes,
/// resists, HP, mana, endurance, haste and regens that are positive. The
/// client grows SV Void only when there are at least two.
pub(crate) fn void_qualifiers(stats: &[(String, i64, Option<i64>)]) -> usize {
    stats
        .iter()
        .filter(|(n, v, _)| {
            *v > 0
                && (ATTRIBUTES.contains(&n.as_str())
                    || (exalts_itself(n) && n != "AC")
                    || matches!(scale_kind(n), "flat" | "regen"))
        })
        .count()
}

/// Applies the grade rule in the browser.
///
/// Small and dependency-free: the page is a document that works without
/// script, and the slider only ever shows numbers the reader can recompute by
/// hand from the caption.
// The `<script>` tags are the page's, not the file's. They were baked
// into the string, which is why `node --check` refused it the moment
// it became a file — the check earning its place on the first thing
// it was pointed at.
pub(crate) const GRADE_SCRIPT: &str = include_str!("../../js/grade.js");

/// A recipe reconstructed from combines.
///
/// Rendered unlike a book recipe on purpose. A book states the recipe; this
/// reports what went in across however many combines the client described.
///
/// A fractional quantity is still left fractional rather than rounded, but
/// there are none today: each is averaged over the combines that named that
/// component rather than over the recipe's whole coverage, so a fraction now
/// means the observations disagreed instead of meaning the component was
/// often taken from a bag.
///
/// Nothing says how many combines named a component any more. `seen_in`
/// still records it, and the quantity is still derived from it, but a
/// component read "1 × Birthwort (13 of 81 combines said so)" — a caveat
/// about the evidence attached to a number that is not in doubt. Alchemy
/// takes one Birthwort; how many times the client happened to announce it
/// is a fact about depots.
pub(crate) fn observed_block(
    r: &eqldb_core::store::ObservedView,
    show_product: bool,
    show_skill: bool,
    // Whether to offer the editor. A recipe reconstructed from combines is a
    // floor, not a statement -- the log saw what went into a depot draw and
    // cannot say what the recipe takes -- so the row that shows one is the
    // natural place to go and say it properly.
    editable: bool,
) -> Markup {
    html! {
        .card style="min-width:100%;margin-bottom:10px" {
            div {
                @if show_product {
                    (section_wrap("items", item_url(&r.product), html! { strong { (r.product) } }))
                    " "
                }
                @if show_skill && !r.skill.is_empty() {
                    (tradeskill_link(&r.skill))
                }
                // From a stated recipe rather than from the combines — no log
                // says where a recipe sits on the ladder. It rides here so a
                // product a person has written down and a log has watched is
                // one row instead of two.
                @if let Some(t) = r.trivial { span.tag { "trivial " (t) } }
                @if r.components_stated { span.tag { "recipe stated" } }
                @if r.contributors > 1 { span.tag { (r.contributors) " contributors" } }
                @if editable {
                    " "
                    a.tag href=(format!("/admin/recipe-builder?product={}&skill={}",
                                        enc(&r.product), enc(&r.skill))) {
                        @if r.components_stated { "edit recipe" } @else { "state recipe" }
                    }
                }
            }

            // No made/failed/skill-up line here, deliberately.
            //
            // It used to print "47 made, 48 failed (49.5%) · 61 skill-ups in
            // 95". Every one of those numbers is about the person who did the
            // combining -- how many they ran, and what their skill was while
            // they ran them -- and none of them is about the recipe. A 49.5%
            // rate means the crafter was near the trivial, not that the
            // recipe is a coin flip; the same recipe read 100% off somebody
            // who came back to it later. hammackj: "specific to the parse and
            // not relative to the data".
            //
            // `trivial` is the figure that does describe the recipe, and it
            // is printed above. The counts stay in the store for anyone
            // asking about a contributor's own crafting.

            @if r.components.is_empty() {
                // Not a gap. The client never states what goes into a
                // combine -- it announces only that something came out -- so
                // a log establishes what a skill produces and how often it
                // fails, and never a recipe. Saying so is the difference
                // between this row and a recipe that takes nothing.
                p.unknown style="margin:8px 0 0" { "Nothing was seen going in." }
            } @else {
                ul style="margin:8px 0 0" {
                    @for c in &r.components {
                        li {
                            (quantity(c.per_combine)) " × "
                            (item_link(&c.item))
                        }
                    }
                }
            }

            @if !r.unpriced.is_empty() {
                p.unknown style="margin:6px 0 0" {
                    "Never bought, so never priced: "
                    @for (i, u) in r.unpriced.iter().enumerate() {
                        @if i > 0 { ", " }
                        (item_link(u))
                    }
                }
            }
        }
    }
}

/// A per-combine count: whole where the observations agreed, two decimals
/// where they did not.
pub(crate) fn quantity(n: f64) -> String {
    if (n - n.round()).abs() < 0.001 {
        format!("{:.0}", n)
    } else {
        format!("{n:.2}")
    }
}

/// The weekday a lockout resets on, as a reader plans by.
pub(crate) fn weekday(n: u8) -> &'static str {
    match n {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    }
}

/// How long a timer is, in the words somebody would say it in.
pub(crate) fn duration(seconds: u32) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} second{}", if s == 1 { "" } else { "s" }),
        (m, 0) => format!("{m} minute{}", if m == 1 { "" } else { "s" }),
        (m, s) => format!("{m} min {s} sec"),
    }
}

/// How a mode and tier reads on its own.
pub(crate) fn tier_label(mode: &str, difficulty: u8) -> String {
    match mode {
        "open" => "open world".to_string(),
        // The tier alone. The client stated it and did not state the mode, so
        // a label saying "instance" would be printing the absence as though
        // it were a third kind of instance beside solo and group.
        "instance" if difficulty > 0 => format!("tier {difficulty}"),
        "instance" => "an instance".to_string(),
        m if difficulty > 0 => format!("{m} d{difficulty}"),
        m => m.to_string(),
    }
}

/// One creature in a zone, expanding to the difficulties it was met at.
///
/// A zone played at three tiers used to list the same ghoul knight three
/// times, so the column could not be read as "how many creatures are here".
/// The creature is the row now, and the tiers hang under it.
/// What a consider established about a creature, for a list.
///
/// The two marks are not the same kind of claim and are drawn differently.
/// `rare` is the client's own word, interjected into the consider line, and
/// its absence means nothing — a creature met once as ordinary may still have
/// a rare version. `raid` is asserted by hand in the spawn registry, because
/// nothing in a consider line says so: across 428 consider lines the game
/// uses exactly one interjection, and Cazic-Thule cons with none at all.
///
/// The level goes here too because a consider is the only place a log states
/// one, and a zone's creature list is where somebody asks what they are
/// walking into.
pub(crate) fn consider_marks(levels: &[u32], rare: bool, raid: bool) -> Markup {
    html! {
        @if !levels.is_empty() {
            span.tag title="Level, from a consider line" {
                "L"
                @for (i, l) in levels.iter().enumerate() {
                    @if i > 0 { "/" }
                    (l)
                }
            }
            " "
        }
        @if raid {
            span.tag style="border-color:var(--red);color:var(--red)"
                 title="A raid target: instanced, on a weekly lockout" { "raid" }
            " "
        }
        @if rare {
            span.tag style="border-color:var(--gold);color:var(--gold)"
                 title="The client called it a rare creature when considered" { "rare" }
        }
    }
}
