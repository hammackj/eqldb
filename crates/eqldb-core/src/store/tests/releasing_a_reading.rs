use super::*;
use crate::reading::Reading;

fn reading(who: &str, record: serde_json::Value) -> Reading {
    Reading {
        crop: "ocr_004088_0.png".into(),
        record,
        contributor: who.into(),
        ..Default::default()
    }
}

fn gorget(evidence: &str) -> serde_json::Value {
    serde_json::json!({
        "item": "Abalone Gorget",
        "slot": "Neck",
        "size": "SMALL",
        "flags": ["Lore"],
        "classes": ["ALL"],
        "stats": [{"name": "AC", "value": 10}],
        "evidence": evidence,
        // The reader's own bookkeeping, which the projection drops.
        "crops": ["eql_abalone_gorget.png"]
    })
}

#[test]
fn an_accepted_reading_lands_and_is_searchable() {
    let mut s = Store::scratch().unwrap();
    let r = reading("Rowan", gorget("EQ002238.jpg"));
    let f = r.as_item_facts().unwrap().unwrap();
    assert!(s.promote_item(&f, &r.contributor).unwrap());

    let got = s.item_facts("Abalone Gorget").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].slot, "Neck");
    assert_eq!(got[0].stats, vec![("AC".to_string(), 10, None)]);
    // Under the photographer's name, not the site's and not the editor's.
    assert_eq!(got[0].contributor, "Rowan");
    // The complaint that opened the card: "ive added items via review and
    // they are not searchable in the db yet".
    let hits = s.search("Abalone Gorget", 50, &[], 20).unwrap();
    assert!(
        hits.iter().any(|h| h.name == "Abalone Gorget"),
        "released and still not searchable: {hits:?}"
    );
}

/// `clear_overlay` must never learn about `item_facts`.
///
/// The four authored kinds are cleared and laid again on every promote,
/// which is right for them and would be a data-loss bug here: a released
/// reading is written under the contributor who photographed it, beside
/// the readings their bundles carry and indistinguishable from them.
#[test]
fn a_promote_does_not_clear_what_a_bundle_put_there() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("Rowan", 1_000);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = vec![crate::bundle::ItemFacts {
        item: "Rusty Dagger".into(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        source: "screenshot".into(),
        evidence: "EQ002240.jpg".into(),
        slot: "Primary".into(),
        ..Default::default()
    }];
    s.ingest(&b, "b1", 1_000).unwrap();

    s.clear_overlay().unwrap();
    let r = reading("Rowan", gorget("EQ002238.jpg"));
    s.promote_item(&r.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    s.clear_overlay().unwrap();

    assert_eq!(
        s.item_facts("Rusty Dagger").unwrap().len(),
        1,
        "clearing the overlay deleted a contributor's ingested reading"
    );
    assert_eq!(
        s.item_facts("Abalone Gorget").unwrap().len(),
        1,
        "clearing the overlay deleted a released reading"
    );
}

/// A later reading of the same window replaces the one before it.
///
/// Which is what accepting a corrected reading has to mean. The queue's
/// own index already says two windows of one item cannot both be
/// published, so this is the site's rule reaching the table.
#[test]
fn a_corrected_reading_replaces_the_one_it_corrects() {
    let mut s = Store::scratch().unwrap();
    let first = reading("Rowan", gorget("EQ002238.jpg"));
    s.promote_item(&first.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();

    let mut record = gorget("EQ002241.jpg");
    record["slot"] = serde_json::json!("Neck, Shoulders");
    record["stats"] = serde_json::json!([{"name": "AC", "value": 12}]);
    let again = reading("Rowan", record);
    s.promote_item(&again.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();

    let got = s.item_facts("Abalone Gorget").unwrap();
    assert_eq!(got.len(), 1, "two readings of one window, both live");
    assert_eq!(got[0].slot, "Neck, Shoulders");
    assert_eq!(got[0].stats, vec![("AC".to_string(), 12, None)]);
}

/// A Lore tab merges into the reading somebody else took.
///
/// The path `lore_only` guards, reached from the queue rather than from a
/// bundle. It answered false for every real reading until eqlparser
/// bf576aa, so this is the assertion that would have caught it.
#[test]
fn a_released_lore_tab_does_not_blank_the_stats() {
    let mut s = Store::scratch().unwrap();
    let first = reading("Rowan", gorget("EQ002238.jpg"));
    s.promote_item(&first.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();

    let lore = reading(
        "Rowan",
        serde_json::json!({
            "item": "Abalone Gorget",
            "tab": "Lore",
            "lore": "A gorget of abalone shell",
            "has_lore_tab": true,
            "evidence": "EQ002239.jpg",
            "crops": ["eql_abalone_gorget_lore.png"]
        }),
    );
    let f = lore.as_item_facts().unwrap().unwrap();
    assert!(
        !s.promote_item(&f, "Rowan").unwrap(),
        "a Lore tab is one field, not a reading"
    );

    let got = &s.item_facts("Abalone Gorget").unwrap()[0];
    assert_eq!(got.lore, "A gorget of abalone shell");
    assert_eq!(
        got.slot, "Neck",
        "the Lore tab replaced the reading of the item"
    );
    assert_eq!(got.stats, vec![("AC".to_string(), 10, None)]);
    assert_eq!(got.evidence, "EQ002238.jpg, EQ002239.jpg", "both windows");
}

#[test]
fn a_reading_needs_a_contributor_to_be_filed_under() {
    let mut s = Store::scratch().unwrap();
    let r = reading("", gorget("EQ002238.jpg"));
    assert!(s
        .promote_item(&r.as_item_facts().unwrap().unwrap(), "  ")
        .is_err());
}

/// A released item appears in the lists that announce new items.
///
/// Without the stamp it is on its own page and in none of them, which is
/// the shape of a promote nobody notices worked.
#[test]
fn a_released_item_gets_its_arrival_dates() {
    let mut s = Store::scratch().unwrap();
    let r = reading("Rowan", gorget("EQ002238.jpg"));
    s.promote_item(&r.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    s.stamp_new_items(1_788_000_000).unwrap();

    let (first_at, facts_at): (i64, i64) = s
        .conn
        .query_row(
            "SELECT first_at, facts_at FROM item_expansion WHERE base_key = $1",
            &params!["abalone gorget"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(first_at, 1_788_000_000);
    assert_eq!(
        facts_at, 1_788_000_000,
        "the item stopped being a bare name"
    );
}

/// A release and then its Lore tab, merged into one reading.
///
/// `promote_item` runs as `eqldb_web`, which until 8 September held
/// SELECT on these four tables and nothing else -- so this path had never
/// executed against PostgreSQL at all, and the grant is only half of
/// making it work.
#[test]
fn a_released_reading_takes_its_lore_tab_without_losing_its_stats() {
    let mut store = Store::scratch().unwrap();

    let r = reading("Rowan", gorget("EQ002238.jpg"));
    store
        .promote_item(&r.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    let lore = reading(
        "Rowan",
        serde_json::json!({
            "item": "Abalone Gorget",
            "tab": "Lore",
            "lore": "A gorget of abalone shell",
            "has_lore_tab": true,
            "evidence": "EQ002239.jpg"
        }),
    );
    store
        .promote_item(&lore.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    store.stamp_new_items(1_788_000_000).unwrap();

    // The merge, rather than the row replaced with a Lore tab.
    let b = store.item_facts("Abalone Gorget").unwrap();
    assert_eq!(b.len(), 1);
    let g = &b[0];
    assert_eq!(g.slot, "Neck");
    assert_eq!(g.lore, "A gorget of abalone shell");
    assert_eq!(g.stats, vec![("AC".to_string(), 10, None)]);
    assert_eq!(g.has_lore_tab, Some(true));
    assert!(store
        .search("Abalone Gorget", 50, &[], 20)
        .unwrap()
        .iter()
        .any(|h| h.name == "Abalone Gorget"));
}

/// Print the worklist's SQL, so it can be run by hand against
/// production before an editor is the one to find out it does not.
#[test]
#[ignore]
fn print_the_icon_worklist_sql() {
    let s = Store::scratch().unwrap();
    println!("{}", s.icon_worklist_sql());
}

/// The icon worklist: the items with no icon, and off it once picked.
///
/// On PostgreSQL specifically because the query was new SQL and `EXISTS`
/// is a BOOLEAN column there and was an INTEGER on SQLite, and reading one
/// as the other is the exact shape of failure that passed the whole SQLite
/// suite before and 500'd on dev. The *read* is what is tested here, not
/// only the write.
#[test]
fn the_icon_worklist_lists_the_items_with_no_icon() {
    let mut store = Store::scratch().unwrap();

    // Photographed, so it is on the list by way of `item_facts`.
    let r = reading("Rowan", gorget("EQ002238.jpg"));
    store
        .promote_item(&r.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    // Never photographed, and known only from an inventory dump --
    // which is also what carries its id.
    store
        .conn
        .execute(
            "INSERT INTO item_ids
                 (contributor, item, base_key, item_id, grades_held)
                 VALUES ('a player', 'Met Helm', $1, 4201, '')",
            &params![base_key("Met Helm")],
        )
        .unwrap();

    let rows = store.items_wanting_an_icon().unwrap();
    let want: Vec<&str> = rows.iter().map(|r| r.item.as_str()).collect();
    assert!(
        want.contains(&"Abalone Gorget"),
        "the photographed one is missing"
    );
    assert!(want.contains(&"Met Helm"), "the dumped one is missing");

    let helm = rows.iter().find(|r| r.item == "Met Helm").unwrap();
    assert_eq!(
        helm.item_id,
        Some(4201),
        "the id a loot filter states an icon for"
    );
    assert!(!helm.photographed, "nobody has shot it");

    let gorget = rows.iter().find(|r| r.item == "Abalone Gorget").unwrap();
    assert_eq!(gorget.item_id, None, "no id on file");
    assert!(gorget.photographed, "it has a reading");

    // And giving one an icon takes it off the list -- the property
    // the page exists to change.
    store
        .set_icon_pick("Abalone Gorget", 639, 0.0, 0.0, "")
        .unwrap();
    let after = store.items_wanting_an_icon().unwrap();
    assert!(
        !after.iter().any(|r| r.item == "Abalone Gorget"),
        "a picked icon left the item on the worklist"
    );
    assert!(
        after.iter().any(|r| r.item == "Met Helm"),
        "it took the other one too"
    );
}

/// EQLDB-269: a reading moved to another name takes back the facts it laid
/// under the old one, and only those: a row a later reading has since
/// written over is somebody else's and stays.
#[test]
fn a_retired_reading_takes_back_only_its_own_facts() {
    let mut s = Store::scratch().unwrap();
    let wrong = reading("Rowan", gorget("EQ002238.jpg"));
    let f = wrong.as_item_facts().unwrap().unwrap();
    s.promote_item(&f, "Rowan").unwrap();
    assert_eq!(s.retract_item_reading(&f, "Rowan").unwrap(), 1);
    assert!(s.item_facts("Abalone Gorget").unwrap().is_empty());

    // Laid again, then written over by another photograph of the item.
    s.promote_item(&f, "Rowan").unwrap();
    let later = reading("Rowan", gorget("EQ009999.jpg"));
    s.promote_item(&later.as_item_facts().unwrap().unwrap(), "Rowan")
        .unwrap();
    assert_eq!(s.retract_item_reading(&f, "Rowan").unwrap(), 0);
    assert_eq!(s.item_facts("Abalone Gorget").unwrap().len(), 1);
}
