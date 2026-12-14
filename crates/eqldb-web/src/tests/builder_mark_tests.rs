/// A builder that releases something records the release in `site`.
///
/// `promote_recipe`, `promote_raid` and `promote_quest` all set their
/// marks on `game.published`, which is the copy the reader's gate reads
/// and *not* the source. `eqldb-web --promote-content` ends by replacing
/// every row in `game.published` with what `site.marks` holds -- replace
/// and not merge, because replacing is what makes an un-mark work.
///
/// So a builder that promotes and does not `keep_mark` releases something
/// that goes back to held-back the next time content is laid down, with
/// nothing anywhere saying it happened. All three shipped that way; the
/// quest one was caught on eqldb-dev before it ever ran on production and
/// the other two had been live for a day.
///
/// Checked against the source rather than by running a promote, because
/// the failure needs two commands and a day apart to show itself, and the
/// thing that goes missing is one call.
/// Accepting a reading records the icon its window drew.
///
/// The icon travels on the reading now, and the whole value of that is
/// one call in the accept arm. Without it the number arrives, is stored,
/// is rendered on the review page and is thrown away at the moment
/// somebody says yes --- which is indistinguishable from the state this
/// replaced, where 30 of 59 published readings had no icon and every one
/// had been photographed with its icon in frame.
///
/// Checked against the source for the reason the test below is: the
/// failure is a missing call in a handler with no test harness, and what
/// goes wrong is silent.
/// A correction is a new reading, accepted the same way as any other.
///
/// Read from the source, because `review_act` has no harness. What goes
/// wrong is silent either way: amending the published row in place would
/// change it with nothing recording that it changed, and publishing the
/// new row by any route but `accept_reading` would skip laying it into
/// `game`, so the page would keep the mistake the editor just fixed.
#[test]
fn a_correction_is_a_new_reading_accepted_through_the_same_path() {
    let src: &str = &crate::source_text::whole();
    let i = src
        .find("async fn review_act(")
        .expect("review_act has moved");
    let rest = &src[i..];
    let body = &rest[..rest.find("\n}\n").expect("review_act has no end")];
    let fix = &body[body
        .find("State::Published {")
        .expect("no published branch")..];
    let fix = &fix[..fix
        .find("\n    }\n")
        .expect("the published branch has no end")];
    assert!(
        fix.contains(r#"action != "correct""#),
        "a published reading takes an action other than correct"
    );
    assert!(
        fix.contains("put_content(") && fix.contains("State::Review"),
        "a correction is not a new row"
    );
    assert!(
        fix.contains("accept_reading(&app, &viewer, &fixed.id"),
        "a correction is not accepted through accept_reading"
    );
    assert!(
        !fix.contains("amend_content("),
        "a published reading is amended in place"
    );
    assert!(
        body.contains(r#""accept" => accept_reading("#),
        "Accept does not go through accept_reading"
    );
}

#[test]
fn accepting_a_reading_records_the_icon_its_window_drew() {
    let src: &str = &crate::source_text::whole();
    // `accept_reading`, which both Accept and Correct go through, and
    // only that function: sliced to its own closing brace, so a match in
    // whatever the file puts after it cannot satisfy this.
    let i = src
        .find("\nfn accept_reading(")
        .expect("accept_reading has moved");
    let rest = &src[i..];
    let end = rest.find("\n}\n").expect("accept_reading has no end");
    let body = &rest[..end];
    assert!(
        body.contains("icon_is_certain()"),
        "review_act writes an icon without asking whether the match is \
             clear enough, so a hedge sprite at 0.47 becomes an item's icon"
    );
    assert!(
        body.contains("pick_icon(") && body.contains("set_icon_pick("),
        "review_act does not record the reading's icon on accept: the \
             number arrives, is rendered, and is dropped when somebody says yes"
    );
    // The source of truth first, then the cache. The other order shows
    // the icon and forgets it at the next publish, which is the failure
    // that cannot be seen.
    assert!(
        body.find("pick_icon(") < body.find("set_icon_pick("),
        "the cache is written before the decision it caches"
    );
    // And never over a decision somebody made by eye.
    assert!(
        body.contains("icon_pick(&item)?.is_some()"),
        "review_act replaces an existing pick, so an editor's chosen \
             sprite is overwritten by the next accepted window of that item"
    );
}

#[test]
fn every_builder_that_releases_records_it_where_it_survives() {
    let src: &str = &crate::source_text::whole();
    for head in [
        "async fn state_recipe(",
        "async fn state_raid(",
        "async fn state_quest(",
    ] {
        let i = src.find(head).unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &src[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        let body = &rest[..end];
        // Both halves, in the one body: the promote is what writes the
        // game copy and keep_mark is what writes the source. A body with
        // only the first is the bug this test is named for.
        assert!(
            body.contains("promote_"),
            "{head} does not promote anything; has this test's roster gone stale?"
        );
        assert!(
            body.contains("keep_mark("),
            "{head} promotes without keep_mark, so what it releases is \
                 un-released by the next --promote-content"
        );
    }
}
