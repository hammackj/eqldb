//! The request path actually notes that a session was used.
//!
//! This test exists because of what it is guarding against, which is not a
//! bug in any function. `Site::touch_session` was written, was documented as
//! what keeps `last_seen` current, was covered by its own unit test — and had
//! no caller outside the tests. Every session on the account page had
//! therefore been "last seen" at the instant it was issued, for as long as
//! the feature had existed, and nothing anywhere failed.
//!
//! A unit test on the core function cannot catch that: the function was
//! always correct. What was missing was the call. So this asserts the call,
//! from the one place a request resolves a session.
//!
//! `sweep_sessions` was in the same state and is covered differently — it is
//! called by `issue_session`, in core, where a core test can see it.

#[path = "common/source.rs"]
mod source;

/// Every handler file, not `main.rs` alone -- see `common/source.rs`.
fn main_rs() -> String {
    source::whole()
}

/// The body of `Viewer::from_request_parts`, which is where a cookie becomes
/// an account and so the only place that knows a session was used.
///
/// Comment lines are stripped. Without that, this file asserts almost
/// nothing: the first version passed against an extractor with the call
/// deleted, because the *comment* above the call still named the function.
/// A test that a word appears somewhere is not a test that anything happens.
fn viewer_extractor(src: &str) -> String {
    let at = src
        .find("impl FromRequestParts<App> for Viewer")
        .expect("the Viewer extractor is gone, and with it the only place a session is resolved");
    let rest = &src[at..];
    let end = rest.find("\n}\n").map(|e| e + 3).unwrap_or(rest.len());
    rest[..end]
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn resolving_a_session_notes_that_it_was_used() {
    let body = viewer_extractor(&main_rs());

    assert!(
        body.contains("note_session_use"),
        "the Viewer extractor reads a session and does not note that it was used, so \
         every row on the account page will report the moment it was issued and a \
         reader cannot tell which session is not theirs.\n\n{body}"
    );

    // And through the throttled call, not the raw one. `touch_session` writes
    // unconditionally; on a request path that is an UPDATE per page view.
    assert!(
        !body.contains("touch_session"),
        "the extractor calls `touch_session` directly, which has no throttle -- \
         every page a signed-in reader loads becomes a write. `note_session_use` \
         is the one that decides whether the write is worth doing."
    );
}

/// Failing to record the visit does not refuse the visit.
///
/// Housekeeping on a request path has to be unable to break the request. The
/// extractor's own comment says a database failure here is "a reader who is
/// not signed in, not a 500"; the same has to be true one line later.
#[test]
fn a_failed_note_does_not_cost_the_reader_their_page() {
    let body = viewer_extractor(&main_rs());
    let line = body
        .lines()
        .find(|l| l.contains("note_session_use"))
        .expect("checked by the test above");

    // The call is one line, so the shape of that line is the property: its
    // error is handled where it is made, rather than left to a `?`.
    assert!(
        line.starts_with("if let Err(") || line.starts_with("let _ ="),
        "the result of noting a session use is not swallowed where it is made, so \
         a write failure here could turn a served page into a 500 for the sake of \
         a timestamp.\n  line: {line}"
    );
    assert!(
        !line.contains(")?"),
        "noting a session use propagates its error, which makes recording the \
         visit able to refuse the visit.\n  line: {line}"
    );
}
