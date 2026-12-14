//! Text the client writes with its own markup: messages, rewards, decoded names.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// One piece of a description: the client's text, or its own markup.
pub(crate) enum Bit<'a> {
    Text(&'a str),
    Break,
    Lit(&'a str),
}

/// A rendered spell description, with the client's own markup honoured.
///
/// A description is not plain text once `spells::render_full` has finished
/// with it. The client writes two things into these sentences, and both
/// arrive as literal angle brackets:
///
///     ... every 3 seconds for 23 seconds.<br>Servant of Ro Bolt I deals ...
///     ... summons a <c "#66CCFF">Modulation Shard</c> for all allies ...
///
/// Handed to maud as a string, both escape, and the page prints `<br>` at
/// the reader mid-sentence. Two thousand seven hundred descriptions carry a
/// break; only one of them is in era today, which is exactly why this was
/// worth fixing before the expansions that carry the rest are released.
///
/// Parsed here rather than trusted as raw markup. The difference between
/// "the client may write a line break" and "the client may write anything"
/// is the whole question, and this is a 38 MB file read off disk. Only the
/// two forms below cross; an angle bracket that begins anything else stays
/// text, and is shown rather than swallowed.
///
/// The colour is deliberately not carried through. The client picks
/// `#66CCFF` against its own dark chrome, and this page is read on whichever
/// background the reader's system asked for — so the emphasis survives and
/// the specific blue does not.
pub(crate) fn client_markup(text: &str) -> Markup {
    let mut bits: Vec<Bit> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some(i) = rest.find('<') else {
            bits.push(Bit::Text(rest));
            break;
        };
        if i > 0 {
            bits.push(Bit::Text(&rest[..i]));
        }
        let tail = &rest[i..];
        if let Some(after) = tail.strip_prefix("<br>") {
            bits.push(Bit::Break);
            rest = after;
            continue;
        }
        // `<c "#66CCFF">text</c>`. The attribute is skipped rather than read:
        // nothing here wants the value, and not reading it is one less thing
        // that has to be safe.
        if tail.starts_with("<c ") {
            if let Some(open) = tail.find('>') {
                let after = &tail[open + 1..];
                if let Some(close) = after.find("</c>") {
                    bits.push(Bit::Lit(&after[..close]));
                    rest = &after[close + 4..];
                    continue;
                }
            }
        }
        bits.push(Bit::Text(&tail[..1]));
        rest = &tail[1..];
    }
    html! {
        @for bit in &bits {
            @match bit {
                Bit::Text(t) => (t),
                Bit::Break => br;,
                Bit::Lit(t) => span.lit { (t) },
            }
        }
    }
}

/// A decoded value, or the raw number when nobody has confirmed what it means.
pub(crate) fn decoded(name: Option<&str>, raw: i64) -> Markup {
    html! {
        @match name {
            Some(n) => (n),
            None => span.unknown { (raw) " (undecoded)" },
        }
    }
}

pub(crate) fn message_label(key: &str) -> &'static str {
    match key {
        "cast_self" => "You cast it",
        "cast_other" => "Somebody else casts it",
        "landed_self" => "It lands on you",
        "landed_other" => "It lands on somebody else",
        "gone" => "It wears off",
        _ => "Message",
    }
}

/// One label-and-value row of a fact table.
pub(crate) fn fact(label: &str, value: Markup) -> Markup {
    html! {
        tr {
            th style="width:11em;text-align:left;color:var(--dim);font-weight:500" { (label) }
            td { (value) }
        }
    }
}

/// An item named in a quest, linked where it has a page.
///
/// The name arrives as prose and carries two kinds of trailing note. A count
/// — "Metal Bits ×400" — and a source hint the Sky chain adds, "Wind Rune
/// Fana (rune)" or "Glowing Diamond (7-SotS)". Both are worth showing and
/// neither is part of the item's name, so they are set aside for the lookup
/// and printed dim after the link.
///
/// That suffix was silently costing almost every Sky item its link: 198 of
/// the 224 entries carry one, and 188 of those name an item eqldb has a page
/// for.
/// A reward that is not an item, linked to the achievement it grants.
///
/// "Unlocks the Iksar race" and "Deity unlock: Agnostic" are the reward a
/// reader came to the page for, and both name something the site has a page
/// about — the quest already carries the achievement in its own field and
/// prints it under "Completes", several sections further down. So the reward
/// was plain text sitting above a link to the very thing it describes.
///
/// Only where the reward is not an item. An item reward has its own page and
/// that is the better destination; this is for the ones that unlock
/// something instead of handing it over.
pub(crate) fn reward_link<'a>(
    q: &'a QuestView,
    item_pages: &std::collections::BTreeSet<String>,
) -> Option<&'a str> {
    if q.achievement.is_empty() {
        return None;
    }
    let name = eqldb_core::store::trim_quest_item(&q.reward);
    if item_pages.contains(&eqldb_core::store::base_key(name)) {
        return None;
    }
    // The reward has to be about the achievement before it becomes a link to
    // it. Having one is not enough: a quest can *count towards* an
    // achievement without being rewarded with it, and Joogl Honeybugger's
    // bandage does — it moves faction the Halfling unlock wants and the
    // unlock's own steps ask for maximum standing with five separate lines.
    // Linking anyway wrapped a whole sentence of prose in an anchor pointing
    // somewhere it never mentioned.
    //
    // The test is that the reward names the achievement's subject, which is
    // what follows the dash: "Unlocks the Iksar race" for `Race Unlock -
    // Iksar`, "Deity unlock: Agnostic" for `Deity Unlock - Agnostic`. Both
    // read as a label for the link they carry. The achievement is on the page
    // regardless, in its own section, so a reward that fails this loses no
    // navigation — only a link that was pretending to be the reward.
    let subject = q.achievement.rsplit(" - ").next().unwrap_or(&q.achievement);
    if subject.is_empty() || !q.reward.to_lowercase().contains(&subject.to_lowercase()) {
        return None;
    }
    Some(&q.achievement)
}
