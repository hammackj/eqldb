use super::*;
use crate::bundle::{Augment, ItemStat};

fn reading(
    item: &str,
    evidence: &str,
    slot: &str,
    stats: &[(&str, i64)],
    augments: &[(&str, &str)],
    effects: &[&str],
) -> crate::bundle::ItemFacts {
    crate::bundle::ItemFacts {
        item: item.into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        tier: 0,
        source: "screenshot".into(),
        evidence: evidence.into(),
        slot: slot.into(),
        classes: vec!["ALL".into()],
        stats: stats
            .iter()
            .map(|(n, v)| ItemStat {
                name: (*n).into(),
                value: *v,
                heroic: None,
            })
            .collect(),
        augments: augments
            .iter()
            .map(|(s, i)| Augment {
                slot: (*s).into(),
                item: (*i).into(),
            })
            .collect(),
        effects: effects.iter().map(|e| (*e).to_string()).collect(),
        ..Default::default()
    }
}

/// The shape that used to empty the table: a bundle that read the
/// tooltips and declares it.
fn send(store: &mut Store, id: &str, at: i64, facts: Vec<crate::bundle::ItemFacts>) {
    let mut b = Bundle::new("someone", at);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = facts;
    store.ingest(&b, id, at).unwrap();
}

fn stats_of(s: &Store, item: &str) -> Vec<(String, i64)> {
    s.item_facts(item).unwrap()[0]
        .stats
        .iter()
        .map(|(n, v, _)| (n.clone(), *v))
        .collect()
}

/// The change itself, in one assertion.
///
/// Two items photographed, then one of them re-read in a bundle that
/// names nothing else. Before this, the second bundle deleted the Rusty
/// Dagger — it declared authority over `item_facts` and did not mention
/// it, and that was read as *there is no such reading*.
#[test]
fn a_bundle_that_names_one_item_leaves_the_others_alone() {
    let mut s = Store::scratch().unwrap();
    send(
        &mut s,
        "b1",
        1_000,
        vec![
            reading(
                "Abalone Gorget",
                "EQ002238.jpg",
                "Neck",
                &[("AC", 10)],
                &[],
                &[],
            ),
            reading(
                "Rusty Dagger",
                "EQ002240.jpg",
                "Primary",
                &[("AC", 2)],
                &[],
                &[],
            ),
        ],
    );
    assert_eq!(s.item_facts("Rusty Dagger").unwrap().len(), 1);

    // The slot was read wrongly the first time and this is the fix.
    send(
        &mut s,
        "b2",
        2_000,
        vec![reading(
            "Abalone Gorget",
            "EQ002241.jpg",
            "Neck, Shoulders",
            &[("AC", 12)],
            &[],
            &[],
        )],
    );

    let dagger = s.item_facts("Rusty Dagger").unwrap();
    assert_eq!(
        dagger.len(),
        1,
        "a bundle that never mentioned it deleted it"
    );
    assert_eq!(dagger[0].evidence, "EQ002240.jpg");
    assert_eq!(stats_of(&s, "Rusty Dagger"), vec![("AC".to_string(), 2)]);

    // And the item it did name is fully replaced, which is the half that
    // must not be lost: a correction has to be able to change a field.
    let gorget = &s.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(gorget.slot, "Neck, Shoulders");
    assert_eq!(gorget.evidence, "EQ002241.jpg");
    assert_eq!(stats_of(&s, "Abalone Gorget"), vec![("AC".to_string(), 12)]);
}

/// A re-read window drops what it no longer shows — for that item.
///
/// This is the reason the detail tables get a scoped `DELETE` rather than
/// an upsert alone. They are keyed on what they name, so a stat the new
/// reading does not mention has nothing to conflict with and the old row
/// simply stays: read `STA: 5` off a blurry tooltip once and it would be
/// on the item forever.
#[test]
fn a_re_read_window_drops_the_stat_augment_and_effect_it_no_longer_shows() {
    let mut s = Store::scratch().unwrap();
    send(
        &mut s,
        "b1",
        1_000,
        vec![reading(
            "Abalone Gorget",
            "EQ002238.jpg",
            "Neck",
            &[("AC", 10), ("STA", 5)],
            &[("Focus", "Diamond of Ice")],
            &["Worn Effect: Haste"],
        )],
    );
    assert_eq!(stats_of(&s, "Abalone Gorget").len(), 2);
    assert_eq!(s.item_spells("Abalone Gorget").unwrap().len(), 1);

    // The same window, read properly: no STA line, no augment in the
    // socket, and the effect was a click rather than a worn one.
    send(
        &mut s,
        "b2",
        2_000,
        vec![reading(
            "Abalone Gorget",
            "EQ002241.jpg",
            "Neck",
            &[("AC", 10)],
            &[],
            &["Click Effect: Minor Healing"],
        )],
    );

    assert_eq!(stats_of(&s, "Abalone Gorget"), vec![("AC".to_string(), 10)]);
    let spells = s.item_spells("Abalone Gorget").unwrap();
    assert_eq!(
        spells.len(),
        1,
        "the worn effect is gone, not kept beside the click"
    );
    assert_eq!(spells[0].spell, "Minor Healing");
    assert_eq!(spells[0].kind, "click");
    assert!(
        s.item_facts("Abalone Gorget").unwrap()[0]
            .augments
            .is_empty(),
        "an empty socket is a socket with nothing in it"
    );
}

/// The scope of that delete, which is the whole point of the card.
#[test]
fn correcting_one_item_does_not_touch_its_neighbours_details() {
    let mut s = Store::scratch().unwrap();
    send(
        &mut s,
        "b1",
        1_000,
        vec![
            reading(
                "Abalone Gorget",
                "a.jpg",
                "Neck",
                &[("AC", 10), ("STA", 5)],
                &[("Focus", "Diamond of Ice")],
                &["Worn Effect: Haste"],
            ),
            reading(
                "Rusty Dagger",
                "b.jpg",
                "Primary",
                &[("AC", 2), ("DEX", 3)],
                &[("Ornamentation", "Bronze Filigree")],
                &["Click Effect: Minor Healing"],
            ),
        ],
    );
    send(
        &mut s,
        "b2",
        2_000,
        vec![reading(
            "Abalone Gorget",
            "c.jpg",
            "Neck",
            &[("AC", 10)],
            &[],
            &[],
        )],
    );

    assert_eq!(
        stats_of(&s, "Rusty Dagger"),
        vec![("AC".to_string(), 2), ("DEX".to_string(), 3)]
    );
    assert_eq!(s.item_spells("Rusty Dagger").unwrap().len(), 1);
    assert_eq!(
        s.item_facts("Rusty Dagger").unwrap()[0].augments.len(),
        1,
        "the neighbour's socket emptied itself"
    );
    // And the item that *was* re-read lost its detail, as it should.
    assert_eq!(stats_of(&s, "Abalone Gorget").len(), 1);
    assert!(s.item_spells("Abalone Gorget").unwrap().is_empty());
}

/// A Lore tab looked at one field and must not be read as a survey either.
///
/// The window carries no stats, so the scoped delete above would empty the
/// item's if it ran — which is why it is guarded on the *reading* rather
/// than on whether anything is on file. This is the shape the review queue
/// sends, and the shape `[cyv69qs]` will send from the server.
#[test]
fn a_lore_tab_keeps_the_stats_it_never_looked_at() {
    let mut s = Store::scratch().unwrap();
    send(
        &mut s,
        "b1",
        1_000,
        vec![reading(
            "Abalone Gorget",
            "a.jpg",
            "Neck",
            &[("AC", 10), ("STA", 5)],
            &[],
            &[],
        )],
    );

    let mut lore = Bundle::new("someone", 2_000);
    lore.sources = Some(vec!["item_facts".into()]);
    lore.item_facts = vec![crate::bundle::ItemFacts {
        item: "Abalone Gorget".into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        tier: 0,
        source: "screenshot".into(),
        evidence: "b.jpg".into(),
        lore: "A gorget of abalone shell".into(),
        has_lore_tab: Some(true),
        ..Default::default()
    }];
    s.ingest(&lore, "b2", 2_000).unwrap();

    let g = &s.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(g.lore, "A gorget of abalone shell");
    assert_eq!(
        g.slot, "Neck",
        "the Lore tab replaced the reading of the item"
    );
    assert_eq!(
        stats_of(&s, "Abalone Gorget"),
        vec![("AC".to_string(), 10), ("STA".to_string(), 5)]
    );
}

/// An icon is often a person's pick, and a re-export has never known it.
///
/// `item_icons` is in `NEVER_CLEARED` for a reason of its own: a row in it
/// can come from the picker on the site, so a workstation bundle emptying
/// the contributor's icons would undo a decision somebody made in a
/// browser and had no way to send back.
#[test]
fn an_icon_survives_a_bundle_that_does_not_carry_it() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.sources = Some(vec!["item_facts".into(), "item_icons".into()]);
    b.item_facts = vec![reading("Abalone Gorget", "a.jpg", "Neck", &[], &[], &[])];
    b.item_icons = vec![crate::bundle::ItemIcon {
        item: "Abalone Gorget".into(),
        icon: 7703,
        score: 0.61,
        gap: 0.01,
        ..Default::default()
    }];
    s.ingest(&b, "b1", 1_000).unwrap();
    assert_eq!(s.item_facts("Abalone Gorget").unwrap()[0].icon, Some(7703));

    // A later bundle that declares icons and carries none. Under the old
    // contract that was a statement that there are none.
    send(
        &mut s,
        "b2",
        2_000,
        vec![reading("Abalone Gorget", "b.jpg", "Neck", &[], &[], &[])],
    );
    assert_eq!(
        s.item_facts("Abalone Gorget").unwrap()[0].icon,
        Some(7703),
        "an icon nobody re-sent was deleted"
    );
}

/// The same five tables, written and read back on PostgreSQL.
///
/// The write is the easy half. Every one of these tables is read through
/// a different query -- `item_facts` and `item_facts_stats` and
/// `item_augments` and the icon subquery in `item_facts()`, and
/// `item_effects` in `item_spells()` -- and new SQL is SQLite-only until
/// something runs it against PostgreSQL. `rowid` passed the whole suite
/// here and failed on eqldb-dev; `has_lore_tab = 1` did it again.
#[test]
fn the_item_family_survives_a_bundle_that_names_one_item() {
    let mut store = Store::scratch().unwrap();

    let mut b = Bundle::new("someone", 1_000);
    b.sources = Some(vec!["item_facts".into(), "item_icons".into()]);
    b.item_facts = vec![
        reading(
            "Abalone Gorget",
            "a.jpg",
            "Neck",
            &[("AC", 10), ("STA", 5)],
            &[("Focus", "Diamond of Ice")],
            &["Worn Effect: Haste"],
        ),
        reading(
            "Rusty Dagger",
            "b.jpg",
            "Primary",
            &[("AC", 2)],
            &[],
            &["Click Effect: Minor Healing"],
        ),
    ];
    b.item_icons = vec![crate::bundle::ItemIcon {
        item: "Abalone Gorget".into(),
        icon: 7703,
        score: 0.61,
        gap: 0.01,
        ..Default::default()
    }];
    store.ingest(&b, "b1", 1_000).unwrap();
    // Names one item, carries no icon, and under the old contract
    // took everything above with it.
    send(
        &mut store,
        "b2",
        2_000,
        vec![reading(
            "Abalone Gorget",
            "c.jpg",
            "Neck",
            &[("AC", 12)],
            &[],
            &[],
        )],
    );

    // Kept, rather than deleted along with everything else.
    let dagger = store.item_facts("Rusty Dagger").unwrap();
    assert_eq!(
        dagger.len(),
        1,
        "the dagger survived a bundle that never named it"
    );
    assert_eq!(dagger[0].slot, "Primary");
    assert_eq!(dagger[0].stats, vec![("AC".to_string(), 2, None)]);
    assert_eq!(store.item_spells("Rusty Dagger").unwrap().len(), 1);
    let gorgets = store.item_facts("Abalone Gorget").unwrap();
    assert_eq!(gorgets.len(), 1);
    let gorget = &gorgets[0];
    assert_eq!(gorget.icon, Some(7703), "the icon nobody re-sent");
    assert_eq!(
        gorget.stats,
        vec![("AC".to_string(), 12, None)],
        "and the re-read item was replaced"
    );
    assert!(gorget.augments.is_empty());
    assert!(store.item_spells("Abalone Gorget").unwrap().is_empty());
}

/// EQLDB-194 Group A: a reading is keyed on the item, not on who read it.
///
/// A second photographer's reading of the same item replaces the first --
/// one row, credited to whoever's reading is on file -- and takes the first
/// one's stats, augments and effects with it, because those describe the
/// window that is no longer the one on file. Before the key changed, the two
/// stood side by side and the item page showed two tooltips.
#[test]
fn a_second_contributors_reading_replaces_the_first() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("first", 1_000);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = vec![reading(
        "Abalone Gorget",
        "EQ1.jpg",
        "Neck",
        &[("AC", 10), ("STA", 5)],
        &[("Type 7", "")],
        &["Effect: Minor Shielding (Worn)"],
    )];
    s.ingest(&b, "b1", 1_000).unwrap();

    let mut b = Bundle::new("second", 2_000);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = vec![reading(
        "Abalone Gorget",
        "EQ2.jpg",
        "Neck",
        &[("AC", 11)],
        &[],
        &[],
    )];
    s.ingest(&b, "b2", 2_000).unwrap();

    let facts = s.item_facts("Abalone Gorget").unwrap();
    assert_eq!(
        facts.len(),
        1,
        "two readings of one item stood side by side"
    );
    assert_eq!(stats_of(&s, "Abalone Gorget"), [("AC".to_string(), 11)]);
    let n = |t: &str| -> i64 {
        s.conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {t} WHERE base_key = 'abalone gorget'"),
                &[],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(
        n("item_augments"),
        0,
        "the first reading's augment survived"
    );
    assert_eq!(n("item_effects"), 0, "the first reading's effect survived");
    let who: String = s
        .conn
        .query_row(
            "SELECT contributor FROM item_facts WHERE base_key = 'abalone gorget'",
            &[],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(who, "second", "the credit is not the reading's");
}

/// A Lore tab read by somebody else lands on the reading on file, rather
/// than replacing a full tooltip with one field.
#[test]
fn a_lore_tab_from_another_contributor_lands_on_the_reading_on_file() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("first", 1_000);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = vec![reading(
        "Abalone Gorget",
        "EQ1.jpg",
        "Neck",
        &[("AC", 10)],
        &[],
        &[],
    )];
    s.ingest(&b, "b1", 1_000).unwrap();

    let mut lore = reading("Abalone Gorget", "EQ2.jpg", "", &[], &[], &[]);
    lore.lore = "Shimmers.".into();
    lore.classes = vec![];
    assert!(lore.lore_only(), "the fixture is not a Lore-tab reading");
    let mut b = Bundle::new("second", 2_000);
    b.item_facts = vec![lore];
    s.ingest(&b, "b2", 2_000).unwrap();

    let f = &s.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(f.slot, "Neck", "a Lore tab blanked the tooltip");
    assert_eq!(f.lore, "Shimmers.");
    assert_eq!(stats_of(&s, "Abalone Gorget"), [("AC".to_string(), 10)]);
}
