/// Accepting a reading puts it on the item's page, not in a queue.
///
/// The accept button used to move a row in `site` and stop. The reading
/// reached `game` on the next `--promote-content`, which is a batch job
/// somebody runs by hand -- so the honest description of the button was
/// *marks this for the next time anyone remembers*, and forty-one
/// accepted readings sat unseen because of it.
///
/// Checked against the source, like its neighbour below and for the same
/// reason: the failure needs a running server, a signed-in editor and a
/// reading in the queue to show itself, and what goes missing is a call.
///
/// Asserted three ways, because each is a different way to lose it. The
/// call has to be there; it has to be in the arm that runs on *accept*
/// rather than on save or reject; and the stamp has to follow it, or the
/// item is on its page and missing from every list that says what is new.
#[test]
fn accepting_a_reading_lays_it_down_there_and_then() {
    // The tests cut off, because this one names the things it is
    // counting and would otherwise count itself.
    let src: &str = &crate::source_text::code();
    // `accept_reading`, which Accept and Correct both call, to its own
    // closing brace. It was the accept arm to the next arm, and before
    // that `i + 2_000`, which had to be raised every time the arm gained
    // a paragraph and went red on a call that was there.
    let i = src
        .find("\nfn accept_reading(")
        .expect("accept_reading has moved");
    let arm = &src[i..][..src[i..].find("\n}\n").expect("accept_reading has no end")];
    assert!(
        src.contains(r#""accept" => accept_reading("#),
        "the accept arm no longer goes through accept_reading"
    );
    assert!(
        arm.contains("lay_down_reading"),
        "accepting a reading no longer lays it into `game`, so it goes live \
             only when somebody next runs --promote-content"
    );
    assert!(
        arm.contains("stamp_new_items"),
        "a reading laid down without the stamp is on its item's page and in \
             none of the lists that announce new items"
    );
    // And the one function both callers must share, so the accept button
    // and the batch job cannot drift into writing different rows.
    assert_eq!(
        src.matches("fn lay_down_reading(").count(),
        1,
        "there is more than one way to lay a reading down"
    );
    assert_eq!(
        src.matches("lay_down_reading(").count(),
        3,
        "lay_down_reading has gained or lost a caller: it should be its own \
             definition, promote_overlay, and the accept button"
    );
    // And the index that decides whether anything links to it.
    //
    // Laying the reading down is not the whole job. `views::is_page` reads
    // a slug index, and until 9 Sep that index was a `OnceLock` filled
    // before serving --- correct while a reading only reached `game`
    // through `--promote-content`, because that job runs beside a deploy
    // and a deploy restarts the process. The line above ended that. On
    // production the first 40 items laid down this way existed, answered
    // at their own URLs, and were named in plain text on every page that
    // mentioned them, for as long as the server kept running.
    //
    // Here rather than as a render test for the same reason as the rest of
    // this module, plus one of its own: `learn_slugs` writes a process-wide
    // static, and a test that filled it would race every other test in this
    // binary --- all of which turn on the index being empty, deliberately,
    // so an unknown name renders as no link rather than a wrong one.
    assert!(
        arm.contains("learn_slugs"),
        "the accept arm lays the reading down and does not re-learn the \
             slugs, so the item is live and nothing on the site links to it \
             until somebody restarts the server"
    );
}

/// Every path that mints a page key re-reads the index.
///
/// The accept button was found doing this wrong on production and fixed;
/// the quest builder had the same hole and nobody had looked, because a
/// quest written in the builder is rarer than an item accepted in review
/// and the symptom is a name rendered flat rather than an error.
///
/// Written as a roster rather than two asserts so that the next runtime
/// write to a `page_keys` kind is a line here, not a rediscovery. Anything
/// that writes `game.items`, `game.quests`, `game.creatures`, `game.zones`
/// or the six smaller kinds belongs in it.
///
/// Source-read for the same reason as its neighbour: `learn_slugs` writes
/// a process-wide static that every other test in this binary needs empty.
#[test]
fn everything_that_mints_a_page_key_relearns_the_slugs() {
    let src: &str = &crate::source_text::code();
    for (head, mints) in [
        ("async fn state_quest(", "a quest name"),
        (
            "\nfn accept_reading(",
            "an item accepted or corrected in review",
        ),
    ] {
        let i = src.find(head).unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &src[i + head.len()..];
        // To the function's own closing brace: `\nasync fn ` alone would
        // run past a plain `fn` into whatever follows it.
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        let body = &rest[..end];
        assert!(
            body.contains("relearn_slugs("),
            "{head} writes {mints} into `game` and does not re-read the slug \
                 index, so the page answers at its own URL and nothing on the \
                 site links to it until somebody restarts the server"
        );
    }
}

/// Every table the site may write is one the promoter lays again.
///
/// `quests` and `quest_items` were granted to `eqldb_web` and written by
/// the quest builder from the day it shipped, and neither `clear_overlay`
/// nor `promote_overlay` knew about them. A publish replaces the whole
/// game schema from the bundles, so a walkthrough typed into the builder
/// was dropped by the next one -- while `site.content` still held it and
/// the marks still said released and verified. What a reader saw was a
/// quest marked **verified** with nothing written on it.
///
/// Checked against the source rather than by running a publish, because
/// the failure needs a deploy and a publish to show itself and the thing
/// that goes missing is a name in a list.
///
/// `published` and `item_flags` are the marks, which are replaced by
/// their own path at the end of `promote_overlay` and deliberately not
/// cleared with the rows -- see `clear_overlay`. `item_icons` is the
/// picker's, written when a pick is made rather than laid from content.
///
/// The four item tables are the exception this test's rule cannot cover,
/// and they are exempted rather than added because clearing them would
/// be the bug. `promote_item` writes under the contributor who
/// photographed the window, beside the readings their bundles carry and
/// indistinguishable from them, so `clear_overlay` naming `item_facts`
/// would delete ingested data on every promote. What it costs is stated
/// on `Store::promote_item`: a reading unpublished on the site stays in
/// `game` until something removes it by name.
#[test]
fn every_overlay_table_is_one_the_promoter_lays_again() {
    let src = include_str!("../../../eqldb-core/src/store/items/overlay.rs");
    let i = src
        .find("pub fn clear_overlay")
        .expect("clear_overlay has moved");
    let body = &src[i..i + 600];
    for t in eqldb_core::pg::OVERLAY_TABLES {
        if matches!(
            t,
            "published"
                | "item_flags"
                | "item_icons"
                | "item_facts"
                | "item_facts_stats"
                | "item_augments"
                | "item_effects"
        ) {
            continue;
        }
        assert!(
            body.contains(&format!("\"{t}\"")),
            "{t} is granted to the site and `clear_overlay` does not clear it, \
                 so a row written there is never laid again after a publish"
        );
    }
}

/// And every kind of content is promoted, not just the first two.
///
/// The other half of the same bug: a kind cleared but never re-promoted
/// is a kind that a publish deletes for good.
#[test]
fn every_content_kind_the_overlay_owns_is_promoted() {
    let src: &str = &crate::source_text::whole();
    let i = src
        .find("fn promote_overlay")
        .expect("promote_overlay has moved");
    let body = &src[i..i + 4000];
    // No exemptions any more. `item` and `task` were skipped here from
    // the day the test was written, with the note that a reading "becomes
    // a bundle field on the workstation" -- which was true and was the
    // problem: 41 accepted readings were sitting on the site waiting for
    // a workstation pull that had never once run. Both are promoted now.
    for kind in eqldb_core::site::content::KINDS {
        let want = kind.to_uppercase();
        assert!(
            body.contains(&format!("content::{want}")),
            "`site.content` holds {kind} rows and `promote_overlay` does not \
                 lay them, so the next publish drops every one of them"
        );
    }
}
