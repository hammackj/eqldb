/// Every editor-gated page is on the editor's page.
///
/// The bug this exists for is the one that prompted the page: eight
/// editor surfaces, none of them linked from anywhere, each 404ing for a
/// reader so nothing on the site could point at it. A dashboard fixes
/// that exactly once and then rots -- the ninth page gets added, nobody
/// remembers this file, and it is invisible again with a dashboard
/// sitting there implying otherwise, which is worse than no dashboard.
///
/// So the list is checked against the source rather than maintained
/// beside it. Every gated handler already names its own path, to
/// `no_editor`, for the sign-in prompt; that is the roster.
#[test]
fn every_editor_gated_page_is_linked_from_the_dashboard() {
    let src: &str = &crate::source_text::whole();
    let mut gated: Vec<String> = Vec::new();
    for line in src.lines() {
        let Some(rest) = line.split_once("no_editor(&app,") else {
            continue;
        };
        // The third argument, which is the path. A formatted one --
        // `&format!("/admin/reviews/{id}")` -- is a sub-page reached through a
        // listed one and carries no literal to check.
        let Some(open) = rest.1.rfind('"') else {
            continue;
        };
        let before = &rest.1[..open];
        let Some(start) = before.rfind('"') else {
            continue;
        };
        let path = &before[start + 1..];
        if path.starts_with('/') {
            gated.push(path.to_string());
        }
    }
    assert!(
        gated.len() >= 8,
        "found only {} gated pages: {gated:?}",
        gated.len()
    );

    let page = crate::views::admin("hammackj", &dashboard_tasks(), true).into_string();
    for path in &gated {
        // `/admin` is the page itself, and a page linking to itself is
        // furniture. Everything else must be reachable from here.
        if path == "/admin" {
            continue;
        }
        // A sub-page of something listed -- `/reviews/prompt` under
        // `/reviews` -- is reached by working the queue, not from here.
        if gated
            .iter()
            .any(|p| p != path && path.starts_with(&format!("{p}/")))
        {
            continue;
        }
        assert!(
            page.contains(&format!("href=\"{path}\"")),
            "{path} is editor-gated and the editor's page does not link it"
        );
    }
}

/// Every editing page is under `/admin`, and the dashboard's own links
/// prove it.
///
/// The roster below is the whole editing section --- it is what the
/// dashboard draws --- so an `href` on it that is not under `/admin` is a
/// page that got left behind, which is exactly the state this move was
/// fixing. `/account` is the one exception and is not on this list: it
/// belongs to whoever is signed in, not to the editors.
#[test]
fn every_editing_page_lives_under_admin() {
    for t in dashboard_tasks() {
        let ok = t.href.starts_with("/admin")
                // A filter on a public page rather than an editing page of
                // its own. `/quests` is the quest list everybody can read.
                || t.href.starts_with("/quests?")
                || t.href == "/account";
        assert!(
            ok,
            "{} is at {}, which is not under /admin",
            t.label, t.href
        );
    }
}

/// And every address they used to have still answers.
///
/// `MOVED` is the redirect table the router is built from. This walks it
/// and checks the shape of each pair rather than trusting that a line
/// added to one half was added to the other --- a bookmark that 404s is
/// silent, and the person it fails is the one person who uses these
/// pages.
#[test]
fn every_moved_page_still_answers_at_its_old_address() {
    use super::MOVED;
    assert!(MOVED.len() >= 13, "the roster shrank: {}", MOVED.len());
    let mut seen = std::collections::HashSet::new();
    for (from, to) in MOVED {
        assert!(from.starts_with('/'), "{from} is not a path");
        assert!(
            to.starts_with("/admin/"),
            "{from} does not move under /admin: {to}"
        );
        assert!(
            !from.starts_with("/admin"),
            "{from} is already under /admin and would redirect to itself"
        );
        assert!(seen.insert(*from), "{from} is listed twice");
    }
    // The dashboard's links are the destinations. Every one of them that
    // moved has to be reachable from its old address, or the redirect
    // table and the page disagree about where a thing is.
    for t in dashboard_tasks() {
        if t.href == "/account" || t.href.starts_with("/quests?") {
            continue;
        }
        let bare = t.href.split('?').next().unwrap();
        assert!(
            MOVED.iter().any(|(_, to)| *to == bare),
            "{bare} is linked from the dashboard and has no old address to come from"
        );
    }
}

/// Every editing page renders through `editing_page`, so every one of
/// them has a way back.
///
/// Source-read, and a roster rather than a rule: there is nothing about
/// an editing handler that a compiler can tell from a public one, and the
/// failure this catches is silent --- a page that renders perfectly and
/// strands whoever opened it, which is the state all thirteen were in.
///
/// `review_one` had grown a hand-written `← Item review` link because it
/// was the page people got stuck on. That link is gone; this is what
/// replaced it, on every page rather than one.
#[test]
fn every_editing_handler_draws_the_trail_back() {
    let whole: &str = &crate::source_text::whole();
    for head in [
        "async fn flagged(",
        "async fn item_tags(",
        "async fn item_icons(",
        // `recipe_builder` and a refused `state_recipe` both draw through it.
        "fn recipe_edit_page(",
        "async fn quest_builder(",
        "async fn npc_editor(",
        "async fn recipe_review(",
        "async fn raid_review(",
        "async fn raid_builder(",
        "async fn bundle_queue(",
        "async fn bundle_one(",
        "async fn review_queue(",
        "async fn review_prompt(",
        "async fn review_one(",
        // Not a handler --- `tokens_page` and `token_act` both render
        // through it, which is why it is the one that has to carry the
        // trail.
        "fn render_tokens(",
    ] {
        let i = whole
            .find(head)
            .unwrap_or_else(|| panic!("{head} has moved"));
        let rest = &whole[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        let end = end.min(rest.find("\nfn ").unwrap_or(rest.len()));
        let body = &rest[..end];
        assert!(
            body.contains("editing_page("),
            "{head} renders with `page(` and not `editing_page(`, so it \
                 draws no trail back to /admin --- and these pages are not in \
                 the nav, so the browser button is the only way out"
        );
    }
}

/// The trail names where you are without offering to take you there.
#[test]
fn the_last_crumb_is_not_a_link() {
    let deep = crate::views::crumbs(&[("Item review", "/admin/reviews"), ("Cloak of Flames", "")])
        .into_string();
    assert!(deep.contains(r#"<a href="/admin">Editing</a>"#), "{deep}");
    assert!(
        deep.contains(r#"<a href="/admin/reviews">Item review</a>"#),
        "{deep}"
    );
    assert!(
        deep.contains(r#"aria-current="page">Cloak of Flames<"#),
        "{deep}"
    );
    assert!(
        !deep.contains(r#"<a href="">"#),
        "the page you are on was drawn as a link to nowhere: {deep}"
    );
    // Two separators for three crumbs.
    assert_eq!(deep.matches(r#"class="sep""#).count(), 2, "{deep}");

    // The dashboard itself would be one crumb, and it is the root, so it
    // is never a link either.
    let top = crate::views::crumbs(&[("Bundles", "")]).into_string();
    assert_eq!(top.matches(r#"class="sep""#).count(), 1, "{top}");
    assert!(top.contains(r#"aria-current="page">Bundles<"#), "{top}");
}

/// An editor does not see the admin-only rows, and is not told about them.
#[test]
fn a_row_an_editor_may_not_use_is_absent_rather_than_refused() {
    let editor = crate::views::admin("someone", &dashboard_tasks(), false).into_string();
    let admin = crate::views::admin("someone", &dashboard_tasks(), true).into_string();
    assert!(
        admin.contains("href=\"/admin/tokens\""),
        "an admin cannot reach the tokens page"
    );
    assert!(
        !editor.contains("href=\"/admin/tokens\""),
        "an editor is shown a door they may not open"
    );
}

/// The same set the handler builds, without a request to build it from.
/// Kept here rather than shared with the handler: a test that took its
/// roster from the code under test would pass on an empty roster.
fn dashboard_tasks() -> Vec<crate::views::Task> {
    vec![
        task("/admin/reviews", "Item windows", Some(33), false),
        task("/quests?draft=1", "Draft quests", Some(2), false),
        task("/admin/recipes", "Recipes", Some(0), false),
        task("/admin/raids", "Raids", Some(0), false),
        task("/admin/item-tags", "Item tags", Some(4), false),
        task("/admin/flagged", "Flagged", Some(1), false),
        task("/admin/recipe-builder", "Recipe builder", None, false),
        task("/admin/raid-builder", "Raid builder", None, false),
        task("/admin/quest-builder", "Quest builder", Some(600), false),
        task("/admin/npc-editor", "Creature editor", Some(156), false),
        task("/admin/bundles", "Bundles", Some(4), false),
        task("/admin/tokens", "Upload tokens", None, true),
        task("/account", "Account", None, false),
    ]
}

fn task(
    href: &'static str,
    label: &'static str,
    waiting: Option<i64>,
    admin_only: bool,
) -> crate::views::Task {
    crate::views::Task {
        href,
        label,
        waiting,
        blurb: "",
        admin_only,
    }
}
