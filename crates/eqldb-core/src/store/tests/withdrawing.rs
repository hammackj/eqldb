use super::a_bundle_of_everything::everything;
use super::*;

fn two_contributors() -> Store {
    let mut s = Store::scratch().unwrap();
    let mut mine = everything("someone");
    mine.complete = true;
    s.ingest(&mine, "mine", 1_000).unwrap();
    let mut theirs = everything("someone else");
    theirs.complete = true;
    s.ingest(&theirs, "theirs", 1_000).unwrap();
    s
}

#[test]
fn takes_every_table_the_person_wrote() {
    let mut s = two_contributors();
    let removed = s.withdraw("someone", false).unwrap();

    assert!(!removed.is_empty());
    for (t, _) in &removed {
        // The one table in the report with no `contributor` column: it is
        // swept by orphaned key, not by name, and this query would not
        // compile against it. Skipped rather than silently absent, so the
        // reason is here rather than in whoever next reads a failure.
        if t == "item_expansion" {
            continue;
        }
        let n: i64 = s
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {t} WHERE contributor = 'someone'"),
                &[],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "{t} still holds rows from the withdrawn contributor");
    }
}

/// Including the five a complete bundle does not clear.
///
/// A withdrawal is not an ingest and the exception does not apply to it.
/// `NEVER_CLEARED` exists because an exporter cannot state what the site
/// wrote from that person's screenshots -- but a withdrawal is the site,
/// and those readings are the person's too.
#[test]
fn takes_the_item_readings_a_bundle_could_not() {
    let mut s = two_contributors();
    for t in crate::bundle::NEVER_CLEARED {
        assert!(rows(&s, t) > 0, "{t}: the fixture proves nothing");
    }
    s.withdraw("someone", false).unwrap();
    for t in crate::bundle::NEVER_CLEARED {
        let n: i64 = s
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {t} WHERE contributor = 'someone'"),
                &[],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "{t} survived a withdrawal");
    }
}

/// The property that makes one site and many exporters safe.
///
/// It costs nothing to have and everything to lose: if a withdrawal could
/// reach another person's rows, no contributor could be removed without
/// re-collecting everybody.
#[test]
fn leaves_everybody_else_exactly_as_they_were() {
    let mut s = two_contributors();
    let before: Vec<i64> = a_bundle_of_everything::KEPT
        .iter()
        .map(|t| {
            s.conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {t} WHERE contributor = 'someone else'"),
                    &[],
                    |r| r.get(0),
                )
                .unwrap()
        })
        .collect();

    s.withdraw("someone", false).unwrap();

    let after: Vec<i64> = a_bundle_of_everything::KEPT
        .iter()
        .map(|t| {
            s.conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {t} WHERE contributor = 'someone else'"),
                    &[],
                    |r| r.get(0),
                )
                .unwrap()
        })
        .collect();
    assert_eq!(before, after);
    assert!(before.iter().all(|n| *n > 0), "the fixture proves nothing");
}

/// A rehearsal writes nothing and counts the same way the real one does.
#[test]
fn a_dry_run_says_what_it_would_take_and_takes_nothing() {
    let mut s = two_contributors();
    let would = s.withdraw("someone", true).unwrap();
    assert!(!would.is_empty());
    assert!(rows(&s, "drops") > 0, "a dry run deleted something");

    let did = s.withdraw("someone", false).unwrap();
    assert_eq!(would, did, "the rehearsal and the run disagreed");
}

/// One contributor's item, withdrawn: the stamp goes with it.
///
/// `item_expansion` is keyed on `base_key` alone --- the one table in the
/// item family with no `contributor` column --- so the delete loop cannot
/// reach it and the stamp used to outlive the item.
#[test]
fn a_stamp_with_nothing_behind_it_does_not_survive_the_withdrawal() {
    let mut s = Store::scratch().unwrap();
    let mut only = everything("someone");
    only.complete = true;
    s.ingest(&only, "one", 1_000).unwrap();

    let before = rows(&s, "item_expansion");
    assert!(
        before > 0,
        "the fixture stamped nothing, so this proves nothing"
    );

    let removed = s.withdraw("someone", false).unwrap();
    assert!(
        removed
            .iter()
            .any(|(t, n)| t == "item_expansion" && *n as i64 == before),
        "the sweep is not in the report: {removed:?}"
    );
    assert_eq!(
        rows(&s, "item_expansion"),
        0,
        "a stamp outlived every item behind it"
    );
}

/// A key somebody else still asserts keeps its stamp.
///
/// The other half, and the one that says the sweep is scoped: withdrawing
/// one of two contributors must not un-date items the other still
/// supplies. Swept against `ITEM_KEYS`, so "still known" is the site's own
/// answer rather than "still photographed" --- an item nobody has
/// photographed but somebody still drops is not an orphan.
#[test]
fn a_stamp_an_item_still_stands_behind_is_kept() {
    let mut s = two_contributors();
    let before = rows(&s, "item_expansion");
    assert!(before > 0);

    let removed = s.withdraw("someone", false).unwrap();
    assert!(
        !removed.iter().any(|(t, _)| t == "item_expansion"),
        "the sweep took stamps for items the other contributor still asserts: {removed:?}"
    );
    assert_eq!(rows(&s, "item_expansion"), before);
}

/// A stamp that was already an orphan is not this withdrawal's doing.
///
/// Measured on eqldb-dev: withdrawing a probe that had contributed one
/// item reported 78 stamps swept, of which one was theirs. The other 77
/// were already pointing at nothing --- an item renamed, a key that
/// changed shape --- and reporting them against a person who did not
/// cause them makes the number meaningless and the deletion a surprise.
#[test]
fn a_stamp_that_was_already_an_orphan_is_left_alone() {
    let mut s = Store::scratch().unwrap();
    let mut only = everything("someone");
    only.complete = true;
    s.ingest(&only, "one", 1_000).unwrap();

    // A stamp nothing has ever stood behind, reaching back before this
    // contributor arrived.
    s.conn
        .execute(
            "INSERT INTO item_expansion (base_key, expansion, first_at, facts_at)
                 VALUES ('an item nobody mentions', 'EverQuest', 1, 0)",
            &[],
        )
        .unwrap();
    let before = rows(&s, "item_expansion");

    let removed = s.withdraw("someone", false).unwrap();
    let swept = removed
        .iter()
        .find(|(t, _)| t == "item_expansion")
        .map(|(_, n)| *n)
        .expect("the sweep did not run");
    assert_eq!(
        swept as i64,
        before - 1,
        "the pre-existing orphan was counted as this withdrawal's doing"
    );

    let left: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM item_expansion WHERE base_key = 'an item nobody mentions'",
            &[],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        left, 1,
        "a stamp this withdrawal did not orphan was swept anyway"
    );
}

/// The part that actually bites: a withdrawn item is new again.
///
/// A sweep test alone would not catch this. `stamp_new_items` is
/// `ON CONFLICT (base_key) DO NOTHING` with a `WHERE facts_at = 0` guard,
/// both deliberately write-once --- so a surviving stamp means the item
/// comes back carrying the *withdrawn* dates and is missing from
/// "recently added" and "recently photographed" both. On the site, and
/// absent from every list whose whole job is to say it arrived.
#[test]
fn an_item_contributed_again_after_a_withdrawal_is_new_again() {
    let mut s = Store::scratch().unwrap();
    let mut first = everything("someone");
    first.complete = true;
    s.ingest(&first, "one", 1_000).unwrap();

    let dated: Vec<(String, i64)> = stamps(&s);
    assert!(!dated.is_empty(), "nothing was stamped");
    assert!(dated.iter().all(|(_, at)| *at == 1_000), "{dated:?}");

    s.withdraw("someone", false).unwrap();

    // Somebody else contributes the same items, later.
    let mut again = everything("somebody new");
    again.complete = true;
    s.ingest(&again, "two", 2_000).unwrap();

    let restamped = stamps(&s);
    assert_eq!(
        restamped.len(),
        dated.len(),
        "a different set of keys came back: {restamped:?}"
    );
    for (key, at) in &restamped {
        assert_eq!(
            *at, 2_000,
            "{key} came back carrying the withdrawn stamp, so it will never \
                 appear in the lists that announce a new item"
        );
    }
}

fn stamps(s: &Store) -> Vec<(String, i64)> {
    let mut st = s
        .conn
        .prepare("SELECT base_key, first_at FROM item_expansion ORDER BY base_key")
        .unwrap();
    st.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .unwrap()
        .collect::<crate::store::db::Result<Vec<_>>>()
        .unwrap()
}

/// Nothing anywhere in `game` still carries the withdrawn name.
///
/// Asked of the schema rather than of a list, because a list beside the
/// code is a second statement of the schema and the failure it produces
/// is the quiet one --- a table gains a `contributor` column, the
/// withdrawal cannot reach it, and every existing test still passes.
///
/// Three tables were missed when this was written, all found by asking
/// this question rather than by reading:
///
///  * `item_ids`, append-only for an ingest and so in neither
///    `INGEST_CLEARS` nor `NEVER_CLEARED` --- which kept every item a
///    withdrawn contributor named alive in `ITEM_KEYS`;
///  * `consider_levels` and `achievement_requirements`, unpacked from
///    their parents by `refill_unpacked` and rebuilt by nothing the
///    withdrawal called.
///
/// The exemptions below are the upload service's own state. Those rows
/// are the *server's*, not a contributor's assertion, and they have their
/// own commands --- `--forget-bundle`, `--revoke-token`, `--forget-shot`.
/// A withdrawal that revoked somebody's token would be doing two
/// different things under one name.
#[test]
fn no_table_in_the_schema_still_holds_the_withdrawn_name() {
    let mut s = Store::scratch().unwrap();
    let mut all = everything("someone");
    all.complete = true;
    s.ingest(&all, "one", 1_000).unwrap();

    // The server's own record of how far each log has been read. The
    // upload records were here too until EQLDB-179; `uploads::state` owns
    // them now.
    const THE_SERVERS_OWN: &[&str] = &["log_progress"];

    let named: Vec<String> = s
        .conn
        .prepare(
            "SELECT c.table_name::TEXT FROM information_schema.columns c
                   JOIN information_schema.tables t
                     ON t.table_schema = c.table_schema AND t.table_name = c.table_name
                  WHERE c.table_schema = current_schema() AND c.column_name = 'contributor'
                    AND t.table_type = 'BASE TABLE'
                  ORDER BY 1",
        )
        .unwrap()
        .query_map(&[], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<crate::store::db::Result<Vec<_>>>()
        .unwrap();
    assert!(
        named.len() > 30,
        "only {} tables carry a contributor",
        named.len()
    );

    let count = |s: &Store, t: &str| -> i64 {
        s.conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {t} WHERE contributor = 'someone'"),
                &[],
                |r| r.get(0),
            )
            .unwrap()
    };

    let filled: Vec<&String> = named
        .iter()
        .filter(|t| !THE_SERVERS_OWN.contains(&t.as_str()))
        .collect();
    let before: Vec<(&String, i64)> = filled
        .iter()
        .map(|t| (*t, count(&s, t)))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(
        before.len() > 25,
        "the fixture only filled {}",
        before.len()
    );

    s.withdraw("someone", false).unwrap();

    let left: Vec<(&String, i64)> = filled
        .iter()
        .map(|t| (*t, count(&s, t)))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(
        left.is_empty(),
        "the withdrawal left rows under that name behind: {left:?}"
    );
}

/// Twice is the same as once, and a stranger is not an error.
#[test]
fn withdrawing_nobody_is_not_a_failure() {
    let mut s = two_contributors();
    s.withdraw("someone", false).unwrap();
    assert!(s.withdraw("someone", false).unwrap().is_empty());
    // Including the stamp sweep. A site can hold an orphaned stamp for
    // reasons that have nothing to do with anybody leaving, and reporting
    // those under the name of somebody who has nothing here would be a
    // general cleanup wearing a withdrawal's name.
    assert!(s.withdraw("never heard of them", false).unwrap().is_empty());
    // But an empty name is: it would match nothing and read as "withdraw
    // everybody" to whoever typed it.
    assert!(s.withdraw("   ", false).is_err());
}
