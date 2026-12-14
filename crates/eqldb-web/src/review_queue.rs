//! The review queues: uploaded bundles waiting to be admitted, and item readings
//! waiting to be accepted.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Everything waiting to be looked at.
///
/// Editor-gated like every other review surface, and gated the same way:
/// `viewer.editor()`, which on a server with no accounts is whatever
/// `EQLDB_SHOW_UNPUBLISHED` says. That switch is why this page needs saying
/// out loud — the gate that hides an editor page from production also hides
/// it from every check that runs against production, and `/recipe-builder`
/// What has been sent to `POST /api/bundle` and what it would do.
///
/// # Why it is editor-gated and per-request
///
/// It names contributors, their file sizes and what they have sent, none of
/// which is a reader's business. Gated on `app.site.is_none() || !editor`
/// before anything else runs, for the reason `review_queue` states above and
/// `/recipe-builder` demonstrated: a page whose gate hides it from production
/// is a page nothing has ever run there.
pub(crate) async fn bundle_queue(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if app.site.is_none() || !viewer.editor() {
        return Ok(no_editor(&app, "Bundles", "/admin/bundles"));
    }
    // No uploads directory means nothing can have been sent, which is a
    // different answer from an empty list and is worth saying that way.
    let Some(dir) = app.uploads.as_ref().clone() else {
        return Ok(no_editor(&app, "Bundles", "/admin/bundles"));
    };
    let nav = app.nav_sel(&sel);

    // Read whole rather than one lookup per row: the list is tens of bundles
    // and this is one query instead of tens of round trips.
    let decided: std::collections::HashMap<(String, String), String> = app
        .site(|s| s.bundle_decisions())?
        .into_iter()
        .map(|d| ((d.contributor, d.bundle_id), d.decision))
        .collect();

    // Which sections of which bundles are unlike their sender's others. One
    // query for the queue, and the judging is `census::stand_out`, which is
    // the same rule the bundle page applies --- the queue is a shorter way of
    // saying what that page would say, not a second opinion.
    //
    // Empty on failure rather than a 500: a queue that will not render
    // because a comparison failed is worse than a queue without the column.
    let odd = app
        .site(|s| Ok(eqldb_core::site::census::stand_out(&s.census_all()?)))
        .unwrap_or_default();

    let mut rows: Vec<views::Sent> = Vec::new();
    for who in app.state(|s| s.contributors_with_bundles())? {
        for b in app.state(|s| s.uploaded_bundles(&who))? {
            let on_disk = dir
                .join(&who)
                .join("bundles")
                .join(format!("{}.json", b.bundle_id))
                .exists();
            let decision = decided
                .get(&(who.clone(), b.bundle_id.clone()))
                .cloned()
                .unwrap_or_default();
            rows.push(views::Sent {
                decision,
                received: when(b.received),
                generated: when(b.generated_at),
                generator: b.generator,
                size: eqldb_core::fmt::bytes(b.bytes),
                ingested: if b.ingested_at == 0 {
                    String::new()
                } else {
                    when(b.ingested_at)
                },
                odd: odd
                    .get(&(who.clone(), b.bundle_id.clone()))
                    .map(|v| {
                        let mut said: Vec<String> =
                            v.iter().map(|(t, r)| views::odd_says(t, r)).collect();
                        // Alphabetical, so a row reads the same on every
                        // refresh: `stand_out` returns a hash map's order,
                        // which is nobody's.
                        said.sort();
                        said
                    })
                    .unwrap_or_default(),
                who: who.clone(),
                id: b.bundle_id,
                on_disk,
            });
        }
    }
    // Newest first: the one that arrived last is the one waiting to be
    // looked at, and the list only grows.
    rows.sort_by(|a, b| b.received.cmp(&a.received));

    Ok(editing_page(
        "Bundles",
        "",
        &nav,
        &[("Bundles", "")],
        views::bundles(&rows),
    ))
}

/// One stored bundle, read off disk and counted against the site.
///
/// Reads the document rather than the ingest record, because the record says
/// only that something arrived. Everything shown is either in the file or a
/// `SELECT` away, which is what makes this page reachable under the web
/// credential at all --- see `store::preview`.
pub(crate) async fn bundle_one(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Path((who, id)): axum::extract::Path<(String, String)>,
) -> PageResult {
    if app.site.is_none() || !viewer.editor() {
        return Ok(no_editor(&app, "Bundles", "/admin/bundles"));
    }
    let Some(dir) = app.uploads.as_ref().clone() else {
        return Ok(no_editor(&app, "Bundles", "/admin/bundles"));
    };
    // Both halves of the path become a directory and a filename, so both are
    // checked as one. `who` is a contributor name the token issued under and
    // `id` is a content digest; neither has any business containing a
    // separator, and a page that took them on trust would serve any file on
    // the host.
    if !eqldb_core::uploads::name_is_a_safe_directory(&who)
        || !eqldb_core::uploads::name_is_a_safe_directory(&id)
    {
        return Ok((StatusCode::NOT_FOUND, "no such bundle").into_response());
    }
    let path = dir.join(&who).join("bundles").join(format!("{id}.json"));
    let nav = app.nav_sel(&sel);
    // Up to 64 MB read and parsed: off the async workers (EQLDB-301).
    let Ok(text) = crate::uploads::offload(|| std::fs::read_to_string(&path)) else {
        return Ok((StatusCode::NOT_FOUND, "no such bundle").into_response());
    };
    let parsed = crate::uploads::offload(|| serde_json::from_str(&text));
    let bundle: eqldb_core::bundle::Bundle = match parsed {
        Ok(b) => b,
        // Said rather than 500'd: a document that will not parse is exactly
        // what an inspector is for, and the parse error names the field.
        Err(e) => {
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("that bundle does not parse, so nothing can ingest it either: {e}"),
            )
                .into_response())
        }
    };
    let preview = app.with(|s| s.preview_bundle(&bundle))?;

    let held = app.site(|s| s.bundle_decision(&who, &id))?;
    // Whether it has already been folded in, which is the one thing that
    // makes the form pointless: the rows are in, and a decision after the
    // fact is `--withdraw`'s job rather than this page's.
    let ingested = app
        .state(|s| s.uploaded_bundles(&who))?
        .into_iter()
        .any(|b| b.bundle_id == id && b.ingested_at != 0);
    // Backfill: this bundle may predate the census table, and the document
    // is parsed and counted in hand either way. Recording it here also means
    // a bundle read twice is not counted twice --- the row is keyed on the
    // bundle id, which is the digest of its bytes.
    let counted: Vec<eqldb_core::site::census::Counted> = preview
        .sections
        .iter()
        .map(|s| eqldb_core::site::census::Counted {
            table_name: s.table.to_string(),
            rows: s.carried as i64,
        })
        .collect();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    // Only when it is not already counted. The write is one statement per
    // section, and this page is opened repeatedly while somebody decides.
    if let Err(e) = app.site(|s| {
        if !s.census_recorded(&who, &id)? {
            s.record_census(&who, &id, preview.generated_at, &counted, now)?;
        }
        Ok(())
    }) {
        eprintln!("[eqldb-web] could not record what {id} carried: {e:#}");
    }
    // How each section reads against this sender's earlier bundles: their
    // whole history in one query, and the rule applied to it here. The rule
    // is a pure function of the numbers, which is what makes that safe --
    // the page and its tests are reading the same `against`, not two
    // statements of one rule.
    //
    // Empty on failure rather than a 500: a missing comparison costs a
    // column, and refusing to show a bundle because its history could not be
    // read would be the page failing at the job it exists for.
    let history = app
        .site(|s| s.census_by_table(&who, &id))
        .unwrap_or_default();
    let readings: Vec<eqldb_core::site::census::Reading> = counted
        .iter()
        .map(|c| {
            eqldb_core::site::census::against(
                history
                    .get(&c.table_name)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
                c.rows,
            )
        })
        .collect();

    let decided = views::Decided {
        decision: held.as_ref().map(|d| d.decision.as_str()).unwrap_or(""),
        why: held.as_ref().map(|d| d.why.as_str()).unwrap_or(""),
        when: &held.as_ref().map(|d| when(d.decided)).unwrap_or_default(),
        ingested,
    };
    Ok(editing_page(
        "Bundle",
        "",
        &nav,
        // The id rather than the contributor: a person can send several, and
        // the id is what the queue row, the ingest log and the worker's
        // output all name it by.
        &[("Bundles", "/admin/bundles"), (&id, "")],
        views::bundle(
            &who,
            &id,
            &preview,
            &readings,
            &decided,
            viewer.csrf.as_deref(),
        ),
    ))
}

/// Accept or reject one bundle.
///
/// # What pressing it does, and what it does not
///
/// It writes a row to `site.bundle_decisions` and nothing else. The rows a
/// bundle carries are still folded in by `worker.sh --bundles`, under the
/// importer's credential, because `eqldb_web` holds INSERT on eight tables in
/// `game` and a bundle writes thirty-four. That split is deliberate and is
/// what stops a form on a page from writing what a bundle says.
///
/// So the honest description of this button is *decides*, not *imports*, and
/// the page says so in those words rather than leaving somebody to discover
/// it when the numbers do not move.
pub(crate) async fn bundle_decide(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Path((who, id)): axum::extract::Path<(String, String)>,
    axum::extract::Form(form): axum::extract::Form<DecideForm>,
) -> Response {
    if app.site.is_none() || !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    if !eqldb_core::uploads::name_is_a_safe_directory(&who)
        || !eqldb_core::uploads::name_is_a_safe_directory(&id)
    {
        return (StatusCode::NOT_FOUND, "no such bundle").into_response();
    }
    use eqldb_core::site::decisions::{ACCEPTED, REJECTED};
    let decision = match form.action.as_str() {
        "accept" => ACCEPTED,
        "reject" => REJECTED,
        // Not a redirect: the only way to arrive here is a hand-built
        // request, and it is not reading the answer either way.
        other => {
            return (
                StatusCode::BAD_REQUEST,
                format!("{other:?} is not a decision"),
            )
                .into_response()
        }
    };
    // The reason is insisted on in `Site::decide_bundle` as well, and that is
    // where the rule lives. Here it is a better message: an editor who left
    // the box empty wants the page back with their reject button still
    // there, not a 500 shaped like a database error.
    let why: String = form.why.trim().chars().take(600).collect();
    if decision == REJECTED && why.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            "a rejection needs a reason -- it is what the sender is given to fix",
        )
            .into_response();
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    match app.site(|s| s.decide_bundle(&who, &id, decision, &why, viewer.who(), now)) {
        Ok(()) => Redirect::to(&format!("/admin/bundles/{who}/{id}")).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// went out 500ing on PostgreSQL because nothing had ever opened it there.
/// The tests below open this one signed in.
pub(crate) async fn review_queue(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    // The queue lives in `site.content`, so a server without a `site` schema
    // has no queue at all -- not an empty one. Checked *before* the role,
    // because `EQLDB_SHOW_UNPUBLISHED` makes a server with no accounts an
    // editor: without this the gate would pass and `app.site` would then bail,
    // which is a 500 on the one kind of server that can never serve this page.
    // That is exactly how `/recipe-builder` shipped broken -- the gate that
    // hid it from production hid it from every check as well.
    if app.site.is_none() || !viewer.editor() {
        return Ok(no_editor(&app, "Item review", "/admin/reviews"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.site(|s| s.queue(Some(eqldb_core::site::content::ITEM)))?;
    let counts = app.site(|s| s.content_counts())?;
    let of = |state: &str| -> i64 {
        counts
            .iter()
            .filter(|(k, st, _)| k == eqldb_core::site::content::ITEM && st == state)
            .map(|(_, _, n)| *n)
            .sum()
    };
    // Parsed once here rather than in the view, so a payload that will not
    // read is dropped from the list instead of making the page 500. Same
    // rule `site::content::row` follows for the same reason.
    let mut waiting: Vec<views::Waiting> = rows
        .iter()
        .filter_map(|row| {
            eqldb_core::reading::Reading::from_payload(&row.payload)
                .map(|reading| views::Waiting { row, reading })
        })
        .collect();
    // Worst first. `sort_by` on a partial order needs a total one, and the
    // readings with no score at all sort last rather than compare unequal to
    // everything.
    waiting.sort_by(|a, b| {
        views::queue_rank(a)
            .partial_cmp(&views::queue_rank(b))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.row.created.cmp(&b.row.created))
    });
    // The icon half of the queue: every item with no icon that a ranking
    // covers. Derived rather than stored, so a ranking imported later joins
    // the queue by itself and an approved one leaves it by having an icon.
    let mut ranked: std::collections::BTreeMap<String, eqldb_core::site::icons::Suggestion> = app
        .site(|s| s.icon_suggestions())?
        .into_iter()
        .map(|s| (eqldb_core::store::base_key(&s.item), s))
        .collect();
    // The picture each ranking came off, where a reading carried it here: an
    // editor approving an icon wants to see the window, not its file name.
    let pictures = ranked_crop_urls(&app)?;
    let mut icons: Vec<_> = app
        .with(|s| s.items_wanting_an_icon())?
        .into_iter()
        .filter_map(|r| {
            ranked.remove(&r.base_key).map(|s| {
                let url = pictures.get(&s.evidence).cloned();
                (r, s, url)
            })
        })
        .collect();
    // Clear ones first, then the most-looted: the order the work pays off in.
    icons.sort_by_key(|(r, s, _)| (!s.is_certain(), std::cmp::Reverse(r.looted)));
    Ok(editing_page(
        "Item review",
        "items",
        &nav,
        &[("Item review", "")],
        views::review_queue(
            &waiting,
            (of("review"), of("published"), of("rejected")),
            time::OffsetDateTime::now_utc().unix_timestamp(),
            app.uploads.is_some(),
            &views::Csrf(viewer.csrf.as_deref()),
            &icons,
        ),
    ))
}

/// The fix-list: every rejection, as one block for the reader.
pub(crate) async fn review_prompt(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if app.site.is_none() || !viewer.editor() {
        return Ok(no_editor(&app, "Item review", "/admin/reviews/prompt"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.site(|s| s.decided_since(eqldb_core::site::content::ITEM, 0, 5000))?;
    let pairs: Vec<(
        &eqldb_core::site::content::Content,
        eqldb_core::reading::Reading,
    )> = rows
        .iter()
        .filter(|r| r.state == eqldb_core::site::content::State::Rejected)
        .filter_map(|r| {
            eqldb_core::reading::Reading::from_payload(&r.payload).map(|read| (r, read))
        })
        .collect();
    Ok(editing_page(
        "The fix-list",
        "items",
        &nav,
        &[("Item review", "/admin/reviews"), ("The fix-list", "")],
        views::review_prompt(&pairs),
    ))
}

/// One reading.
pub(crate) async fn review_one(
    State(app): State<App>,
    Path(id): Path<String>,
    viewer: Viewer,
    sel: Sel,
) -> PageResult {
    if app.site.is_none() || !viewer.editor() {
        return Ok(no_editor(
            &app,
            "Item review",
            &format!("/admin/reviews/{id}"),
        ));
    }
    let nav = app.nav_sel(&sel);
    let Some(row) = app.site(|s| s.content(&id))? else {
        return Ok(missing(&nav, "that reading"));
    };
    if row.kind != eqldb_core::site::content::ITEM {
        return Ok(missing(&nav, "that reading"));
    }
    let Some(reading) = eqldb_core::reading::Reading::from_payload(&row.payload) else {
        return Ok(missing(&nav, "a readable version of that reading"));
    };
    // The URL, not the bytes: the picture is fetched by the browser against
    // its own gate, so a page that renders is not a page that has read a
    // 150 KB file into memory to decide whether to draw an `<img>`.
    let shot = crop_url(&app, &reading);
    let name = reading.item();
    // The catalogue's icon, and what the item is already tagged as. Both are
    // asked of the game store rather than the reading: a reading is one
    // photograph and neither fact belongs to it.
    //
    // An item the catalogue has never heard of gets no icon and no tags —
    // `mark_item_tag` has nothing to hang a tag on, and drawing the buttons
    // would be offering a write that cannot land.
    let icons = views::review::Icons {
        on_file: app.with(|s| s.item_icon(name)).unwrap_or(None),
        chosen: app.with(|s| s.chosen_icon(name)).unwrap_or(None),
        sheets: sheets_installed(&app),
        // Only the uncertain ones. A match that clears the bar is written
        // when the reading is accepted, so it arrives as `chosen` and saying
        // it twice would read as two different facts.
        suggested: match reading.icon {
            Some(n) if n > 0 && !reading.icon_is_certain() => Some((n, reading.icon_score)),
            _ => None,
        },
    };
    // The spell a `Spell:` or `Song:` scroll teaches, and its description as
    // the spell's own page renders it. The client writes a scroll's
    // Description straight off the spell, so this is the same sentence the
    // crop should hold --- out of a table rather than out of a photograph.
    //
    // Every step is allowed to come back empty and the page simply does not
    // draw the panel: not a scroll, a scroll naming a spell this site has
    // never had, or a spell whose row carries no description.
    let scroll = eqldb_core::spells::scroll_of(name)
        .map(str::to_string)
        .and_then(|spell| {
            let id = app.with(|s| s.spell_by_name(&spell)).ok().flatten()?;
            let page = app.with(|s| s.spell(id)).ok().flatten()?;
            let d = eqldb_core::spells::duration(page.duration_formula, page.duration_ticks);
            Some(views::review::Scroll {
                id,
                spell: page.name.clone(),
                description: eqldb_core::spells::render_full(
                    &page.description,
                    &page.effects,
                    d,
                    &page.refs,
                    eqldb_core::store::quoted(&page),
                ),
            })
        });
    let tags: Vec<views::review::Tag> = if name.is_empty() {
        Vec::new()
    } else {
        eqldb_core::store::ITEM_TAGS
            .iter()
            .map(|(kind, label)| {
                (
                    *kind,
                    *label,
                    app.with(|s| s.has_item_tag(name, kind)).unwrap_or(false),
                )
            })
            .collect()
    };
    Ok(editing_page(
        &format!("{} — item review", name),
        "items",
        &nav,
        // The item's name, which is what a reviewer is looking at and what
        // they would search for. The reading's id is in the URL and on the
        // page; it is not what anybody calls this.
        &[("Item review", "/admin/reviews"), (name, "")],
        views::review_one(
            &views::Csrf(viewer.csrf.as_deref()),
            &row,
            &reading,
            shot.as_deref(),
            icons,
            &tags,
            scroll.as_ref(),
            time::OffsetDateTime::now_utc().unix_timestamp(),
        ),
    ))
}

/// Every reading's crop name, mapped to where its picture is served.
///
/// A ranking names the crop it came off, and the same crop is a reading's
/// `crop`; the reading carries the `shot_key` the picture is stored under.
/// Readings in every state, because an accepted window is still the picture
/// an icon was ranked from. Empty on a server that keeps no uploads.
pub(crate) fn ranked_crop_urls(app: &App) -> Result<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    if app.uploads.is_none() {
        return Ok(out);
    }
    let kind = eqldb_core::site::content::ITEM;
    let mut rows = app.site(|s| s.queue(Some(kind)))?;
    rows.extend(app.site(|s| s.decided_since(kind, 0, 1_000_000))?);
    for row in &rows {
        if let Some(reading) = eqldb_core::reading::Reading::from_payload(&row.payload) {
            if let Some(url) = crop_url(app, &reading) {
                out.entry(reading.crop.clone()).or_insert(url);
            }
        }
    }
    Ok(out)
}

/// Where a reading's crop is served from, or `None` when there is no picture.
///
/// A URL rather than a path, and it goes through this server rather than
/// naming the file: the crops sit under the uploads root, which is not
/// public and must not become public because a review page linked into it.
pub(crate) fn crop_url(app: &App, reading: &eqldb_core::reading::Reading) -> Option<String> {
    if reading.shot_key.is_empty() || app.uploads.is_none() {
        return None;
    }
    Some(format!("/admin/reviews/{}/crop", reading.shot_key))
}

/// The picture a reading was read off.
///
/// Addressed by the shot's digest rather than by the reading's id, so the
/// browser caches one copy of a crop that several readings cite. Editor-gated
/// all the same: an uploads directory is not a public directory, and the
/// digest is not a secret — it is printed on the page above the image.
pub(crate) async fn review_crop(
    State(app): State<App>,
    Path(key): Path<String>,
    viewer: Viewer,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    let Some(dir) = app.uploads.as_ref().clone() else {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    };
    // The digest names a file. Checked as one rather than trusted because it
    // came out of a database: a key that is not hex is not a key this server
    // wrote, and `..` in it is somebody walking the disk.
    if key.is_empty() || key.len() > 128 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return (StatusCode::NOT_FOUND, "no such crop").into_response();
    }
    // Which contributor's directory it is in is not on the URL, so it is
    // looked for. There are a handful of contributors and this is an editor
    // fetching one picture, so the walk is cheaper than the column would be.
    let Ok(entries) = std::fs::read_dir(&*dir) else {
        return (StatusCode::NOT_FOUND, "no such crop").into_response();
    };
    for who in entries.flatten() {
        for ext in ["png", "jpg", "jpeg", "gif", "bmp", "webp"] {
            let p = who.path().join("shots").join(format!("{key}.{ext}"));
            if let Ok(bytes) = std::fs::read(&p) {
                let ctype = match ext {
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    "bmp" => "image/bmp",
                    "webp" => "image/webp",
                    _ => "image/png",
                };
                return (
                    [
                        (header::CONTENT_TYPE, ctype),
                        // Immutable: the name is the content's digest, so a
                        // different picture is a different URL by
                        // construction. `private` because this is behind a
                        // sign-in and must not sit in a shared cache.
                        (header::CACHE_CONTROL, "private, max-age=86400, immutable"),
                    ],
                    bytes,
                )
                    .into_response();
            }
        }
    }
    (StatusCode::NOT_FOUND, "no such crop").into_response()
}

/// Accept, save or reject one reading.
///
/// The form field names carry the field names — `f.item`, `f.classes` — so
/// this takes a map rather than a struct. That is the only shape that works:
/// what a window prints is not a fixed list, and a struct here would silently
/// drop any field the reader learned to read after this was compiled.
pub(crate) async fn review_act(
    State(app): State<App>,
    Path(id): Path<String>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<std::collections::HashMap<String, String>>,
) -> Response {
    if app.site.is_none() || !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(form.get("csrf").map(String::as_str)) {
        return stale();
    }
    let row = match app.site(|s| s.content(&id)) {
        Ok(Some(r)) => r,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such reading").into_response(),
        Err(e) => return AppError(e).into_response(),
    };
    if row.kind != eqldb_core::site::content::ITEM {
        return (StatusCode::NOT_FOUND, "no such reading").into_response();
    }
    let Some(mut reading) = eqldb_core::reading::Reading::from_payload(&row.payload) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "that reading will not parse",
        )
            .into_response();
    };
    let action = form.get("action").map(String::as_str).unwrap_or("");

    if row.state == eqldb_core::site::content::State::Published {
        // Already accepted, so it is not edited in place: that would change
        // what the workstation is about to pull without anything recording
        // that it changed, which is the one thing `amend_content` refuses to
        // do.
        //
        // What it can be is *corrected*: the edits go into a new reading of
        // the same window, which is then accepted like any other. `publish`
        // stands this one down to a draft, so the wrong version stays on
        // record beside the right one and nothing is overwritten. Before this
        // a live mistake had no way out short of a new screenshot -- the
        // queue refuses a crop it already holds -- and five live songs sat
        // with the scribe warning for a description.
        if action != "correct" {
            return (
                StatusCode::CONFLICT,
                "that reading has already been accepted; correct it instead of editing it",
            )
                .into_response();
        }
        let was = reading.record.clone();
        let before = reading.clone();
        apply_edits(&mut reading, &form);
        if reading.record == was {
            return (
                StatusCode::BAD_REQUEST,
                "nothing was changed, so there is nothing to correct",
            )
                .into_response();
        }
        let fixed = match app.site(|s| {
            // Under the corrected name, not `row.key` (EQLDB-269): a name
            // that was wrong is the one thing a correction most often fixes.
            s.put_content(
                eqldb_core::site::content::ITEM,
                &reading.content_name(),
                &reading.payload(),
                eqldb_core::site::content::State::Review,
                row.source,
                viewer.who(),
            )
        }) {
            Ok(c) => c,
            Err(e) => return AppError(e).into_response(),
        };
        // Moved to another name, the old live version has to come down with
        // the new one going up, and its facts off the old item's page.
        let retire = (fixed.key != row.key).then(|| Retire {
            id: row.id.clone(),
            was: before,
        });
        return accept_reading(&app, &viewer, &fixed.id, &reading, retire);
    }
    apply_edits(&mut reading, &form);
    // Refiled under the name as corrected (EQLDB-269), so publishing it
    // stands down the live reading of the item it now names.
    if let Err(e) = app.site(|s| {
        s.amend_content_as(&id, &reading.content_name(), &reading.payload())
            .map(|_| ())
    }) {
        return AppError(e).into_response();
    }

    match action {
        "save" => Redirect::to(&format!("/admin/reviews/{id}")).into_response(),
        "accept" => accept_reading(&app, &viewer, &id, &reading, None),
        "reject" => {
            let why = form.get("why").map(String::as_str).unwrap_or("").trim();
            if why.is_empty() {
                // Insisted on here rather than in the markup, because the
                // reason is the deliverable: it becomes the line the reader
                // is given to work from, and a rejection with no reason is a
                // window nobody can act on and nobody will look at again.
                return (
                    StatusCode::BAD_REQUEST,
                    "a rejection needs a reason -- it is what the reader is given to fix",
                )
                    .into_response();
            }
            let why: String = why.chars().take(600).collect();
            match app.site(|s| s.reject(&id, viewer.who(), &why)) {
                Ok(()) => Redirect::to(&format!("/admin/reviews/{id}")).into_response(),
                Err(e) => AppError(e).into_response(),
            }
        }
        other => (
            StatusCode::BAD_REQUEST,
            format!("{other:?} is not something a reading can be"),
        )
            .into_response(),
    }
}

/// Publish one reading and lay it into `game` -- the Accept button, and the
/// second half of Correct.
///
/// One function because they are one act: a correction is a new reading that
/// is accepted, and a second copy of this would be a second place for the icon
/// rule, the stamp and the slug refresh to drift apart.
/// A published reading a correction moved to another name: its row, to
/// stand down, and the reading as it was, to take its facts back.
pub(crate) struct Retire {
    pub id: String,
    pub was: eqldb_core::reading::Reading,
}

pub(crate) fn accept_reading(
    app: &App,
    viewer: &Viewer,
    id: &str,
    reading: &eqldb_core::reading::Reading,
    retire: Option<Retire>,
) -> Response {
    // `publish` and not `state_content`: the row already exists and
    // is the thing being accepted. A reading is keyed on its item, so
    // two windows of one item cannot both be published — the partial
    // unique index says so — and `publish` stands the previous one
    // down to a draft rather than refusing. That is the right
    // behaviour and it is worth being explicit that it happens: the
    // most recent accepted reading of an item is the live one.
    if let Err(e) =
        app.site(|s| s.publish_retiring(id, viewer.who(), retire.as_ref().map(|r| r.id.as_str())))
    {
        return AppError(e).into_response();
    }
    // The old name's page loses what the retired reading put there. Reported
    // and not fatal, as the lay-down below is: the site record is already
    // right, and `--promote-content` re-lays the cache from it.
    if let Some(r) = &retire {
        if let Ok(Some(f)) = r.was.as_item_facts() {
            let who = r.was.contributor.clone();
            if let Err(e) = app.with_mut(|store| store.retract_item_reading(&f, &who)) {
                eprintln!(
                    "[eqldb-web] {id}: {:?} is retired and its facts are still on that page: {e:#}",
                    r.was.subject()
                );
            }
        }
    }
    // And live, now, rather than when somebody next runs
    // `--promote-content`.
    //
    // Accepting used to move a row in `site` and stop. The reading
    // reached the item's page on the next publish, which is a batch
    // job somebody runs by hand -- so the honest description of the
    // accept button was *marks this for the next time anyone
    // remembers*, and forty-one accepted readings sat unseen because
    // of it.
    //
    // `site` is still where the reading lives and still the record
    // `--promote-content` re-lays from: this writes the same rows
    // that job would write, through the same function, so running it
    // afterwards is a no-op rather than a correction. A failure here
    // therefore delays the reading rather than losing it, which is
    // why it is reported and not rolled back -- the acceptance itself
    // is recorded and stands.
    // The icon the window itself drew, if the sender matched one.
    //
    // Accepting a reading is a decision about the whole window, and
    // the icon is part of the window --- so the icon travelled all
    // the way here and then stopped. Thirty of the fifty-nine
    // readings published on production have no icon on their item,
    // and every one of them was photographed with its icon in frame.
    //
    // Never over a pick that already exists. A pick is a decision and
    // a match is a guess, and an editor who chose a sprite by eye
    // must not have it replaced by the next accepted window of the
    // same item. Filling a gap only, which is the same direction the
    // AA window merge takes.
    //
    // Reported and not fatal: the reading is what was accepted, and
    // an icon that did not land is a missing picture rather than a
    // lost fact.
    if let (Some(icon), item) = (reading.icon, reading.item().to_string()) {
        if reading.icon_is_certain() && !item.trim().is_empty() {
            let (score, gap) = (reading.icon_score, reading.icon_gap);
            let crop = reading.crop.clone();
            let who = viewer.who().to_string();
            let r = app.site(|s| {
                if s.icon_pick(&item)?.is_some() {
                    return Ok(false);
                }
                s.pick_icon(&item, icon, score, gap, &crop, &who)?;
                Ok(true)
            });
            match r {
                // Straight into the cache too, so the page draws it
                // now rather than at the next promote --- the same
                // arrangement, and the same argument, as
                // `pick_item_icon`.
                Ok(true) => {
                    if let Err(e) = app.with(|s| s.set_icon_pick(&item, icon, score, gap, &crop)) {
                        eprintln!(
                            "[eqldb-web] {id}: icon {icon} is recorded for {item:?} \
                             and not yet on the page: {e:#}"
                        );
                    }
                }
                Ok(false) => {}
                Err(e) => eprintln!("[eqldb-web] {id}: the icon was not recorded: {e:#}"),
            }
        }
    }
    match app.with_mut(|store| Ok(lay_down_reading(store, reading))) {
        Ok(Laid::Down) => {
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if let Err(e) = app.with_mut(|store| store.stamp_new_items(now)) {
                eprintln!("[eqldb-web] {id} is live but unstamped: {e:#}");
            }
            // The reading is on its page; now let the rest of the
            // site link to it.
            //
            // `is_page` reads a slug index that used to be filled
            // once before serving, which was fine while a reading
            // only reached `game` through `--promote-content` --- a
            // job run beside a deploy, and a deploy restarts. Laying
            // it down here ended that: the first 40 items promoted on
            // production existed, answered at their own URLs, and
            // were named in plain text everywhere else until somebody
            // restarted the server.
            //
            // Reported rather than propagated. The reading is down
            // and stamped by this point, and a stale index costs an
            // anchor and is fixed by the next restart --- undoing an
            // accept over it would be the larger loss.
            relearn_slugs(app, id);
            Redirect::to("/admin/reviews").into_response()
        }
        // Accepted, and deliberately not on the page. Not an error to
        // the person who pressed the button, and not silent either.
        Ok(Laid::Held) => Redirect::to("/admin/reviews").into_response(),
        Ok(Laid::Refused(why)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "accepted, and it is recorded -- but it is not on the item's page: \
                 {why}. Fix it and accept again, or run --promote-content."
            ),
        )
            .into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// Fold a submitted form into the reading, and say which fields moved.
///
/// `edited` accumulates rather than being replaced, because a reading may be
/// corrected across two sittings and the list is what the workstation writes
/// into `ocr_accepted.jsonl` — a second pass that only fixed the weight must
/// not erase the record that the name was fixed in the first.
///
/// A field whose box is emptied is *removed* from the record. That is the
/// difference between "this window has no skill line" and "this window prints
/// an empty skill", and only the first has a spelling in the bundle.
///
/// Returns nothing: what it did is on `reading.edited`, which is the copy
/// that has to survive the round trip anyway. A second return value saying
/// the same thing is a second thing that can disagree with it.
pub(crate) fn apply_edits(
    reading: &mut eqldb_core::reading::Reading,
    form: &std::collections::HashMap<String, String>,
) {
    let mut moved: Vec<String> = Vec::new();
    let Some(record) = reading.record.as_object().cloned() else {
        return;
    };
    let mut next = record.clone();
    for (k, typed) in form {
        let Some(name) = k.strip_prefix("f.") else {
            continue;
        };
        let was = record.get(name);
        match eqldb_core::reading::parse_like(was, typed) {
            Some(v) => {
                if was != Some(&v) {
                    moved.push(name.to_string());
                }
                next.insert(name.to_string(), v);
            }
            None => {
                if was.is_some() {
                    moved.push(name.to_string());
                }
                next.remove(name);
            }
        }
    }
    // `stats` comes back as one row per stat -- `s.<field>.<index>.name` and
    // `.value` -- rather than as a line of JSON in one box. Rebuilt in index
    // order, which is the order the window printed them in and the order the
    // page drew them in, so a reviewer's edits stay where they put them.
    //
    // A row is a stat only when it has both halves. Emptying either is how a
    // stat gets deleted, and it is the only way: there is no delete button,
    // and a name with no value would have to be written as `null`, which is
    // not a number the bundle has any use for.
    use std::collections::BTreeMap;
    let mut rows: BTreeMap<String, BTreeMap<usize, (String, String)>> = BTreeMap::new();
    for (k, typed) in form {
        let Some(rest) = k.strip_prefix("s.") else {
            continue;
        };
        // From the right, because a field name is what is left over: the
        // index and the half are both known shapes and the name is not.
        let Some((head, half)) = rest.rsplit_once('.') else {
            continue;
        };
        let Some((field, idx)) = head.rsplit_once('.') else {
            continue;
        };
        let (Ok(i), false) = (idx.parse::<usize>(), field.is_empty()) else {
            continue;
        };
        let slot = rows
            .entry(field.to_string())
            .or_default()
            .entry(i)
            .or_default();
        match half {
            "name" => slot.0 = typed.trim().to_string(),
            "value" => slot.1 = typed.trim().to_string(),
            _ => {}
        }
    }
    for (field, by_index) in rows {
        let was = record.get(&field);
        let list: Vec<serde_json::Value> = by_index
            .into_values()
            .filter(|(n, v)| !n.is_empty() && !v.is_empty())
            .map(|(n, v)| {
                // A stat value is a number where it can be one. Parsed rather
                // than passed through as text so that an untouched row comes
                // back byte-identical to what was read, and `edited` stays a
                // list of what a person actually changed.
                let value = v
                    .parse::<i64>()
                    .map(serde_json::Value::from)
                    .or_else(|_| v.parse::<f64>().map(serde_json::Value::from))
                    .unwrap_or(serde_json::Value::String(v));
                serde_json::json!({ "name": n, "value": value })
            })
            .collect();
        match list.is_empty() {
            true => {
                if was.is_some() {
                    moved.push(field.clone());
                }
                next.remove(&field);
            }
            false => {
                let v = serde_json::Value::Array(list);
                if was != Some(&v) {
                    moved.push(field.clone());
                }
                next.insert(field, v);
            }
        }
    }
    // The one row that adds rather than corrects: a field the window prints
    // and the reader did not produce at all.
    let add_name = form.get("add.name").map(|s| s.trim()).unwrap_or("");
    let add_value = form.get("add.value").map(String::as_str).unwrap_or("");
    if !add_name.is_empty() && !add_value.trim().is_empty() {
        // Guessed from the text, because there is no old value to take a
        // type from: a JSON literal is read as one, anything else is a
        // string. That is what makes `stats` and `effects` typeable.
        let v = serde_json::from_str::<serde_json::Value>(add_value.trim())
            .ok()
            .filter(|v| v.is_array() || v.is_object() || v.is_number())
            .unwrap_or_else(|| serde_json::Value::String(add_value.trim().to_string()));
        next.insert(add_name.to_string(), v);
        moved.push(add_name.to_string());
    }
    reading.record = serde_json::Value::Object(next);
    for m in &moved {
        if !reading.edited.contains(m) {
            reading.edited.push(m.clone());
        }
    }
    reading.edited.sort();
}
