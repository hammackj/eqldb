use super::*;

/// An empty schema on eqldb-dev, dropped when the test ends, so that
/// `Site::migrate` is the thing under test.
struct Scratch {
    url: String,
    name: String,
    _held: std::sync::Arc<crate::pg::Scratch>,
}

impl Scratch {
    fn new(label: &str) -> Scratch {
        let held = crate::pg::Scratch::new(label, false).expect("a scratch schema");
        Scratch {
            url: held.url().to_string(),
            name: held.name.clone(),
            _held: held,
        }
    }

    fn open(&self) -> Site {
        Site::open_pg_in(&self.url, &self.name).expect("the site schema on PostgreSQL")
    }
}

macro_rules! scratch {
    ($label:expr) => {
        Scratch::new($label)
    };
}

#[test]
fn the_schema_builds_on_postgresql() {
    let scratch = scratch!("builds");
    let site = scratch.open();
    assert_eq!(site.schema_version().unwrap(), STEPS);

    // Every table the migration claims to make, present under the name
    // the queries use. A CREATE that PostgreSQL rejected would have
    // failed above; a CREATE that landed in the wrong namespace would
    // not, and that is what this counts.
    let mut c = crate::pg::connect(&scratch.url).unwrap();
    let mut names: Vec<String> = c
        .query(
            "SELECT tablename FROM pg_tables WHERE schemaname = $1 ORDER BY tablename",
            &[&scratch.name],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    names.sort();
    // Every table any step builds, so adding one to a step without adding
    // it here fails. Written out rather than counted: a count would pass
    // on a table built in the wrong step, and the point of this test is
    // that they all land in *this* namespace.
    //
    // It went stale once, listing five while the schema built seven, and
    // stayed stale because these tests only run when EQLDB_PG_TEST is set
    // -- `cargo test --workspace` skips the module entirely and reports
    // green. Worth knowing when reading a passing suite.
    assert_eq!(
        names,
        vec![
            "accounts",         // step 1
            "bundle_census",    // step 7
            "bundle_decisions", // step 6
            "content",          // step 2
            "credentials",      // step 1
            "flags",            // step 3
            "icon_picks",       // step 5
            "icon_suggestions", // step 8
            "ingest_log",       // step 4
            "marks",            // step 3
            "sessions",         // step 1
            "site_meta",        // the version itself
        ]
    );
}

/// Does the *existing* pick path work on PostgreSQL? Nothing asked.
#[test]
fn a_pick_survives_a_round_trip_through_postgresql() {
    let scratch = scratch!("pick");
    let site = scratch.open();
    site.pick_icon(
        "Fishing Grubs",
        926,
        0.9207,
        0.2771,
        "eql_fishing_grubs.png",
        "ed",
    )
    .unwrap();
    let all = site.icon_picks().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].icon, 926);
}

/// The suggestion round-trip, on PostgreSQL rather than only in memory.
///
/// New SQL is SQLite-only until a PostgreSQL test *reads* it back: a
/// write can land on both engines and still come back differently, which
/// is how `rowid` passed 420 tests and failed on dev. `candidates` is the
/// column at risk --- it is a TEXT holding JSON, and the two drivers do
/// not agree about every type by themselves.
#[test]
fn a_ranking_survives_a_round_trip_through_postgresql() {
    let scratch = scratch!("suggest");
    let site = scratch.open();

    let n = site
        .suggest_icons(&[
            crate::site::icons::Suggestion {
                item: "Fishing Grubs".into(),
                icon: 926,
                score: 0.9207,
                gap: 0.2771,
                candidates: vec![(926, 0.9207), (1055, 0.6436)],
                evidence: "eql_fishing_grubs.png".into(),
            },
            crate::site::icons::Suggestion {
                item: "Weapon Ornamentation Token".into(),
                icon: 5864,
                score: 0.8097,
                gap: 0.0148,
                candidates: vec![(5864, 0.8097), (5791, 0.7949)],
                evidence: "eql_weapon_ornamentation_token.png".into(),
            },
        ])
        .unwrap();
    assert_eq!(n, 2);

    let grubs = site.icon_suggestion("Fishing Grubs").unwrap().unwrap();
    assert_eq!(grubs.icon, 926);
    assert_eq!(grubs.candidates, vec![(926, 0.9207), (1055, 0.6436)]);
    assert!(grubs.is_certain());

    let token = site
        .icon_suggestion("Weapon Ornamentation Token")
        .unwrap()
        .unwrap();
    assert!(
        !token.is_certain(),
        "the margin was 0.0148 and it stood on its own"
    );

    // Best first, which is the order the worklist relies on.
    let all = site.icon_suggestions().unwrap();
    assert_eq!(
        all.iter().map(|s| s.icon).collect::<Vec<_>>(),
        vec![926, 5864],
        "the ranking came back in the wrong order"
    );
}

#[test]
fn an_account_and_a_session_survive_a_round_trip_through_postgresql() {
    let scratch = scratch!("roundtrip");
    let site = scratch.open();

    let account = site
        .create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .expect("an account on PostgreSQL");
    assert_eq!(account.display_key, "hammackj");

    let SignIn::Ok { token, session } = site
        .sign_in("HAMMACKJ", "correct horse battery staple", "curl/8")
        .expect("signing in")
    else {
        panic!("denied on PostgreSQL with the right password");
    };
    assert_eq!(session.account.role, Role::Admin);

    // Read back on a second connection, which is the shape the pool has:
    // the session was written by one and must be honoured by another.
    let reader = Site::open_pg_in(&scratch.url, &scratch.name).unwrap();
    let found = reader
        .session(&token)
        .unwrap()
        .expect("the session, from another connection");
    assert_eq!(found.account.id, account.id);
    assert_eq!(found.account.display_name, "Hammackj");
    assert!(found.expires > found.issued);

    // The two housekeeping paths, on the engine that actually runs them.
    // `note_session_use` is called from the request path on every page a
    // signed-in reader loads, and `sweep_sessions` from every sign-in --
    // so neither has anywhere to hide if PostgreSQL disagrees about a
    // type or a predicate the way it did over `rowid`.
    assert!(
        !reader.note_session_use(&found).unwrap(),
        "a session issued a moment ago was written on PostgreSQL, so the \
             throttle is not being applied there"
    );
    reader.touch_session(&found.digest).unwrap();
    let touched = reader
        .session(&token)
        .unwrap()
        .expect("still a session after a touch");
    assert!(touched.last_seen >= found.last_seen);

    // The sweep runs against a live row and must not take it.
    assert_eq!(
        reader.sweep_sessions().unwrap(),
        0,
        "the sweep took a live session"
    );
    assert!(site.session(&token).unwrap().is_some());

    reader.end_session(&token).unwrap();
    assert!(site.session(&token).unwrap().is_none());
}

#[test]
fn the_integer_columns_are_read_back_as_integers() {
    // The seam this is aimed at is named in `db.rs`: the two engines
    // disagree about what an integer column is, and `disabled` is read
    // as an i64 while being written as one. A BIGINT that came back as
    // something `FromDb` refused would fail here and nowhere in the
    // SQLite suite.
    let scratch = scratch!("integers");
    let site = scratch.open();
    let account = site
        .create_account("Timestamps", "a long enough password", Role::Editor)
        .unwrap();
    assert_eq!(account.disabled, 0);
    assert!(account.created > 1_700_000_000);

    site.disable_account(&account.id).unwrap();
    let back = site.account(&account.id).unwrap().unwrap();
    assert!(back.disabled > 0, "disabled came back as {}", back.disabled);
    assert!(!back.enabled());

    site.enable_account(&account.id).unwrap();
    assert!(site.account(&account.id).unwrap().unwrap().enabled());
}

#[test]
fn a_duplicate_login_is_refused_by_postgresql_too() {
    // SQLite and PostgreSQL both enforce the UNIQUE and the composite
    // primary key, but the code checks first and only relies on the
    // constraint as a backstop. This proves the backstop exists on the
    // engine that matters -- reaching past `create_account` to insert
    // the row the check would have caught.
    let scratch = scratch!("duplicate");
    let site = scratch.open();
    let a = site
        .create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .unwrap();
    assert!(site
        .create_account("hammackj", "another long password", Role::Editor)
        .is_err());

    // The refusal above now happens *inside* an open transaction, since
    // `create_account` begins one before it checks. So this connection
    // must be clean afterwards, and on PostgreSQL that is a real
    // question: a `BEGIN` that is never ended leaves the session in a
    // transaction, and the next statement on it silently joins one that
    // will never commit. A pooled connection in that state poisons every
    // request that later borrows it.
    //
    // A *successful* read is what proves it. The failing insert below
    // cannot: "current transaction is aborted" is also an error, so
    // asserting `is_err` would pass on a connection that is broken.
    let still_there = site
        .account_by_name("Hammackj")
        .expect("the connection is inside a transaction that was never rolled back");
    assert_eq!(still_there.unwrap().id, a.id);

    let err = site.conn.execute(
        "INSERT INTO credentials (provider, subject, account_id, secret, created, last_used)
             VALUES ($1, $2, $3, 'x', 1, 0)",
        &params![PASSWORD, "hammackj", a.id],
    );
    assert!(
        err.is_err(),
        "PostgreSQL accepted a second credential for one login"
    );
}

/// Changing a password ends its sessions, on the engine that runs it.
///
/// The two statements are one transaction now, and the SQLite tests prove
/// the rollback with an injected trigger. This proves the ordinary path
/// on PostgreSQL: the `BEGIN`/`COMMIT` that `Tx` sends by hand are
/// statements rather than a driver's transaction object, so a mistake
/// there would leave the change uncommitted and every test that reads it
/// back on the same connection would still see it.
///
/// Read on a *second* connection for exactly that reason.
#[test]
fn changing_a_password_on_postgresql_ends_its_sessions_and_commits() {
    let scratch = scratch!("setpassword");
    let site = scratch.open();
    let account = site
        .create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .expect("an account");

    let SignIn::Ok { token, .. } = site
        .sign_in("Hammackj", "correct horse battery staple", "curl")
        .unwrap()
    else {
        panic!("denied with the right password");
    };
    assert!(site.session(&token).unwrap().is_some());

    site.set_password(&account.id, "an entirely different password")
        .unwrap();

    // A different connection, so a transaction that never committed
    // would be invisible here rather than being read back out of its own
    // uncommitted session.
    let reader = Site::open_pg_in(&scratch.url, &scratch.name).unwrap();
    assert!(
        reader.session(&token).unwrap().is_none(),
        "the session survived the password change, so a stolen cookie outlives \
             the password it was obtained with"
    );
    assert!(
        matches!(
            reader.sign_in("Hammackj", "an entirely different password", ""),
            Ok(SignIn::Ok { .. })
        ),
        "the new password did not commit"
    );
    assert!(
        matches!(
            reader.sign_in("Hammackj", "correct horse battery staple", ""),
            Ok(SignIn::Denied)
        ),
        "the old password still works"
    );
}

/// The upgrade production will actually perform.
///
/// Its `site` schema is at version 1 -- accounts landed before content
/// did -- so the next deploy runs step 2 against a live schema holding a
/// real account. Everything else here builds from empty, which is the one
/// case that will never happen again.
#[test]
fn a_schema_at_step_one_upgrades_to_step_two_without_losing_an_account() {
    use crate::site::content::{Source, State, RECIPE};
    let scratch = scratch!("upgrade");
    let site = scratch.open();
    let account = site
        .create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .unwrap();
    let (token, _) = site.issue_session(account.clone(), "").unwrap();

    // Wind it back to the shape production is in: step 1 applied, step 2
    // not. Dropping the table and the version together is what a database
    // that had never seen step 2 looks like.
    site.conn.execute_batch("DROP TABLE content").unwrap();
    site.set_version(1).unwrap();
    assert_eq!(site.schema_version().unwrap(), 1);

    // A restart, which is what a deploy is. It runs *every* step it is
    // behind, not only the next one, so the schema comes back at the
    // newest -- this asserted 2 and went stale the moment there was a
    // third step.
    let upgraded = scratch.open();
    assert_eq!(upgraded.schema_version().unwrap(), STEPS);
    assert_eq!(
        upgraded.accounts().unwrap().len(),
        1,
        "the upgrade lost an account"
    );
    assert!(
        upgraded.session(&token).unwrap().is_some(),
        "the upgrade signed somebody out"
    );

    let mut upgraded = upgraded;
    let c = upgraded
        .put_content(
            RECIPE,
            "Bread",
            &serde_json::json!({"product": "Bread"}),
            State::Draft,
            Source::Web,
            &account.id,
        )
        .unwrap();
    upgraded.publish(&c.id, &account.id).unwrap();
    assert_eq!(upgraded.live(RECIPE, "Bread").unwrap().unwrap().id, c.id);
}

/// The upgrade production will actually perform *next*.
///
/// Its `site` schema is at version 3 -- accounts, then content, then the
/// editorial marks -- so the next deploy runs step 4 against a live schema
/// holding 376 marks and an account. The step-1 test above is the same
/// property for the upgrade that has already happened; this is the one
/// that has not.
///
/// What it is really checking is that step 4 was *appended* rather than
/// folded into an earlier step. A column added by editing step 3 exists
/// only on databases created after the edit, and a deployed schema will
/// never run step 3 again -- so the table would be missing exactly where
/// it matters and present everywhere it is tested.
#[test]
fn a_schema_at_step_three_upgrades_to_step_four_keeping_its_marks() {
    let scratch = scratch!("step4");
    let site = scratch.open();
    let account = site
        .create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .unwrap();
    site.mark("recipe", "bread/baking", &account.id).unwrap();

    // Wind it back to the shape production is in: steps 1-3 applied, step
    // 4 not. Dropping the table and the version together is what a
    // database that had never seen step 4 looks like.
    site.conn.execute_batch("DROP TABLE ingest_log").unwrap();
    site.set_version(3).unwrap();
    assert_eq!(site.schema_version().unwrap(), 3);

    // A restart, which is what a deploy is.
    //
    // Compared against `STEPS` rather than against `4`: an upgrade goes
    // to the latest step, not to the one this test is named after, and
    // writing the number here meant adding step 5 failed a test about
    // step 4. That is the same staleness the table list above carries a
    // paragraph about.
    let upgraded = scratch.open();
    assert_eq!(upgraded.schema_version().unwrap(), super::STEPS);
    assert_eq!(
        upgraded.accounts().unwrap().len(),
        1,
        "the upgrade lost an account"
    );
    assert_eq!(
        upgraded.marks().unwrap().len(),
        1,
        "the upgrade lost a mark"
    );

    // And the new table works on the engine that will hold it.
    assert_eq!(upgraded.ingest_summary().unwrap(), (0, 0));
    upgraded
        .record_ingest(&crate::site::ingest::Ingested {
            bundle_id: "b76569bb55209c54".into(),
            contributor: "Rowan".into(),
            scope: String::new(),
            generator: "eqldb-export 0.16.0".into(),
            generated_at: 1_788_000_000,
            ingested_at: 1_788_000_001,
            arrived_by: "worker".into(),
            summary: "2706 drops".into(),
        })
        .unwrap();
    let (n, last) = upgraded.ingest_summary().unwrap();
    assert_eq!((n, last), (1, 1_788_000_001));

    // And read back, which is the half that was missing. `ingests` is the
    // only query here with an ORDER BY, and its first version tiebroke on
    // `rowid` -- a SQLite column. Every test in `ingest.rs` passed and
    // `--content` failed on the server with `column "rowid" does not
    // exist`. So the read is exercised on the engine that will run it.
    let rows = upgraded.ingests(10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].contributor, "Rowan");
    assert_eq!(rows[0].arrived_by, "worker");
    assert_eq!(rows[0].summary, "2706 drops");
}

/// The partial unique index, on the engine that will enforce it.
///
/// `CREATE UNIQUE INDEX ... WHERE state = 'published'` is accepted by
/// both, and this is the proof that PostgreSQL enforces it the same way
/// -- the SQLite test of the same name would pass on an engine that
/// silently ignored the WHERE.
#[test]
fn postgresql_refuses_two_live_versions_of_one_thing() {
    use crate::site::content::{Source, State, RECIPE};
    let scratch = scratch!("oneline");
    let mut site = scratch.open();
    let a = site
        .put_content(
            RECIPE,
            "Bread",
            &serde_json::json!({}),
            State::Draft,
            Source::Web,
            "",
        )
        .unwrap();
    site.publish(&a.id, "").unwrap();
    let b = site
        .put_content(
            RECIPE,
            "Bread",
            &serde_json::json!({}),
            State::Draft,
            Source::Web,
            "",
        )
        .unwrap();

    let forced = site.conn.execute(
        "UPDATE content SET state = 'published' WHERE id = $1",
        &params![b.id.clone()],
    );
    assert!(forced.is_err(), "PostgreSQL allowed two published versions");

    // And the transaction in `publish` gets it right where a bare UPDATE
    // cannot: the previous version is stood down in the same transaction.
    let stood = site
        .publish(&b.id, "")
        .unwrap()
        .expect("a previous version");
    assert_eq!(stood.id, a.id);
    assert_eq!(site.live(RECIPE, "Bread").unwrap().unwrap().id, b.id);
    assert_eq!(site.versions(RECIPE, "Bread").unwrap().len(), 2);
}

#[test]
fn migrating_twice_on_postgresql_changes_nothing() {
    let scratch = scratch!("idempotent");
    let site = scratch.open();
    site.create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .unwrap();
    // A second process opening the same schema, which is what a restart
    // is -- and what would drop an account if any step were destructive.
    let second = scratch.open();
    assert_eq!(second.schema_version().unwrap(), STEPS);
    assert_eq!(second.accounts().unwrap().len(), 1);
    assert!(matches!(
        second.sign_in("Hammackj", "correct horse battery staple", ""),
        Ok(SignIn::Ok { .. })
    ));
}

/// The review queue's reads, on the engine that will run them.
///
/// `reading_for_crop` is the reason this test exists rather than a
/// nicety. It is the one query here whose meaning differs between the two
/// engines by default: PostgreSQL treats a backslash as `LIKE`'s escape
/// and SQLite has no default escape at all, so the same needle means two
/// things unless `ESCAPE` names one. Every crop name contains an
/// underscore --- a `LIKE` wildcard --- so getting this wrong does not
/// fail, it silently matches the wrong window.
#[test]
fn the_review_queue_reads_on_postgresql() {
    use crate::site::content::{Source, State, ITEM};
    let scratch = scratch!("readings");
    let mut site = scratch.open();

    let mk = |crop: &str, item: &str| {
        let mut r = crate::reading::Reading {
            crop: crop.into(),
            record: serde_json::json!({"item": item, "classes": ["MNK"]}),
            fields: serde_json::json!({"item": {"score": 0.85, "raw": "Chensfa"}}),
            needs_review: vec!["item".into()],
            contributor: "Hammackj".into(),
            ..Default::default()
        };
        r.check().unwrap();
        r
    };

    let a = mk("ocr_004088_0.png", "Cherista's Fangs");
    let b = mk("ocrX004088X0.png", "Something Else");
    // An apostrophe in the item name and in the payload, because the
    // needle is built from the payload's own escaping and a name like
    // this is where a hand-rolled one would come apart.
    let queued_a = site
        .put_content(ITEM, a.item(), &a.payload(), State::Review, Source::Ocr, "")
        .unwrap();
    site.put_content(ITEM, b.item(), &b.payload(), State::Review, Source::Ocr, "")
        .unwrap();

    assert_eq!(
        site.reading_for_crop("ocr_004088_0.png")
            .unwrap()
            .map(|c| c.id),
        Some(queued_a.id.clone())
    );
    // The underscore is not a wildcard.
    assert!(
        site.reading_for_crop("ocr_004088_1.png").unwrap().is_none(),
        "PostgreSQL treated the underscore in a crop name as a wildcard"
    );

    let mut held = site.ocr_crops().unwrap();
    held.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(held.len(), 2);
    assert_eq!(held[0].0, "ocrX004088X0.png");
    assert_eq!(held[1].0, "ocr_004088_0.png");

    // The amendment, and the read that has to see it.
    let mut edited = a.clone();
    edited.record["item"] = serde_json::json!("Cherista's Fangs of Doom");
    edited.edited = vec!["item".into()];
    assert!(site.amend_content(&queued_a.id, &edited.payload()).unwrap());

    site.publish(&queued_a.id, "editor").unwrap();
    let verdicts = site.decided_since(ITEM, 0, 100).unwrap();
    assert_eq!(verdicts.len(), 1);
    assert_eq!(verdicts[0].id, queued_a.id);
    let back = crate::reading::Reading::from_payload(&verdicts[0].payload).unwrap();
    assert_eq!(back.item(), "Cherista's Fangs of Doom");
    assert_eq!(
        back.original.unwrap()["item"],
        serde_json::json!("Cherista's Fangs")
    );

    // And the refusal, on the engine that enforces it.
    assert!(
        !site.amend_content(&queued_a.id, &a.payload()).unwrap(),
        "PostgreSQL let a published reading be rewritten in place"
    );
}

/// A decision, on the engine that will be asked for it.
///
/// The worker reads this through a second credential on a second
/// connection, so the seam that matters is not "does the insert work" but
/// "does another connection see it" -- and on PostgreSQL that is a real
/// question about visibility, not a formality the way it is in a
/// single-connection SQLite test.
#[test]
fn a_decision_is_visible_to_the_connection_that_enforces_it() {
    let scratch = scratch!("decisions");
    let site = scratch.open();

    site.decide_bundle(
        "Rowan",
        "abc",
        decisions::ACCEPTED,
        "",
        "editor-1",
        1_700_000_000,
    )
    .unwrap();
    site.decide_bundle(
        "Rowan",
        "def",
        decisions::REJECTED,
        "two logs in one",
        "editor-1",
        1_700_000_100,
    )
    .unwrap();

    // The worker's connection, not the one that wrote it.
    let worker = Site::open_pg_in(&scratch.url, &scratch.name).unwrap();
    assert!(worker
        .bundle_decision("Rowan", "abc")
        .unwrap()
        .unwrap()
        .accepted());
    let no = worker.bundle_decision("Rowan", "def").unwrap().unwrap();
    assert!(!no.accepted());
    assert_eq!(no.why, "two logs in one");
    assert!(
        worker.bundle_decision("Rowan", "ghi").unwrap().is_none(),
        "PostgreSQL invented a decision for a bundle nobody looked at"
    );

    // Newest first, and the reconsideration replaced rather than joined.
    site.decide_bundle(
        "Rowan",
        "def",
        decisions::ACCEPTED,
        "on reflection",
        "editor-1",
        1_700_000_200,
    )
    .unwrap();
    let all = worker.bundle_decisions().unwrap();
    assert_eq!(all.len(), 2, "the reconsideration was a second row");
    assert_eq!(all[0].bundle_id, "def");
    assert!(all[0].accepted());
}

/// The census, written and then *read back as a judgement*.
///
/// The write alone would pass on either engine and prove nothing: the
/// rule is arithmetic over what comes back, so the query is the part that
/// can be wrong here. `rowid` cleared 420 SQLite tests and failed on the
/// first PostgreSQL page for exactly this shape --- new SQL whose write
/// was tested and whose read was not.
///
/// Three earlier bundles and a fourth being read, which is the smallest
/// history the rule will speak about at all.
#[test]
fn a_census_read_back_on_postgres_answers_the_same_rule() {
    use census::{Counted, Reading};

    let scratch = scratch!("census");
    let site = scratch.open();

    let counted = |drops: i64, kills: i64| {
        vec![
            Counted {
                table_name: "drops".into(),
                rows: drops,
            },
            Counted {
                table_name: "kills".into(),
                rows: kills,
            },
            // Always written, including as a zero: a section that stops
            // arriving can only be seen if its absence was recorded.
            Counted {
                table_name: "quests".into(),
                rows: 0,
            },
        ]
    };
    for (i, drops) in [900i64, 1_000, 1_100].into_iter().enumerate() {
        site.record_census(
            "Rowan",
            &format!("b{i}"),
            1_700_000_000 + i as i64,
            &counted(drops, 40),
            1_700_000_000,
        )
        .unwrap();
    }

    // A fourth, ten times over. Recorded first, exactly as the page does
    // it, so the exclusion of the bundle being read is under test too:
    // included in its own history it would drag the median and mask
    // itself.
    site.record_census(
        "Rowan",
        "big",
        1_700_000_400,
        &counted(11_000, 41),
        1_700_000_400,
    )
    .unwrap();

    let reader = Site::open_pg_in(&scratch.url, &scratch.name).unwrap();
    assert_eq!(
        reader.census_history("Rowan", "drops", "big").unwrap(),
        vec![900, 1_000, 1_100],
        "the bundle being read was part of its own history"
    );
    let Reading::Above { median, times } = reader
        .how_it_reads("Rowan", "big", "drops", 11_000)
        .unwrap()
    else {
        panic!("11,000 against a median of 1,000 is the case this exists for")
    };
    assert_eq!(median, 1_000);
    assert!((times - 11.0).abs() < 0.001, "{times}");

    // The other three answers, on the same connection.
    assert!(matches!(
        reader.how_it_reads("Rowan", "big", "kills", 41).unwrap(),
        Reading::Ordinary { .. }
    ));
    assert_eq!(
        reader.how_it_reads("Rowan", "big", "quests", 12).unwrap(),
        Reading::Appeared,
        "a section that has always been empty and now is not"
    );
    assert!(
        matches!(
            reader
                .how_it_reads("Somebody Else", "big", "drops", 11_000)
                .unwrap(),
            Reading::TooEarly { seen: 0 }
        ),
        "one contributor's history answered for another"
    );

    // The form the page actually calls: one query for the whole
    // history, with the rule applied to what comes back. Asserted to
    // agree with the per-table form, because two ways to ask the same
    // question is two chances to answer it differently.
    let whole = reader.census_by_table("Rowan", "big").unwrap();
    assert_eq!(whole.get("drops").unwrap(), &vec![900, 1_000, 1_100]);
    assert_eq!(
        census::against(whole.get("drops").unwrap(), 11_000),
        reader
            .how_it_reads("Rowan", "big", "drops", 11_000)
            .unwrap(),
        "the page's route and the readable one disagree"
    );
    assert!(
        reader.census_recorded("Rowan", "big").unwrap()
            && !reader.census_recorded("Rowan", "never-sent").unwrap()
    );

    // Idempotent: a bundle counted twice replaces its own row. Its id is
    // the digest of its bytes, so there is only one true answer, and the
    // page records the census every time it renders.
    site.record_census(
        "Rowan",
        "b0",
        1_700_000_000,
        &counted(900, 40),
        1_700_000_999,
    )
    .unwrap();
    assert_eq!(
        reader
            .census_history("Rowan", "drops", "big")
            .unwrap()
            .len(),
        3,
        "recording the same bundle again added a row"
    );
}

/// EQLDB-284: a password change that commits while a sign-in is between
/// verifying the old password and issuing its session must leave no session
/// the old password authorised. The change runs on a second connection, as
/// a second request would, inside the window `sign_in_racing` exposes.
#[test]
fn a_password_change_mid_sign_in_leaves_no_session_from_the_old_password() {
    let scratch = scratch!("signin_race");
    let site = scratch.open();
    let other = scratch.open();
    let (old, new) = ("correct horse battery staple", "a brand new long password");
    let account = site.create_account("Hammackj", old, Role::Admin).unwrap();

    let raced = site
        .sign_in_racing("Hammackj", old, "curl", || {
            other.set_password(&account.id, new).unwrap();
        })
        .unwrap();
    if let SignIn::Ok { token, .. } = raced {
        assert!(
            site.session(&token).unwrap().is_none(),
            "a session authorised by the old password outlived the change"
        );
    }
    assert!(matches!(
        site.sign_in("Hammackj", old, "").unwrap(),
        SignIn::Denied
    ));
    let SignIn::Ok { token, .. } = site.sign_in("Hammackj", new, "").unwrap() else {
        panic!("the new password does not sign in");
    };
    assert!(site.session(&token).unwrap().is_some());

    // And an ordinary sign-in is untouched by the hook being a no-op.
    other.set_password(&account.id, old).unwrap();
    assert!(matches!(
        site.sign_in_racing("Hammackj", old, "", || {}).unwrap(),
        SignIn::Ok { .. }
    ));
}

/// EQLDB-269: correcting a reading's item name moves the reading to the
/// corrected item, both while it waits and after it is live.
#[test]
fn a_reading_corrected_to_another_name_is_filed_under_that_name() {
    use crate::site::content::{Source, State, ITEM};
    use crate::store::key;
    let scratch = scratch!("rekey");
    let mut site = scratch.open();
    let mk = |crop: &str, item: &str| {
        let mut r = crate::reading::Reading {
            crop: crop.into(),
            record: serde_json::json!({"item": item, "classes": ["MNK"]}),
            contributor: "Hammackj".into(),
            ..Default::default()
        };
        r.check().unwrap();
        r
    };
    let live_named = |site: &Site, name: &str| site.live(ITEM, name).unwrap().map(|c| c.id);
    let published = |site: &Site| {
        site.live_of_kind(ITEM)
            .unwrap()
            .into_iter()
            .map(|c| c.key)
            .collect::<Vec<_>>()
    };

    // Pending: A queued as "Wrong Name", B already live as "Correct Name".
    let a = mk("ocr_a.png", "Wrong Name");
    let qa = site
        .put_content(ITEM, a.item(), &a.payload(), State::Review, Source::Ocr, "")
        .unwrap();
    let b = mk("ocr_b.png", "Correct Name");
    let qb = site
        .put_content(ITEM, b.item(), &b.payload(), State::Review, Source::Ocr, "")
        .unwrap();
    site.publish(&qb.id, "editor").unwrap();

    let mut fixed = a.clone();
    fixed.record["item"] = serde_json::json!("Correct Name");
    assert!(site
        .amend_content_as(&qa.id, fixed.subject(), &fixed.payload())
        .unwrap());
    site.publish(&qa.id, "editor").unwrap();
    assert_eq!(
        published(&site),
        vec![key("Correct Name")],
        "one live reading of the corrected item"
    );
    assert_eq!(live_named(&site, "Correct Name"), Some(qa.id.clone()));

    // A later acceptance for the old name does not touch the correction.
    let c = mk("ocr_c.png", "Wrong Name");
    let qc = site
        .put_content(ITEM, c.item(), &c.payload(), State::Review, Source::Ocr, "")
        .unwrap();
    site.publish(&qc.id, "editor").unwrap();
    assert_eq!(live_named(&site, "Correct Name"), Some(qa.id.clone()));

    // Published: C, live as "Wrong Name", corrected to "Other Name". The
    // correction is a new row under the new name, and C comes down with it.
    let mut moved = c.clone();
    moved.record["item"] = serde_json::json!("Other Name");
    let qm = site
        .put_content(
            ITEM,
            moved.subject(),
            &moved.payload(),
            State::Review,
            Source::Ocr,
            "",
        )
        .unwrap();
    assert_eq!(qm.key, key("Other Name"));
    site.publish_retiring(&qm.id, "editor", Some(&qc.id))
        .unwrap();
    assert_eq!(
        live_named(&site, "Wrong Name"),
        None,
        "the old identity is still live"
    );
    assert_eq!(live_named(&site, "Other Name"), Some(qm.id.clone()));
    let mut keys = published(&site);
    keys.sort();
    assert_eq!(keys, vec![key("Correct Name"), key("Other Name")]);
}

/// A reading is amended only by the contributor it was filed under, and
/// only while undecided, both enforced by the UPDATE (EQLDB-293).
#[test]
fn only_the_sender_amends_a_pending_reading() {
    use crate::site::content::{Source, State, ITEM};
    let scratch = scratch!("reading-owner");
    let site = scratch.open();
    let mut r = crate::reading::Reading {
        crop: "ocr_000001_0.png".into(),
        record: serde_json::json!({"item": "Rusty Dagger", "classes": ["WAR"]}),
        contributor: "Hammackj".into(),
        ..Default::default()
    };
    r.check().unwrap();
    let held = site
        .put_content(ITEM, r.item(), &r.payload(), State::Review, Source::Ocr, "")
        .unwrap();

    let mut theirs = r.clone();
    theirs.contributor = "Rowan".into();
    theirs.record["item"] = serde_json::json!("Rusty Dagger of Rowan");
    assert!(
        !site
            .amend_reading_for(&held.id, "Rowan", &r.payload(), &theirs.payload())
            .unwrap(),
        "another contributor rewrote somebody else's pending reading"
    );
    let seen = r.payload();
    r.icon = Some(512);
    assert!(site
        .amend_reading_for(&held.id, "Hammackj", &seen, &r.payload())
        .unwrap());
    let now = site.reading_for_crop("ocr_000001_0.png").unwrap().unwrap();
    let back = crate::reading::Reading::from_payload(&now.payload).unwrap();
    assert_eq!((back.item(), back.icon), ("Rusty Dagger", Some(512)));

    site.reject(&held.id, "editor", "blurry").unwrap();
    assert!(
        !site
            .amend_reading_for(&held.id, "Hammackj", &r.payload(), &r.payload())
            .unwrap(),
        "a rejected reading was rewritten under its verdict"
    );
}

/// An amendment does not undo an editor's correction made after the sender
/// read the reading (EQLDB-304): a full amendment built on the old copy is
/// refused, and an icon amendment changes the icon fields and nothing else.
#[test]
fn an_amendment_keeps_a_review_edit_made_meanwhile() {
    use crate::site::content::{Source, State, ITEM};
    let scratch = scratch!("reading-revision");
    let site = scratch.open();
    let mut r = crate::reading::Reading {
        crop: "ocr_000002_0.png".into(),
        record: serde_json::json!({"item": "Rusty Dagger", "classes": ["WAR"]}),
        contributor: "Hammackj".into(),
        icon: Some(100),
        icon_score: 0.9,
        ..Default::default()
    };
    r.check().unwrap();
    let held = site
        .put_content(ITEM, r.item(), &r.payload(), State::Review, Source::Ocr, "")
        .unwrap();
    let seen = r.payload();

    // An editor fixes the class list.
    let mut edited = r.clone();
    edited.record["classes"] = serde_json::json!(["WAR", "PAL"]);
    site.amend_reading_for(&held.id, "Hammackj", &seen, &edited.payload())
        .unwrap();
    let classes = |site: &crate::site::Site| {
        let now = site.reading_for_crop("ocr_000002_0.png").unwrap().unwrap();
        crate::reading::Reading::from_payload(&now.payload).unwrap()
    };

    // The sender, still holding the old copy, sends a whole new reading.
    let mut stale = r.clone();
    stale.record["item"] = serde_json::json!("Rusty Dagger of Old");
    assert!(
        !site
            .amend_reading_for(&held.id, "Hammackj", &seen, &stale.payload())
            .unwrap(),
        "a reading built on a stale copy replaced the editor's correction"
    );

    // And an icon from the old copy: only the icon fields move, and a score
    // the new reading leaves out is not kept from the old icon.
    let mut icon = r.clone();
    icon.icon = Some(512);
    icon.icon_score = 0.0;
    assert!(site
        .amend_reading_icon_for(&held.id, "Hammackj", &icon.payload())
        .unwrap());
    let back = classes(&site);
    assert_eq!(back.icon, Some(512));
    assert_eq!(back.icon_score, 0.0, "the old icon's score stayed");
    assert_eq!(back.record["classes"], serde_json::json!(["WAR", "PAL"]));
}

/// EQLDB-303: a password change proved with the old password does not
/// overwrite an administrator's reset that lands between the proof and the
/// write, and proving the password issues no session.
#[test]
fn a_password_change_does_not_overwrite_a_reset_made_meanwhile() {
    let scratch = scratch!("change_race");
    let site = scratch.open();
    let other = scratch.open();
    let (old, mine, reset) = (
        "correct horse battery staple",
        "the owner's new long password",
        "the administrator's reset password",
    );
    let account = site.create_account("Hammackj", old, Role::Admin).unwrap();
    let sessions = |site: &crate::site::Site| site.sessions_for(&account.id).unwrap().len();

    let changed = site
        .change_password_racing(&account.id, old, mine, || {
            other.set_password(&account.id, reset).unwrap();
        })
        .unwrap();
    assert!(!changed, "the change reported success over the reset");
    assert!(
        matches!(
            site.sign_in("Hammackj", reset, "").unwrap(),
            SignIn::Ok { .. }
        ),
        "the reset was overwritten"
    );
    assert!(matches!(
        site.sign_in("Hammackj", mine, "").unwrap(),
        SignIn::Denied
    ));

    // Uncontested, it changes the password, ends every session, and the
    // proof itself left none behind.
    assert_eq!(sessions(&site), 1);
    assert!(site.change_password(&account.id, reset, mine).unwrap());
    assert_eq!(sessions(&site), 0);
    assert!(!site.change_password(&account.id, "wrong", reset).unwrap());
    assert!(site
        .change_password(&account.id, mine, "too short")
        .is_err());
    assert_eq!(sessions(&site), 0, "checking a password issued a session");
}

/// EQLDB-299: the worker claims each bundle's verdict right before ingesting
/// it. A rejection made after the run began but before the claim stops the
/// ingest; one made during the ingest waits for it to end.
#[test]
fn a_rejection_reaches_the_worker_before_or_after_the_ingest_never_beside_it() {
    let scratch = scratch!("bundle_claim");
    let site = scratch.open();
    let editor = scratch.open();
    let accept = |s: &crate::site::Site, id: &str| {
        s.decide_bundle("Rowan", id, decisions::ACCEPTED, "", "editor-1", 1)
            .unwrap()
    };
    let reject = |s: &crate::site::Site, id: &str| {
        s.decide_bundle(
            "Rowan",
            id,
            decisions::REJECTED,
            "wrong server",
            "editor-1",
            2,
        )
        .unwrap()
    };

    // Accepted when the run read the list, rejected before its turn.
    accept(&site, "early");
    reject(&editor, "early");
    assert!(site.claim_bundle("Rowan", "early").unwrap().is_none());
    assert!(site
        .claim_bundle("Rowan", "never-decided")
        .unwrap()
        .is_none());

    // Rejected while the ingest runs: the editor waits for the claim.
    accept(&site, "during");
    let claim = site
        .claim_bundle("Rowan", "during")
        .unwrap()
        .expect("accepted");
    let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = finished.clone();
    let t = std::thread::spawn(move || {
        reject(&editor, "during");
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        editor
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(
        !finished.load(std::sync::atomic::Ordering::SeqCst),
        "the rejection committed while the bundle was being ingested"
    );
    drop(claim);
    let editor = t.join().unwrap();
    assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
    let now = editor.bundle_decision("Rowan", "during").unwrap().unwrap();
    assert!(!now.accepted(), "the rejection was lost");
    assert!(site.claim_bundle("Rowan", "during").unwrap().is_none());
}
