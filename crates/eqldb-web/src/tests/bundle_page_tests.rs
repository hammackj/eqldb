/// The inspector looks; it does not ingest.
///
/// The boundary this is protecting is not a style preference. `eqldb-web`
/// connects as `eqldb_web`, which holds `INSERT` on eight named tables in
/// `game` and on none of the thirty-four a bundle writes, and
/// `postgres-setup.sh` states the reason in as many words --- *what a
/// bundle says is the importer's to write, and a form on a page must not
/// be able to reach it.* A handler that called an ingest would not
/// compile into a working page; it would compile into a 500 on
/// production and pass every test on a SQLite workstation, which is the
/// same shape as `/recipe-builder` shipping broken.
///
/// So it is checked here, where it is cheap, rather than discovered
/// there.
#[test]
fn the_bundle_pages_only_read() {
    let src: &str = &crate::source_text::whole();
    for head in ["async fn bundle_queue(", "async fn bundle_one("] {
        let i = src.find(head).unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &src[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        let body = &rest[..end];
        for forbidden in [
            "with_mut",
            ".ingest(",
            "ingest_dry",
            "promote_",
            "lay_down_",
        ] {
            assert!(
                !body.contains(forbidden),
                "{head} reaches `{forbidden}`, and the web credential cannot \
                     write what a bundle says"
            );
        }
    }
}

/// Both are gated, and gated before anything else runs.
///
/// Per-request rather than per-process: `EQLDB_SHOW_UNPUBLISHED` makes a
/// server with no accounts an editor, so a gate that trusted the process
/// would open this to a reader on exactly the deployment that has no
/// accounts to check.
#[test]
fn both_bundle_pages_are_editor_gated() {
    let src: &str = &crate::source_text::whole();
    for head in ["async fn bundle_queue(", "async fn bundle_one("] {
        let i = src.find(head).expect("the handler");
        let rest = &src[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        let body = &rest[..end];
        assert!(
            body.contains("app.site.is_none() || !viewer.editor()"),
            "{head} is not gated on the viewer"
        );
    }
}

/// Neither half of the path is trusted to stay inside `uploads/`.
///
/// `who` becomes a directory and `id` becomes a filename. A contributor
/// name is checked as a directory everywhere else it is used, and the
/// bundle id is a content digest that has no business holding a
/// separator; taken on trust, the pair serves any file the process can
/// read.
#[test]
fn the_path_is_checked_before_it_becomes_one() {
    let src: &str = &crate::source_text::whole();
    let i = src.find("async fn bundle_one(").expect("the handler");
    let rest = &src[i..];
    let end = rest.find("\nasync fn ").unwrap_or(rest.len());
    let body = &rest[..end];
    let checks = body.matches("name_is_a_safe_directory").count();
    assert_eq!(
        checks, 2,
        "both `who` and `id` have to be checked, and {checks} call(s) are here"
    );
    assert!(
        body.find("name_is_a_safe_directory").unwrap() < body.find(".join(&who)").unwrap(),
        "the check runs after the path is built, which is not a check"
    );
}

/// The page says which way the contract runs, in words, both ways.
///
/// `complete` is one boolean and the entire contract: true and the
/// contributor's rows are re-laid from the document, false and nothing is
/// removed. An operator deciding whether to run the importer is deciding
/// on that sentence, so it is asserted rather than left to the markup.
#[test]
fn the_page_says_whether_it_replaces_or_merges() {
    use eqldb_core::store::{BundlePreview, Section};
    let mut p = BundlePreview {
        contributor: "somebody".into(),
        generator: "eqldb-export 0.18.0".into(),
        generated_at: 1_788_000_000,
        complete: false,
        sections: vec![Section {
            label: "drops",
            table: "drops",
            carried: 7,
            held: 3,
        }],
        new_items: vec!["cloak of flames".into()],
        new_creatures: Vec::new(),
        new_zones: Vec::new(),
        roster: None,
        shared_logs: Vec::new(),
    };

    let undecided = crate::views::Decided {
        decision: "",
        why: "",
        when: "",
        ingested: false,
    };
    // No readings: this fixture is the sender's first bundle, which is
    // the state the page has to render without claiming anything.
    let merging = crate::views::bundle("somebody", "abc", &p, &[], &undecided, None).into_string();
    assert!(
        merging.contains("Nothing to compare against yet"),
        "a first bundle must say it has no history, not imply it is normal: {merging}"
    );
    assert!(merging.contains("not complete"), "{merging}");
    assert!(merging.contains("removes nothing"), "{merging}");
    assert!(
        merging.contains("cloak of flames"),
        "a new item is not named"
    );

    p.complete = true;
    let replacing =
        crate::views::bundle("somebody", "abc", &p, &[], &undecided, None).into_string();
    assert!(replacing.contains("replace"), "{replacing}");
    // And it says where the removal check actually happens, because this
    // page cannot run it.
    assert!(replacing.contains("tenth"), "{replacing}");
}

/// A rejected bundle is not counted as work the worker still has to do.
///
/// The summary line used to say "decided and not yet folded in", which
/// counted the accepted and the rejected together --- so a queue whose
/// every remaining bundle had been turned away read as a queue with work
/// left in it, and the operator's next question ("what is the worker
/// waiting for?") had no answer on the page. Rejected is terminal and now
/// says so.
#[test]
fn the_summary_separates_rejected_from_still_to_come() {
    use eqldb_core::site::decisions;
    let row = |decision: &str, ingested: &str| crate::views::Sent {
        decision: decision.into(),
        who: "somebody".into(),
        id: format!("{decision}{ingested}"),
        received: "2026-09-08 18:00".into(),
        generated: "2026-09-08 17:55".into(),
        generator: "eqldb-export 0.18.0".into(),
        size: "1 KB".into(),
        ingested: ingested.into(),
        on_disk: true,
        odd: Vec::new(),
    };
    let page = crate::views::bundles(&[
        row("", ""),
        row(decisions::ACCEPTED, ""),
        row(decisions::REJECTED, ""),
        row(decisions::REJECTED, ""),
        row(decisions::ACCEPTED, "2026-09-08 18:01"),
    ])
    .into_string();

    assert!(page.contains("1 waiting for a decision"), "{page}");
    assert!(page.contains("1 accepted and not yet folded in"), "{page}");
    assert!(page.contains("2 rejected"), "{page}");
    assert!(page.contains("1 already folded in"), "{page}");
    // Nothing stands out here, and the page must not imply otherwise.
    assert!(
        !page.contains("unlike its sender"),
        "a queue with no marked bundle claimed one: {page}"
    );
}

/// The queue points at the bundle worth opening first.
///
/// The whole argument for reviewing every submission is that somebody
/// looks; a list of twenty rows that all read alike is a list nobody
/// looks at twice. The mark is the difference between a review screen and
/// a formality, so it is asserted rather than left to the markup --- and
/// so is its absence above.
#[test]
fn the_queue_says_which_one_to_open_first() {
    let row = |id: &str, odd: &[&str]| crate::views::Sent {
        decision: String::new(),
        who: "somebody".into(),
        id: id.into(),
        received: "2026-09-08 18:00".into(),
        generated: "2026-09-08 17:55".into(),
        generator: "eqlparserd 0.1.0".into(),
        size: "700 KB".into(),
        ingested: String::new(),
        on_disk: true,
        odd: odd.iter().map(|s| (*s).to_string()).collect(),
    };
    let page =
        crate::views::bundles(&[row("ordinary", &[]), row("odd", &["drops ×11"])]).into_string();
    assert!(page.contains("1"), "{page}");
    assert!(page.contains("unlike its sender's other bundles"), "{page}");
    assert!(
        page.contains("drops ×11"),
        "the mark is not on the row: {page}"
    );
    // And it is a prompt, not a verdict --- the page says so, because an
    // operator who reads it as an accusation will start ignoring it.
    assert!(page.contains("prompt, not a verdict"), "{page}");
}

/// A reading turns into the few words a queue row has.
#[test]
fn a_reading_is_said_in_a_table_cell() {
    use crate::views::odd_says;
    use eqldb_core::site::census::Reading;

    // The table's reader-facing label, not the table name.
    assert_eq!(
        odd_says(
            "kills",
            &Reading::Above {
                median: 10,
                times: 11.0
            }
        ),
        "kill tallies ×11"
    );
    assert_eq!(
        odd_says(
            "drops",
            &Reading::Below {
                median: 900,
                times: 0.0
            }
        ),
        "drops gone"
    );
    assert_eq!(
        odd_says(
            "drops",
            &Reading::Below {
                median: 900,
                times: 0.1
            }
        ),
        "drops 1/10"
    );
    assert_eq!(odd_says("quests", &Reading::Appeared), "quests new");
    // A table with no section of its own falls back to its own name
    // rather than vanishing from the row.
    assert_eq!(odd_says("nonesuch", &Reading::Appeared), "nonesuch new");
}
