use super::{lore_key, lore_with_links, other_lores};

fn fact(tier: u8, lore: &str) -> eqldb_core::store::ItemFactsView {
    eqldb_core::store::ItemFactsView {
        tier,
        lore: lore.to_string(),
        ..Default::default()
    }
}

/// The real pair, which must not read as two items.
///
/// `The Baron's Blade` is the only item in the dataset with two distinct
/// `lore` strings, and they differ by an apostrophe and a space --- two
/// passes over the same glyphs. If this fires on that, the first thing
/// anybody ever sees from this block is a false alarm.
#[test]
fn a_reader_disagreeing_about_an_apostrophe_is_not_two_items() {
    let facts = vec![
        fact(0, "The Blade of Baron Telyx V' Zher"),
        fact(5, "The Blade of Baron Telyx V`Zher"),
    ];
    assert!(
        other_lores(&facts).into_string().is_empty(),
        "the Baron's Blade read as two items"
    );
    assert_eq!(
        lore_key("The Blade of Baron Telyx V' Zher"),
        lore_key("The Blade of Baron Telyx V`Zher"),
    );
}

/// And two genuinely different sentences must.
#[test]
fn two_different_lores_under_one_name_are_shown() {
    let facts = vec![
        fact(0, "Taken from the hoard of Lord Nagafen."),
        fact(0, "A trinket sold in the bazaar at Shadowhaven."),
    ];
    let html = other_lores(&facts).into_string();
    assert!(html.contains("Another lore on file"), "{html}");
    assert!(
        html.contains("Shadowhaven"),
        "the second lore is not drawn: {html}"
    );
    // The one the page already prints is not repeated underneath it.
    assert!(
        !html.contains("Nagafen"),
        "the shown lore was drawn twice: {html}"
    );
}

/// The fold stops at punctuation and case. `f` for `t` is the reader's
/// other habit, and folding letters would merge sentences that differ.
#[test]
fn the_fold_does_not_touch_letters() {
    assert_eq!(lore_key("  A   Blade\n"), "ablade");
    assert_ne!(
        lore_key("Reaper of fhe Dead"),
        lore_key("Reaper of the Dead")
    );
    assert_ne!(lore_key("a blade"), lore_key("a blade of fire"));
}

/// An item nobody has photographed a Lore tab for draws nothing, which is
/// almost every item: 172 of 2,282 readings carry one.
#[test]
fn no_lore_anywhere_draws_nothing() {
    assert!(other_lores(&[]).into_string().is_empty());
    assert!(other_lores(&[fact(0, ""), fact(2, "")])
        .into_string()
        .is_empty());
}

/// Lore that names nothing comes back as it went in.
///
/// And so does lore that names something with no page: these tests run
/// without `learn_slugs`, so `is_page` answers false for everything,
/// which is the same path a real name with no page takes. A dead link
/// inside a sentence is worse than no link, so false is the safe answer
/// and this is what pins it.
#[test]
fn lore_with_nothing_to_link_is_untouched() {
    for text in [
        "A potion that grants bonus AA points.",
        "",
        "This key unlocks the portal to the island of Bazzt Zzzt in the Plane of Sky.",
        "Once activated this key is saved as part of the achievement, Islands of Sky Keys, removing the need.",
    ] {
        assert_eq!(
            lore_with_links(text).into_string(),
            maud::html! { (text) }.into_string(),
            "{text:?}"
        );
    }
}
