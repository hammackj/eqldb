//! Accounts: signing in and out, changing a password, and the upload-token
//! pages an admin issues from. Moved out of main.rs by EQLDB-204.

use super::*;

#[derive(Deserialize)]
pub(crate) struct LoginForm {
    pub(crate) username: String,
    pub(crate) password: String,
    /// Where to land afterwards. Checked before it is used -- see [`safe_next`].
    #[serde(default)]
    pub(crate) next: String,
}

#[derive(Deserialize)]
pub(crate) struct LogoutForm {
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) everywhere: String,
}

#[derive(Deserialize)]
pub(crate) struct PasswordForm {
    #[serde(default)]
    pub(crate) csrf: String,
    pub(crate) current: String,
    pub(crate) new: String,
    pub(crate) again: String,
}

/// A redirect target that came from a form field.
///
/// Only a path on this site: it must start with a single `/` and not `//`,
/// which is the whole check and the whole attack. `//evil.example/` is a
/// protocol-relative URL, so a `Location:` carrying it sends the reader to
/// another host -- and an open redirect on a login page is what turns a
/// phishing link into one that really does start at eqldb.hammackj.com.
pub(crate) fn safe_next(next: &str) -> Option<&str> {
    let ok = next.starts_with('/')
        && !next.starts_with("//")
        && !next.contains('\\')
        && !next.contains(char::is_control);
    ok.then_some(next)
}

/// Where the account pages live, or 404 for a site that has no accounts.
pub(crate) fn no_accounts(app: &App) -> Option<Response> {
    app.site.is_none().then(|| {
        // The same answer as any path this build does not serve. A site
        // without accounts does not have a login page, and saying so plainly
        // is better than a page that explains it cannot sign anybody in.
        let (sections, _) = app.nav();
        let chrome = views::Chrome {
            section: "",
            sections: &sections,
        };
        (
            StatusCode::NOT_FOUND,
            Html(
                views::layout("Not on file", &chrome, None, views::not_found("that page"))
                    .into_string(),
            ),
        )
            .into_response()
    })
}

/// Sign in, or the account page for somebody already signed in.
pub(crate) async fn account_page(
    State(app): State<App>,
    viewer: Viewer,
    RawQuery(query): RawQuery,
    sel: Sel,
) -> Response {
    if let Some(r) = no_accounts(&app) {
        return r;
    }
    let nav = app.nav_sel(&sel);
    let Some(account) = viewer.account.clone() else {
        // `?next=` is carried through the form so that a reader who followed
        // a link to an editor page lands back on it rather than on the front
        // page having forgotten why they signed in.
        let next = next_param(query.as_deref());
        return page("Sign in", "", &nav, views::sign_in(false, next.as_deref()));
    };

    let here = viewer.digest.clone().unwrap_or_default();
    let rows = match app.site(|s| s.sessions_for(&account.id)) {
        Ok(rows) => rows,
        Err(e) => return AppError(e).into_response(),
    };
    let sessions: Vec<(bool, String, String, String)> = rows
        .into_iter()
        .map(|(digest, issued, seen, ua)| (digest == here, when(issued), when(seen), ua))
        .collect();
    page(
        &account.display_name,
        "",
        &nav,
        views::account(
            &account.display_name,
            account.role.as_str(),
            &when(account.created),
            &sessions,
            viewer.admin() && app.uploads.as_ref().is_some(),
            viewer.csrf.as_deref(),
        ),
    )
}

/// The upload tokens this site has issued.
///
/// Admin only, and 404 rather than 403 like every other closed door here: a
/// path a reader may not use is a path this site does not have, as far as they
/// can tell. `app.uploads` being absent is the same answer for the same
/// reason — a site that takes no uploads has no tokens and nothing to say
/// about them.
pub(crate) async fn tokens_page(State(app): State<App>, viewer: Viewer, sel: Sel) -> Response {
    render_tokens(&app, &viewer, &sel, None, None)
}

/// Both buttons on that page.
///
/// The issued value is rendered straight from the POST rather than carried
/// through a redirect. There is nowhere to carry it that is not worse: a query
/// string puts a credential in history, in the referrer and in any log in
/// front of this server, and there is no flash store to put it in. The cost is
/// that a re-submitted form issues a *second* token and retires the first —
/// which is visible on screen and recoverable, unlike a secret in a URL.
pub(crate) async fn token_act(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Form(form): axum::extract::Form<TokenForm>,
) -> Response {
    if app.uploads.as_ref().is_none() || !viewer.admin() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let who = form.who.trim().to_string();

    if form.action == "revoke" {
        return match app.state(|s| s.revoke_token(&who)) {
            Ok(_) => Redirect::to("/admin/tokens").into_response(),
            Err(e) => AppError(e).into_response(),
        };
    }

    // The name becomes a directory under `uploads/`, so it is checked as one
    // here rather than trusted because an admin typed it. `admitted` checks it
    // again on every request, and that check staying is the point: this one is
    // a better error message, not the guard.
    if !eqldb_core::uploads::name_is_a_safe_directory(&who) {
        return render_tokens(
            &app,
            &viewer,
            &sel,
            None,
            Some(&format!(
                "{who:?} cannot be a contributor name. It becomes a directory, \
                 so it is 1 to 64 characters of letters, digits, dot, dash and \
                 underscore, and not \".\" or \"..\"."
            )),
        );
    }

    let expires = match form.span.trim() {
        "" => 0,
        span => match eqldb_core::uploads::admin::span_seconds(span) {
            Ok(secs) => time::OffsetDateTime::now_utc().unix_timestamp() + secs,
            Err(e) => {
                return render_tokens(&app, &viewer, &sel, None, Some(&format!("{e:#}")));
            }
        },
    };

    let mut raw = [0u8; 32];
    if let Err(e) = eqldb_core::uploads::admin::getrandom(&mut raw) {
        return AppError(e).into_response();
    }
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    if let Err(e) = app.state(|s| s.issue_token(&who, &token, expires)) {
        return AppError(e).into_response();
    }
    let note = match expires {
        0 => "It does not expire. Revoke it here when the program holding it \
              stops needing it."
            .to_string(),
        t => format!("It stops working on {}.", when(t)),
    };
    render_tokens(&app, &viewer, &sel, Some((&who, &token, &note)), None)
}

/// Draw the page, with an optional freshly issued token and an optional
/// complaint. One function so the four ways of arriving here cannot render
/// four slightly different pages.
pub(crate) fn render_tokens(
    app: &App,
    viewer: &Viewer,
    sel: &Sel,
    fresh: Option<(&str, &str, &str)>,
    problem: Option<&str>,
) -> Response {
    if app.uploads.as_ref().is_none() || !viewer.admin() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    let rows = match app.state(|s| s.tokens()) {
        Ok(rows) => rows,
        Err(e) => return AppError(e).into_response(),
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let held: Vec<views::Held> = rows
        .into_iter()
        .map(|(who, issued, used, expires)| views::Held {
            who,
            issued: when(issued),
            // A token issued and never used is the row worth noticing: it
            // usually means the value never arrived where it was going.
            used: if used == 0 {
                "never".into()
            } else {
                when(used)
            },
            expires: if expires == 0 {
                "—".into()
            } else {
                when(expires)
            },
            dead: expires != 0 && expires <= now,
        })
        .collect();
    let suggested = viewer
        .account
        .as_ref()
        .map(|a| contributor_name(&a.display_name))
        .unwrap_or_default();
    let nav = app.nav_sel(sel);
    let body = views::tokens(&held, &suggested, fresh, problem, viewer.csrf.as_deref());
    let mut res =
        editing_page("Upload tokens", "", &nav, &[("Upload tokens", "")], body).into_response();
    // A rendered token must not sit in a disk cache or a back-forward buffer.
    // `no-store` rather than `no-cache`: the second still allows storing it.
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    res
}

/// A display name folded into something that can be a directory.
///
/// Only a suggestion in a text box — the admin types whatever they like and
/// `name_is_a_safe_directory` is what decides. It exists because the common
/// case is issuing yourself a token for a program on your own machine, and
/// retyping your own name in a different shape is the sort of small friction
/// that gets a feature ignored.
pub(crate) fn contributor_name(display: &str) -> String {
    let mut out = String::new();
    for c in display.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    out.chars().take(64).collect()
}

#[derive(Deserialize)]
pub(crate) struct TokenForm {
    #[serde(default)]
    pub(crate) csrf: String,
    /// `issue` or `revoke`. Anything else is an issue, which is wrong in the
    /// harmless direction: a typo cannot silently delete a token.
    #[serde(default)]
    pub(crate) action: String,
    #[serde(default)]
    pub(crate) who: String,
    #[serde(default)]
    pub(crate) span: String,
}

/// `?next=` off the query string, kept only if it is a path on this site.
///
/// Read from `Parts` rather than through a `Query` extractor because the
/// account page already takes `Sel`, which reads the raw query for `s=`, and
/// two parsers over one string is how they come to disagree.
pub(crate) fn next_param(query: Option<&str>) -> Option<String> {
    let q = query?;
    for pair in q.split('&') {
        if let Some(v) = pair.strip_prefix("next=") {
            let decoded = percent_decode(v);
            return safe_next(&decoded).map(|s| s.to_string());
        }
    }
    None
}

/// A timestamp, for a person. Minutes, because "which of these sessions is
/// the one I started this morning" is a question the date alone cannot
/// answer.
pub(crate) fn when(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .map(|d| {
            format!(
                "{} {:02}:{:02}",
                d.date(),
                d.time().hour(),
                d.time().minute()
            )
        })
        .unwrap_or_else(|_| "-".to_string())
}

/// Whether a request came from a page on this site, as far as the browser
/// says (EQLDB-302).
///
/// `Sec-Fetch-Site` first: every current browser sends it and it cannot be
/// set by a page. Failing that, `Origin` against `Host` -- Caddy passes the
/// Host through -- and `Origin: null`, which a sandboxed frame sends, is
/// not this site. A request with neither header is not a browser's form
/// post (curl, a script), and there is nobody's browser to sign in, so it
/// passes.
pub(crate) fn same_origin(headers: &axum::http::HeaderMap) -> bool {
    let get = |h: &str| headers.get(h).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return matches!(site, "same-origin" | "none");
    }
    let Some(origin) = get("origin") else {
        return true;
    };
    let host = get("host").unwrap_or("");
    let authority = origin
        .split_once("://")
        .map(|(_, rest)| rest.trim_end_matches('/'))
        .unwrap_or("");
    !host.is_empty() && authority.eq_ignore_ascii_case(host)
}

/// Check a name and a password, and set a cookie.
///
/// Answers **401** on a refusal rather than re-rendering with 200, because
/// the fail2ban filter counts statuses in Caddy's access log and cannot see
/// inside a page. `deploy/fail2ban/eqldb-auth.conf` matches this path.
pub(crate) async fn do_login(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    axum::extract::Form(form): axum::extract::Form<LoginForm>,
) -> Response {
    if let Some(r) = no_accounts(&app) {
        return r;
    }
    // Before the password is looked at: a login posted from another site
    // signs the reader's browser into an account somebody else chose, and
    // there is no session yet for a CSRF token to belong to (EQLDB-302).
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "sign in from this site's own form").into_response();
    }
    let nav = app.nav();
    let chrome = views::Chrome {
        section: "",
        sections: &nav.0,
    };
    let next = safe_next(&form.next).map(|s| s.to_string());
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let outcome = app.site(|s| s.sign_in(&form.username, &form.password, &ua));
    let signed = match outcome {
        Ok(v) => v,
        Err(e) => return AppError(e).into_response(),
    };

    let eqldb_core::site::SignIn::Ok { token, .. } = signed else {
        // Logged so a journal reading is possible, without the name: a
        // refused attempt is as likely to be a stranger guessing as a person
        // mistyping, and writing attempted usernames to a log turns the
        // journal into the directory the form refuses to be.
        eprintln!("[eqldb-web] sign-in refused");
        return (
            StatusCode::UNAUTHORIZED,
            Html(
                views::layout(
                    "Sign in",
                    &chrome,
                    None,
                    views::sign_in(true, next.as_deref()),
                )
                .into_string(),
            ),
        )
            .into_response();
    };

    let mut res = Redirect::to(next.as_deref().unwrap_or("/account")).into_response();
    if let Ok(v) = header::HeaderValue::from_str(&session_cookie(&token)) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

/// The cookie a signed-in browser carries.
///
/// * `__Host-` is enforced by the browser, not by us: it refuses to be set
///   without `Secure`, refuses a `Domain`, and requires `Path=/`. A deploy
///   that ended up serving plain HTTP would get no session rather than an
///   insecure one.
/// * `HttpOnly`, so no script on the page can read it. Nothing here needs
///   to; the session is used by the server and by nothing else.
/// * `SameSite=Lax` rather than `Strict`, so a link from Discord to an item
///   page still arrives signed in. Lax already withholds the cookie from a
///   cross-site *POST*, which is the request CSRF is about -- and the token
///   on every form is the belt to that's braces.
pub(crate) fn session_cookie(token: &str) -> String {
    format!(
        "{}={token}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        eqldb_core::site::COOKIE,
        eqldb_core::site::SESSION_LIFETIME
    )
}

/// Clearing it. `Max-Age=0` with the same attributes, because a browser
/// matches a cookie for removal on name, path and domain -- a `Set-Cookie`
/// that omits `Secure` here would leave the real one in place.
pub(crate) fn cleared_cookie() -> String {
    format!(
        "{}=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Lax",
        eqldb_core::site::COOKIE
    )
}

pub(crate) async fn do_logout(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<LogoutForm>,
) -> Response {
    if let Some(r) = no_accounts(&app) {
        return r;
    }
    // No session, nothing to end, and no cookie to clear. `csrf_ok` passes a
    // request that carries no session, so answering this with a clearing
    // cookie let any site sign a reader out with a cross-site POST that the
    // Lax session cookie did not ride along on (EQLDB-329).
    if viewer.digest.is_none() {
        return Redirect::to("/").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let out = if form.everywhere == "1" {
        // Every session, which is what somebody clicks when they think a
        // cookie has been taken. Disabling and re-enabling would do it too
        // and would also lock them out, so this is its own path.
        match &viewer.account {
            Some(a) => app.site(|s| {
                for (digest, ..) in s.sessions_for(&a.id)? {
                    s.end_session_by_digest(&digest)?;
                }
                Ok(())
            }),
            None => Ok(()),
        }
    } else {
        match &viewer.digest {
            Some(d) => app.site(|s| s.end_session_by_digest(d)),
            None => Ok(()),
        }
    };
    if let Err(e) = out {
        return AppError(e).into_response();
    }
    let mut res = Redirect::to("/").into_response();
    if let Ok(v) = header::HeaderValue::from_str(&cleared_cookie()) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

/// Change your own password. Needs the current one, so a borrowed session
/// cannot lock the owner out of their own account.
pub(crate) async fn do_password(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<PasswordForm>,
) -> Response {
    if let Some(r) = no_accounts(&app) {
        return r;
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let Some(account) = viewer.account.clone() else {
        return (StatusCode::UNAUTHORIZED, "sign in first").into_response();
    };
    if form.new != form.again {
        return (StatusCode::BAD_REQUEST, "those did not match").into_response();
    }
    // Proved and changed in one call, under the credential row's lock, so a
    // reset landing in between is not overwritten and no session is issued
    // as a side effect of checking (EQLDB-303). A disabled account is
    // refused there, as a sign-in would be.
    match app.site(|s| s.change_password(&account.id, &form.current, &form.new)) {
        Err(e) => return (StatusCode::BAD_REQUEST, format!("{e}")).into_response(),
        Ok(false) => {
            return (StatusCode::FORBIDDEN, "that is not the current password").into_response()
        }
        Ok(true) => {}
    }
    let mut res = Redirect::to("/account").into_response();
    if let Ok(v) = header::HeaderValue::from_str(&cleared_cookie()) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}
