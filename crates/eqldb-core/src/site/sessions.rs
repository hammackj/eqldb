//! Accounts and sessions: signing in, cookies, and how long a session lasts.
//! Moved out of site.rs by EQLDB-204.

use super::*;

/// Random bytes, from the OS. One source in the whole codebase.
pub(crate) fn random(n: usize) -> Result<String> {
    let mut raw = vec![0u8; n];
    crate::uploads::admin::getrandom(&mut raw)?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// A session token as it is stored.
///
/// Its own domain string rather than reusing [`crate::store::token_digest`],
/// so an upload token and a session cookie cannot be substituted for one
/// another even if one of the two tables were ever readable by the wrong
/// query. They are 32 bytes of hex either way; only the prefix says which.
pub fn session_digest(token: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"eqldb-session-v1\0");
    h.update(token.trim().as_bytes());
    crate::hex(&h.finalize())
}

pub(crate) fn row_account(r: &db::DbRow<'_>) -> db::Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        display_name: r.get(1)?,
        display_key: r.get(2)?,
        role: Role::parse(&r.get::<_, String>(3)?),
        created: r.get(4)?,
        disabled: r.get(5)?,
    })
}

pub(crate) const ACCOUNT_COLS: &str = "id, display_name, display_key, role, created, disabled";

impl Site {
    /// Create an account with a username and password.
    ///
    /// There is no signup. This is reached from the admin CLI and, later,
    /// from an admin page — never from an anonymous request.
    pub fn create_account(
        &self,
        display_name: &str,
        password: &str,
        role: Role,
    ) -> Result<Account> {
        let display_name = display_name.trim();
        check_display_name(display_name)?;
        let display_key = key(display_name);
        anyhow::ensure!(
            role != Role::Anonymous,
            "anonymous is what a request without a session has, not a role an account can hold"
        );
        check_password(password)?;

        // An account and its password are one thing, so they are one
        // transaction. Two statements left a window where the first had
        // committed and the second had not: an `accounts` row with no way to
        // sign in to it, which nothing on the site can see, report or repair
        // -- and which makes the name unavailable to a second attempt.
        //
        // The reads below run on this connection, so they are inside this
        // transaction on both engines: SQLite scopes a transaction to the
        // connection, and on PostgreSQL the `BEGIN` was sent on this session.
        // That is what makes the two checks worth anything against a
        // concurrent create rather than merely usually right.
        let tx = self.conn.unchecked_transaction()?;

        if self.account_by_name(display_name)?.is_some() {
            anyhow::bail!("there is already an account called {display_name:?}");
        }
        if self.credential(PASSWORD, &display_key)?.is_some() {
            anyhow::bail!("{display_name:?} is already a login");
        }

        let id = random(16)?;
        let created = now();
        tx.execute(
            "INSERT INTO accounts (id, display_name, display_key, role, created, disabled)
             VALUES ($1, $2, $3, $4, $5, 0)",
            &params![id, display_name, display_key, role.as_str(), created],
        )?;
        // The username is the folded display name, so that "Hammackj" and
        // "hammackj" are one login rather than two. `display_name` keeps the
        // capitals for showing.
        tx.execute(
            "INSERT INTO credentials (provider, subject, account_id, secret, created, last_used)
             VALUES ($1, $2, $3, $4, $5, 0)",
            &params![PASSWORD, display_key, id, hash_password(password)?, created],
        )?;
        tx.commit()?;
        Ok(Account {
            id,
            display_name: display_name.to_string(),
            display_key,
            role,
            created,
            disabled: 0,
        })
    }

    pub fn account(&self, id: &str) -> Result<Option<Account>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id = $1"),
                &params![id],
                row_account,
            )
            .optional()?)
    }

    pub fn account_by_name(&self, name: &str) -> Result<Option<Account>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE display_key = $1"),
                &params![key(name)],
                row_account,
            )
            .optional()?)
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {ACCOUNT_COLS} FROM accounts ORDER BY display_key"
        ))?;
        let rows = st.query_map(&[], row_account)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The stored secret for one credential, or `None`.
    pub(crate) fn credential(
        &self,
        provider: &str,
        subject: &str,
    ) -> Result<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT account_id, secret FROM credentials WHERE provider = $1 AND subject = $2",
                &params![provider, subject],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?)
    }

    /// Change an account's role. Returns what it was.
    pub fn set_role(&self, id: &str, role: Role) -> Result<Role> {
        anyhow::ensure!(
            role != Role::Anonymous,
            "an account cannot hold the anonymous role"
        );
        let was = self
            .account(id)?
            .ok_or_else(|| anyhow::anyhow!("no account {id}"))?
            .role;
        self.conn.execute(
            "UPDATE accounts SET role = $1 WHERE id = $2",
            &params![role.as_str(), id],
        )?;
        Ok(was)
    }

    /// Disable an account, and end every session it holds.
    ///
    /// Both halves, because either alone is a bug that looks like it worked:
    /// clearing the flag without the sessions leaves the person signed in
    /// until their cookie expires, which can be a fortnight.
    pub fn disable_account(&self, id: &str) -> Result<()> {
        // Disabling an account and ending its sessions is one statement of
        // intent, so it is one transaction. Apart, the dangerous order is the
        // one that was written: the account is marked disabled, the delete
        // fails, and every session it already holds stays live. `Site::session`
        // does refuse a disabled account, so this is not a hole today -- but
        // the API says these sessions end, and a caller is entitled to build
        // on that. Half of a revocation must not be durable.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE accounts SET disabled = $1 WHERE id = $2",
            &params![now(), id],
        )?;
        tx.execute("DELETE FROM sessions WHERE account_id = $1", &params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn enable_account(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE accounts SET disabled = 0 WHERE id = $1",
            &params![id],
        )?;
        Ok(())
    }

    /// Replace an account's password. Every session it holds ends.
    pub fn set_password(&self, id: &str, password: &str) -> Result<()> {
        check_password(password)?;
        let account = self
            .account(id)?
            .ok_or_else(|| anyhow::anyhow!("no account {id}"))?;
        // Hashed once, outside the transaction. It was hashed twice -- once
        // for the update and again for the insert that only runs when the
        // update matched nothing -- which is two independent Argon2 runs at
        // 19 MiB each for one password. The second also produced a different
        // salt for the same secret, so the two branches were not writing the
        // same row.
        //
        // Outside, because it is the slowest thing here by three orders of
        // magnitude and a transaction should not be held open across it.
        let secret = hash_password(password)?;

        // The invariant this card is really about. "Change the password and
        // every session ends" is one promise, and a failure between the two
        // statements broke it in the worst direction: the new password is
        // durable, and the sessions opened with the old one are still live.
        // Somebody changing their password because it was stolen would have
        // been told it worked, and the thief would still be signed in.
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "UPDATE credentials SET secret = $1, created = $2
              WHERE provider = $3 AND account_id = $4",
            &params![secret.clone(), now(), PASSWORD, id],
        )?;
        if n == 0 {
            tx.execute(
                "INSERT INTO credentials (provider, subject, account_id, secret, created, last_used)
                 VALUES ($1, $2, $3, $4, $5, 0)",
                &params![PASSWORD, account.display_key, id, secret, now()],
            )?;
        }
        tx.execute("DELETE FROM sessions WHERE account_id = $1", &params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// Change a password the caller proves they know, in one step
    /// (EQLDB-303).
    ///
    /// The password page used to call `sign_in` to check the current one --
    /// which issued a session nobody asked for, and left one behind when the
    /// new password was then refused -- and `set_password` afterwards, in a
    /// separate transaction. An administrator's reset landing between the
    /// two was overwritten by a change proved with the password the reset
    /// had just replaced.
    ///
    /// Argon2 stays outside the transaction, as in `sign_in`. Inside, the
    /// credential row is locked and must still hold the hash that was
    /// verified; a reset that committed first leaves a different one, and
    /// this changes nothing. Returns whether it changed the password.
    pub fn change_password(&self, id: &str, current: &str, new: &str) -> Result<bool> {
        self.change_password_racing(id, current, new, || {})
    }

    /// `change_password`, with a hook between verifying and writing. Only
    /// tests pass anything but a no-op.
    pub(crate) fn change_password_racing(
        &self,
        id: &str,
        current: &str,
        new: &str,
        between: impl FnOnce(),
    ) -> Result<bool> {
        check_password(new)?;
        if current.len() > MAX_PASSWORD {
            return Ok(false);
        }
        let Some(account) = self.account(id)? else {
            return Ok(false);
        };
        if !account.enabled() {
            return Ok(false);
        }
        let held = self
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE provider = $1 AND account_id = $2",
                &params![PASSWORD, id],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let Some(verified) = held else {
            let _ = verify_password(current, DUMMY_HASH);
            return Ok(false);
        };
        if !verify_password(current, &verified) {
            return Ok(false);
        }
        let secret = hash_password(new)?;
        between();

        let tx = self.conn.unchecked_transaction()?;
        let still = tx
            .query_row(
                "SELECT secret FROM credentials WHERE provider = $1 AND account_id = $2
                    FOR UPDATE",
                &params![PASSWORD, id],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if still.as_deref() != Some(verified.as_str()) {
            return Ok(false);
        }
        tx.execute(
            "UPDATE credentials SET secret = $1, created = $2
              WHERE provider = $3 AND account_id = $4",
            &params![secret, now(), PASSWORD, id],
        )?;
        tx.execute("DELETE FROM sessions WHERE account_id = $1", &params![id])?;
        tx.commit()?;
        Ok(true)
    }
}

/// How long a session lasts without being renewed.
///
/// A fortnight, matching what a person expects from "remember me" and short
/// enough that a stolen cookie is not a permanent key. `last_seen` is
/// updated on use but the expiry is not extended by it: a session that is
/// used every day still ends fourteen days after it was issued, which is the
/// property that makes the number mean anything.
pub const SESSION_LIFETIME: i64 = 14 * 24 * 60 * 60;

/// How stale a session's `last_seen` may get before a request writes it.
///
/// Five minutes. The account page's session list says "Firefox, three days
/// ago", so a finer grain buys a reader nothing, and a write per request
/// would buy them a write per request: reading a page would become a write
/// to the database purely to record that a page was read.
///
/// The number is a bound on both things at once. Nobody can be shown a
/// `last_seen` more than five minutes behind, and no session can cost more
/// than one `UPDATE` per five minutes however many pages are loaded.
pub const TOUCH_AFTER: i64 = 5 * 60;

/// The name of the cookie. Prefixed, and the prefix is enforced by the
/// browser rather than by us: `__Host-` refuses to be set without `Secure`,
/// refuses a `Domain`, and requires `Path=/`. So a misconfigured deploy
/// serving this over plain HTTP does not get a session cookie that works —
/// it gets no session at all, which is the failure that is noticed.
pub const COOKIE: &str = "__Host-eqldb_session";

/// What a sign-in attempt produced.
///
/// One type rather than `Result<Session>` because the caller must be able to
/// tell "wrong password" from "the database is down", and must show the same
/// page for the first three. A disabled account is deliberately not its own
/// message to the person typing — see [`Site::sign_in`].
#[derive(Debug)]
pub enum SignIn {
    Ok {
        token: String,
        session: Session,
    },
    /// No such login, wrong password, or the account is disabled. One
    /// variant on purpose.
    Denied,
}

impl Site {
    /// Check a username and password, and issue a session if they are good.
    ///
    /// # Why there is one denial and not three
    ///
    /// Because the three are a directory. "No such user" tells a stranger
    /// which names exist, and "this account is disabled" tells them the name
    /// is right and worth keeping. The person who genuinely has a disabled
    /// account gets told by whoever disabled it, not by the login form.
    ///
    /// The unknown-user path still hashes, against a stored dummy, so that
    /// the two answers take the same time. Argon2 is deliberately slow, which
    /// makes skipping it a very legible timing signal: without this, an
    /// unknown name answers in under a millisecond and a real one in about
    /// a hundred.
    ///
    /// # Why the length check comes first
    ///
    /// Everything below this line is expensive on purpose or expensive by
    /// accident: `key` lowercases and allocates, `credential` is a query,
    /// and Argon2 is 19 MiB and two passes *by design*. All three run for an
    /// unauthenticated caller, so their inputs cannot be unbounded -- a
    /// megabyte pasted into the password field is a way to spend the
    /// server's memory and CPU without having an account, repeatedly.
    ///
    /// Refusing early is sound rather than merely convenient, because
    /// [`check_password`] and [`check_display_name`] enforce the same two
    /// limits when a credential is *made*. Nothing longer can be stored, so
    /// nothing longer can be correct, so refusing it denies no one.
    ///
    /// It answers `Denied`, not an error: the reply a stranger sees is the
    /// same 401 and the same page as any other refusal. The elapsed time is
    /// not the same, and that is fine -- it says "what you sent was too
    /// long", which the sender already knew, and says nothing about which
    /// accounts exist. That is the property the dummy hash below protects,
    /// and it is untouched here.
    pub fn sign_in(&self, username: &str, password: &str, user_agent: &str) -> Result<SignIn> {
        self.sign_in_racing(username, password, user_agent, || {})
    }

    /// `sign_in`, with a hook run after the password is verified and before
    /// the session is issued: the window a password change can land in. Only
    /// tests pass anything but a no-op.
    pub(crate) fn sign_in_racing(
        &self,
        username: &str,
        password: &str,
        user_agent: &str,
        between: impl FnOnce(),
    ) -> Result<SignIn> {
        if username.len() > MAX_USERNAME || password.len() > MAX_PASSWORD {
            return Ok(SignIn::Denied);
        }
        let subject = key(username);
        let found = self.credential(PASSWORD, &subject)?;

        let (account_id, secret) = match found {
            Some(pair) => pair,
            None => {
                // Verify against a hash of nothing anybody knows, and throw
                // the answer away. The point is the elapsed time.
                let _ = verify_password(password, DUMMY_HASH);
                return Ok(SignIn::Denied);
            }
        };
        if !verify_password(password, &secret) {
            return Ok(SignIn::Denied);
        }
        let Some(account) = self.account(&account_id)? else {
            return Ok(SignIn::Denied);
        };
        if !account.enabled() {
            return Ok(SignIn::Denied);
        }
        between();

        // The verification above is of the hash as it was read, and Argon2
        // takes long enough for a password change to commit in between
        // (EQLDB-284). Issued unconditionally, that session outlived the
        // change: `set_password` had already deleted every session there was.
        //
        // So the session is issued in a transaction that first locks the
        // credential row and checks it still holds the hash that was
        // verified. `set_password` updates that row, so the two queue on its
        // lock: a change that committed first leaves a different hash here
        // and this signs nobody in; one that comes second waits, then deletes
        // the session this inserted. Argon2 stays outside, as the change's
        // hash does.
        let _ = self.sweep_sessions();
        let tx = self.conn.unchecked_transaction()?;
        let still = tx
            .query_row(
                "SELECT secret FROM credentials WHERE provider = $1 AND subject = $2
                    FOR UPDATE",
                &params![PASSWORD, subject.clone()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if still.as_deref() != Some(secret.as_str()) {
            return Ok(SignIn::Denied);
        }
        tx.execute(
            "UPDATE credentials SET last_used = $1 WHERE provider = $2 AND subject = $3",
            &params![now(), PASSWORD, subject],
        )?;
        let (token, session) = self.insert_session(account, user_agent)?;
        tx.commit()?;
        Ok(SignIn::Ok { token, session })
    }

    /// Start a session for an account that has already proved who it is.
    ///
    /// Returns the token once. Only its digest is stored, so this is the
    /// only moment the value exists — the same shape as `--issue-token`.
    pub fn issue_session(&self, account: Account, user_agent: &str) -> Result<(String, Session)> {
        // The only thing that adds a row to `sessions`, so it is the only
        // place that has to take one away. Sweeping here bounds the table by
        // the number of *live* sessions rather than by how long the process
        // has been up: a row cannot arrive except alongside a sweep, so an
        // expired one cannot outlive the next sign-in.
        //
        // That is why this is not a timer. `sweep_sessions` had no caller at
        // all, and the alternatives -- a background thread, or a sweep on a
        // request path -- both make a reader pay for housekeeping on a
        // schedule nobody chose. This one runs exactly as often as the table
        // grows.
        //
        // The error is dropped on purpose, and it is the only place in this
        // module that drops one. An expired row is already refused by
        // `Site::session`, so a failed sweep costs disk and nothing else --
        // and housekeeping must not be able to refuse somebody a login.
        let _ = self.sweep_sessions();
        self.insert_session(account, user_agent)
    }

    /// The insert alone, so `sign_in` can make it inside its transaction.
    fn insert_session(&self, account: Account, user_agent: &str) -> Result<(String, Session)> {
        let token = random(32)?;
        let digest = session_digest(&token);
        let issued = now();
        let expires = issued + SESSION_LIFETIME;
        // Truncated because it is a header a client controls, kept only so
        // an account page can say "Firefox, three days ago", and unbounded
        // text from a stranger has no business being a row this size.
        let ua: String = user_agent.chars().take(200).collect();
        self.conn.execute(
            "INSERT INTO sessions (digest, account_id, issued, expires, last_seen, user_agent)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &params![
                digest.clone(),
                account.id.clone(),
                issued,
                expires,
                issued,
                ua
            ],
        )?;
        Ok((
            token,
            Session {
                digest,
                account,
                issued,
                expires,
                last_seen: issued,
            },
        ))
    }

    /// Who is holding this token, if anybody.
    ///
    /// `None` covers every reason — unknown, expired, account disabled,
    /// account deleted — because a caller has exactly one thing to do about
    /// all of them.
    ///
    /// The expiry is compared in the query rather than after it, so an
    /// expired row cannot be honoured by a caller that forgets to look.
    pub fn session(&self, token: &str) -> Result<Option<Session>> {
        let digest = session_digest(token);
        let found = self
            .conn
            .query_row(
                &format!(
                    "SELECT s.issued, s.expires, s.last_seen, {cols}
                       FROM sessions s JOIN accounts a ON a.id = s.account_id
                      WHERE s.digest = $1 AND s.expires > $2 AND a.disabled = 0",
                    cols = ACCOUNT_COLS
                        .split(", ")
                        .map(|c| format!("a.{c}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                &params![digest, now()],
                |r| {
                    Ok(Session {
                        digest: String::new(),
                        issued: r.get(0)?,
                        expires: r.get(1)?,
                        last_seen: r.get(2)?,
                        account: Account {
                            id: r.get(3)?,
                            display_name: r.get(4)?,
                            display_key: r.get(5)?,
                            role: Role::parse(&r.get::<_, String>(6)?),
                            created: r.get(7)?,
                            disabled: r.get(8)?,
                        },
                    })
                },
            )
            .optional()?;
        Ok(found.map(|mut s| {
            s.digest = digest;
            s
        }))
    }

    /// Note that a session was used, at most once every [`TOUCH_AFTER`].
    ///
    /// The decision and the write are one call so that a caller cannot take
    /// the second without the first. The finding that prompted this was the
    /// opposite mistake -- `touch_session` existed, was documented as what
    /// keeps `last_seen` current, and had no caller outside the tests, so
    /// every session on the account page had been "last seen" at the moment
    /// it was issued and nothing else. A list of sessions that all claim the
    /// same instant cannot answer the question it is there for, which is
    /// which of these is not me.
    ///
    /// Returns whether it wrote.
    pub fn note_session_use(&self, session: &Session) -> Result<bool> {
        if !session.stale() {
            return Ok(false);
        }
        self.touch_session(&session.digest)?;
        Ok(true)
    }

    /// Note that a session was used. Best-effort: a failure here must not
    /// turn a served page into a 500.
    ///
    /// Unconditional. [`Site::note_session_use`] is the one a request path
    /// wants.
    pub fn touch_session(&self, digest: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET last_seen = $1 WHERE digest = $2",
            &params![now(), digest],
        )?;
        Ok(())
    }

    /// End one session. Signing out.
    pub fn end_session(&self, token: &str) -> Result<()> {
        self.end_session_by_digest(&session_digest(token))
    }

    /// The same, for a caller that holds the digest and not the token.
    ///
    /// Which is everything past the web server's extractor: a request is read
    /// once, the cookie is turned into a digest, and the token itself is not
    /// carried any further. Signing out from a page listing your sessions can
    /// only name them by digest, because that is all the listing has.
    pub fn end_session_by_digest(&self, digest: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE digest = $1", &params![digest])?;
        Ok(())
    }

    /// Every live session for an account, newest first. For an account page
    /// that offers "sign out everywhere".
    pub fn sessions_for(&self, account_id: &str) -> Result<Vec<(String, i64, i64, String)>> {
        let mut st = self.conn.prepare(
            "SELECT digest, issued, last_seen, user_agent
               FROM sessions WHERE account_id = $1 AND expires > $2
              ORDER BY issued DESC",
        )?;
        let rows = st.query_map(&params![account_id, now()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Delete sessions that expired. Housekeeping, not security: an expired
    /// row is already refused by [`Site::session`], so this only stops the
    /// table growing. Returns how many went.
    pub fn sweep_sessions(&self) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM sessions WHERE expires <= $1", &params![now()])?)
    }
}
