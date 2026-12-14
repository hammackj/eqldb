//! The admin page and the editor actions on items: tags, icons, flags, and laying
//! authored content over the game cache.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Mark a quest, from the quest's own page. Dev servers only.
///
/// # Why this exists at all
///
/// Releasing a quest is `eqldb-ingest --publish` and `--verify`, and the way
/// you decide is by reading the page. So the decision happens in a browser and
/// the action happens in a terminal, with a name copied between them -- which
/// is exactly how the two marks landed on `druid_test_of_wolf` while the quest
/// is `druid test of wolf`, matching nothing, reported as success.
///
/// # Why it cannot exist in production
///
/// Gated on `viewer.editor()`, which is `EQLDB_SHOW_UNPUBLISHED` and nothing
/// else. A server that hides unreleased quests answers 404 here, exactly as it
/// does for a page it does not serve -- not 403, because "this site does not
/// have that" is the truth.
///
/// One switch rather than two so the buttons and the endpoint cannot disagree.
/// Two would allow a build where the controls render and every press fails,
/// and a build where they do not render and the endpoint still writes.
///
/// # What it deliberately does not do
///
/// It does not verify on your behalf when you publish, and it will not let a
/// quest be verified without saying that it is unpublished and therefore still
/// invisible. Publishing and verifying answer different questions -- "is this
/// worth showing" and "has somebody run it" -- and a button that did both
/// would make the second one free.
/// Tag items as cash loot or tradeskill.
///
/// EverQuest Live prints both and Legends prints neither, so both are
/// judgements somebody makes rather than facts anything can be read to find.
/// They live in `published` where a refresh cannot erase them — the same
/// place the quest, recipe and raid marks live.
pub(crate) async fn item_tags(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "Tagging items", "/admin/item-tags"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.item_tag_candidates())?;
    Ok(editing_page(
        "Item tags",
        "items",
        &nav,
        &[("Item tags", "")],
        views::item_tags(&views::Csrf(viewer.csrf.as_deref()), &rows),
    ))
}

/// The items with no icon.
///
/// A list rather than a picker: the picker lives on the item page, where you
/// can see what the item is before choosing a sprite for it. See
/// [`views::item_icons`] for why the item id column is the one to read.
pub(crate) async fn item_icons(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "Picking icons", "/admin/item-icons"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.items_wanting_an_icon())?;
    // Fetched whole and indexed, not asked per row: 1,476 rows against a
    // table of at most as many, and a query each would be 1,476 round trips
    // to answer one page. `site` may be absent on a workstation, and the
    // column then reads "not ranked yet" throughout, which is true.
    let ranked: std::collections::BTreeMap<String, eqldb_core::site::icons::Suggestion> = app
        .site(|s| s.icon_suggestions())
        .unwrap_or_default()
        .into_iter()
        .map(|s| (eqldb_core::store::base_key(&s.item), s))
        .collect();
    Ok(editing_page(
        "Items with no icon",
        "items",
        &nav,
        &[("Items with no icon", "")],
        views::item_icons(&views::Csrf(viewer.csrf.as_deref()), &rows, &ranked),
    ))
}

pub(crate) async fn mark_item_tag(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<ItemTagForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    // A direction where one was given, and a toggle where none was.
    //
    // The tag list sends `mark` because it draws one button per tag per row
    // and knows which way each should go. The item page draws both tags in
    // one form, where a submit button's name is sent and a hidden field's
    // value cannot depend on which button was used — so it says which tag
    // and lets the current state decide the direction.
    let yes = match form.mark.as_deref() {
        Some("0") => false,
        Some(_) => true,
        None => !app
            .with(|s| s.has_item_tag(&form.item, &form.tag))
            .unwrap_or(false),
    };
    // `mark_item_tag` refuses a kind that is not in `ITEM_TAGS`, so a typed
    // URL cannot write a mark nothing ever reads.
    let key = eqldb_core::store::base_key(&form.item);
    if let Err(e) = keep_mark(&app, &form.tag, &key, yes, viewer.who()) {
        return AppError(e).into_response();
    }
    match app.with(|s| s.mark_item_tag(&form.item, &form.tag, yes)) {
        Ok(_) => Redirect::to(form.back.as_deref().unwrap_or("/admin/item-tags")).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response(),
    }
}

/// Record which sprite an item shows, as chosen by somebody looking at it.
///
/// Written twice on purpose, and the two writes are different claims. The
/// site's `icon_picks` is the decision and is what survives a publish; the
/// game schema's `item_icons` row is the cache, written here so the page
/// shows the new icon immediately rather than at the next promote. That is
/// the arrangement `mark_item_tag` already uses, and the reason is the same:
/// an editor who picks an icon and still sees the old one has no way to tell
/// a saved pick from a lost one.
///
/// The site write goes first. If the cache write then fails the pick is still
/// recorded and the next `--promote-content` lays it down; the other order
/// would show the icon and forget it at the next publish, which is the
/// failure that cannot be seen.
pub(crate) async fn pick_item_icon(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<ItemIconForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let item = form.item.trim();
    if item.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            "an icon needs an item to belong to",
        )
            .into_response();
    }
    // Zero is the clear. The form sends it from a second submit button, so
    // the two actions are one field and there is no way to send both.
    let clearing = form.icon <= 0;
    let evidence = form.evidence.unwrap_or_default();
    // Same guard `keep_mark` uses: a workstation with no site database still
    // has a game one, and the cache write below is the whole of what it can do.
    if app.site.is_some() {
        let r = app.site(|s| {
            if clearing {
                s.unpick_icon(item).map(|_| ())
            } else {
                s.pick_icon(
                    item,
                    form.icon,
                    form.score,
                    form.gap,
                    &evidence,
                    viewer.who(),
                )
            }
        });
        if let Err(e) = r {
            return AppError(e).into_response();
        }
    }
    let r = app.with(|s| {
        if clearing {
            s.clear_icon_pick(item).map(|_| ())
        } else {
            s.set_icon_pick(item, form.icon, form.score, form.gap, &evidence)
        }
    });
    if let Err(e) = r {
        return (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response();
    }
    Redirect::to(form.back.as_deref().unwrap_or("/admin/reviews")).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ItemIconForm {
    pub(crate) csrf: String,
    pub(crate) item: String,
    /// The sprite number, or 0 to take the pick back.
    pub(crate) icon: i64,
    /// The crop it was chosen off, so the pick can be re-examined against the
    /// same pixels. Optional: a pick made from the item page has no crop.
    #[serde(default)]
    pub(crate) evidence: Option<String>,
    /// The matcher's score and margin, when the button came off a ranking.
    /// Zero, the default, means chosen by eye --- see `site::icons`.
    #[serde(default)]
    pub(crate) score: f64,
    #[serde(default)]
    pub(crate) gap: f64,
    #[serde(default)]
    pub(crate) back: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ItemTagForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    pub(crate) item: String,
    pub(crate) tag: String,
    #[serde(default)]
    pub(crate) mark: Option<String>,
    /// Where to go back to, so marking from an item page stays on it.
    #[serde(default)]
    pub(crate) back: Option<String>,
}

/// Where the editing happens, in one place.
///
/// Eight editor pages existed with nothing linking them: every one 404s for a
/// reader, so nothing on the site could point at any of them and an editor
/// had to remember the addresses. A queue nobody can see is a queue nobody
/// works, and the item review queue proved it -- 33 windows waiting, findable
/// only by typing the path.
///
/// The counts are asked the way each page asks them, so this cannot disagree
/// with the page it links to. That costs a handful of queries on a page one
/// person opens; a cached summary would cost a second place for the same
/// number to be wrong, and it would be the one somebody trusts.
pub(crate) async fn admin_page(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "The editor's page", "/admin"));
    }
    let nav = app.nav_sel(&sel);
    let n = |v: usize| Some(v as i64);

    // Each of these is the same call the page behind it makes.
    let reviews = app
        .site(|s| s.queue(Some(eqldb_core::site::content::ITEM)))
        .map(|v| v.len());
    let flagged = app.with(|s| s.flagged_items()).map(|v| v.len());
    // Bundles that arrived and have changed nothing --- the count that says
    // somebody is waiting on the operator rather than the other way round.
    let bundles = app.state(|s| {
        let mut n = 0usize;
        for who in s.contributors_with_bundles()? {
            n += s
                .uploaded_bundles(&who)?
                .iter()
                .filter(|b| b.ingested_at == 0)
                .count();
        }
        Ok(n)
    });
    let tags = app.with(|s| s.item_tag_candidates()).map(|v| v.len());
    // The whole list, not the ones worth doing. Narrowing it to "no item id"
    // here would make the dashboard number disagree with the page's own, and
    // the page is where the two columns that sort the work are.
    let no_icon = app.with(|s| s.items_wanting_an_icon()).map(|v| v.len());
    let recipes = app.with(|s| s.recipe_marks()).map(|v| v.len());
    let raids = app.with(|s| s.raid_marks()).map(|v| v.len());
    // Quests carry three marks; a draft is the one that means "written from a
    // log and not walked", which is the one that is somebody's next job.
    let drafts = app
        .with(|s| s.all_quest_marks())
        .map(|m| m.values().filter(|q| q.draft).count());
    // Ungated: this page is the editor's, and a quest held back is exactly
    // the kind that has no walkthrough yet.
    let unwritten = app.with_gate(true, |s| s.quests_without_steps());
    // Creatures with a pin and no subtitle. The number the editor exists for:
    // 156 of the 167 on the map, because the macro that marks them states a
    // kind and has nowhere to write what the thing is for.
    let unnamed = app
        .with(|s| s.creatures_with_a_marker())
        .map(|v| v.iter().filter(|(_, _, noted)| !noted).count());

    let tasks = vec![
        views::Task {
            href: "/admin/reviews",
            label: "Item windows",
            waiting: reviews.ok().and_then(n),
            blurb: "screenshots read by the parser, waiting for a person",
            admin_only: false,
        },
        views::Task {
            href: "/quests?draft=1",
            label: "Draft quests",
            waiting: drafts.ok().and_then(n),
            blurb: "written from a log, not yet walked",
            admin_only: false,
        },
        views::Task {
            href: "/admin/recipes",
            label: "Recipes",
            waiting: recipes.ok().and_then(n),
            blurb: "observed combines waiting to be stated",
            admin_only: false,
        },
        views::Task {
            href: "/admin/raids",
            label: "Raids",
            waiting: raids.ok().and_then(n),
            blurb: "encounters seen in a log",
            admin_only: false,
        },
        views::Task {
            href: "/admin/item-tags",
            label: "Item tags",
            waiting: tags.ok().and_then(n),
            blurb: "items whose tag the site had to guess",
            admin_only: false,
        },
        views::Task {
            href: "/admin/item-icons",
            label: "Items with no icon",
            waiting: no_icon.ok().and_then(n),
            blurb: "sprites nobody has chosen yet",
            admin_only: false,
        },
        views::Task {
            href: "/admin/flagged",
            label: "Flagged",
            waiting: flagged.ok().and_then(n),
            blurb: "what a reader said was wrong",
            admin_only: false,
        },
        views::Task {
            href: "/admin/recipe-builder",
            label: "Recipe builder",
            waiting: None,
            blurb: "state a recipe the site has not been told",
            admin_only: false,
        },
        views::Task {
            href: "/admin/raid-builder",
            label: "Raid builder",
            waiting: None,
            blurb: "write up an encounter",
            admin_only: false,
        },
        views::Task {
            href: "/admin/quest-builder",
            label: "Quest builder",
            waiting: unwritten.ok().filter(|v| *v > 0),
            blurb: "write the walkthrough a log cannot state",
            admin_only: false,
        },
        views::Task {
            href: "/admin/npc-editor",
            label: "Creature editor",
            waiting: unnamed.ok().filter(|v| *v > 0).and_then(n),
            blurb: "say what a merchant sells, and where it stands",
            admin_only: false,
        },
        views::Task {
            href: "/admin/bundles",
            label: "Bundles",
            waiting: bundles.ok().filter(|v| *v > 0).and_then(n),
            blurb: "sent over the API, and not yet folded in",
            admin_only: false,
        },
        views::Task {
            href: "/admin/tokens",
            label: "Upload tokens",
            waiting: None,
            blurb: "issue and revoke what a contributor uploads with",
            admin_only: true,
        },
        views::Task {
            href: "/account",
            label: "Account",
            waiting: None,
            blurb: "sessions, and where you are signed in",
            admin_only: false,
        },
    ];
    Ok(page(
        "Editing",
        "",
        &nav,
        views::admin(
            viewer
                .account
                .as_ref()
                .map(|a| a.display_name.as_str())
                .unwrap_or(""),
            &tasks,
            viewer.admin(),
        ),
    ))
}

/// Everything somebody has flagged as wrong — the worklist.
///
/// Editable servers only, like the flags themselves. A reader has no use for
/// a list of things the site is unsure about; whoever maintains the data has
/// nothing but use for it.
pub(crate) async fn flagged(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "The flag list", "/admin/flagged"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.flagged_items())?;
    Ok(editing_page(
        "Flagged",
        "items",
        &nav,
        &[("Flagged", "")],
        views::flagged(&rows),
    ))
}

/// State a raid, on a server that can.
///
/// Writes `site.content`, which is the half of the database a publish cannot
/// reach -- `raids` is a table a bundle owns and the ingest empties per
/// contributor, so a raid typed *there* would last until the next refresh and
/// no longer. A server with no accounts has no `site` schema and writes the
/// asset instead; see `stated_store`.
pub(crate) async fn raid_builder(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<RaidQuery>,
    sel: Sel,
) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "The raid builder", "/admin/raid-builder"));
    }
    let nav = app.nav_sel(&sel);
    let path = app.assets.join("raids.json");
    let disp = path.display().to_string();
    let stated = read_raids(&app, &path);
    let mut names = app.with(|s| s.creature_names())?;
    // `creature_names` is longest-first, which is what substring matching in
    // achievement text needs and the wrong order for a list somebody reads.
    names.sort_by_key(|n| n.to_lowercase());
    let want = q.raid.trim().to_lowercase();
    let prefill = (!want.is_empty())
        .then(|| {
            stated
                .iter()
                .find(|r| r.raid.to_lowercase() == want)
                .cloned()
        })
        .flatten();
    Ok(editing_page(
        "Raid builder",
        "items",
        &nav,
        &[("Raid builder", "")],
        views::raid_builder(
            &views::Csrf(viewer.csrf.as_deref()),
            &stated_store(&app, &disp),
            &stated,
            &names,
            prefill.as_ref(),
            &[],
        ),
    ))
}

/// Write one stated raid, live.
pub(crate) async fn state_raid(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Form(form): axum::extract::Form<RaidForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let nav = app.nav_sel(&sel);
    let path = app.assets.join("raids.json");
    let disp = path.display().to_string();
    let mut names = app.with(|s| s.creature_names()).unwrap_or_default();
    names.sort_by_key(|n| n.to_lowercase());
    let anyway = form.anyway.is_some();
    let was = form.was.trim().to_string();
    let raid = form.into_raid();

    let refuse = if raid.raid.trim().is_empty() {
        Some("A raid needs a name.")
    } else if raid.zone.trim().is_empty() {
        Some("A raid needs a zone.")
    } else if raid.encounters.is_empty() {
        Some(
            "A raid with no encounters is a name and nothing else. \
              Name at least one creature.",
        )
    } else {
        None
    };
    let stated = read_raids(&app, &path);
    if let Some(why) = refuse {
        let body = views::raid_builder(
            &views::Csrf(viewer.csrf.as_deref()),
            &stated_store(&app, &disp),
            &stated,
            &names,
            Some(&raid),
            &[],
        );
        return page(&format!("Raid builder — {why}"), "items", &nav, body);
    }

    // The near miss, caught here rather than at review. A raid stating
    // `Innoruuk` where the bestiary says `Innoruuk, the Prince of Hate`
    // joins to nothing and draws no encounter at all.
    if !anyway {
        let unknown = app
            .with(|s| s.unknown_creature_names(&raid.encounters))
            .unwrap_or_default();
        if !unknown.is_empty() {
            let body = views::raid_builder(
                &views::Csrf(viewer.csrf.as_deref()),
                &stated_store(&app, &disp),
                &stated,
                &names,
                Some(&raid),
                &unknown,
            );
            return page("Raid builder", "raids", &nav, body);
        }
    }

    let base = app
        .site(|s| {
            let k = if was.is_empty() {
                raid.key()
            } else {
                was.clone()
            };
            s.live(eqldb_core::site::content::RAID, &k)
        })
        .unwrap_or(None)
        .map(|c| c.payload);
    let payload = raid.entry_over(base.as_ref());
    let written = if app.site.is_some() {
        save_stated(
            &app,
            eqldb_core::site::content::RAID,
            &raid.key(),
            &payload,
            &was,
            viewer.account.as_ref().map(|a| a.id.as_str()).unwrap_or(""),
        )
        .and_then(|down| {
            app.with(|s| {
                for old in &down {
                    s.demote_raid(&old.payload)?;
                }
                s.promote_raid(&payload, true)
            })
        })
        // As above. A raid's mark key is the raid's name key, which is what
        // `Store::mark_raid` uses.
        .and_then(|()| {
            use eqldb_core::store::RaidMark as M;
            let key = eqldb_core::store::key(&raid.raid);
            let who = viewer.who();
            keep_mark(&app, M::Published.kind(), &key, true, who)?;
            keep_mark(&app, M::Verified.kind(), &key, true, who)?;
            keep_mark(&app, M::Draft.kind(), &key, false, who)
        })
    } else {
        eqldb_core::store::Store::state_raid(&path, &raid).map(|_| ())
    };
    match written {
        Ok(()) => Redirect::to("/admin/raid-builder").into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// Take in `pipeline/rank_icons.py`'s output, so the picker has something to
/// offer.
///
/// The ranking cannot be computed here. It needs the crops, the client's icon
/// atlases and about four seconds of numpy an item --- a workstation build,
/// not a query --- so it arrives as a file:
///
/// ```text
/// python3 pipeline/rank_icons.py --crops DIR --out ranked.json
/// eqldb-web --import-icon-ranks ranked.json
/// ```
///
/// The shape is that script's: an object keyed by crop file, each value
/// carrying `item_name`, `score`, `gap` and `candidates` as `[[icon, score],
/// ...]`. Read rather than reshaped by a second script, because a format with
/// one writer and one reader is one thing to keep in step, and two would be
/// three.
///
/// A row the site cannot place is skipped rather than refused: the crops
/// cover items this site has never heard of, and a batch of four hundred
/// should not fail on the one that names a thing nobody has recorded.
pub(crate) fn carry_icon_ranks(site: &eqldb_core::site::Site, path: &str) -> Result<usize> {
    #[derive(serde::Deserialize)]
    struct Ranked {
        item_name: String,
        #[serde(default)]
        score: f64,
        #[serde(default)]
        gap: f64,
        #[serde(default)]
        candidates: Vec<(i64, f64)>,
        #[serde(default)]
        crop: String,
    }
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading the ranking at {path}"))?;
    let by_crop: std::collections::BTreeMap<String, Ranked> = serde_json::from_str(&raw)
        .with_context(|| format!("{path} is not rank_icons.py's output"))?;

    let rows: Vec<eqldb_core::site::icons::Suggestion> = by_crop
        .into_iter()
        .filter_map(|(file, r)| {
            // The top candidate *is* the answer --- `score` is its score.
            // Taking the icon from the list rather than a separate field
            // means the two cannot disagree.
            let &(icon, _) = r.candidates.first()?;
            (!r.item_name.trim().is_empty()).then_some(eqldb_core::site::icons::Suggestion {
                item: r.item_name,
                icon,
                score: r.score,
                gap: r.gap,
                candidates: r.candidates,
                evidence: if r.crop.is_empty() { file } else { r.crop },
            })
        })
        .collect();
    site.suggest_icons(&rows)
}

/// Carry the marks a game schema already holds into `site`, once.
///
/// The step that has to happen before `site` can be the source. `game` holds
/// 376 of them on production --- 98 published quests, 31 released recipes, 36
/// tradeskill tags and the rest --- and every one is an editorial decision
/// somebody made. `promote_overlay` *replaces* what is in `game` with what is
/// in `site`, so running it first on a box that has never been imported would
/// delete all 376 and write none.
///
/// Additive and idempotent: a mark `site` already knows is left alone, so a
/// second run does not rewrite a decider or take a timestamp back. It records
/// that it ran, in `site_meta`, because "no marks" and "no marks any more"
/// are different states and only a record tells them apart.
pub(crate) fn carry_marks(site: &eqldb_core::site::Site, db: &str, schema: &str) -> Result<()> {
    let source = eqldb_core::store::Source::parse(db, schema)?;
    let store = source.open()?;
    let marks = store.all_marks()?;
    let flags = store.all_flags()?;
    let already = site.marks_imported()?;

    let (m, f) = site.import_marks(&marks, &flags)?;
    println!(
        "carried {m} mark(s) and {f} flag(s) from {} into site.",
        source.describe()
    );
    if let Some(at) = already {
        println!("  (an import was already recorded at {at}; this one added what was new)");
    }
    // The counts are the check. `game` had some and `site` ended with none is
    // the shape of a carry that silently did nothing, and it is the state that
    // would make the next promote destructive.
    let have = site.marks()?.len();
    anyhow::ensure!(
        marks.is_empty() || have > 0,
        "{} holds {} mark(s) and site now holds none. Nothing was replaced, \
         but do not run --promote-content until this is understood.",
        source.describe(),
        marks.len()
    );
    println!(
        "site now holds {have} mark(s) and {} flag(s).",
        site.flags()?.len()
    );
    Ok(())
}

/// What became of one accepted reading when it was laid into `game`.
///
/// Three outcomes rather than a `Result`, because "held back" is not an error
/// and counting it as one would have an operator chasing a failure that is
/// the system working.
pub(crate) enum Laid {
    /// In `game`, on the item's page, live.
    Down,
    /// Deliberately not promoted. A graded reading states numbers the grade
    /// rule produces, so publishing it as an item's facts would feed the rule
    /// its own output. The reading stays accepted and stays on the site.
    Held,
    /// Could not be laid down, and why.
    Refused(String),
}

/// Re-read the slug index after something with a page of its own was written.
///
/// `views::is_page` and the three link helpers around it answer from an index
/// built once, from `store.page_keys()`. Anything this process adds to `game`
/// after that is absent from it, and the whole site renders the new thing's
/// name as plain text while its own URL answers perfectly well --- the page
/// exists and nothing leads to it.
///
/// That was invisible while `game` only ever changed between restarts. Two
/// paths ended it: the accept button lays a reading down where it stands, and
/// the quest builder has written `game.quests` from the day it shipped. Both
/// mint keys of a kind `page_keys` reports --- `item` and `quest` --- so both
/// call this.
///
/// Reported, never propagated. By the time this runs the write has committed;
/// a stale index costs an anchor until the next restart, and failing the
/// request over it would tell the editor their work was lost when it was not.
///
/// The cost is `page_keys()` --- 3,843 rows today, already paid once per start
/// --- so it belongs on a write path and not on a render.
pub(crate) fn relearn_slugs(app: &App, what: &str) {
    match app.with(|store| store.page_keys(&app.live())) {
        Ok(keys) => views::learn_slugs(keys),
        Err(e) => eprintln!(
            "[eqldb-web] {what} is live but nothing will link to it \
             until a restart: {e:#}"
        ),
    }
}

/// Lay one accepted item reading into `game`, under the person who saw it.
///
/// Shared by the two callers that must not disagree: `promote_overlay`, which
/// re-lays every accepted reading after a publish, and the accept button,
/// which lays this one down now. They were one loop and one batch job until
/// 8 Sep 2026, which meant an editor accepted a reading and then waited for
/// somebody to run a command before anybody could see it.
///
/// The contributor is the reading's own, which the intake endpoint set from
/// the token. Refused rather than substituted where there is none: the editor
/// who accepted it is not who saw it, and the site's own name would file
/// somebody's photograph as the site's observation. Either would be a worse
/// record than the reading not landing, which is at least visible.
pub(crate) fn lay_down_reading(
    store: &mut eqldb_core::store::Store,
    reading: &eqldb_core::reading::Reading,
) -> Laid {
    match reading.as_item_facts() {
        Ok(None) => Laid::Held,
        Ok(Some(f)) => {
            let who = reading.contributor.trim();
            if who.is_empty() {
                return Laid::Refused("it names no contributor to file it under".into());
            }
            match store.promote_item(&f, who) {
                Ok(_) => Laid::Down,
                Err(e) => Laid::Refused(format!("{e:#}")),
            }
        }
        Err(e) => Laid::Refused(format!("it is not a reading of an item: {e:#}")),
    }
}

/// Copy every live piece of authored content into the game schema.
///
/// # Why this exists as a command
///
/// Because a publish replaces the game schema wholesale. `game_next` is built
/// empty, filled from a bundle and renamed over `game`, and the overlay was
/// never in the bundle -- so a publish leaves `site.content` intact and the
/// pages that read `game` short by however much has been stated since the
/// last one. The overlay is a cache and this is how it is rebuilt.
///
/// Idempotent, and destructive of its own rows only: everything under the
/// overlay contributor is cleared and laid again, so a recipe that was
/// unpublished on the site disappears from the game schema too. Nothing
/// belonging to a real contributor is touched.
///
/// Run by `deploy.sh` immediately after a promote, and by hand as
/// `eqldb-web --promote-content` when something needs putting back.
pub(crate) fn promote_overlay(site: &eqldb_core::site::Site, db: &str, schema: &str) -> Result<()> {
    use eqldb_core::site::content;

    let source = eqldb_core::store::Source::parse(db, schema)?;
    let mut store = source.open()?;
    store.clear_overlay().context(
        "clearing the overlay. This needs INSERT, UPDATE and DELETE on the six \
         tables postgres-setup.sh names -- see eqldb_core::pg::OVERLAY_TABLES.",
    )?;

    let recipes = site.live_of_kind(content::RECIPE)?;
    let raids = site.live_of_kind(content::RAID)?;
    // Quests were missing from this list for as long as the builder existed.
    // A walkthrough typed in went straight into the game schema and was never
    // laid again, so the next publish -- which replaces the schema from the
    // bundles -- dropped it, while `site.content` still held it and the marks
    // still said released and verified. What a reader saw was a quest marked
    // **verified** with nothing written on it.
    let quests = site.live_of_kind(content::QUEST)?;
    let npcs = site.live_of_kind(content::NPC)?;
    let book_pages = site.live_of_kind(content::BOOK_PAGE)?;
    let book_tags = site.live_of_kind(content::BOOK)?;
    let book_recipes = site.live_of_kind(content::BOOK_RECIPE)?;
    // The two kinds `content::KINDS` has always named and nothing has ever
    // promoted. An accepted item reading went into `site.content` and stopped
    // there; 41 of them were accepted and invisible on 8 September, and the
    // only route out was a pull back to the workstation, which is the round
    // trip the review queue exists to remove.
    let items = site.live_of_kind(content::ITEM)?;
    let tasks = site.live_of_kind(content::TASK)?;
    let (mut r, mut d, mut bad) = (0usize, 0usize, 0usize);
    let (mut q, mut n) = (0usize, 0usize);
    let (mut i, mut held, mut t) = (0usize, 0usize, 0usize);
    for c in &recipes {
        // The stored payload, not a struct rebuilt from part of it: the
        // payload is the whole asset entry, and `recipe_id` hashes fields
        // the builder's form does not edit. See `Store::promote_recipe`.
        // Released only where an editor stated it here. An imported recipe
        // carries whatever release decision was already recorded against it,
        // and re-asserting that in bulk would publish a review backlog.
        let release = c.source == content::Source::Web;
        match store.promote_recipe(&c.payload, release) {
            Ok(_) => r += 1,
            // Named, not skipped: a live row this cannot read is a recipe
            // somebody stated and nobody will ever see, and the count would
            // otherwise report a success that is short by one.
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    for c in &raids {
        match store.promote_raid(&c.payload, c.source == content::Source::Web) {
            Ok(()) => d += 1,
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    for c in &quests {
        // Released only where an editor stated it here, as above: an imported
        // quest carries whatever decision was already recorded against it.
        match store.promote_quest(&c.payload, c.source == content::Source::Web) {
            Ok(()) => q += 1,
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    for c in &npcs {
        match store.promote_npc(&c.payload) {
            Ok(()) => n += 1,
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    // The book editor's three kinds, counted together: a page correction,
    // a book's tags and a recipe attributed to it are all one editor's
    // statements about one book.
    let mut b = 0usize;
    let books = book_pages
        .iter()
        .map(|c| (c, store.promote_book_page(&c.payload)))
        .chain(
            book_tags
                .iter()
                .map(|c| (c, store.promote_book_tags(&c.payload))),
        )
        .chain(
            book_recipes
                .iter()
                .map(|c| (c, store.promote_book_recipe(&c.payload))),
        );
    for (c, laid) in books {
        match laid {
            Ok(()) => b += 1,
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    // The readings, after the four authored kinds and after `clear_overlay`
    // has already run -- which is safe only because `clear_overlay` does not
    // name `item_facts`. It must never be added to it: a tooltip is written
    // under the contributor who photographed it, indistinguishable from the
    // rows their bundles carry, so clearing would delete ingested data.
    for c in &items {
        let Some(reading) = eqldb_core::reading::Reading::from_payload(&c.payload) else {
            eprintln!("  {} is live and will not parse as a reading", c.key);
            bad += 1;
            continue;
        };
        match lay_down_reading(&mut store, &reading) {
            Laid::Down => i += 1,
            Laid::Held => held += 1,
            Laid::Refused(why) => {
                eprintln!("  {} is live and was not promoted: {why}", c.key);
                bad += 1;
            }
        }
    }
    // A task reading goes through the quest path, because that is what it is:
    // `Reading::as_quest` fills in the two things a journal window states and
    // leaves the giver, reward and notes for a person. It lands under
    // `OVERLAY_CONTRIBUTOR` like every other authored quest, so unlike an
    // item reading it *is* re-laid on every promote and does come down when
    // it is unpublished.
    for c in &tasks {
        let Some(reading) = eqldb_core::reading::Reading::from_payload(&c.payload) else {
            eprintln!("  {} is live and will not parse as a reading", c.key);
            bad += 1;
            continue;
        };
        let quest = reading.as_quest();
        if quest.name.trim().is_empty() {
            eprintln!("  {} is live and names no task", c.key);
            bad += 1;
            continue;
        }
        // Never released by promoting. A journal window is evidence that a
        // task exists, not a walkthrough somebody wrote, and releasing it
        // would publish a page with two fields on it.
        match serde_json::to_value(&quest)
            .map_err(anyhow::Error::from)
            .and_then(|v| store.promote_quest(&v, false))
        {
            Ok(()) => t += 1,
            Err(e) => {
                eprintln!("  {} is live and could not be promoted: {e:#}", c.key);
                bad += 1;
            }
        }
    }
    // Once, for the batch. Both statements are set-based over the whole item
    // key union, so one per reading would be forty scans to do the work of
    // one -- and without either, a released reading is on its item's page and
    // missing from every list that says what is new.
    let mut unstamped = None;
    if i > 0 {
        if let Err(e) = store.stamp_new_items(time::OffsetDateTime::now_utc().unix_timestamp()) {
            eprintln!("  the readings landed and the arrival dates did not: {e:#}");
            // Its own outcome, not `bad += 1`.
            //
            // `bad` counts rows that would not parse, and the message it
            // feeds says they are "still in `site.content`; nothing was
            // lost". Neither half is true of this: every reading landed, and
            // what is missing is one set-based stamp over all of them. It
            // read as one unreadable row and sent the reader looking for a
            // row that was fine.
            unstamped = Some(format!("{e:#}"));
        }
    }

    println!(
        "promoted {r} recipe(s), {d} raid(s), {q} quest(s), {n} creature note(s), \
         {b} book statement(s), {i} item reading(s) and {t} task reading(s) into {}.",
        source.describe()
    );
    if held > 0 {
        // Not a failure and not silent. A graded reading is held by the same
        // rule `emit_itemfacts.py` applies, and a reviewer who accepted one
        // and cannot find it on the site deserves to be told why.
        println!(
            "  {held} accepted reading(s) held back as graded: a +N window states \
             numbers the grade rule produces, so it is not an input to it."
        );
    }
    if let Some(why) = unstamped {
        anyhow::bail!(
            "{i} reading(s) landed and none of them are dated: {why}\n       \
             They are on their items' pages and missing from every list that \
             asks when an item arrived. Nothing is lost and nothing needs \
             re-accepting -- grant the privilege and run --promote-content again."
        );
    }
    anyhow::ensure!(
        bad == 0,
        // `source.describe()` and not `{schema}`, which is empty on the
        // path that reaches here: the schema is parsed out of the connection
        // by `Source::parse`, and the bare argument is only set when somebody
        // passed `--schema`. The line above it had it right and this one read
        // "are not in ." for as long as it has existed -- found on eqldb-dev
        // by making a reading fail on purpose, which is the only way anybody
        // sees this string.
        "{bad} live row(s) could not be read and are not in {}. \
         They are still in `site.content`; nothing was lost.",
        source.describe()
    );
    // The claim this makes is "the game schema now says what the site says",
    // and a count is what can check it. Zero on both sides is a legitimate
    // answer on a box where nothing has been stated -- said rather than
    // passed over in silence, because it is also what a broken import looks
    // like.
    if r == 0 && d == 0 && q == 0 && n == 0 && i == 0 && t == 0 {
        println!("Nothing is live in `site.content`, so the overlay is empty.");
    }

    // And the marks, which are replaced rather than added to.
    //
    // A publish loads the workstation's snapshot marks and all, so a merge
    // would leave every row that snapshot carries standing -- and a recipe
    // taken down on the site would come back at the next deploy. Replacing is
    // what makes an un-mark work.
    //
    // Guarded on the record of the carry-across and not on a row count,
    // because an editor who removed every mark on purpose looks exactly like
    // a schema nobody has imported, and the two want opposite treatment. This
    // refuses rather than guesses.
    match site.marks_imported()? {
        None => {
            let live = store.all_marks()?.len();
            anyhow::ensure!(
                live == 0,
                "{schema} holds {live} editorial mark(s) and site has never been \
                 imported, so replacing them would delete every one. Run\n\n    \
                 eqldb-web --import-marks\n\nfirst -- it is additive and can be \
                 run twice. The overlay above is laid; only the marks were \
                 left alone."
            );
            println!("No marks anywhere yet, so there is nothing to lay down.");
        }
        Some(_) => {
            let marks: Vec<_> = site
                .marks()?
                .into_iter()
                .map(|m| (m.kind, m.key, m.marked))
                .collect();
            let flags: Vec<_> = site
                .flags()?
                .into_iter()
                .map(|f| (f.base_key, f.note, f.flagged_at))
                .collect();
            let (gone_m, put_m) = store.replace_marks(&marks)?;
            let (gone_f, put_f) = store.replace_flags(&flags)?;
            println!("marks: {put_m} laid over {gone_m}; flags: {put_f} over {gone_f}.");
        }
    }

    // And the icon choices, which are laid over their own rows only.
    //
    // Not guarded the way the marks are. That guard exists because a schema
    // full of marks and a site that has never been imported are the same
    // picture, and replacing would delete somebody's work. There is no
    // equivalent here: nothing ever wrote a `PICKED_BY` row except this, so
    // an empty `site.icon_picks` means nobody has picked an icon and clearing
    // that contributor is exactly right. Every contributed icon is left
    // standing either way -- that is what makes this safe and the marks not.
    let picks: Vec<_> = site
        .icon_picks()?
        .into_iter()
        .map(|p| (p.base_key, p.item, p.icon, p.score, p.gap, p.evidence))
        .collect();
    let (gone_i, put_i) = store.replace_icon_picks(&picks)?;
    println!("icons: {put_i} chosen icon(s) laid over {gone_i}.");
    Ok(())
}
