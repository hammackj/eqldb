//! Upload tokens, issued from the browser instead of a shell on the server.
//!
//! A contributor token is what `POST /api/shots`, `/api/bundle` and
//! `/api/readings` accept (and `/api/logs`, until it was removed on 12 Nov
//! 2026), and until now the only way to get one was
//! `eqldb-web --issue-token WHO` run on the host. That is fine for inviting a
//! person once and wrong for a program that needs one on somebody's own
//! machine: `eqlparserd` reads screenshots and sends the item windows here,
//! and asking its user to ssh somewhere to start doing that is asking them not
//! to.
//!
//! # Why this is admin-only
//!
//! A token is an invitation to write to this site, and handing one out is the
//! same class of act as making an account — which is [`Role::Admin`]'s whole
//! definition. It is deliberately not something a contributor can mint for
//! themselves: their account says they may upload *as themselves*, and a token
//! names a contributor, which is to say it decides where the files land, whose
//! quota they spend and whose name goes on them.
//!
//! [`Role::Admin`]: eqldb_core::site::Role::Admin
//!
//! # The value exists for one render
//!
//! Only a digest is stored, so the page that issues a token is the only place
//! it will ever be shown. That page is sent `no-store`, and it says so in
//! words rather than leaving somebody to discover it by coming back.

use maud::{html, Markup};

/// One row of the list: who, when it was issued, when it was last used, and
/// when it stops working.
pub struct Held {
    pub who: String,
    pub issued: String,
    pub used: String,
    pub expires: String,
    /// Whether `expires` is in the past. Kept apart from the text because a
    /// dead token still has to be listed — it is the explanation for a program
    /// that has started being refused.
    pub dead: bool,
}

/// How long a new token may last. The value is what `span_seconds` parses,
/// empty for never.
pub const SPANS: [(&str, &str); 5] = [
    ("", "never"),
    ("30d", "30 days"),
    ("90d", "90 days"),
    ("52w", "a year"),
    ("7d", "a week"),
];

pub fn tokens(
    held: &[Held],
    suggested: &str,
    fresh: Option<(&str, &str, &str)>,
    problem: Option<&str>,
    csrf: Option<&str>,
) -> Markup {
    html! {
        h1 { "Upload tokens" }
        p {
            "A token lets a program write to this site — send a log, a "
            "screenshot, a bundle, or an item window for review. It is not an "
            "account and it cannot read anything: it names a contributor, and "
            "that is the name the uploads are filed under."
        }

        @if let Some((who, token, note)) = fresh {
            section.fresh {
                h2 { "The token for " (who) }
                p.once { "This is the only time it will be shown." }
                pre.token { code { (token) } }
                p { (note) }
                p.note {
                    "Paste it into the program that needs it. In eqlparser: "
                    "Settings → " strong { "eqldb upload token" } ". Do not put it "
                    "on a command line — " code { "/proc/<pid>/cmdline" } " is "
                    "readable by every account on the machine and the "
                    "environment is not."
                }
            }
        }

        @if let Some(why) = problem {
            p.problem { (why) }
        }

        h2 { "Issue one" }
        form method="post" action="/admin/tokens" .tokenform {
            @if let Some(t) = csrf { input type="hidden" name="csrf" value=(t); }
            input type="hidden" name="action" value="issue";
            label for="who" { "Contributor" }
            input #who type="text" name="who" value=(suggested) required
                  maxlength="64" autocomplete="off"
                  pattern="[A-Za-z0-9_.-]+"
                  title="letters, digits, dot, dash and underscore — it becomes a directory";
            label for="span" { "Lasts" }
            select #span name="span" {
                @for (value, label) in SPANS {
                    option value=(value) { (label) }
                }
            }
            button type="submit" { "Issue" }
        }
        p.note {
            "The name becomes a directory under " code { "uploads/" } ", so it is "
            "letters, digits, dot, dash and underscore. Issuing a second token "
            "for a name that already has one " strong { "replaces" } " it — which "
            "is how a leaked token is rotated."
        }

        h2 { "Tokens that exist" }
        @if held.is_empty() {
            p.note { "None. Nothing can upload to this site." }
        } @else {
            table {
                thead {
                    tr {
                        th { "Contributor" } th { "Issued" }
                        th { "Last used" } th { "Until" } th { }
                    }
                }
                tbody {
                    @for h in held {
                        tr {
                            td { (h.who) }
                            td { (h.issued) }
                            // "never" rather than a date, because a token
                            // issued and never used is the interesting row:
                            // it usually means the value never arrived where
                            // it was going.
                            td.dim { (h.used) }
                            td { (h.expires) @if h.dead { " " span.tag { "expired" } } }
                            td {
                                form method="post" action="/admin/tokens" {
                                    @if let Some(t) = csrf {
                                        input type="hidden" name="csrf" value=(t);
                                    }
                                    input type="hidden" name="action" value="revoke";
                                    input type="hidden" name="who" value=(h.who);
                                    button type="submit" { "Revoke" }
                                }
                            }
                        }
                    }
                }
            }
        }
        p.note {
            "Only a digest of each token is kept, so none of these can be shown "
            "again. Revoking one stops it at once; the files it already sent stay."
        }
    }
}
