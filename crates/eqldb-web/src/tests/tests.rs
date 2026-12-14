use super::Released;
use super::{resolve_theme, THEMES};

/// This file's own code, with the tests cut off the end.
///
/// Every test below greps `main.rs` for a call it wants to prove is
/// there, and a test that greps the file it is written in will find its
/// own assertion. Two of these were passing on their own text: deleting
/// the call they guard changed nothing. So the needle is looked for in
/// the code only, where finding it means the code does it.
fn code() -> String {
    // Every handler file, each cut at its own tests -- see
    // `tests/common/source.rs`.
    crate::source_text::code()
}

/// The link-preview icon is the right cell, scaled, and still a PNG.
///
/// The only png code in the workspace, so the test the png 0.17 -> 0.18
/// bump (EQLDB-255) stands on: a sheet of two cells in two colours is
/// encoded, one is cut out, and what comes back is decoded and read.
#[test]
fn an_icon_is_cut_from_its_sheet_and_scaled() {
    let cell = eqldb_core::items::ICON_PIXELS;
    let (w, h) = (cell * 2, cell);
    let mut sheet_px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let c: [u8; 4] = if x < cell {
                [200, 10, 10, 255]
            } else {
                [10, 200, 30, 255]
            };
            sheet_px[i..i + 4].copy_from_slice(&c);
        }
    }
    let encode = |px: &[u8], w: u32, h: u32, color: png::ColorType| {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(color);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(px).unwrap();
        out
    };
    let sheet = encode(&sheet_px, w, h, png::ColorType::Rgba);

    let got = crate::crop_icon(&sheet, 1, 0).expect("the second cell");
    let mut r = png::Decoder::new(std::io::Cursor::new(&got))
        .read_info()
        .unwrap();
    let mut px = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut px).unwrap();
    let side = cell * crate::OG_ICON_SCALE;
    assert_eq!((info.width, info.height), (side, side));
    assert!(
        px.chunks(4).all(|p| p == [10, 200, 30, 255]),
        "the picture is not the second cell's colour throughout"
    );

    // Past the edge of the sheet, and a sheet that is not RGBA.
    assert!(crate::crop_icon(&sheet, 2, 0).is_none());
    assert!(crate::crop_icon(&sheet, 0, 1).is_none());
    let rgb = encode(&vec![0u8; (w * h * 3) as usize], w, h, png::ColorType::Rgb);
    assert!(crate::crop_icon(&rgb, 0, 0).is_none());
    assert!(crate::crop_icon(b"not a png", 0, 0).is_none());
}

/// A request that ends early takes its temporary upload with it.
///
/// A client that disconnects mid-body drops the handler at an `.await`,
/// past every hand-written `remove_file`. The guard is what runs then.
#[test]
fn an_abandoned_upload_leaves_nothing_behind() {
    let root = std::env::temp_dir().join(format!("eqldb-rod-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();

    let file = root.join(".incoming-1-0");
    std::fs::write(&file, b"half a body").unwrap();
    drop(crate::RemoveOnDrop(file.clone()));
    assert!(!file.exists(), "the temporary file outlived its request");

    let dir = root.join(".incoming-1-0.unzip");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("inner/EQ000001.png"), b"x").unwrap();
    drop(crate::RemoveOnDrop(dir.clone()));
    assert!(!dir.exists(), "the unpack directory outlived its request");

    // Already moved into place: nothing to do, and nothing to complain about.
    drop(crate::RemoveOnDrop(root.join("gone")));
    std::fs::remove_dir_all(&root).ok();
}

/// Every upload handler waits for a slot, guards its temporary file, and
/// does its whole-file work off the request thread (EQLDB-265).
///
/// Three handlers and three chances to forget one of the three. Read off
/// the source with whitespace collapsed, so where rustfmt breaks a line
/// does not decide the answer.
#[test]
fn every_upload_handler_is_bounded_guarded_and_offloaded() {
    let flat = code().split_whitespace().collect::<Vec<_>>().join(" ");
    for handler in [
        "async fn api_upload_shot_zip(",
        "async fn api_upload_shot(",
        "async fn api_upload_bundle(",
    ] {
        let at = flat.find(handler).unwrap_or_else(|| panic!("no {handler}"));
        let rest = &flat[at + handler.len()..];
        let body = &rest[..rest.find("async fn ").unwrap_or(rest.len())];

        let slot = body.find("UPLOAD_SLOTS.acquire().await");
        let guard = body.find("RemoveOnDrop(tmp.clone())");
        let write = body.find("stream_to_file(");
        assert!(slot.is_some(), "{handler} does not wait for an upload slot");
        assert!(
            guard.is_some(),
            "{handler} does not guard its temporary file"
        );
        assert!(
            guard < write,
            "{handler} writes the body before it guards the file"
        );
        // The slot after the body and before the work: held while a slow
        // sender streams, two senders would stop every other upload.
        let work = body.find("offload(||");
        assert!(
            write < slot && slot < work,
            "{handler} takes its slot outside the body-then-work gap"
        );

        for call in [
            "eqldb_core::uploads::expand_in_place(",
            "eqldb_core::uploads::sniff_picture(",
            "eqldb_core::uploads::digest_whole(",
            "eqldb_core::uploads::unpack_pictures(",
            "serde_json::from_slice(",
        ] {
            for (i, _) in body.match_indices(call) {
                let before = &body[i.saturating_sub(16)..i];
                assert!(
                    before.contains("offload(||"),
                    "{handler} calls {call}..) on the request thread"
                );
            }
        }
    }
}

/// The leaderboard has a switch of its own, and it is off by default.
///
/// It is not finished, and the thing that must not happen is a routine
/// deploy publishing one player's kill times because some *other* section
/// was opened. Three claims, because each fails differently:
///
///   1. Both pages gate, and on `leaderboard`. A handler that forgot the
///      gate is not a compile error, it is a public page.
///   2. Neither gates on `raids`. `/raids` is ungated and answers today
///      with `raids` absent from every sections list, so sharing that key
///      would not even have shown up as a locked page -- opening the raid
///      encyclopaedia would simply have published the leaderboard.
///   3. The production settings file does not carry the key. That is the
///      one a person edits under time pressure, and it is checked here
///      rather than remembered.
#[test]
fn the_leaderboard_is_behind_its_own_switch() {
    let text = code();

    for handler in ["async fn raid_leaderboard", "async fn raid_kill"] {
        let at = text.find(handler).unwrap_or_else(|| panic!("no {handler}"));
        // The gate is the first thing in the body, so a short window is
        // enough and a match further down the function is not one.
        let body = &text[at..(at + 1400).min(text.len())];
        assert!(
            body.contains(r#"app.open("leaderboard")"#),
            "{handler} does not gate on the leaderboard section"
        );
        assert!(
            !body.contains(r#"app.open("raids")"#),
            "{handler} gates on `raids`, so opening the raid list would \
                 publish the leaderboard with it"
        );
    }

    // The link that leads there is gated on the same answer, or the raids
    // page offers a door the gate refuses (EQLDB-196).
    // Whitespace collapsed first: rustfmt puts each argument of a long
    // call on its own line, and a match that depends on where the line
    // breaks fall is a test of the formatter, not of the gate.
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(r#"!q.all.is_empty(), app.open("leaderboard")"#),
        "the /raids page must be told whether the leaderboard is open"
    );

    // Production, if this machine has its settings. Skipped where the
    // file is absent -- it is gitignored, so a fresh checkout has none --
    // and that is the only case where this cannot fail.
    let env = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/deploy.env");
    if let Ok(settings) = std::fs::read_to_string(&env) {
        let line = settings
            .lines()
            .find(|l| l.starts_with("EQLDB_SECTIONS="))
            .expect("deploy.env states EQLDB_SECTIONS");
        assert!(
            !line.contains("leaderboard"),
            "deploy.env opens the leaderboard on production, and it is not \
                 ready for that: {line}"
        );
    }
}

/// A palette name reaches an HTML attribute, so the list of them is closed.
///
/// `data-theme` is written straight onto `<html>`. maud escapes what it
/// interpolates, so this is not the last line of defence, but a value
/// arriving from a query string and landing in markup is exactly the
/// shape that wants a whitelist rather than a trust in the escaper --
/// and the fallback is also the useful behaviour for a stale bookmark.
#[test]
fn only_a_palette_this_site_has_can_be_asked_for() {
    // The two that exist, by either route.
    assert_eq!(resolve_theme(Some("spellbook"), None), "spellbook");
    assert_eq!(resolve_theme(None, Some("spellbook")), "spellbook");
    assert_eq!(resolve_theme(Some(""), None), "");
    assert_eq!(resolve_theme(None, None), "");

    // Anything else is the house palette, not an error and not itself.
    for bad in [
        "\"><script>alert(1)</script>",
        "Spellbook", // the names are exact; this is not one of them
        "stone",     // named in a comment in eqlparser, never defined
        "../../etc/passwd",
        "spellbook evil",
    ] {
        assert_eq!(
            resolve_theme(Some(bad), None),
            "",
            "{bad:?} should fall back to the house palette"
        );
        // And a bad *cookie* cannot pin a reader to anything either.
        assert_eq!(resolve_theme(None, Some(bad)), "", "cookie {bad:?}");
    }

    // The URL is the more specific statement and wins, the same way `?s=`
    // beats the server cookie.
    assert_eq!(resolve_theme(Some(""), Some("spellbook")), "");
    assert_eq!(resolve_theme(Some("spellbook"), Some("")), "spellbook");

    // Every name offered in the footer resolves to itself, or the picker
    // would draw a link that does not do what it says.
    for (value, _) in THEMES {
        assert_eq!(resolve_theme(Some(value), None), value);
    }
}

/// Two cookies on one response, and neither eats the other.
///
/// The server picker and the palette both write a `Set-Cookie` onto a
/// response somebody else built, and `HeaderMap::insert` REPLACES every
/// value already under a name rather than adding to it. With both using
/// `insert`, whichever ran second silently dropped the other -- the
/// reader would change palette and lose their server, or the reverse,
/// with nothing at all to see.
///
/// Only these two. The three sign-in writes use `insert` and are right to:
/// each is putting the first cookie onto a `Redirect` it built one line
/// above, where there is nothing to replace. The rule being checked is
/// not "never insert" -- it is "never insert onto a response that is
/// already carrying somebody else's cookie", and these are the two places
/// in this file where that is true.
#[test]
fn a_cookie_is_appended_so_the_other_one_survives() {
    let text = code();
    for f in ["fn page_previewed", "async fn themed"] {
        let at = text.find(f).unwrap_or_else(|| panic!("no {f}"));
        let body = &text[at..];
        let end = body.find("\n}\n").map(|e| at + e).unwrap_or(text.len());
        let body = &text[at..end];
        assert!(
            body.contains("append(header::SET_COOKIE"),
            "{f} should append its cookie"
        );
        assert!(
            !body.contains("insert(header::SET_COOKIE"),
            "{f} writes Set-Cookie with `insert`, which replaces the other \
                 cookie already on the same response"
        );
    }
}

/// Every kind `/api/card` serves names a section the gate knows.
///
/// A card is a second door onto a page's content, and a door the section
/// list never had an opinion about is how `/maps` went public. So the
/// four kinds are checked against `SECTION_KEYS` here rather than trusted
/// to be spelled right: a typo in `app.open("npcs")` would not fail to
/// compile, it would quietly answer `false` and the card would simply
/// never appear — or, if the arm were dropped instead, quietly answer for
/// a section being held back.
#[test]
fn every_card_kind_gates_on_a_section_that_exists() {
    for (kind, section) in super::CARD_SECTIONS {
        assert!(
            eqldb_core::store::SECTION_KEYS.contains(section),
            "the {kind} card gates on {section:?}, which is not a section"
        );
    }
    // And the list covers what the router actually routes.
    for kind in ["item", "npc", "quest", "spell"] {
        assert!(
            super::CARD_SECTIONS.iter().any(|(k, _)| *k == kind),
            "/api/card/{kind} has no section declared"
        );
    }
}

/// `EQLDB_SECTIONS` releases a list and holds back everything else.
///
/// It used to take a `game:sections` form too, so one site could hold back
/// different things for each of two games. Those cases are gone with the
/// second game, and what they were guarding is not: a lock has to fail
/// shut. The pair of tests that checked "open for any game" have become
/// the single question the census actually asks.
#[test]
fn a_list_releases_those_sections_and_no_others() {
    let r = Released::parse("spells");
    assert!(r.open("spells"));
    assert!(!r.open("items"));

    // Several, by either separator: the semicolon is what the two-game
    // form used between clauses, and an operator who still types it
    // should not silently release one long non-existent section.
    let r = Released::parse("spells,quests");
    assert!(r.open("spells"));
    assert!(r.open("quests"));
    assert!(!r.open("items"));
    let r = Released::parse("spells; quests");
    assert!(r.open("spells"));
    assert!(r.open("quests"));

    // Whitespace and case are the operator's, not the parser's.
    let r = Released::parse("  Spells , Items  ");
    assert!(r.open("items"));

    // The front page is never gated, or a locked site would have no page
    // to explain itself from.
    assert!(Released::parse("spells").open(""));

    // Unset means everything.
    let r = Released::default();
    assert!(!r.gating());
    assert!(r.open("items"));
}

/// A list naming nothing shuts the site rather than opening it.
///
/// The failure the two-game form kept producing, in its remaining shape:
/// `EQLDB_SECTIONS=` with a typo behind it releases no section, and that
/// has to read as "everything is shut" rather than as "no restriction".
/// The census asks this to decide whether to print a count, and answering
/// it the wrong way published 4,923 items while every item page 404ed.
#[test]
fn a_list_that_names_nothing_is_shut_not_unrestricted() {
    let r = Released::parse("spels");
    assert!(r.gating());
    assert!(!r.open("items"));
    assert!(!r.open("spells"));
    assert!(r.open(""), "the front page still explains itself");
}

/// A login form's `next=` must not be able to send somebody elsewhere.
///
/// An open redirect on a sign-in page is what makes a phishing link that
/// genuinely starts at eqldb.hammackj.com, which is the whole value of
/// the link to whoever sends it.
#[test]
fn a_redirect_after_signing_in_stays_on_this_site() {
    use super::safe_next;
    for good in [
        "/",
        "/items",
        "/item/embalming_dust",
        "/admin/recipes?skill=Baking",
    ] {
        assert_eq!(
            safe_next(good),
            Some(good),
            "{good} should have been allowed"
        );
    }
    for bad in [
        "//evil.example/", // protocol-relative: a different host
        "//evil.example",
        "https://evil.example/", // and the plain form
        "http://evil.example/",
        "evil.example", // no leading slash: relative to nothing useful
        "",
        "/\\evil.example",      // a backslash, which some parsers fold to /
        "/items\n Location: x", // header splitting, if it ever got that far
    ] {
        assert_eq!(safe_next(bad), None, "{bad:?} should have been refused");
    }
}

/// The CSRF token is written into every editor page, where anybody who
/// can see the page can read it. If it equalled the session digest, a
/// page source would be a session.
#[test]
fn the_csrf_token_is_not_the_session_digest() {
    use super::csrf_token;
    let token = "a-session-token";
    let digest = eqldb_core::site::session_digest(token);
    let csrf = csrf_token(&digest);
    assert_ne!(csrf, digest);
    assert_ne!(csrf, token);
    // And it is a function of the session, so two sessions do not share
    // one -- otherwise a token lifted from any page would work on every
    // account's forms.
    assert_ne!(
        csrf,
        csrf_token(&eqldb_core::site::session_digest("another-token"))
    );
    // Stable, because the same session must produce the same token on
    // the page that renders the form and on the request that checks it.
    assert_eq!(csrf, csrf_token(&digest));
}

#[test]
fn a_token_comparison_rejects_the_near_misses() {
    use super::same_token;
    let t = "0123456789abcdef";
    assert!(same_token(t, t));
    assert!(!same_token(t, "0123456789abcdee")); // last byte
    assert!(!same_token(t, "1123456789abcdef")); // first byte
    assert!(!same_token(t, "0123456789abcde")); // short
    assert!(!same_token(t, ""));
    assert!(!same_token("", t));
    assert!(same_token("", ""));
}

/// `csrf_ok` answering true for a viewer with no session is deliberate
/// and is the part most likely to be read as a hole, so it is pinned:
/// no session means no cookie for a third party to ride, and the role
/// gate has already refused an anonymous request by the time this runs.
#[test]
fn a_viewer_with_a_session_must_present_its_token() {
    use eqldb_core::site::Role;
    let signed_in = super::Viewer {
        account: None,
        role: Role::Editor,
        csrf: Some("the-token".to_string()),
        digest: Some("d".to_string()),
    };
    assert!(signed_in.csrf_ok(Some("the-token")));
    assert!(!signed_in.csrf_ok(Some("the-tokeN")));
    assert!(!signed_in.csrf_ok(Some("")));
    assert!(!signed_in.csrf_ok(None));

    let dev = super::Viewer {
        account: None,
        role: Role::Editor,
        csrf: None,
        digest: None,
    };
    assert!(dev.csrf_ok(None));
    assert!(dev.csrf_ok(Some("anything")));
}

/// The gate is `>=`, not `==`. Four roles compared pairwise would be
/// four chances to write the wrong one.
#[test]
fn only_an_editor_and_an_admin_may_edit() {
    use eqldb_core::site::Role;
    let viewer = |r| super::Viewer {
        account: None,
        role: r,
        csrf: None,
        digest: None,
    };
    assert!(!viewer(Role::Anonymous).editor());
    assert!(!viewer(Role::Contributor).editor());
    assert!(viewer(Role::Editor).editor());
    assert!(
        viewer(Role::Admin).editor(),
        "an admin must not be locked out of the editor"
    );
}

/// Client text is escaped; only the client's own `<br>` and colour tags
/// become markup (EQLDB-307).
///
/// The item page passed a taught spell's rendered description straight to
/// `PreEscaped`, so a description or a referenced spell name carrying `<`
/// was markup on a public page. Every `PreEscaped` left in the handlers is a
/// compiled-in script or the zone map's SVG; nothing read from data.
#[test]
fn client_text_is_escaped_and_nothing_from_data_is_pre_escaped() {
    let out = crate::views::client_markup(
        "Heals <b>you</b> & <script>x</script><br>Then <c \"#66CCFF\">this</c>",
    )
    .into_string();
    assert!(
        out.contains("&lt;b&gt;you&lt;/b&gt; &amp; &lt;script&gt;"),
        "{out}"
    );
    assert!(out.contains("<br>"), "{out}");
    assert!(!out.contains("<script>"), "{out}");

    // Every source file, views included: `code()` reads the top-level
    // handler files only, and the item page is in `views/`. Each is cut at
    // its first column-zero `#[cfg(test)]` so this test does not find itself.
    fn walk(dir: &std::path::Path, out: &mut String) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                out.push_str(text.split("\n#[cfg(test)]").next().unwrap_or_default());
            }
        }
    }
    let mut code = String::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut code,
    );
    assert!(code.contains("UPLOAD_JS"), "the walk read nothing");
    let allowed = |arg: &str| {
        arg.starts_with("body.to_string()")
            || arg.starts_with("\"</svg>\"")
            || arg.starts_with("{konst}")
            || arg.split(')').next().is_some_and(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
            })
    };
    let raw: Vec<&str> = code
        .split("PreEscaped(")
        .skip(1)
        .map(|rest| rest.lines().next().unwrap_or_default())
        .filter(|arg| !allowed(arg))
        .collect();
    assert!(
        raw.is_empty(),
        "PreEscaped on something not compiled in: {raw:?}"
    );
}

/// A selected filename reaches the upload page's notes escaped (EQLDB-306).
///
/// `note` sets innerHTML, and the progress line and the refusal list put
/// `f.name` into it. Every name a note can show goes through `esc`.
#[test]
fn an_upload_filename_is_not_markup() {
    let js = crate::views::UPLOAD_JS;
    assert!(js.contains("function esc(s)"), "the escaper is gone");
    for (n, line) in js.lines().enumerate() {
        let bare = line
            .replace("esc(f.name)", "")
            .replace("headerSafe(f.name)", "")
            .replace("tally.bad.push(f.name)", "");
        assert!(
            !bare.contains("f.name"),
            "upload.js:{}: a filename used without esc: {line}",
            n + 1
        );
    }
    assert!(
        js.contains("tally.bad.slice(0, 6).map(esc)"),
        "the refused names are listed unescaped"
    );
}

/// Logout clears the cookie only for a request that brought a session
/// (EQLDB-329). A cross-site POST arrives without the Lax cookie, passes the
/// CSRF check for having no session, and used to be answered with a
/// clearing cookie all the same.
#[test]
fn a_logout_without_a_session_clears_nothing() {
    let src = crate::source_text::whole();
    let i = src
        .find("async fn do_logout(")
        .expect("do_logout has moved");
    let body = &src[i..];
    let body = &body[..body[20..]
        .find("\nasync fn ")
        .map(|e| e + 20)
        .unwrap_or(body.len())];
    let guard = body
        .find("if viewer.digest.is_none()")
        .expect("logout answers a sessionless request like a real one");
    let clear = body
        .find("cleared_cookie()")
        .expect("logout no longer clears");
    let csrf = body
        .find("viewer.csrf_ok(")
        .expect("logout lost its CSRF check");
    assert!(
        guard < csrf && csrf < clear,
        "the order is: no session, CSRF, then clear"
    );
    assert!(
        !body[guard..csrf].contains("cleared_cookie"),
        "the sessionless branch sends a clearing cookie"
    );
}

/// A public NPC picture is revalidated on every use, and the revalidation
/// asks whether it is still attached (EQLDB-321). A week of `immutable` let
/// shared caches go on serving a picture an editor had detached.
#[test]
fn a_detached_npc_picture_is_not_served_from_cache() {
    assert!(crate::media::SHOT_CACHE.contains("no-cache"));
    assert!(!crate::media::SHOT_CACHE.contains("immutable"));
    let src = crate::source_text::whole();
    let i = src.find("async fn npc_shot(").expect("npc_shot has moved");
    let body = &src[i..];
    let body = &body[..body[20..]
        .find("\nasync fn ")
        .map(|e| e + 20)
        .unwrap_or(body.len())];
    let public = body
        .find("shot_is_public")
        .expect("the attachment check is gone");
    let not_modified = body.find("NOT_MODIFIED").expect("no revalidation answer");
    assert!(
        public < not_modified,
        "a 304 is given before asking whether it is attached"
    );
    assert!(!body.contains("immutable"), "npc_shot still says immutable");
}

/// The bundle endpoint refuses a format version before it stores anything,
/// with the check eqldb-ingest makes (EQLDB-320).
#[test]
fn a_bundle_ingest_cannot_read_is_refused_at_upload() {
    let src = crate::source_text::whole();
    let i = src
        .find("async fn api_upload_bundle(")
        .expect("the handler has moved");
    let body = &src[i..];
    let body = &body[..body[20..]
        .find("\nasync fn ")
        .map(|e| e + 20)
        .unwrap_or(body.len())];
    let check = body
        .find("check_bundle(&doc)")
        .expect("no version check at upload");
    let store = body
        .find("admit_bundle(")
        .expect("the bundle is no longer admitted");
    assert!(
        check < store,
        "the version is checked after the bundle is stored"
    );
}

/// Every HTML response carries the CSP: a POST's page, an error page and the
/// fallback 404, not only a 200 GET (EQLDB-319). Served over a socket by a
/// small router with the real layer, because the header is the router's
/// doing and not any handler's.
#[test]
fn every_html_response_carries_the_csp() {
    use axum::response::Html;
    use std::io::{Read, Write};
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let addr = rt.block_on(async {
        let router = axum::Router::new()
            .route(
                "/token",
                axum::routing::post(|| async { Html("<p>your token</p>") }),
            )
            .route(
                "/refused",
                axum::routing::get(|| async {
                    (axum::http::StatusCode::UNAUTHORIZED, Html("<p>no</p>"))
                }),
            )
            .route("/json", axum::routing::get(|| async { axum::Json(1) }))
            .fallback(|| async { (axum::http::StatusCode::NOT_FOUND, Html("<p>gone</p>")) })
            .layer(axum::middleware::from_fn(crate::middleware::csp_on_html));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
        addr
    });
    let ask = |method: &str, path: &str| -> String {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out.to_ascii_lowercase()
    };
    for (m, p) in [("POST", "/token"), ("GET", "/refused"), ("GET", "/nowhere")] {
        let r = ask(m, p);
        assert!(
            r.contains("content-security-policy:"),
            "{m} {p} has no CSP:\n{r}"
        );
    }
    assert!(
        !ask("GET", "/json").contains("content-security-policy:"),
        "JSON is not a page"
    );
}

/// A login posted from another site is refused before the password is
/// checked (EQLDB-302).
#[test]
fn a_cross_site_login_is_refused() {
    let h = |pairs: &[(&'static str, &str)]| {
        let mut m = axum::http::HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, v.parse().unwrap());
        }
        crate::accounts::same_origin(&m)
    };
    let host = ("host", "eqldb.hammackj.com");
    assert!(h(&[host, ("sec-fetch-site", "same-origin")]));
    assert!(!h(&[host, ("sec-fetch-site", "cross-site")]));
    assert!(!h(&[host, ("sec-fetch-site", "same-site")]));
    assert!(h(&[host, ("origin", "https://eqldb.hammackj.com")]));
    assert!(!h(&[host, ("origin", "https://evil.example")]));
    assert!(!h(&[host, ("origin", "null")]));
    assert!(h(&[host]), "curl, with neither header, is not a browser");
    // Fetch metadata wins over an Origin that agrees with it.
    assert!(!h(&[
        host,
        ("sec-fetch-site", "cross-site"),
        ("origin", "https://eqldb.hammackj.com")
    ]));

    let src = crate::source_text::whole();
    let i = src.find("async fn do_login(").expect("do_login has moved");
    let body = &src[i..];
    let check = body
        .find("!same_origin(&headers)")
        .expect("do_login does not check the origin");
    let sign = body.find(".sign_in(").expect("do_login no longer signs in");
    assert!(check < sign, "the origin is checked after the password");
}
