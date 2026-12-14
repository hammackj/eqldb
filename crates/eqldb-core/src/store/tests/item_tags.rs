//! Tests for `store::items::tags`: the Tradeskill tag the server states.

use super::*;

fn reading(s: &Store, item: &str, flags: &str) {
    s.conn
        .execute(
            "INSERT INTO item_facts (contributor, item, base_key, tier, source, evidence,
                                     flags, classes, races, slot, size, skill, effects, note)
             VALUES ('t', $1, $2, 0, 'capture', 'item record 1', $3, '', '', '', '', '', '', '')",
            &params![item, base_key(item), flags],
        )
        .unwrap();
}

/// An item whose own data says Tradeskill is tagged without anybody marking
/// it; a flag that merely contains the word is not; and an editor's mark
/// still tags an item the server does not flag.
#[test]
fn the_servers_tradeskill_flag_tags_the_item() {
    let s = Store::scratch().unwrap();
    reading(&s, "Diamond", "Tradeskill");
    reading(&s, "Bone Chips", "No Trade|Tradeskill|Quest");
    reading(&s, "Fangol", "Attunable");
    reading(&s, "Odd Thing", "Tradeskills Unknown");

    assert!(s.has_item_tag("Diamond", "tradeskill").unwrap());
    assert!(s.has_item_tag("Bone Chips", "tradeskill").unwrap());
    assert!(!s.has_item_tag("Fangol", "tradeskill").unwrap());
    assert!(!s.has_item_tag("Odd Thing", "tradeskill").unwrap());
    // The flag answers Tradeskill and nothing else.
    assert!(!s.has_item_tag("Diamond", "cash-loot").unwrap());

    s.mark_item_tag("Fangol", "tradeskill", true).unwrap();
    let keys = s.item_tag_keys("tradeskill").unwrap();
    for k in ["diamond", "bone chips", "fangol"] {
        assert!(keys.contains(&base_key(k)), "{k} is not tagged");
    }
    assert!(!keys.contains(&base_key("Odd Thing")));
    assert!(s.item_tag_keys("cash-loot").unwrap().is_empty());
}
