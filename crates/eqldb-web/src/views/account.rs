//! Signing in, and the account page.
//! Moved out of views.rs by EQLDB-204.

use super::*;

pub struct Csrf<'a>(pub Option<&'a str>);

impl Csrf<'_> {
    /// Goes inside every `method="post"` form. `Viewer::csrf_ok` is the
    /// other half; the two are useless apart, which is why the doc on each
    /// names the other.
    pub fn field(&self) -> Markup {
        html! {
            @if let Some(t) = self.0 {
                input type="hidden" name="csrf" value=(t);
            }
        }
    }
}

/// The sign-in form.
///
/// One page rather than a link in the top bar, reached at `/account`, which
/// is also where somebody already signed in lands. That keeps the nav out of
/// it: `layout` is called from three places and `page` from fifty, and none
/// of them knows who is reading. When the editor surface needs a name in the
/// corner it can thread one through; a link that says "Sign in" to somebody
/// who already is would be worse than no link.
pub fn sign_in(failed: bool, next: Option<&str>) -> Markup {
    html! {
        h1 { "Sign in" }
        @if failed {
            // One message for every reason, matching what the server does.
            // Saying "no such account" here would hand a stranger a way to
            // ask which names exist, one guess at a time.
            p.warn role="alert" { "That did not work. Check the name and the password." }
        }
        form method="post" action="/login" .signin {
            @if let Some(n) = next {
                input type="hidden" name="next" value=(n);
            }
            label for="u" { "Name" }
            input #u type="text" name="username" autocomplete="username"
                  autocapitalize="none" spellcheck="false" required autofocus;
            label for="p" { "Password" }
            input #p type="password" name="password" autocomplete="current-password" required;
            button type="submit" { "Sign in" }
        }
        p.note {
            "There is no signup. Accounts are made by an administrator, and "
            "there is no password reset by email — ask whoever made yours."
        }
    }
}

/// One person's own account page.
///
/// `sessions` is (this one?, issued, last seen, user agent).
pub fn account(
    name: &str,
    role: &str,
    created: &str,
    sessions: &[(bool, String, String, String)],
    // Whether to offer the token page. Passed rather than derived from
    // `role`, because it also depends on this server taking uploads at all —
    // a link to a page that answers 404 is worse than no link.
    tokens: bool,
    csrf: Option<&str>,
) -> Markup {
    html! {
        h1 { (name) }
        p {
            "Signed in as " strong { (name) } ", with " strong { (role) } " rights. "
            "Account made " (created) "."
        }

        form method="post" action="/logout" {
            @if let Some(t) = csrf { input type="hidden" name="csrf" value=(t); }
            button type="submit" { "Sign out" }
        }

        p.note {
            a href="/admin" { "Editing" }
            " — every queue and builder on this site, and what is waiting in each."
        }

        @if tokens {
            p.note {
                a href="/admin/tokens" { "Upload tokens" }
                " — issue one for a program that sends logs, screenshots or "
                "item windows here, such as eqlparser's screenshot reader."
            }
        }

        h2 { "Where you are signed in" }
        @if sessions.is_empty() {
            p.note { "Nowhere — which cannot be true if you are reading this." }
        } @else {
            table {
                thead { tr { th { "Started" } th { "Last used" } th { "Browser" } } }
                tbody {
                    @for (here, issued, seen, ua) in sessions {
                        tr {
                            td { (issued) @if *here { " " span.tag { "this one" } } }
                            td { (seen) }
                            // The client's own string, escaped by maud, and
                            // truncated when it was stored. It is shown so a
                            // session you do not recognise is recognisable as
                            // one you do not recognise.
                            td.dim { (ua) }
                        }
                    }
                }
            }
            form method="post" action="/logout" {
                @if let Some(t) = csrf { input type="hidden" name="csrf" value=(t); }
                input type="hidden" name="everywhere" value="1";
                button type="submit" { "Sign out everywhere" }
            }
        }

        h2 { "Change your password" }
        form method="post" action="/account/password" .signin {
            @if let Some(t) = csrf { input type="hidden" name="csrf" value=(t); }
            label for="cur" { "Current password" }
            input #cur type="password" name="current" autocomplete="current-password" required;
            label for="new" { "New password" }
            input #new type="password" name="new" autocomplete="new-password" required;
            label for="again" { "New password again" }
            input #again type="password" name="again" autocomplete="new-password" required;
            button type="submit" { "Change it" }
        }
        p.note { "Changing it signs you out everywhere, including here." }
    }
}

/// What a page says when it needs a sign-in that is not there.
///
/// 404 and not 403, matching every other closed door on this site: a path a
/// reader may not use is a path this site does not have, as far as they can
/// tell. The difference is that this one offers the way in, because the
/// reader following a link to the recipe builder is usually somebody who has
/// an account and is not signed in.
pub fn needs_sign_in(what: &str, next: &str) -> Markup {
    html! {
        h1 { "Not open" }
        p { (what) " is for editors." }
        p { a href=(format!("/account?next={}", enc(next))) { "Sign in" } " if you have an account." }
    }
}
