//! Who is asking: the `Viewer` extractor, its session cookie and its CSRF
//! token. Moved out of main.rs by EQLDB-204.

use super::*;

/// Who is making this request, and what they may do.
///
/// # Why this exists rather than a boolean on `App`
///
/// Because `viewer.editor()` was one switch for the whole process, and a
/// process now serves several people at once who are not the same. The
/// property the old switch had is the one worth keeping: the buttons and the
/// endpoint consult *the same* value, so there is no build where the
/// controls render and every press fails, nor one where they do not render
/// and the endpoint still writes. That is why every gate below is
/// `viewer.may(Role::Editor)` and never a second flag consulted beside it.
///
/// `EQLDB_SHOW_UNPUBLISHED` did not become a second switch: on a server with
/// no accounts it is what makes the viewer an editor, which is one place
/// rather than seven, and on a server with accounts it decides nothing.
#[derive(Clone)]
pub(crate) struct Viewer {
    /// `None` for a reader who is not signed in, and for the dev server,
    /// which has an editor's rights and no account behind them.
    pub(crate) account: Option<eqldb_core::site::Account>,
    pub(crate) role: eqldb_core::site::Role,
    /// The token every mutating form must carry, or `None` where there is no
    /// session to ride and therefore nothing to forge. See [`csrf_token`].
    pub(crate) csrf: Option<String>,
    /// The session's digest, for `last_seen`.
    pub(crate) digest: Option<String>,
}

impl Viewer {
    pub(crate) fn may(&self, role: eqldb_core::site::Role) -> bool {
        self.role >= role
    }

    /// May change what the site says. The seven mutating routes and the
    /// controls that reach them.
    pub(crate) fn editor(&self) -> bool {
        self.may(eqldb_core::site::Role::Editor)
    }

    /// May hand out the right to write to this site. Issuing an upload token
    /// is the same class of act as making an account, which is what this role
    /// is for -- see `views::tokens`.
    pub(crate) fn admin(&self) -> bool {
        self.may(eqldb_core::site::Role::Admin)
    }

    /// Who to record against a decision. Empty on a server with no accounts,
    /// which is the workstation -- there is nobody to name there, and an
    /// invented name would be worse than an absent one.
    pub(crate) fn who(&self) -> &str {
        self.account.as_ref().map(|a| a.id.as_str()).unwrap_or("")
    }
}

/// The token a mutating form carries, derived from the session it belongs to.
///
/// # Why derived and not stored
///
/// Because a stored token needs a table, an expiry and a sweep, and buys
/// nothing here. What CSRF defends against is a *third party* causing the
/// browser to submit a form using a cookie it cannot read. Such a party
/// cannot read the cookie, so it cannot compute this, so it cannot fill the
/// field in. That is the whole requirement.
///
/// Derived from the digest rather than from the cookie value, so that a
/// process which has only ever seen the digest -- which is everything after
/// the extractor -- can still check one. The digest is itself a secret: it
/// exists in the database and in this process, and the only way to obtain it
/// is to hold the cookie.
///
/// A different domain string from the session digest, so the two cannot be
/// substituted: a CSRF token is written into HTML and read by anybody who
/// can see the page, and if it equalled the digest then a page source would
/// be a session.
pub(crate) fn csrf_token(digest: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"eqldb-csrf-v1\0");
    h.update(digest.as_bytes());
    eqldb_core::hex(&h.finalize())
}

/// Compare two tokens without leaking where they differ.
///
/// A CSRF token is not guessable by the attack this defends against, so a
/// timing signal here is not the hole it would be on a password. It is
/// constant-time because writing `==` on a secret is the habit worth not
/// having, and because this is four lines.
pub(crate) fn same_token(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

impl Viewer {
    /// Whether a submitted form may act.
    ///
    /// `None` where the viewer has no session: there is then no cookie for a
    /// third party to ride, so there is nothing for a token to prove. That
    /// is the dev server, and it is also every anonymous request -- which
    /// the role gate has already refused by the time this is reached.
    pub(crate) fn csrf_ok(&self, submitted: Option<&str>) -> bool {
        match &self.csrf {
            None => true,
            Some(want) => submitted.is_some_and(|got| same_token(want, got)),
        }
    }
}

impl FromRequestParts<App> for Viewer {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Self::Rejection> {
        use eqldb_core::site::Role;

        let anonymous = |role: Role| Viewer {
            account: None,
            role,
            csrf: None,
            digest: None,
        };

        // No accounts: the dev switch is what grants an editor's rights, in
        // this one place. On a production server `app.site` is `Some` and
        // this branch is not reached, so the switch decides nothing there.
        let Some(_) = app.site.as_ref() else {
            return Ok(anonymous(if app.editable {
                Role::Editor
            } else {
                Role::Anonymous
            }));
        };

        let Some(token) = cookie(parts, eqldb_core::site::COOKIE) else {
            return Ok(anonymous(Role::Anonymous));
        };

        // A failure here is a reader who is not signed in, not a 500. The
        // database being unreachable is already going to show on the next
        // page they load; refusing to serve a public page over it would turn
        // a degraded site into a dark one.
        let found = app.site(|s| s.session(&token)).unwrap_or_else(|e| {
            eprintln!("[eqldb-web] reading a session: {e:#}");
            None
        });
        let Some(session) = found else {
            return Ok(anonymous(Role::Anonymous));
        };

        // Note that this session was used. Throttled inside
        // `note_session_use`, so this is a write at most once every five
        // minutes per session and nothing at all on the other requests.
        //
        // Best-effort, and deliberately after the viewer has been decided:
        // recording that somebody was here must not be able to stop them
        // being here. A failure is a log line and a stale timestamp.
        if let Err(e) = app.site(|s| s.note_session_use(&session)) {
            eprintln!("[eqldb-web] noting a session was used: {e:#}");
        }

        Ok(Viewer {
            role: session.account.role,
            account: Some(session.account),
            csrf: Some(csrf_token(&session.digest)),
            digest: Some(session.digest),
        })
    }
}

/// One cookie by name, from the request headers.
pub(crate) fn cookie(parts: &Parts, name: &str) -> Option<String> {
    parts
        .headers
        .get(header::COOKIE)
        .and_then(|c| c.to_str().ok())
        .and_then(|c| {
            c.split(';').find_map(|kv| {
                let kv = kv.trim();
                kv.strip_prefix(name).and_then(|r| r.strip_prefix('='))
            })
        })
        .map(|v| v.to_string())
}
