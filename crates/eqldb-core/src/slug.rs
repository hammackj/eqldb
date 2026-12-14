//! The address a page is reached at.
//!
//! Every name-keyed page used to be `/item/Banded%20Gorget` — the item's own
//! name with its spaces encoded. That is a valid URL and an unpleasant one,
//! and it gets worse the moment a name carries an apostrophe, a colon or a
//! backtick, all of which this game's names do.
//!
//! # What comes out
//!
//! `[a-z0-9_]+`, and nothing else. Not "mostly safe" — there is no context in
//! which any of it needs escaping or can be misread: an `href`, an HTML
//! attribute, a sitemap entry, a Markdown link, a shell argument, a chat
//! message somebody pastes. Most of the punctuation in these names is in fact
//! legal in a path segment; restricting further is about the places a URL
//! travels to after it leaves the page.
//!
//! # The two rules that are not obvious
//!
//! **An asterisk is spelled out rather than dropped.** Eight items end in one
//! — `Backpack*`, `Bandages*`, `Short Sword*` — and they are the newbie
//! starter items, genuinely distinct from their unstarred twins: Backpack is
//! item 17005 and Backpack\* is 32601. Dropping the character collides three
//! of them, which would put two items on one page. `_star` is derived from
//! the name, so unlike a numeric suffix it does not depend on what order
//! things were inserted in.
//!
//! **An apostrophe is removed rather than turned into a separator.** It sits
//! inside a word. `al_kabor_s_cap_of_binding` splits one word into three and
//! reads as a different name; `alkabors_cap_of_binding` does not.
//!
//! # It does not reverse
//!
//! Characters are dropped, so a slug cannot be turned back into a name and
//! has to be stored and looked up. That is the price of the strict character
//! set and it is worth paying — see `store::Store::slugs`, which holds them,
//! and the test below, which is what says the price buys uniqueness.

/// The address for a name.
///
/// Lower-cases, so it may be given either a display name or an already-keyed
/// one and answers the same.
pub fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending_sep = false;
    for ch in name.trim().to_lowercase().chars() {
        match ch {
            // Part of the name, and the only character here that becomes a
            // word rather than a separator or nothing.
            '*' => {
                if !out.is_empty() {
                    out.push('_');
                }
                out.push_str("star");
                pending_sep = true;
            }
            // Inside a word. Skipped without breaking it.
            '\'' | '`' | '\u{2019}' => {}
            c if c.is_ascii_alphanumeric() => {
                if pending_sep && !out.is_empty() {
                    out.push('_');
                }
                pending_sep = false;
                out.push(c);
            }
            // Everything else — spaces, punctuation, an em-dash, a letter
            // with an accent — is a break between words. Runs collapse,
            // because "a - b" should not become "a___b".
            _ => pending_sep = true,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shapes that actually occur, each from a real name on file.
    #[test]
    fn a_slug_is_lowercase_alphanumeric_and_underscores() {
        for (name, want) in [
            ("Banded Gorget", "banded_gorget"),
            // A backtick and an apostrophe in one name. The client writes
            // both and is not consistent between items.
            ("Al`Kabor's Cap of Binding", "alkabors_cap_of_binding"),
            // A colon, which is legal in a path and still goes.
            (
                "Song: Cassindra's Chorus of Clarity",
                "song_cassindras_chorus_of_clarity",
            ),
            // A question mark ends the path, so it cannot survive.
            ("Might They Be Giants?", "might_they_be_giants"),
            // A percent sign is the escape character itself.
            ("Now .49999%", "now_49999"),
            // An em-dash, in one of our own quest titles.
            ("Paladin — Soulfire", "paladin_soulfire"),
            // Runs of separators collapse rather than stacking up.
            (
                "Potential of the Void - Innoruuk - Weekly",
                "potential_of_the_void_innoruuk_weekly",
            ),
            ("  Fangol  ", "fangol"),
            // A grade is part of the name here; `base_key` is what strips it,
            // and it does so before this ever sees the name.
            ("Fangol +10", "fangol_10"),
            ("a guard", "a_guard"),
        ] {
            assert_eq!(slug(name), want, "slug of {name:?}");
        }
    }

    /// The newbie items, which are the whole reason `*` is a word.
    ///
    /// Backpack is item 17005 and Backpack* is 32601 — two items, and the
    /// asterisk is the only thing telling them apart. A slug that drops it
    /// puts them on one page.
    #[test]
    fn a_starred_newbie_item_keeps_its_own_address() {
        assert_eq!(slug("Backpack"), "backpack");
        assert_eq!(slug("Backpack*"), "backpack_star");
        assert_ne!(slug("Backpack"), slug("Backpack*"));
        assert_eq!(slug("Short Sword*"), "short_sword_star");
        // And an asterisk that is not at the end still reads as a word.
        assert_eq!(slug("a * b"), "a_star_b");
    }

    /// A slug never carries anything a URL would have to escape.
    #[test]
    fn nothing_needs_escaping() {
        for name in [
            "Al`Kabor's Cap of Binding",
            "Song: Cassindra's Chorus of Clarity",
            "Now .49999%",
            "Paladin — Soulfire",
            "Backpack*",
            "Torn Bonecutters Tunic*",
            "a guard (Freeport)",
            "Kavruul`s Mystic Pouch",
        ] {
            let s = slug(name);
            assert!(
                s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{name:?} slugged to {s:?}, which is not [a-z0-9_]"
            );
            assert!(
                !s.starts_with('_') && !s.ends_with('_'),
                "{s:?} has a loose edge"
            );
            assert!(!s.contains("__"), "{s:?} has a doubled separator");
        }
    }

    /// A name with nothing addressable in it has no slug rather than a bad one.
    #[test]
    fn a_name_with_no_letters_slugs_to_nothing() {
        assert_eq!(slug(""), "");
        assert_eq!(slug("   "), "");
        assert_eq!(slug("---"), "");
    }
}

#[cfg(test)]
mod idempotence {
    use super::slug;

    /// `slug` over its own output is that output.
    ///
    /// What lets `views::from_slug` slug the incoming path segment without
    /// having to know whether it is already one — which is what makes a
    /// capitalised address resolve. If this ever stops holding, a published
    /// URL stops answering.
    #[test]
    fn slugging_a_slug_changes_nothing() {
        for name in [
            "Orc Centurion",
            "a Teir`Dal priest",
            "1H Slashing",
            "Backpack*",
            "Nagafen's Lair",
            "East Freeport",
            "Fine Steel Dagger +2",
        ] {
            let once = slug(name);
            assert_eq!(slug(&once), once, "slug is not idempotent over {name:?}");
        }
    }

    /// And case never survives it, which is the property the index relies on.
    #[test]
    fn a_slug_is_lower_case() {
        for name in ["Orc Centurion", "1H Slashing", "EAST FREEPORT"] {
            let s = slug(name);
            assert_eq!(s, slug(&name.to_uppercase()));
            assert!(!s.chars().any(|c| c.is_uppercase()), "{s}");
        }
    }
}
