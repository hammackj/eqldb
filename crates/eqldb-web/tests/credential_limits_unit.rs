//! Every route that can reach Argon2 refuses an oversized body first.
//!
//! `Site::sign_in` bounds the username and password it is given, which is the
//! check that matters and is tested where it lives. This is the outer one:
//! axum buffers a `Form` body before any handler sees it, at a 2 MiB default,
//! so without a route limit a stranger can make the server allocate two
//! megabytes per request whatever `sign_in` later does with it.
//!
//! Read out of the router rather than listed here, for the reason
//! `fail2ban_unit.rs` gives about its own list: a second hand-written copy is
//! a second thing to forget, and forgetting is the whole failure mode. A
//! third credential route added without a limit fails this test.

#[path = "common/source.rs"]
mod source;

/// Every handler file, not `main.rs` alone -- see `common/source.rs`.
fn main_rs() -> String {
    source::whole()
}

/// The handlers that put a caller-supplied password through Argon2.
///
/// `do_password` qualifies because it checks the *current* password by
/// calling `sign_in` — deliberately, so there is one verify path and not two,
/// which also means there is one place to bound and not two.
fn argon2_handlers(src: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (i, line) in src.lines().enumerate() {
        // `change_password` verifies with Argon2 too (EQLDB-303).
        if !line.contains("s.sign_in(") && !line.contains("s.change_password(") {
            continue;
        }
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
        if !name.is_empty() && !found.iter().any(|f| f == name) {
            found.push(name.to_string());
        }
    }
    assert!(
        found.len() >= 2,
        "expected at least do_login and do_password to reach Argon2, found {found:?}"
    );
    found
}

#[test]
fn every_route_that_reaches_argon2_caps_its_body() {
    let src = main_rs();
    let handlers = argon2_handlers(&src);

    for handler in &handlers {
        // The router spells these across several lines, so take the text
        // from the handler's `post(...)` to the end of that `.route(` call
        // and require the limit inside it.
        let needle = format!("axum::routing::post({handler})");
        let at = src
            .find(&needle)
            .unwrap_or_else(|| panic!("{handler} reaches sign_in but no POST route points at it"));
        let window = &src[at..src.len().min(at + 400)];
        let end = window.find("\n        .route(").unwrap_or(window.len());
        assert!(
            window[..end].contains("DefaultBodyLimit::max(FORM_BYTES)"),
            "the route for {handler} has no body limit, so axum will buffer up to its \
             2 MiB default before sign_in ever sees the credentials.\n  found: {}",
            &window[..end.min(200)]
        );
    }
}

/// And the cap is a credential-sized number, not an upload-sized one.
///
/// A limit large enough to stop mattering is the same as no limit, and it
/// would still pass the test above.
#[test]
fn the_form_cap_is_small_enough_to_be_worth_having() {
    let src = main_rs();
    let line = src
        .lines()
        .find(|l| l.trim_start().starts_with("const FORM_BYTES"))
        .expect("FORM_BYTES is gone");
    let value: usize = line
        .split('=')
        .nth(1)
        .and_then(|r| {
            let expr = r.trim().trim_end_matches(';').replace('_', "");
            // `8 * 1024` and friends, which is how the constant is written.
            expr.split('*')
                .map(|p| p.trim().parse::<usize>().ok())
                .try_fold(1usize, |acc, n| n.map(|n| acc * n))
        })
        .unwrap_or_else(|| panic!("cannot read a size out of {line:?}"));

    assert!(
        (256..=64 * 1024).contains(&value),
        "FORM_BYTES is {value}, which is not a credential form. Below 256 bytes it \
         would refuse a real login; above 64 KiB it is not a limit, it is a formality"
    );
}
