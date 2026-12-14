/// The tag is a hash of the bytes, so equal bodies tag equally and a
/// changed body does not.
///
/// Asserted against a literal as well as against itself, because the
/// property that matters is not only that it is a function of the bytes
/// but that it is the *same* function tomorrow. A hash seeded per process
/// would satisfy the first and fail the second, and the failure would look
/// like every client revalidating in vain after a restart.
/// Base64, against the RFC's own vectors and a real digest.
///
/// The padding cases are the ones that matter and the ones a 32-byte
/// digest never exercises: 32 is not a multiple of three, so every CSP
/// hash this produces ends in a single `=`. The two-`=` case is here
/// because it is the one a hand-written encoder gets wrong, and it would
/// stay wrong and unnoticed until something other than a digest was
/// passed in.
#[test]
fn base64_encodes_what_rfc_4648_says_it_does() {
    use super::base64;
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foob"), "Zm9vYg==");
    assert_eq!(base64(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    // Both characters of the non-URL-safe tail of the alphabet, which a
    // URL-safe encoder would spell `-` and `_` and a browser would not
    // accept in a CSP hash.
    assert_eq!(base64(&[0xff, 0xef, 0xfe]), "/+/+");

    // And a real SHA-256, the shape every hash in the policy has.
    use sha2::{Digest, Sha256};
    assert_eq!(
        base64(&Sha256::digest(b"")),
        "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
    );
}

/// Every script a page inlines is named in the policy.
///
/// A seventh script added to a page and not added to `INLINE_SCRIPTS`
/// does not fail to compile. It is simply blocked by the browser, on that
/// one page, and the feature stops working somewhere nobody is looking.
/// So the list is checked against the files in `js/`, which is where the
/// scripts actually live.
/// Every `getElementById('...')` `upload.js` performs.
fn ids_the_upload_script_wants(js: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in js.match_indices("getElementById(") {
        let rest = &js[i + "getElementById(".len()..];
        let quote = match rest.chars().next() {
            Some(c @ ('\'' | '"')) => c,
            _ => continue,
        };
        if let Some(end) = rest[1..].find(quote) {
            out.push(rest[1..1 + end].to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The upload page and its script have to agree about what is on the page.
///
/// `upload.js` reaches for elements by id. If the markup renames one,
/// nothing fails to compile and nothing fails to render: the page comes up
/// looking exactly right and the button does nothing, because the script
/// took an early return or threw on a null. That is the shape of the bug
/// that broke the hover card when `spots` became `markers` -- two files
/// agreeing by convention with no compiler between them.
#[test]
fn every_element_the_upload_script_reaches_for_is_on_the_page() {
    let js = include_str!("../../js/upload.js");
    let wants = ids_the_upload_script_wants(js);
    assert!(
        wants.len() >= 6,
        "expected the script to look up the form's elements, found {wants:?}"
    );

    let page = crate::views::upload(32 * 1024 * 1024, 400).into_string();
    let missing: Vec<&String> = wants
        .iter()
        .filter(|id| !page.contains(&format!("id=\"{id}\"")))
        .collect();
    assert!(
        missing.is_empty(),
        "upload.js reaches for {missing:?}, which the page does not render. \
             The form would come up looking correct and do nothing."
    );
}

/// A zone with nothing in the sorted column sinks in both directions.
///
/// This is the whole reason the sort is not `sort_by_key` followed by
/// `reverse`. Half the roster is a zone nobody has walked into, so a
/// plain reverse answers "show me the deepest zones" with a screenful of
/// dashes and the answer somewhere below them. Checked in both
/// directions, because the naive version is right in exactly one.
#[test]
fn zones_with_nothing_in_a_column_sort_last_either_way() {
    use eqldb_core::store::{ZoneLevels, ZoneSummary};
    let zone = |name: &str, low: Option<u32>| ZoneSummary {
        continent: "Antonica".into(),
        visited: true,
        name: name.into(),
        creatures: 1,
        kills: 1,
        items: 1,
        levels: low.map(|low| ZoneLevels {
            low,
            high: low + 5,
            mean: low as f64 + 1.0,
            creatures: 1,
        }),
    };
    let start = || {
        vec![
            zone("Unwalked", None),
            zone("Deep", Some(50)),
            zone("Shallow", Some(5)),
            zone("Unvisited", None),
        ]
    };
    let names = |v: &[ZoneSummary]| -> Vec<String> { v.iter().map(|z| z.name.clone()).collect() };

    let mut asc = start();
    crate::sort_zones(&mut asc, "levels", false);
    assert_eq!(names(&asc), ["Shallow", "Deep", "Unvisited", "Unwalked"]);

    let mut desc = start();
    crate::sort_zones(&mut desc, "levels", true);
    assert_eq!(
        names(&desc),
        ["Deep", "Shallow", "Unvisited", "Unwalked"],
        "the dashes stay at the bottom when the order flips"
    );

    // And no sort at all leaves the store's own ordering alone, which is
    // what makes "busiest place first" the default rather than something
    // a reader has to ask for.
    let mut untouched = start();
    crate::sort_zones(&mut untouched, "", false);
    assert_eq!(
        names(&untouched),
        ["Unwalked", "Deep", "Shallow", "Unvisited"]
    );
}

/// A coin reward reads as a range only where the payments differed.
///
/// The whole point of recording both ends is that the reader should not
/// take one figure for the price. Two failures are possible and this
/// catches both: a range printed for identical payments, which invents a
/// variation the evidence does not show, and a bare figure printed for
/// payments that differed, which is the mistake the field exists to
/// prevent.
#[test]
fn a_coin_reward_is_a_range_only_when_the_payments_differed() {
    let quest = |coin: eqldb_core::bundle::CoinReward| {
        let q = eqldb_core::store::QuestView {
            name: "Test of Something".into(),
            giver: String::new(),
            zone: String::new(),
            classes: Vec::new(),
            start: String::new(),
            steps: Vec::new(),
            items: Vec::new(),
            reward: String::new(),
            reward_coin: Some(coin),
            reward_one_of: Vec::new(),
            notes: String::new(),
            dialogue: Vec::new(),
            source: String::new(),
            achievement: String::new(),
            achievement_points: 0,
            updated: 0,
            contributors: 0,
            task: false,
            weekly: false,
            verified: false,
            draft: false,
        };
        let none = std::collections::BTreeSet::new();
        crate::views::quest(
            &crate::views::Csrf(None),
            &q,
            &[],
            &none,
            &none,
            &none,
            None,
            None,
        )
        .into_string()
    };

    let varied = quest(eqldb_core::bundle::CoinReward {
        low: 152,
        high: 662,
        seen: 5,
    });
    assert!(varied.contains("1g 5s 2c to 6g 6s 2c"), "{varied}");

    let same = quest(eqldb_core::bundle::CoinReward {
        low: 152,
        high: 152,
        seen: 5,
    });
    assert!(same.contains("1g 5s 2c"), "{same}");
    assert!(
        !same.contains(" to "),
        "identical payments are not a range: {same}"
    );
}

/// A reward the game rolls for is listed and linked.
///
/// Linked where the item has a page and plain where it does not, which is
/// the rule the rest of the quest page follows — a set like this is the
/// reader's next click.
#[test]
fn a_random_reward_links_the_pieces_that_have_pages() {
    let q = eqldb_core::store::QuestView {
        name: "Test of Something".into(),
        giver: String::new(),
        zone: String::new(),
        classes: Vec::new(),
        start: String::new(),
        steps: Vec::new(),
        items: Vec::new(),
        reward: String::new(),
        reward_coin: None,
        reward_one_of: vec!["Iron Visor".into(), "Ringmail Coif".into()],
        notes: String::new(),
        dialogue: Vec::new(),
        source: String::new(),
        achievement: String::new(),
        achievement_points: 0,
        updated: 0,
        contributors: 0,
        task: false,
        weekly: false,
        verified: false,
        draft: false,
    };
    let mut pages = std::collections::BTreeSet::new();
    pages.insert("iron visor".to_string());
    let none = std::collections::BTreeSet::new();
    let page = crate::views::quest(
        &crate::views::Csrf(None),
        &q,
        &[],
        &pages,
        &none,
        &none,
        None,
        None,
    )
    .into_string();

    assert!(page.contains("One piece at random"), "{page}");
    // Asserted on the anchor rather than on the slug: the URL comes from
    // an index the running site fills in and a test render has none of it.
    assert!(page.contains(">Iron Visor</a>"), "{page}");
    assert!(!page.contains(">Ringmail Coif</a>"), "{page}");
}

/// The quest controls exist only where the marks can be changed.
///
/// One switch drives both the buttons and the endpoint, and this is what
/// says so. Two would allow a build where the controls render and every
/// press fails, and — the one that matters — a build where they do not
/// render and the endpoint writes anyway.
#[test]
fn a_quest_page_offers_no_controls_without_marks() {
    let q = eqldb_core::store::QuestView {
        name: "Test of Something".into(),
        giver: String::new(),
        zone: String::new(),
        classes: Vec::new(),
        start: String::new(),
        steps: Vec::new(),
        items: Vec::new(),
        reward: String::new(),
        reward_coin: None,
        reward_one_of: Vec::new(),
        notes: String::new(),
        dialogue: Vec::new(),
        source: String::new(),
        achievement: String::new(),
        achievement_points: 0,
        updated: 0,
        contributors: 0,
        task: false,
        weekly: false,
        verified: false,
        draft: false,
    };
    let none = std::collections::BTreeSet::new();
    let off = crate::views::quest(
        &crate::views::Csrf(None),
        &q,
        &[],
        &none,
        &none,
        &none,
        None,
        None,
    )
    .into_string();
    assert!(
        !off.contains("class=\"marks\""),
        "a page rendered without marks must carry no controls"
    );
    assert!(!off.contains("/publish") && !off.contains("/verify"));

    let marks = eqldb_core::store::QuestMarks {
        key: "test of something".into(),
        published: false,
        verified: false,
        draft: false,
    };
    let on = crate::views::quest(
        &crate::views::Csrf(None),
        &q,
        &[],
        &none,
        &none,
        &none,
        None,
        Some(&marks),
    )
    .into_string();
    assert!(
        on.contains("class=\"marks\""),
        "with marks, the controls appear"
    );
    for action in ["publish", "verify", "draft"] {
        assert!(
            on.contains(&format!("/quest/test_of_something/{action}")),
            "the {action} control posts to the quest's own slug"
        );
    }
}

/// The release column is absent unless the marks are.
///
/// The same one switch as the quest page's controls. In production every
/// quest a reader can see is released by definition, so the column would
/// print the same word on every row and tell them nothing.
#[test]
fn the_quest_list_shows_release_only_where_it_can_be_changed() {
    let q = eqldb_core::store::QuestView {
        name: "Test of Something".into(),
        giver: String::new(),
        zone: String::new(),
        classes: Vec::new(),
        start: String::new(),
        steps: Vec::new(),
        items: Vec::new(),
        reward: String::new(),
        reward_coin: None,
        reward_one_of: Vec::new(),
        notes: String::new(),
        dialogue: Vec::new(),
        source: String::new(),
        achievement: String::new(),
        achievement_points: 0,
        updated: 0,
        contributors: 0,
        task: false,
        weekly: false,
        verified: false,
        draft: false,
    };
    let none = std::collections::BTreeSet::new();
    let render = |marks: &std::collections::HashMap<String, eqldb_core::store::QuestMarks>| {
        crate::views::quest_list(
            std::slice::from_ref(&q),
            1,
            &[],
            &[],
            "",
            "name",
            false,
            0,
            50,
            &none,
            &none,
            &none,
            marks,
            false,
            maud::html! {},
        )
        .into_string()
    };

    let empty = Default::default();
    assert!(
        !render(&empty).contains("Release"),
        "no marks means no column: a reader is shown released quests only"
    );

    // And each half-done state names itself, because the pair is what
    // decides visibility and half of it looks finished.
    for (published, verified, want) in [
        (true, true, "released"),
        (true, false, "needs verifying"),
        (false, true, "not published"),
        (false, false, "not published"),
    ] {
        let mut m = std::collections::HashMap::new();
        m.insert(
            "test of something".to_string(),
            eqldb_core::store::QuestMarks {
                key: "test of something".into(),
                published,
                verified,
                draft: false,
            },
        );
        let out = render(&m);
        assert!(out.contains("Release"), "with marks the column appears");
        assert!(
            out.contains(want),
            "published={published} verified={verified} should say {want:?}"
        );
    }
}

/// Published and verified are asked separately, and the page says so.
///
/// The pair is what decides whether a reader sees anything, and half of it
/// is the state that looks done and is not — which is how a quest ends up
/// verified, invisible, and nobody wondering why.
#[test]
fn the_controls_say_which_half_is_missing() {
    let q = eqldb_core::store::QuestView {
        name: "Test of Something".into(),
        giver: String::new(),
        zone: String::new(),
        classes: Vec::new(),
        start: String::new(),
        steps: Vec::new(),
        items: Vec::new(),
        reward: String::new(),
        reward_coin: None,
        reward_one_of: Vec::new(),
        notes: String::new(),
        dialogue: Vec::new(),
        source: String::new(),
        achievement: String::new(),
        achievement_points: 0,
        updated: 0,
        contributors: 0,
        task: false,
        weekly: false,
        verified: false,
        draft: false,
    };
    let none = std::collections::BTreeSet::new();
    let render = |published, verified| {
        let m = eqldb_core::store::QuestMarks {
            key: "test of something".into(),
            published,
            verified,
            draft: false,
        };
        crate::views::quest(
            &crate::views::Csrf(None),
            &q,
            &[],
            &none,
            &none,
            &none,
            None,
            Some(&m),
        )
        .into_string()
    };
    assert!(render(true, true).contains("a reader can see this page"));
    assert!(render(true, false).contains("nobody has said they ran it"));
    assert!(render(false, true).contains("Verified and not published"));
    assert!(render(false, false).contains("Neither published nor verified"));
}

/// The page carries the script, not merely permission to run it.
///
/// This is the assertion that was missing when `/upload` first shipped.
/// The page rendered, the form looked right, and the browser submitted it
/// natively -- `GET /upload?` -- because nothing had prevented the default.
/// The script was never on the page.
///
/// Everything that was supposed to catch it passed, and each one is a
/// question adjacent to the real one: `every_inline_script_is_named_in_the_policy`
/// asks whether the CSP allows it, and the id test reads the `.js` file
/// from disk and asks whether the page has the elements it reaches for.
/// Both are true of a page that does not include the script at all.
#[test]
fn the_upload_page_carries_its_script() {
    let js = include_str!("../../js/upload.js");
    let page = crate::views::upload(32 * 1024 * 1024, 400).into_string();
    assert!(
        page.contains(js),
        "/upload does not carry upload.js, so the form submits natively \
             and nothing is ever sent"
    );
}

/// Every script in `js/` is either on every page or on the page that needs
/// it, and none is merely permitted.
///
/// The layout emits four; `map.js`, `grade.js` and `upload.js` belong to
/// one page each. A script named in the policy and rendered nowhere is the
/// failure this pins: it costs nothing, breaks nothing, and silently does
/// not work.
#[test]
fn no_script_is_permitted_without_being_rendered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rendered = String::new();
    rendered.push_str(&std::fs::read_to_string(dir.join("views.rs")).unwrap());
    for f in std::fs::read_dir(dir.join("views")).unwrap().flatten() {
        rendered.push_str(&std::fs::read_to_string(f.path()).unwrap());
    }
    for (name, konst) in [
        ("notice.js", "NOTICE_JS"),
        ("hover.js", "HOVER_JS"),
        ("copy.js", "COPY_JS"),
        ("sort.js", "SORT_JS"),
        ("map.js", "MAP_JS"),
        ("grade.js", "GRADE_SCRIPT"),
        ("upload.js", "UPLOAD_JS"),
        ("pick.js", "PICK_JS"),
        ("guide.js", "GUIDE_JS"),
    ] {
        assert!(
            rendered.contains(&format!("script {{ (PreEscaped({konst}))"))
                || rendered.contains(&format!("script {{ (maud::PreEscaped({konst}))")),
            "{name} is named in the policy and rendered on no page"
        );
    }
}

/// The numbers shown are the server's, not a second copy of them.
#[test]
fn the_upload_limits_shown_are_the_ones_passed_in() {
    let page = crate::views::upload(32 * 1024 * 1024, 400).into_string();
    assert!(
        page.contains("32 MB"),
        "the picture ceiling is not on the page"
    );
    assert!(page.contains("400"), "the picture rate is not on the page");

    let other = crate::views::upload(8 * 1024 * 1024, 9).into_string();
    assert!(other.contains("8 MB"));
    assert!(
        !other.contains("32 MB") && !other.contains("400"),
        "a limit is written into the markup rather than taken from the server"
    );
}

/// The key is a credential handed out in a public channel.
///
/// A browser offering to save it, or somebody reading it off the screen,
/// is the ordinary way one leaks. The page tells the sender it is not
/// stored; this is what keeps that sentence true.
#[test]
fn the_upload_key_is_a_password_field_that_nothing_saves() {
    let page = crate::views::upload(1, 1).into_string();
    let at = page.find("id=\"token\"").expect("the key field");
    let field = &page[at.saturating_sub(250)..(at + 250).min(page.len())];
    assert!(
        field.contains("type=\"password\""),
        "the key field is not a password field: {field}"
    );
    assert!(
        field.contains("autocomplete=\"off\""),
        "the browser is not told to leave the key alone: {field}"
    );

    let js = include_str!("../../js/upload.js");
    // The name is remembered on purpose. The key must not be.
    assert!(
        js.contains("localStorage.setItem('eqldb.who'"),
        "the name is meant to be remembered"
    );
    for stash in ["setItem('eqldb.token", "setItem(\"eqldb.token"] {
        assert!(!js.contains(stash), "the script stores the key: {stash}");
    }
}

#[test]
fn every_inline_script_is_named_in_the_policy() {
    let js = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("js");
    let mut on_disk: Vec<String> = std::fs::read_dir(&js)
        .expect("js/ must exist")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".js"))
        .collect();
    on_disk.sort();
    assert_eq!(
        on_disk.len(),
        crate::views::INLINE_SCRIPTS.len(),
        "{} script(s) in js/ but {} named in the policy: {on_disk:?}",
        on_disk.len(),
        crate::views::INLINE_SCRIPTS.len(),
    );

    // And each one is genuinely in the list, matched by content rather
    // than by filename -- the names are not the link between them.
    for name in &on_disk {
        let body = std::fs::read_to_string(js.join(name)).unwrap();
        assert!(
            crate::views::INLINE_SCRIPTS.contains(&body.as_str()),
            "js/{name} is on disk and not in INLINE_SCRIPTS"
        );
    }
}

/// The policy names a hash per script and leaves framing to the proxy.
///
/// `form-action` is here because the first version said `'none'`, on the
/// assumption that a reference site has no forms. Every page has a search
/// box, and `'none'` would have blocked the one thing on the page a
/// reader types into -- silently, in the browser, with the page still
/// rendering perfectly.
#[test]
fn the_policy_hashes_its_scripts_and_says_nothing_about_frames() {
    let p = super::csp();
    assert!(
        p.contains("form-action 'self'"),
        "the search box posts: {p}"
    );
    assert_eq!(
        p.matches("'sha256-").count(),
        crate::views::INLINE_SCRIPTS.len(),
        "one hash per script: {p}"
    );
    assert!(p.starts_with("default-src 'none'"), "{p}");
    // Caddy sets its own CSP under /embed naming the blog hostnames. Two
    // headers intersect, so a frame-ancestors here would silently
    // override that and break the embedded spell tooltips.
    assert!(
        !p.contains("frame-ancestors"),
        "framing is the proxy's: {p}"
    );
    // `'unsafe-inline'` for scripts would permit exactly what the policy
    // exists to stop. Styles are a different case and keep it.
    let scripts = p.split("; ").find(|d| d.starts_with("script-src")).unwrap();
    assert!(!scripts.contains("unsafe-inline"), "{scripts}");
}

/// What gets a tag, checked against what the site actually serves.
///
/// The charset matters: every HTML response here is
/// `text/html; charset=utf-8`, so an exact-match test would have passed
/// while the real thing never tagged a single page.
#[test]
fn html_and_json_are_tagged_and_nothing_else_is() {
    use super::taggable;
    assert_eq!(taggable("text/html; charset=utf-8"), Some(true), "a page");
    assert_eq!(taggable("text/html"), Some(true));
    assert_eq!(taggable("application/json"), Some(false), "the API");
    // The fragment endpoint. It is HTML and wants a tag like a page.
    assert_eq!(taggable("text/html; charset=utf-8"), Some(true));

    // Static files, which carry their own long max-age and are not worth
    // hashing on every request.
    for ct in [
        "image/svg+xml", // a zone map, up to 237 KB
        "image/png",     // an icon sheet
        "text/css",
        "text/plain; charset=utf-8", // robots.txt
        "application/javascript",
        "", // no content type at all
    ] {
        assert_eq!(taggable(ct), None, "{ct:?} should pass through");
    }
}

#[test]
fn the_tag_follows_the_bytes_and_not_the_run() {
    use sha2::{Digest, Sha256};
    let tag = |b: &[u8]| format!("\"{}\"", &eqldb_core::hex(&Sha256::digest(b))[..16]);

    assert_eq!(tag(b"{\"a\":1}"), tag(b"{\"a\":1}"));
    assert_ne!(tag(b"{\"a\":1}"), tag(b"{\"a\":2}"));
    assert_eq!(
        tag(b"{\"a\":1}"),
        "\"015abd7f5cc57a2d\"",
        "a fixed body must tag the same in every build and every process"
    );
    assert_eq!(tag(b"").len(), 18, "sixteen hex characters, quoted");
}

/// A released draft says it is unfinished, above the walkthrough; a
/// finished quest says nothing of the kind.
#[test]
fn a_draft_quest_carries_an_in_progress_banner() {
    let mut q = eqldb_core::store::QuestView {
        name: "Key of Something".into(),
        giver: String::new(),
        zone: String::new(),
        classes: Vec::new(),
        start: String::new(),
        steps: vec!["Hail somebody".into()],
        items: Vec::new(),
        reward: String::new(),
        reward_coin: None,
        reward_one_of: Vec::new(),
        notes: String::new(),
        dialogue: Vec::new(),
        source: String::new(),
        achievement: String::new(),
        achievement_points: 0,
        updated: 0,
        contributors: 0,
        task: false,
        weekly: false,
        verified: true,
        draft: true,
    };
    let none = std::collections::BTreeSet::new();
    let render = |q: &eqldb_core::store::QuestView| {
        crate::views::quest(
            &crate::views::Csrf(None),
            q,
            &[],
            &none,
            &none,
            &none,
            None,
            None,
        )
        .into_string()
    };
    let page = render(&q);
    let banner = page
        .find("In progress.")
        .expect("a draft is marked in progress");
    let steps = page.find("Hail somebody").expect("the step renders");
    assert!(banner < steps, "the banner comes before the walkthrough");

    q.draft = false;
    assert!(
        !render(&q).contains("In progress."),
        "a finished quest carries no banner"
    );
}
