/// The numbered rows survive the form, in order, with the gaps closed.
///
/// This is the failure the row scheme exists to prevent and the one that
/// would not look like a failure: a flat HTML form sends `step=a&step=b`
/// and `serde_urlencoded` keeps only the last, so a six-step walkthrough
/// saves as a one-step one and the page shows a plausible short quest.
/// `serde(flatten)` into a map is what makes `step1..step10` reachable,
/// and a rename that broke it would break it quietly.
#[test]
fn the_numbered_rows_come_back_as_a_list() {
    let body = "name=Test+of+Brass&giver=Guard+Halfshield&zone=Freeport                    &classes=Paladin%2C+Cleric                    &step1=Hail+him&step3=Bring+the+brass&step7=Hail+him+again                    &item1=Brass+Ingot+x4&item2=A+Letter                    &oneof1=A+Brass+Ring&oneof2=A+Brass+Torc                    &reward=A+Brass+Medallion&task=1";
    let form: super::QuestForm = serde_urlencoded::from_str(body).expect("parses");
    let q = form.into_quest();

    assert_eq!(q.name, "Test of Brass");
    assert_eq!(
        q.steps,
        vec!["Hail him", "Bring the brass", "Hail him again"],
        "the rows keep their order and the blank ones close up"
    );
    assert_eq!(q.items, vec!["Brass Ingot x4", "A Letter"]);
    assert_eq!(q.reward_one_of, vec!["A Brass Ring", "A Brass Torc"]);
    assert_eq!(q.classes, vec!["Paladin", "Cleric"], "split on the comma");
    assert!(q.task, "a checkbox that was ticked");
    assert!(
        !q.weekly,
        "and one that was not, which sends nothing at all"
    );
}

/// The two fields the builder refuses to take stay empty.
///
/// Dialogue is what the client printed and the coin figures are what
/// somebody watched happen more than once. Neither is a thing a form can
/// state, and a form that quietly grew a field for one of them would put
/// a remembered line on a page beside captured ones with nothing to tell
/// them apart.
#[test]
fn the_builder_does_not_invent_evidence() {
    let form: super::QuestForm =
        serde_urlencoded::from_str("name=Test+of+Brass&reward=A+Brass+Medallion").expect("parses");
    let q = form.into_quest();
    assert!(
        q.dialogue.is_empty(),
        "dialogue comes out of a log, not a box"
    );
    assert!(
        q.reward_coin.is_none(),
        "the coin figures are watched, not stated"
    );
    assert!(
            !q.verified,
            "the row's own verified column is a bundle's claim; releasing sets              the editorial mark instead"
        );
}

/// The builder is behind the editor gate on both verbs.
///
/// A GET that renders the form to anybody would leak the shape of what is
/// unreleased; a POST that took one would let anybody write `game.quests`
/// through the grant added for this page. Checked against the source
/// because both are one `if` and neither has a test that would notice.
#[test]
fn both_halves_are_gated() {
    let src: &str = &crate::source_text::whole();
    for head in ["async fn quest_builder(", "async fn state_quest("] {
        let i = src.find(head).unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &src[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        assert!(
            rest[..end].contains("if !viewer.editor()"),
            "{head} does not check viewer.editor()"
        );
    }
}

/// Every book editor POST is behind the editor gate and the CSRF check.
///
/// They write `game.book_pages`, `book_tags` and `book_recipes` through the
/// grants EQLDB-249 added, so a handler that skipped either would let
/// anybody rewrite a book. The three share `book_item`, so the checks are
/// asserted there and each handler is asserted to go through it first.
#[test]
fn the_book_editor_is_gated() {
    let src: &str = &crate::source_text::code();
    let body = |head: &str| {
        let i = src.find(head).unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &src[i + head.len()..];
        let end = rest
            .find("\nfn ")
            .into_iter()
            .chain(rest.find("\npub(crate) "))
            .min();
        rest[..end.unwrap_or(rest.len())].to_string()
    };
    let gate = body("fn book_item(");
    assert!(
        gate.contains("if !viewer.editor()"),
        "book_item does not check viewer.editor()"
    );
    assert!(
        gate.contains("viewer.csrf_ok("),
        "book_item does not check the CSRF token"
    );
    for head in [
        "async fn book_page(",
        "async fn book_tags(",
        "async fn book_recipe(",
    ] {
        let b = body(head);
        let first = b.find("book_item(&app, &viewer").unwrap_or(usize::MAX);
        let write = b
            .find("state_or_lift(")
            .expect("the handler writes nothing");
        assert!(
            first < write,
            "{head} writes before it passes the editor gate"
        );
    }
}
