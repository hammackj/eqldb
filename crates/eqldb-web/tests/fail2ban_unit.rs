//! What the jails watch, held against what the site exposes.
//!
//! `deploy/fail2ban/eqldb-auth.conf` names the endpoints whose refusals count
//! towards a ban. It names them as a whole-URI alternation, so an endpoint
//! missing from it is simply not watched — and nothing anywhere fails when
//! one is added to the router and not to the filter. It is silent in both
//! directions, which is the kind of gap that is only ever found by looking.
//!
//! Two were missing when this file was written. `/api/shots/zip` had never
//! been in it: the pattern matched `/api/shots` up to a closing quote, and
//! `shots` does not match `shots/zip`. `/api/bundle` shipped the same day the
//! endpoint did and was not added.

use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "common/source.rs"]
mod source;

fn read(rel: &str) -> String {
    let p = repo().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}

/// The POST routes whose handler goes through `admitted()`.
///
/// Read out of the router rather than listed here, so that adding an endpoint
/// is what makes this test notice it. A second hand-written list would be a
/// second thing to forget, which is the fault this test exists to catch.
fn token_gated_routes() -> Vec<String> {
    let src = source::whole();

    // Which handlers call the admission gate.
    let mut gated: Vec<&str> = Vec::new();
    for (i, line) in src.lines().enumerate() {
        if !line.contains("admitted(&app") {
            continue;
        }
        // Walk back to the enclosing `async fn NAME(`.
        let above: Vec<&str> = src.lines().take(i).collect();
        let name = above
            .iter()
            .rev()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("async fn ")
                    .map(|r| r.split('(').next().unwrap_or(""))
            })
            .unwrap_or_else(|| panic!("no enclosing `async fn` above line {}", i + 1));
        assert!(!name.is_empty(), "unnamed handler above line {}", i + 1);
        gated.push(name);
    }
    assert!(
        gated.len() >= 4,
        "expected at least the four upload endpoints to be token-gated, found {gated:?}"
    );

    // And which routes point at them.
    //
    // Both verbs. `POST` was the only one when every token-gated endpoint
    // took a body, and it stopped being the only one when the review queue
    // added two reads a token opens -- `/api/readings/known` and
    // `/api/readings/verdicts`. A caller guessing tokens against those is
    // refused at the same lookup, before the same limiter, so they need the
    // same jail; a POST-only scan would have found their handlers, not found
    // their routes, and failed the count assertion below rather than the
    // useful one -- which is what happened.
    //
    // Over the source with its whitespace collapsed, not line by line:
    // rustfmt puts a long `.route(` on three lines, and a line scan then
    // finds the path without its handler and drops the route.
    let flat = src.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut routes = Vec::new();
    for rest in flat.split(".route(").skip(1) {
        // `.route( "/api/…"` once rustfmt has broken the call: the space is
        // where the newline was.
        let Some(rest) = rest.trim_start().strip_prefix('"') else {
            continue;
        };
        let Some((path, tail)) = rest.split_once("\",") else {
            continue;
        };
        let handler = ["routing::post(", "get(", "post("]
            .iter()
            .find_map(|verb| tail.split(verb).nth(1))
            .and_then(|t| t.split(&[')', '.'][..]).next())
            .unwrap_or("")
            .trim();
        if gated.contains(&handler) {
            routes.push(path.to_string());
        }
    }
    assert_eq!(
        routes.len(),
        gated.len(),
        "every gated handler should have exactly one route: handlers {gated:?}, routes {routes:?}"
    );
    routes
}

/// Every endpoint behind a bearer token is watched by the auth jail.
///
/// The jail is what meters an address offering tokens this site does not
/// know. The app cannot: its rate limiter is keyed by *contributor*, which
/// only exists once a token has been recognised, so a caller guessing tokens
/// is refused at the lookup and never reaches the thing that would count it.
/// An unwatched write endpoint is therefore not rate-limited at all against a
/// stranger — which is precisely the case `/api/bundle` was in.
#[test]
fn the_auth_jail_watches_every_token_gated_endpoint() {
    let conf = read("deploy/fail2ban/eqldb-auth.conf");
    let failregex = conf
        .lines()
        .find(|l| l.trim_start().starts_with("failregex"))
        .expect("eqldb-auth.conf has no failregex line");

    for path in token_gated_routes() {
        // The pattern spells the paths inside an alternation without the
        // leading `/api/`, so match on the distinctive tail rather than
        // reimplementing the regex.
        let tail = path.strip_prefix("/api/").unwrap_or(&path);
        assert!(
            failregex.contains(&format!("{tail}|")) || failregex.contains(&format!("{tail})")),
            "{path} takes a bearer token and is not in the eqldb-auth failregex, so \
             an address offering bad tokens to it is never counted.\n  failregex: {failregex}"
        );
    }
}

/// The login form is watched too, and for a different reason.
///
/// A token is 32 random bytes and will not be guessed. A password is a
/// person's. `do_login` answers 401 rather than a 200 page saying "that did
/// not work" specifically so that fail2ban, which reads Caddy's access log
/// and cannot see inside a page, can tell a refusal from a success.
#[test]
fn the_login_form_is_watched_and_answers_a_status_the_jail_can_see() {
    let conf = read("deploy/fail2ban/eqldb-auth.conf");
    assert!(
        conf.contains("/login"),
        "the login form is not in the auth jail"
    );
    // 401 and 403 are the two the pattern accepts.
    assert!(
        conf.contains("40[13]"),
        "the jail no longer matches the statuses the app answers with"
    );

    let src = source::whole();
    let login = src
        .split("async fn do_login")
        .nth(1)
        .expect("do_login is gone");
    let body = &login[..login.len().min(4000)];
    assert!(
        body.contains("UNAUTHORIZED"),
        "do_login stopped answering 401, which is the only thing the jail can see. \
         See eqldb-auth.conf, which says so."
    );
}
