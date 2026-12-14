use super::*;

fn site() -> Site {
    Site::scratch().expect("a site store in memory")
}

fn admin(s: &Site) -> Account {
    s.create_account("Hammackj", "correct horse battery staple", Role::Admin)
        .expect("an account")
}

fn count_accounts(s: &Site) -> i64 {
    s.conn
        .query_row("SELECT COUNT(*) FROM accounts", &[], |r| r.get::<_, i64>(0))
        .unwrap()
}

fn count_sessions(s: &Site) -> i64 {
    s.conn
        .query_row("SELECT COUNT(*) FROM sessions", &[], |r| r.get::<_, i64>(0))
        .unwrap()
}

fn has_session(s: &Site, digest: &str) -> bool {
    s.conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE digest = $1",
            &params![digest],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        > 0
}

/// A password stored by an older argon2 still lets its owner in.
///
/// Hashed by argon2 0.5.3 on 12 Nov 2026 and pasted here, because that is
/// what every account on production holds. Hashing and verifying in the
/// same test only proves the current version agrees with itself; a bump
/// that changed how a PHC string is parsed or checked would lock every
/// existing account out while that stayed green (EQLDB-256).
#[test]
fn a_password_hashed_by_an_older_argon2_still_verifies() {
    const STORED: &str = "$argon2id$v=19$m=19456,t=2,p=1$EMjyU+TkHY/2Z5kWAM7hog$\
                              AbyQZtVzyc94iP+m4mYw2vOYPTJZ9fYPqm7sQQE4doU";
    assert!(verify_password("correct horse battery staple", STORED));
    assert!(!verify_password("correct horse battery stapler", STORED));
}

#[test]
fn the_dummy_hash_is_a_real_hash() {
    // The reason this test exists: DUMMY_HASH is a constant somebody
    // typed, and `verify_password` returns false for a string it cannot
    // parse. If it were malformed, the unknown-username path would
    // return in microseconds while a real username spent ~100ms in
    // Argon2 -- and every one of the tests below would still pass. The
    // defence would be a comment.
    use argon2::password_hash::phc::PasswordHash;
    assert!(
        PasswordHash::new(DUMMY_HASH).is_ok(),
        "DUMMY_HASH does not parse as a PHC string, so the unknown-user \
             path skips hashing and leaks which usernames exist by timing"
    );
    assert!(!verify_password("anything at all", DUMMY_HASH));
}

#[test]
fn an_unknown_username_costs_what_a_wrong_password_costs() {
    // The property the dummy hash exists for, measured rather than
    // asserted from the code's shape. Argon2 at these parameters is
    // ~50-150ms; the failure this catches is one path taking under a
    // millisecond, so the bar is deliberately loose -- a factor of ten,
    // not a percentage. A tight bound here would be a flaky test on a
    // loaded machine, and would be measuring the machine.
    let s = site();
    admin(&s);

    let t0 = std::time::Instant::now();
    assert!(matches!(
        s.sign_in("nobody at all", "wrong password here", ""),
        Ok(SignIn::Denied)
    ));
    let unknown = t0.elapsed();

    let t1 = std::time::Instant::now();
    assert!(matches!(
        s.sign_in("Hammackj", "wrong password here", ""),
        Ok(SignIn::Denied)
    ));
    let wrong = t1.elapsed();

    let ratio = unknown.as_secs_f64().max(1e-9) / wrong.as_secs_f64().max(1e-9);
    assert!(
        (0.1..=10.0).contains(&ratio),
        "an unknown username took {unknown:?} and a wrong password took {wrong:?} \
             -- a {ratio:.1}x difference is a username oracle"
    );
}

/// A credential of exactly the maximum length still works.
///
/// This is the half of the bound that is easy to get wrong and hard to
/// notice: a verify-side limit even one byte below the create-side limit
/// accepts a password and then refuses to let its owner in for ever
/// after, and it looks exactly like a forgotten password. So the
/// boundary is tested from the inside, not only from the outside.
#[test]
fn a_credential_at_exactly_the_maximum_is_accepted_and_still_signs_in() {
    let s = site();
    let name = "N".repeat(MAX_USERNAME);
    let password = "p".repeat(MAX_PASSWORD);
    assert_eq!(name.len(), MAX_USERNAME);
    assert_eq!(password.len(), MAX_PASSWORD);

    s.create_account(&name, &password, Role::Editor)
        .expect("a name and password at exactly the limit are within it");
    assert!(
        matches!(s.sign_in(&name, &password, ""), Ok(SignIn::Ok { .. })),
        "sign_in refused a credential that create_account had just \
             accepted, so the two limits disagree and this account can \
             never be used"
    );
}

/// One byte past either limit is refused where it is created.
#[test]
fn a_credential_past_the_maximum_is_refused_when_it_is_made() {
    let s = site();
    assert!(check_password(&"p".repeat(MAX_PASSWORD)).is_ok());
    assert!(check_password(&"p".repeat(MAX_PASSWORD + 1)).is_err());
    assert!(check_display_name(&"N".repeat(MAX_USERNAME)).is_ok());
    assert!(check_display_name(&"N".repeat(MAX_USERNAME + 1)).is_err());
    assert!(
        check_display_name("   ").is_err(),
        "a name of spaces is no name"
    );

    assert!(
        s.create_account(
            &"N".repeat(MAX_USERNAME + 1),
            "a long enough password",
            Role::Editor
        )
        .is_err(),
        "create_account took a name sign_in will refuse to look up"
    );
}

/// And one byte past either limit is a denial at the login, not an error.
///
/// A refusal has to look like every other refusal. An `Err` here would
/// reach `do_login` as a 500 rather than a 401, which tells a stranger
/// that this particular input was special -- and answers a different
/// status to the fail2ban jail that counts refusals.
#[test]
fn an_oversized_credential_is_denied_like_any_other() {
    let s = site();
    admin(&s);
    let right = "correct horse battery staple";

    // The right password, with a username too long to be anybody's.
    assert!(matches!(
        s.sign_in(&"N".repeat(MAX_USERNAME + 1), right, ""),
        Ok(SignIn::Denied)
    ));
    // The right username, with a password too long to have been stored.
    assert!(matches!(
        s.sign_in("Hammackj", &"p".repeat(MAX_PASSWORD + 1), ""),
        Ok(SignIn::Denied)
    ));
    // And the account still works, so nothing was locked out on the way.
    assert!(matches!(
        s.sign_in("Hammackj", right, ""),
        Ok(SignIn::Ok { .. })
    ));
}

/// The limit is applied *before* the expensive work, not after it.
///
/// The point of the bound is that an unauthenticated caller cannot spend
/// the server's CPU. A check placed after `key`, the lookup and Argon2
/// would satisfy every assertion above and none of the purpose, so this
/// measures instead of reading the code: Argon2 at these parameters is
/// ~50-150ms, and a refusal that does no work is microseconds. The bar
/// is a factor of ten, loose for the same reason the timing test above
/// is loose -- a tighter one would measure the machine.
#[test]
fn an_oversized_password_is_refused_without_paying_for_argon2() {
    let s = site();
    admin(&s);

    let t0 = std::time::Instant::now();
    assert!(matches!(
        s.sign_in("Hammackj", "not the password", ""),
        Ok(SignIn::Denied)
    ));
    let hashed = t0.elapsed();

    let huge = "p".repeat(MAX_PASSWORD * 16);
    let t1 = std::time::Instant::now();
    assert!(matches!(
        s.sign_in("Hammackj", &huge, ""),
        Ok(SignIn::Denied)
    ));
    let refused = t1.elapsed();

    assert!(
        refused * 10 < hashed,
        "an oversized password took {refused:?} against {hashed:?} for a real \
             verify -- the length check is not in front of the hashing, so a \
             stranger can still spend 19 MiB and two passes per request"
    );
}

/// A session that has just been used is not written again.
///
/// The throttle is the whole reason this is safe to put on a request
/// path. Without it, reading a page becomes a write to the database for
/// no reason but to record that a page was read -- on every request, for
/// every signed-in reader.
#[test]
fn a_fresh_session_is_not_written_on_every_request() {
    let s = site();
    let account = admin(&s);
    let (_, session) = s.issue_session(account, "curl").expect("a session");

    assert!(
        !session.stale(),
        "a session issued a moment ago is not stale"
    );
    assert!(
        !s.note_session_use(&session).unwrap(),
        "a session used seconds after it was issued was written anyway, so \
             every page load is an UPDATE"
    );
}

/// And one that has not been used for a while is.
///
/// The account page exists to answer "which of these sessions is not
/// me". It cannot, if every row says it was last seen at the instant it
/// was issued -- which is what the site did, because `touch_session` had
/// no caller outside these tests.
#[test]
fn a_stale_session_is_written_and_the_account_page_can_see_it() {
    let s = site();
    let account = admin(&s);
    let id = account.id.clone();
    let (_, session) = s.issue_session(account, "Firefox").expect("a session");

    // Push `last_seen` back past the threshold, which is the one thing
    // a test cannot do by waiting.
    let long_ago = session.last_seen - TOUCH_AFTER - 1;
    s.conn
        .execute(
            "UPDATE sessions SET last_seen = $1 WHERE digest = $2",
            &params![long_ago, session.digest.clone()],
        )
        .unwrap();
    let stale = Session {
        last_seen: long_ago,
        ..session
    };

    assert!(stale.stale());
    assert!(
        s.note_session_use(&stale).unwrap(),
        "a stale session was not written"
    );

    let listed = s.sessions_for(&id).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        listed[0].2 > long_ago,
        "the account page still shows {long_ago}, so the list cannot tell one \
             session from another"
    );
}

/// Issuing a session clears the ones that have expired.
///
/// Housekeeping placed where the rows are made rather than on a timer:
/// nothing else inserts into this table, so a row cannot arrive except
/// alongside a sweep, and the table is bounded by the number of live
/// sessions rather than by uptime.
#[test]
fn signing_in_clears_the_sessions_that_have_expired() {
    let s = site();
    let account = admin(&s);
    let id = account.id.clone();
    let (_, dead) = s.issue_session(account.clone(), "old").expect("a session");

    // Expire it in place.
    s.conn
        .execute(
            "UPDATE sessions SET expires = $1 WHERE digest = $2",
            &params![1_i64, dead.digest.clone()],
        )
        .unwrap();
    assert_eq!(count_sessions(&s), 1, "the expired row is still on disk");
    assert!(
        has_session(&s, &dead.digest),
        "the row is there to be swept, or this proves nothing"
    );

    // A second sign-in takes it away.
    let (_, live) = s.issue_session(account, "new").expect("a session");
    assert_eq!(
        count_sessions(&s),
        1,
        "the expired row survived a sign-in, so the table grows with uptime"
    );
    assert!(
        has_session(&s, &live.digest),
        "the sweep took the new session instead"
    );
    assert!(
        !has_session(&s, &dead.digest),
        "the expired row is still there"
    );

    // And an expired session was never listed as live in the first place.
    assert_eq!(
        s.sessions_for(&id).unwrap().len(),
        1,
        "an expired session was listed as live"
    );
}

/// Make the next write to `table` fail, the way a database does.
///
/// The failures this card is about -- a connection dropped between two
/// statements, a disk that filled -- cannot be produced from a test, and
/// a hook in the production code to fake one would be a hook in the
/// production code. A trigger is the database itself refusing a
/// statement, which is the same thing arriving through the same path,
/// and it needs nothing added to `Site` to be observable.
fn refuse(s: &Site, when: &str, table: &str) {
    s.conn
        .execute_batch(&format!(
            "CREATE FUNCTION refuse_{table}_{when}() RETURNS trigger
                   LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$;
                 CREATE TRIGGER refuse_{table}_{when} BEFORE {when} ON {table}
                   FOR EACH ROW EXECUTE FUNCTION refuse_{table}_{when}();"
        ))
        .expect("installing the trigger");
}

/// An account whose password could not be written is not an account.
///
/// Apart, the two inserts left a window where the `accounts` row had
/// committed and the `credentials` row had not: a row nobody can sign in
/// to, that nothing on the site reports as broken, and that holds the
/// name against a second attempt.
#[test]
fn an_account_whose_credential_fails_leaves_no_account_behind() {
    let s = site();
    refuse(&s, "INSERT", "credentials");

    let made = s.create_account("Hammackj", "correct horse battery staple", Role::Admin);
    assert!(
        made.is_err(),
        "the injected failure did not reach create_account"
    );

    assert!(
        s.account_by_name("Hammackj").unwrap().is_none(),
        "an accounts row survived a failed create, so the name is taken by an \
             account that cannot be signed in to and nothing will ever say so"
    );
    assert_eq!(count_accounts(&s), 0, "a half-made account is on disk");
}

/// A password change that could not end the sessions did not change the
/// password either.
///
/// This is the invariant worth the transaction. Apart, and in the order
/// they were written, the failure is the worst one available: the new
/// password is durable and the sessions opened with the old one are
/// still live. Somebody changing a stolen password is told it worked,
/// and the thief stays signed in.
#[test]
fn a_password_change_that_cannot_revoke_does_not_change_the_password() {
    let s = site();
    let account = admin(&s);
    let id = account.id.clone();
    let old = "correct horse battery staple";
    let SignIn::Ok { token, .. } = s.sign_in("Hammackj", old, "curl").unwrap() else {
        panic!("the fixture cannot sign in");
    };

    refuse(&s, "DELETE", "sessions");
    assert!(
        s.set_password(&id, "a brand new long password").is_err(),
        "the injected failure did not reach set_password"
    );

    // The new password must not work...
    assert!(
        matches!(
            s.sign_in("Hammackj", "a brand new long password", ""),
            Ok(SignIn::Denied)
        ),
        "the new password is live while the old sessions are too, which is the \
            exact state this transaction exists to prevent"
    );
    // ...the old one must still be the password...
    assert!(matches!(
        s.sign_in("Hammackj", old, ""),
        Ok(SignIn::Ok { .. })
    ));
    // ...and the session that should have been revoked is still the old
    // password's, which is consistent rather than dangerous.
    assert!(s.session(&token).unwrap().is_some());
}

/// And a disable that could not revoke did not half-disable the account.
#[test]
fn a_disable_that_cannot_revoke_leaves_the_account_enabled() {
    let s = site();
    let account = admin(&s);
    let id = account.id.clone();
    s.sign_in("Hammackj", "correct horse battery staple", "curl")
        .unwrap();

    refuse(&s, "DELETE", "sessions");
    assert!(
        s.disable_account(&id).is_err(),
        "the injected failure did not reach it"
    );

    let back = s.account(&id).unwrap().expect("the account");
    assert!(
        back.enabled(),
        "the account is marked disabled and its sessions were not ended, so the \
             two halves of one decision disagree on disk"
    );
}

#[test]
fn a_wrong_password_is_refused_and_a_right_one_is_not() {
    let s = site();
    admin(&s);
    assert!(matches!(
        s.sign_in("Hammackj", "not the password", ""),
        Ok(SignIn::Denied)
    ));
    assert!(matches!(
        s.sign_in("Hammackj", "correct horse battery staple", "curl"),
        Ok(SignIn::Ok { .. })
    ));
}

#[test]
fn a_login_folds_case_the_way_every_other_key_on_this_site_does() {
    let s = site();
    admin(&s);
    // Signing in under a different capitalisation is the same account...
    assert!(matches!(
        s.sign_in("hammackj", "correct horse battery staple", ""),
        Ok(SignIn::Ok { .. })
    ));
    // ...and a second account cannot be created that differs only by one.
    let again = s.create_account("HAMMACKJ", "another long enough password", Role::Editor);
    assert!(
        again.is_err(),
        "two accounts differing only by capitals were allowed"
    );
}

#[test]
fn the_session_token_is_not_in_the_database() {
    let s = site();
    admin(&s);
    let SignIn::Ok { token, .. } = s
        .sign_in("Hammackj", "correct horse battery staple", "")
        .expect("sign in")
    else {
        panic!("denied");
    };
    // Every text column of every row, searched for the token itself.
    // Storing it would still pass every other test in this file, because
    // every other test looks the token up and finds it.
    let mut st = s
        .conn
        .prepare("SELECT digest, user_agent FROM sessions")
        .unwrap();
    let rows: Vec<(String, String)> = st
        .query_map(&[], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    for (a, b) in &rows {
        assert_ne!(a, &token, "the session token itself is stored");
        assert_ne!(b, &token);
    }
    assert_eq!(rows[0].0, session_digest(&token));
    // And the password is not in `credentials` either.
    let secret = s.credential(PASSWORD, "hammackj").unwrap().unwrap().1;
    assert!(!secret.contains("correct horse battery staple"));
    assert!(secret.starts_with("$argon2id$"));
}

#[test]
fn an_expired_session_is_not_honoured() {
    let s = site();
    let account = admin(&s);
    let (token, _) = s.issue_session(account, "").expect("a session");
    assert!(s.session(&token).unwrap().is_some());

    // Reach past the API to age it, which is the only way to test an
    // expiry without waiting a fortnight.
    s.conn
        .execute(
            "UPDATE sessions SET expires = $1 WHERE digest = $2",
            &params![now() - 1, session_digest(&token)],
        )
        .unwrap();
    assert!(
        s.session(&token).unwrap().is_none(),
        "a session one second past its expiry was still honoured"
    );
}

#[test]
fn disabling_an_account_ends_its_sessions_and_its_logins() {
    let s = site();
    let account = admin(&s);
    let (token, _) = s.issue_session(account.clone(), "").expect("a session");
    assert!(s.session(&token).unwrap().is_some());

    s.disable_account(&account.id).unwrap();

    assert!(
        s.session(&token).unwrap().is_none(),
        "a disabled account kept a live session"
    );
    assert!(
        matches!(
            s.sign_in("Hammackj", "correct horse battery staple", ""),
            Ok(SignIn::Denied)
        ),
        "a disabled account could still sign in"
    );
    assert!(!s.account(&account.id).unwrap().unwrap().enabled());
}

#[test]
fn changing_a_password_ends_every_session_it_had() {
    let s = site();
    let account = admin(&s);
    let (token, _) = s.issue_session(account.clone(), "").unwrap();
    s.set_password(&account.id, "a completely different password")
        .unwrap();
    assert!(
        s.session(&token).unwrap().is_none(),
        "the old cookie still worked after the password changed"
    );
    assert!(matches!(
        s.sign_in("Hammackj", "a completely different password", ""),
        Ok(SignIn::Ok { .. })
    ));
    assert!(matches!(
        s.sign_in("Hammackj", "correct horse battery staple", ""),
        Ok(SignIn::Denied)
    ));
}

#[test]
fn a_role_this_code_does_not_know_is_not_let_in() {
    // The direction of the failure is the point. A row saying 'editorr'
    // must not round up to Editor, and must not round up to Contributor
    // either.
    assert_eq!(Role::parse("editorr"), Role::Anonymous);
    assert_eq!(Role::parse(""), Role::Anonymous);
    assert_eq!(Role::parse("ADMIN"), Role::Admin);
    assert!(Role::Admin > Role::Editor);
    assert!(Role::Editor > Role::Contributor);
    assert!(Role::Contributor > Role::Anonymous);

    let s = site();
    let account = admin(&s);
    s.conn
        .execute(
            "UPDATE accounts SET role = 'wizard' WHERE id = $1",
            &params![&account.id],
        )
        .unwrap();
    let (token, _) = s
        .issue_session(s.account(&account.id).unwrap().unwrap(), "")
        .unwrap();
    assert_eq!(
        s.session(&token).unwrap().unwrap().account.role,
        Role::Anonymous
    );
}

#[test]
fn an_account_cannot_be_given_the_anonymous_role() {
    let s = site();
    let account = admin(&s);
    assert!(s
        .create_account("Nobody", "a long enough password", Role::Anonymous)
        .is_err());
    assert!(s.set_role(&account.id, Role::Anonymous).is_err());
    assert_eq!(s.account(&account.id).unwrap().unwrap().role, Role::Admin);
}

#[test]
fn a_short_password_is_refused_before_it_is_hashed() {
    let s = site();
    assert!(s
        .create_account("Shorty", "hunter2", Role::Contributor)
        .is_err());
    assert!(
        s.account_by_name("Shorty").unwrap().is_none(),
        "a rejected account was created"
    );
    assert!(check_password(&"x".repeat(MIN_PASSWORD)).is_ok());
    assert!(check_password(&"x".repeat(MIN_PASSWORD - 1)).is_err());
    assert!(check_password(&"x".repeat(4096)).is_err());
}

#[test]
fn the_same_password_hashes_differently_every_time() {
    // Which is to say the salt is per-hash and not a constant somebody
    // pasted. Two accounts with one password must not share a row value.
    let a = hash_password("correct horse battery staple").unwrap();
    let b = hash_password("correct horse battery staple").unwrap();
    assert_ne!(
        a, b,
        "two hashes of one password are identical -- the salt is fixed"
    );
    assert!(verify_password("correct horse battery staple", &a));
    assert!(verify_password("correct horse battery staple", &b));
    assert!(!verify_password("correct horse battery stapl", &a));
}

#[test]
fn a_malformed_hash_does_not_let_anybody_in() {
    for junk in [
        "",
        "x",
        "$argon2id$",
        "$argon2id$v=19$m=1,t=1,p=1$YQ$",
        "plaintext",
    ] {
        assert!(
            !verify_password("", junk),
            "{junk:?} accepted an empty password"
        );
        assert!(
            !verify_password("anything", junk),
            "{junk:?} accepted a password"
        );
    }
}

#[test]
fn migrating_twice_changes_nothing() {
    let s = site();
    admin(&s);
    assert_eq!(s.schema_version().unwrap(), STEPS);
    s.migrate().unwrap();
    s.migrate().unwrap();
    assert_eq!(s.schema_version().unwrap(), STEPS);
    assert_eq!(
        s.accounts().unwrap().len(),
        1,
        "a second migration lost an account"
    );
}

#[test]
fn signing_out_ends_that_session_and_not_the_others() {
    let s = site();
    let account = admin(&s);
    let (a, _) = s.issue_session(account.clone(), "one").unwrap();
    let (b, _) = s.issue_session(account.clone(), "two").unwrap();
    assert_eq!(s.sessions_for(&account.id).unwrap().len(), 2);
    s.end_session(&a).unwrap();
    assert!(s.session(&a).unwrap().is_none());
    assert!(
        s.session(&b).unwrap().is_some(),
        "signing out ended somebody else's session"
    );
    assert_eq!(s.sessions_for(&account.id).unwrap().len(), 1);
}

#[test]
fn the_sweep_removes_only_what_is_already_refused() {
    let s = site();
    let account = admin(&s);
    let (live, _) = s.issue_session(account.clone(), "").unwrap();
    let (dead, _) = s.issue_session(account.clone(), "").unwrap();
    s.conn
        .execute(
            "UPDATE sessions SET expires = $1 WHERE digest = $2",
            &params![now() - 1, session_digest(&dead)],
        )
        .unwrap();
    assert_eq!(s.sweep_sessions().unwrap(), 1);
    assert!(
        s.session(&live).unwrap().is_some(),
        "the sweep took a live session"
    );
    assert!(s.session(&dead).unwrap().is_none());
}

#[test]
fn two_accounts_cannot_share_a_login() {
    let s = site();
    admin(&s);
    let dup = s.create_account("Hammackj", "a different long password", Role::Contributor);
    assert!(dup.is_err());
    assert_eq!(s.accounts().unwrap().len(), 1);
}

// -----------------------------------------------------------------------
// The item review queue
// -----------------------------------------------------------------------

/// A reading in the shape `POST /api/readings` stores.
///
/// `check()` is called here for the same reason the endpoint calls it:
/// it is what fills in `original`, and a helper that skipped it would
/// build rows no endpoint can produce and test them instead.
fn reading(crop: &str, item: &str) -> serde_json::Value {
    let mut r = crate::reading::Reading {
        crop: crop.into(),
        record: serde_json::json!({"item": item, "classes": ["MNK"]}),
        fields: serde_json::json!({"item": {"score": 0.85, "raw": "Chensfa"}}),
        needs_review: vec!["item".into()],
        contributor: "Hammackj".into(),
        ..Default::default()
    };
    r.check()
        .expect("a reading the endpoint would have accepted");
    r.payload()
}

fn queued(site: &Site, crop: &str, item: &str) -> content::Content {
    site.put_content(
        content::ITEM,
        item,
        &reading(crop, item),
        content::State::Review,
        content::Source::Ocr,
        "",
    )
    .unwrap()
}

#[test]
fn a_reading_is_found_by_the_crop_it_was_read_off() {
    let site = site();
    let a = queued(&site, "ocr_004088_0.png", "Cherista's Fangs");
    queued(&site, "ocr_004089_0.png", "Abalone Gorget");
    assert_eq!(
        site.reading_for_crop("ocr_004088_0.png")
            .unwrap()
            .map(|c| c.id),
        Some(a.id)
    );
    assert!(site.reading_for_crop("ocr_009999_0.png").unwrap().is_none());
}

/// A journal window does not join the item review queue.
///
/// Both come off the same workstation on the same token through the same
/// endpoint, and the only thing separating them is which kind the handler
/// files them under. Filed as an item, a task would appear at `/reviews`
/// as a window with no item on it, be checked against an item page that
/// does not exist, and have its verdict pulled back into the item
/// pipeline by `ocr/verdicts.py`.
#[test]
fn a_task_reading_waits_somewhere_else_than_the_item_queue() {
    let site = site();
    queued(&site, "ocr_004088_0.png", "Cherista's Fangs");
    let mut r = crate::reading::Reading {
        crop: "quest_004413_0_obj.png".into(),
        record: serde_json::json!({
            "task": "Curse of the Forest",
            "steps": [{"text": "Find the scroll", "score": 0.99}]
        }),
        contributor: "Hammackj".into(),
        ..Default::default()
    };
    r.check()
        .expect("a task reading the endpoint would have accepted");
    site.put_content(
        content::TASK,
        r.task(),
        &r.payload(),
        content::State::Review,
        content::Source::Ocr,
        "",
    )
    .unwrap();

    let items = site.queue(Some(content::ITEM)).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].key, "cherista's fangs");

    let tasks = site.queue(Some(content::TASK)).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].key, "curse of the forest");

    // And the endpoint still refuses a second push of either crop, which
    // is one lookup across both kinds.
    assert!(site
        .reading_for_crop("quest_004413_0_obj.png")
        .unwrap()
        .is_some());
}

/// The underscore in every crop name is a `LIKE` wildcard, and without
/// `ESCAPE` this test is the one that catches it: `ocr_004088_0.png`
/// would match `ocrX004088X0.png` and the queue would report a window it
/// does not hold.
#[test]
fn a_wildcard_in_a_crop_name_does_not_match_a_different_crop() {
    let site = site();
    queued(&site, "ocrX004088X0.png", "Something Else");
    assert!(
        site.reading_for_crop("ocr_004088_0.png").unwrap().is_none(),
        "an underscore was treated as a wildcard"
    );
}

/// The name appearing somewhere else in the payload is not the crop.
/// The `LIKE` narrows and the parse decides, and this is the difference.
#[test]
fn a_crop_name_mentioned_in_a_note_is_not_a_reading_of_it() {
    let site = site();
    let mut r = crate::reading::Reading {
        crop: "ocr_000001_0.png".into(),
        record: serde_json::json!({"item": "Ale"}),
        ..Default::default()
    };
    r.record["note"] = serde_json::json!("a re-read of ocr_004088_0.png");
    r.check().unwrap();
    site.put_content(
        content::ITEM,
        "Ale",
        &r.payload(),
        content::State::Review,
        content::Source::Ocr,
        "",
    )
    .unwrap();
    assert!(site.reading_for_crop("ocr_004088_0.png").unwrap().is_none());
}

#[test]
fn every_crop_the_queue_holds_comes_back_with_its_state() {
    let site = site();
    let a = queued(&site, "one.png", "Ale");
    queued(&site, "two.png", "Bread");
    site.reject(&a.id, "editor", "misread").unwrap();
    let mut held = site.ocr_crops().unwrap();
    held.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(held.len(), 2);
    assert_eq!(held[0].0, "one.png");
    assert_eq!(held[0].2, content::State::Rejected);
    assert_eq!(held[1].0, "two.png");
    assert_eq!(held[1].2, content::State::Review);
}

#[test]
fn an_amendment_replaces_the_payload_without_minting_a_version() {
    let site = site();
    let c = queued(&site, "one.png", "Ale");
    let mut r = crate::reading::Reading::from_payload(&c.payload).unwrap();
    r.record["item"] = serde_json::json!("Ale of Kaladim");
    r.edited = vec!["item".into()];
    assert!(site.amend_content(&c.id, &r.payload()).unwrap());

    let back = site.content(&c.id).unwrap().unwrap();
    let read = crate::reading::Reading::from_payload(&back.payload).unwrap();
    assert_eq!(read.item(), "Ale of Kaladim");
    assert_eq!(read.edited, vec!["item".to_string()]);
    // The parser's answer survives the correction, which is what makes
    // the correction reviewable at all.
    assert_eq!(read.original.unwrap()["item"], serde_json::json!("Ale"));
    assert_eq!(site.versions(content::ITEM, "Ale").unwrap().len(), 1);
}

/// Editing what the site is already serving is not an amendment.
#[test]
fn a_published_reading_cannot_be_amended_underneath_the_site() {
    let mut site = site();
    let c = queued(&site, "one.png", "Ale");
    site.publish(&c.id, "editor").unwrap();
    assert!(
        !site
            .amend_content(&c.id, &serde_json::json!({"crop": "one.png"}))
            .unwrap(),
        "a published row was rewritten in place"
    );
    let back = site.content(&c.id).unwrap().unwrap();
    assert_eq!(
        crate::reading::Reading::from_payload(&back.payload)
            .unwrap()
            .item(),
        "Ale"
    );
}

/// What the workstation pulls back, and the paging it pulls it with.
#[test]
fn verdicts_come_back_in_the_order_they_were_decided() {
    let mut site = site();
    let a = queued(&site, "one.png", "Ale");
    let b = queued(&site, "two.png", "Bread");
    let c = queued(&site, "three.png", "Cheese");
    site.publish(&a.id, "editor").unwrap();
    site.reject(&b.id, "editor", "the name is wrong").unwrap();
    // `c` is still waiting, so it is not a verdict.
    let all = site.decided_since(content::ITEM, 0, 100).unwrap();
    assert_eq!(all.len(), 2, "an undecided reading came back as a verdict");
    assert!(all.iter().all(|r| r.id != c.id));
    assert!(all[0].decided <= all[1].decided);

    // Inclusive, so a caller passing back the last timestamp it saw does
    // not step over a second verdict decided in the same second.
    let last = all.last().unwrap().decided;
    let again = site.decided_since(content::ITEM, last, 100).unwrap();
    assert!(
        again.iter().any(|r| r.decided == last),
        "paging on `since` dropped a verdict decided in the same second"
    );
}

#[test]
fn a_verdict_on_a_recipe_is_not_an_item_verdict() {
    let mut site = site();
    let r = site
        .put_content(
            content::RECIPE,
            "Bread",
            &serde_json::json!({}),
            content::State::Draft,
            content::Source::Web,
            "",
        )
        .unwrap();
    site.publish(&r.id, "editor").unwrap();
    assert!(site
        .decided_since(content::ITEM, 0, 100)
        .unwrap()
        .is_empty());
}

/// Walk `verdicts_after` from the start, a page of `limit` at a time, and
/// return every id in the order it came. Stops at 50 pages: a cursor that
/// does not advance would otherwise never return.
fn walk_verdicts(site: &Site, limit: i64) -> (Vec<String>, usize) {
    let mut ids = Vec::new();
    let mut after: Option<(i64, String)> = None;
    for pages in 1..=50 {
        let page = site
            .verdicts_after(
                content::ITEM,
                0,
                after.as_ref().map(|(t, i)| (*t, i.as_str())),
                limit,
            )
            .unwrap();
        ids.extend(page.rows.iter().map(|r| r.id.clone()));
        after = page.next;
        if !page.more {
            return (ids, pages);
        }
    }
    panic!("50 pages and still more: the cursor is not advancing ({ids:?})");
}

fn decided_at(site: &Site, id: &str, at: i64) {
    site.conn
        .execute(
            "UPDATE content SET decided = $1 WHERE id = $2",
            &params![at, id],
        )
        .unwrap();
}

/// EQLDB-270: one verdict, a page of one -- one page, and done.
#[test]
fn one_verdict_paged_one_at_a_time_comes_once_and_ends() {
    let mut site = site();
    let a = queued(&site, "one.png", "Ale");
    site.publish(&a.id, "editor").unwrap();
    let (ids, pages) = walk_verdicts(&site, 1);
    assert_eq!(ids, vec![a.id]);
    assert_eq!(
        pages, 1,
        "a page that held the only row said there was more"
    );
}

/// EQLDB-270: more verdicts in one second than a page holds. Paging on the
/// timestamp handed the same page back for ever; the cursor walks through
/// them, each once.
#[test]
fn verdicts_sharing_a_second_are_paged_through_each_once() {
    let mut site = site();
    let mut want = Vec::new();
    for (crop, item) in [("a.png", "Ale"), ("b.png", "Bread"), ("c.png", "Cheese")] {
        let r = queued(&site, crop, item);
        site.publish(&r.id, "editor").unwrap();
        decided_at(&site, &r.id, 100);
        want.push(r.id);
    }
    // A full page of that second, then a later one: still reachable.
    let late = queued(&site, "d.png", "Dates");
    site.reject(&late.id, "editor", "no").unwrap();
    decided_at(&site, &late.id, 200);
    want.sort();
    want.push(late.id);

    let (ids, _) = walk_verdicts(&site, 2);
    assert_eq!(ids, want);
}

/// EQLDB-270: the cursor steps past a row whatever its payload holds, so a
/// row nobody can read does not stop the rows after it.
#[test]
fn a_verdict_whose_payload_is_unreadable_does_not_stop_the_cursor() {
    let mut site = site();
    let bad = queued(&site, "a.png", "Ale");
    let good = queued(&site, "b.png", "Bread");
    for (r, at) in [(&bad, 100), (&good, 101)] {
        site.publish(&r.id, "editor").unwrap();
        decided_at(&site, &r.id, at);
    }
    site.conn
        .execute(
            "UPDATE content SET payload = 'not json' WHERE id = $1",
            &params![bad.id],
        )
        .unwrap();
    let first = site.verdicts_after(content::ITEM, 0, None, 1).unwrap();
    assert_eq!(first.next, Some((100, bad.id.clone())));
    assert!(first.more);
    let next = first.next.as_ref().map(|(t, i)| (*t, i.as_str()));
    let second = site.verdicts_after(content::ITEM, 0, next, 1).unwrap();
    assert_eq!(second.rows.len(), 1);
    assert_eq!(second.rows[0].id, good.id);
    assert!(!second.more);
}

/// EQLDB-291: the Description and the Lore tab of one item are filed apart,
/// so accepting one does not stand the other down.
#[test]
fn both_tabs_of_one_item_can_be_live() {
    let mut site = site();
    let desc = crate::reading::Reading::from_payload(&reading("desc.png", "Kilij Plans")).unwrap();
    let mut lore = desc.clone();
    lore.crop = "lore.png".into();
    lore.record = serde_json::json!({"item": "Kilij Plans", "tab": "Lore",
                                     "lore": "Brazen Brass Kilij Plans"});
    assert_ne!(desc.content_name(), lore.content_name());
    // A Description reading that carries the lore line too is still the
    // item's own reading.
    let mut both = desc.clone();
    both.record["lore"] = "Brazen Brass Kilij Plans".into();
    assert_eq!(both.content_name(), desc.content_name());
    let mut ids = Vec::new();
    for r in [&desc, &lore] {
        let c = site
            .put_content(
                content::ITEM,
                &r.content_name(),
                &r.payload(),
                content::State::Review,
                content::Source::Ocr,
                "",
            )
            .unwrap();
        site.publish(&c.id, "editor").unwrap();
        ids.push(c.id);
    }
    let live: Vec<String> = site
        .live_of_kind(content::ITEM)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(
        ids.iter().all(|i| live.contains(i)),
        "accepting one tab stood the other down"
    );
}
