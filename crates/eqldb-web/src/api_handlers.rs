//! The `/api/*` handlers: JSON for the parser, the overlay and anyone else
//! reading the site by program. The shapes they return are in `api.rs`.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// One spell card, standalone, for embedding in a page elsewhere.
///
/// A whole document rather than a fragment, with the stylesheet inlined, so
/// it works in an `<iframe>` from another origin where a `<link>` to this
/// site's CSS would not. That costs a copy of the stylesheet per embed and
/// buys an embed that cannot break when the blog's own CSS changes — which is
/// the failure that matters, because it would be silent and on somebody
/// else's page.
///
/// Read-only over public data, like everything else here.
/// One spell, as data.
///
/// Gated on the spells section like every other way to that data: a route
/// that answered while the pages were shut would be a hole in the lock
/// rather than a feature.
/// One ability, for a tooltip.
pub(crate) async fn api_ability(
    State(app): State<App>,
    Path(name): Path<String>,
) -> Result<Response, AppError> {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("ability", &name).unwrap_or(name);
    if !app.open("skills") {
        return Ok((StatusCode::NOT_FOUND, "skills are not open").into_response());
    }
    match app.ability(&name)? {
        Some(a) => Ok(json_observed(a)),
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": "no such ability",
                "name": name,
            })),
        )
            .into_response()),
    }
}

/// Abilities by name, the same `{name, count, matches}` shape the rest use.
pub(crate) async fn api_ability_named(
    State(app): State<App>,
    Query(q): Query<NameQuery>,
) -> Result<Response, AppError> {
    if !app.open("skills") {
        return Ok((StatusCode::NOT_FOUND, "skills are not open").into_response());
    }
    let want = q.name.trim().to_lowercase();
    let matches: Vec<_> = app
        .abilities()?
        .into_iter()
        .filter(|a| a.name.to_lowercase().contains(&want))
        .collect();
    Ok(json_observed(api::Matches {
        name: q.name.trim().to_string(),
        count: matches.len(),
        matches,
    }))
}

/// One skill, for a tooltip. Carries the ability's words where there is one.
pub(crate) async fn api_skill(
    State(app): State<App>,
    Path(name): Path<String>,
) -> Result<Response, AppError> {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("skill", &name).unwrap_or(name);
    if !app.open("skills") {
        return Ok((StatusCode::NOT_FOUND, "skills are not open").into_response());
    }
    match app.with(|s| s.skill(&name, app.level_cap, &app.live()))? {
        Some(p) => {
            let ability = app.ability(&p.name)?;
            Ok(json_observed(
                serde_json::json!({ "skill": p, "ability": ability }),
            ))
        }
        // Same redirect as the page. A consumer that followed the wiki's
        // spelling gets the skill rather than an error it has to special-case.
        None => match eqldb_core::spells::skill_alias(&name) {
            Some(client) => Ok(
                Redirect::permanent(&format!("/api/skill/{}", views::enc(client))).into_response(),
            ),
            None => Ok((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({
                    "error": "no such skill",
                    "name": name,
                })),
            )
                .into_response()),
        },
    }
}

pub(crate) async fn api_spell(
    State(app): State<App>,
    Path(id): Path<u32>,
) -> Result<Response, AppError> {
    if !app.open("spells") {
        return Ok((StatusCode::NOT_FOUND, "spells are not open").into_response());
    }
    let Some(p) = app.with(|s| s.spell(id))? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": "no such spell",
                "id": id,
            })),
        )
            .into_response());
    };
    // Observed, so it answers with the shorter lifetime the other
    // observation endpoints use: the rest of a spell comes from a file the
    // client ships and never changes, but the grants come from logs and
    // arrive as they are parsed.
    let granted = app.with(|s| s.spell_grant(id))?;
    Ok(json_observed(api::SpellJson::of(&p, &granted)))
}

#[derive(Deserialize)]
pub(crate) struct NameQuery {
    #[serde(default)]
    pub(crate) name: String,
}

/// Every spell in a game with exactly this name.
///
/// The consumer has names, not ids — nobody is hand-writing spell ids into
/// three hundred blog posts. A list comes back even for one hit and even for
/// none, so there is one shape to handle and no branch on the count.
pub(crate) async fn api_spell_named(
    State(app): State<App>,
    Query(q): Query<NameQuery>,
) -> Result<Response, AppError> {
    if !app.open("spells") {
        return Ok((StatusCode::NOT_FOUND, "spells are not open").into_response());
    }
    // A ceiling, because a name can be shared by more than a hundred rows —
    // "npcspellplaceholder" is 113 of them — and nobody asking by name wants
    // that much back.
    const MOST: i64 = 40;
    let ids = app.with(|s| s.spell_ids_named(&q.name, MOST))?;
    let mut matches = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(p) = app.with(|s| s.spell(id))? {
            let granted = app.with(|s| s.spell_grant(id))?;
            matches.push(api::SpellJson::of(&p, &granted));
        }
    }
    Ok(json_observed(api::Matches {
        name: q.name.trim().to_string(),
        count: matches.len(),
        matches,
    }))
}

/// The corpus, as data.
///
/// Through the same gate the pages use. This asked the store directly and so
/// was the one reader that never saw the release list: it published 4,923
/// items, 569 creatures and 4,383 recipes while every one of those sections
/// answered 404.
/// The items a capture pass has a reason to photograph.
///
/// Built for the parser: it watches a log, sees a thing drop, and wants to
/// know whether this site has ever had a picture of it. That was answerable
/// one item at a time -- `/api/item?name=` returns `facts: []` for an item
/// nobody has shot -- and one request per drop is a lot of requests in a
/// loot-heavy zone. This is the whole list, fetched once and kept.
///
/// Ordered by how many have been looted, because a capture pass has an hour
/// and not a week, and something seen two hundred times is worth a detour.
/// Each row says which of the two gaps it has: an item can have a
/// photographed tooltip and still have no icon picked from it, and those are
/// different jobs.
///
/// Cached for five minutes like the census, and for the same reason: it moves
/// on every ingest rather than on every patch.
/// `icon_state` on a wanted row, from whether a ranking exists and clears
/// the bar.
pub(crate) fn icon_state(ranked_certain: Option<bool>) -> &'static str {
    match ranked_certain {
        Some(true) => "ranked",
        Some(false) => "below_bar",
        None => "none",
    }
}

/// Fold the icons carried by readings still in the review queue into the
/// ranked map, keyed as `icon_state` reads it.
///
/// A reading the parser sends now carries its matcher's answer, and that
/// answer reaches a reviewer on the reading's own page --- but it never
/// becomes an `icon_suggestions` row, which only the batch import writes. So
/// without this an item photographed an hour ago, icon and all, read `none`
/// here, and a capture tool that believed `none` would ask for the same
/// picture again. A clear match anywhere wins over an unclear one: the item
/// is waiting on a reviewer either way, and `ranked` is the stronger claim.
pub(crate) fn fold_queued_icons<'a>(
    ranked: &mut std::collections::BTreeMap<String, bool>,
    queued: impl IntoIterator<Item = &'a eqldb_core::reading::Reading>,
) {
    for r in queued {
        if !r.icon.is_some_and(|n| n > 0) || r.item().is_empty() {
            continue;
        }
        let certain = r.icon_is_certain();
        let e = ranked
            .entry(eqldb_core::store::base_key(r.item()))
            .or_insert(certain);
        *e |= certain;
    }
}

pub(crate) async fn api_items_wanted(
    State(app): State<App>,
) -> std::result::Result<Response, AppError> {
    // Gated as the item pages are. The API is the same data by another door.
    if !app.open("items") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    let mut items = app.with(|s| s.items_wanted())?;
    // What stands between an icon-less item and its icon, so a capture tool
    // can tell "a screenshot would help" from "waiting on review". A site
    // with no `site` database has no rankings, and every row reads `none`.
    let mut ranked: std::collections::BTreeMap<String, bool> = app
        .site(|s| s.icon_suggestions())
        .unwrap_or_default()
        .into_iter()
        .map(|s| (eqldb_core::store::base_key(&s.item), s.is_certain()))
        .collect();
    let queued: Vec<eqldb_core::reading::Reading> = app
        .site(|s| s.queue(Some(eqldb_core::site::content::ITEM)))
        .unwrap_or_default()
        .iter()
        .filter_map(|row| eqldb_core::reading::Reading::from_payload(&row.payload))
        .collect();
    fold_queued_icons(&mut ranked, &queued);
    for i in items.iter_mut().filter(|i| i.needs.contains(&"icon")) {
        i.icon_state = Some(icon_state(ranked.get(&i.key).copied()));
    }
    // The levels of the zones this list sends somebody to, so a capture pass
    // can be planned around what the character can survive. The list is
    // ordered by how often an item has been looted, which says what is worth
    // the trip and says nothing about whether the trip is possible -- and a
    // level 11 walking into a zone that averages 45 photographs nothing.
    //
    // Only the zones named above. A zone with nothing wanted in it is a zone
    // this answer has no business describing, and including the other hundred
    // would make the payload a zone roster wearing a wanted list's name.
    let named: std::collections::BTreeSet<&str> = items
        .iter()
        .flat_map(|i| i.zones.iter().map(String::as_str))
        .collect();
    let zones: std::collections::BTreeMap<String, _> = app
        .with(|s| s.zone_levels())?
        .into_iter()
        .filter(|(name, _)| named.contains(name.as_str()))
        .collect();
    Ok((
        [
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        Json(serde_json::json!({
            "count": items.len(),
            // Said rather than left to be counted, because they overlap and a
            // reader adding them would get a number that is not the total.
            //
            // `needing_base` is a different job from the other two and worth
            // its own figure: the item is on file, so nobody has to go and
            // find it -- what is missing is the ungraded rung, and the thing
            // that closes it is a window on a base copy rather than a trip.
            "needing_tooltip": items.iter().filter(|i| i.needs.contains(&"tooltip")).count(),
            "needing_base": items.iter().filter(|i| i.needs.contains(&"base")).count(),
            "needing_icon": items.iter().filter(|i| i.needs.contains(&"icon")).count(),
            // Keyed on the zone's display name, which is what an item's
            // `zones` carries. Absent for a zone nobody has considered
            // anything in -- see `Store::zone_levels`.
            "zones": zones,
            "items": items,
        })),
    )
        .into_response())
}

pub(crate) async fn api_census(State(app): State<App>) -> Response {
    // Five minutes, against the day the rest of the API takes. This is the one
    // answer that moves on every ingest rather than on every patch, and it is
    // also the cheapest to recompute — so it is the wrong thing to hold for a
    // day and the right thing to revalidate often. With an ETag most of those
    // revalidations cost a 304 and no body.
    (
        [
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        Json(app.census()),
    )
        .into_response()
}

/// Every released recipe, as data, for the parser (EQLDB-258).
///
/// Behind the tradeskills section switch, like the pages it mirrors, and
/// through `app.with`, so the release gate is the anonymous one whoever
/// asks. A recipe moves only when somebody marks it, so the census's five
/// minutes is plenty.
pub(crate) async fn api_recipes(State(app): State<App>) -> std::result::Result<Response, AppError> {
    if !app.open("tradeskills") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    let (rs, seen) = app.with(|s| Ok((s.recipes()?, s.observed_recipes()?)))?;
    Ok(json_observed(api::RecipesJson::of(&rs, &seen)))
}

///
/// The card used to be built in the browser from `/api/item`, `/api/npc` and
/// friends, which meant the layout existed twice — once in maud for the page
/// and once in string concatenation for the card. See `views::card` for the
/// four ways those two had already drifted apart.
///
/// HTML under `/api` is unusual and deliberate. This endpoint has exactly one
/// consumer, `hover.js`, and its contract is "what this card looks like" — so
/// the card is what it sends. The JSON for the same objects is untouched and
/// is what anybody building on the data should use.
///
/// Every kind is gated on its own section, the same way its page is: a card
/// must not be a way to read a section that is held back.
/// Which section each card kind reads, in one place.
///
/// The handler matches on these rather than spelling the section inline, so
/// the test below can check them against `SECTION_KEYS`. A misspelt section
/// does not fail to compile — it answers `false` and the card silently never
/// appears, which is the quietest possible failure.
pub(crate) const CARD_SECTIONS: &[(&str, &str)] = &[
    ("item", "items"),
    // A creature page is part of the zones section, not a section of its
    // own -- there is no "npcs" in SECTION_KEYS, which is what the test
    // below caught the moment it was written. Gating on a name that is not
    // a section answers `false` for every request once anything is gated,
    // so the card would have worked in dev and vanished in production.
    ("npc", "zones"),
    ("quest", "quests"),
    ("spell", "spells"),
];

pub(crate) async fn api_card(
    State(app): State<App>,
    Path((kind, key)): Path<(String, String)>,
) -> std::result::Result<Response, AppError> {
    fn fragment(m: maud::Markup) -> Response {
        (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                // A fragment is as stale as the database behind it, which a
                // deploy replaces. Short enough that a data deploy is visible
                // within the minute, long enough that moving down a list of
                // links does not refetch the same card.
                (header::CACHE_CONTROL, "public, max-age=60"),
            ],
            m.into_string(),
        )
            .into_response()
    }
    let missing = || (StatusCode::NOT_FOUND, "not on file").into_response();
    // Panics on a kind not in the table, which cannot happen: the match arms
    // and the table are checked against each other by a test.
    fn section_for(kind: &str) -> &'static str {
        CARD_SECTIONS
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, s)| *s)
            .unwrap_or("")
    }

    // A slug addresses these, as it addresses the pages they came from.
    let name = |k: &'static str| views::from_slug(k, &key).unwrap_or_else(|| key.clone());

    Ok(match kind.as_str() {
        "item" if app.open(section_for("item")) => {
            let name = name("item");
            let known = app.with(|s| s.catalogue_entry(&name))?;
            let effects = known
                .as_ref()
                .map(|k| k.effects.clone())
                .unwrap_or_default();
            match app.with(|s| s.item(&name, None))? {
                Some(p) => fragment(views::item_card(&p, &effects)),
                None => missing(),
            }
        }
        "npc" if app.open(section_for("npc")) => {
            let name = name("npc");
            match app.with(|s| s.creature(&name, None, None, None))? {
                Some(p) => {
                    let portrait = portrait_url(&app, p.zone.as_deref(), &p.name);
                    fragment(views::creature_card(&p, portrait.as_deref()))
                }
                None => missing(),
            }
        }
        "quest" if app.open(section_for("quest")) => {
            let name = name("quest");
            match app.with(|s| s.quest(&name))? {
                Some(q) => {
                    let portrait = portrait_url(&app, None, &q.giver);
                    fragment(views::quest_card(&q, portrait.as_deref()))
                }
                None => missing(),
            }
        }
        "spell" if app.open(section_for("spell")) => {
            let Ok(id) = key.parse::<u32>() else {
                return Ok(missing());
            };
            match app.with(|s| s.spell(id))? {
                Some(p) => fragment(views::spell_tooltip(&p)),
                None => missing(),
            }
        }
        _ => missing(),
    })
}

/// One quest, as data.
///
/// Behind both gates a quest page is behind: the section, and the quest's own
/// release mark, which `store.quest` applies. A held-back quest answers here
/// exactly as its page does.
pub(crate) async fn api_quest(
    State(app): State<App>,
    Path(name): Path<String>,
) -> std::result::Result<Response, AppError> {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("quest", &name).unwrap_or(name);
    if !app.open("quests") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    Ok(match app.with(|s| s.quest(&name))? {
        Some(q) => {
            // The giver's face, for the hover card. A quest's first
            // instruction is to find somebody, and a name is a poorer answer
            // than a picture.
            let portrait = portrait_url(&app, None, &q.giver);
            json_observed(QuestBody {
                quest: api::QuestJson::of(&q),
                giver_portrait: portrait,
            })
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response(),
    })
}

/// One item, as data.
///
/// Carries the catalogue's stats beside the page's own evidence, under
/// `stats`, because that is what a hover card draws and fetching two routes
/// to build one card would be two round trips for one tooltip. Null for an
/// item the catalogue has nothing on, or has something on that this site has
/// not met — which the store decides and this does not second-guess.
#[derive(serde::Serialize)]
pub(crate) struct ItemBody {
    #[serde(flatten)]
    pub(crate) page: eqldb_core::store::ItemPage,
    /// The item's numbers in one place, with the grade they were read at.
    /// See [`api::ItemStats`] — this used to be the community catalogue and
    /// was null for every item after that catalogue was removed.
    pub(crate) stats: Option<api::ItemStats>,
    /// The icon, with its sheet and offset already worked out. See
    /// [`api::ItemIconJson`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) icon: Option<api::ItemIconJson>,
}

/// One item, by eqldb's own id.
///
/// Keyed on an id rather than a name because a consumer pins to one and a
/// name is not a key: it changes with a patch, and the same item is written
/// four ways by four people. See [`eqldb_core::store::item_id`] for why the
/// id is ours rather than the game's — 380 of 817 items have a game id, and
/// which 380 depends on who has been holding what while dumping inventory.
pub(crate) async fn api_item(
    State(app): State<App>,
    Path(id): Path<String>,
) -> std::result::Result<Response, AppError> {
    // Gated exactly as the page is. The API is the same data by another
    // door, and a section held back has to be held back at both.
    if !app.open("items") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    let Some(name) = app.with(|s| s.item_named_by_id(&id))? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "no item with that id"})),
        )
            .into_response());
    };
    Ok(match app.with(|s| s.item(&name, None))? {
        Some(page) => {
            let stats = api::ItemStats::of(&page.facts);
            let icon = page
                .facts
                .iter()
                .find_map(|f| f.icon)
                .and_then(api::ItemIconJson::new);
            json_observed(ItemBody { page, stats, icon })
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response(),
    })
}

/// Items by name, for a caller that has one and needs an id.
///
/// The other half of keying on ids: a name has to get you somewhere, or the
/// id is a wall rather than a key. Shaped like the spell search — `name`,
/// `count`, `matches` — so a consumer written against one works against both.
pub(crate) async fn api_item_named(
    State(app): State<App>,
    Query(q): Query<NameQuery>,
) -> std::result::Result<Response, AppError> {
    // The hover card passes whatever is in the link's path, which is now a
    // slug. Resolved to the key it addresses; a name still arrives from
    // anything that was written by hand, and falls through unchanged.
    let q = NameQuery {
        name: views::from_slug("item", &q.name).unwrap_or(q.name),
    };
    if !app.open("items") {
        return Ok((StatusCode::NOT_FOUND, "items are not open").into_response());
    }
    const MOST: i64 = 40;
    let names = app.with(|s| s.item_names_matching(&q.name, MOST))?;
    let mut matches = Vec::with_capacity(names.len());
    for name in names {
        if let Some(page) = app.with(|s| s.item(&name, None))? {
            let stats = api::ItemStats::of(&page.facts);
            let icon = page
                .facts
                .iter()
                .find_map(|f| f.icon)
                .and_then(api::ItemIconJson::new);
            matches.push(ItemBody { page, stats, icon });
        }
    }
    Ok(json_observed(api::Matches {
        name: q.name.trim().to_string(),
        count: matches.len(),
        matches,
    }))
}

/// A creature, plus whether anybody has photographed it.
///
/// A wrapper rather than a field on `CreaturePage`: whether a picture is on
/// disk is a fact about this deployment's asset directory, and the store has
/// no business knowing where that is.
#[derive(serde::Serialize)]
pub(crate) struct NpcBody {
    #[serde(flatten)]
    pub(crate) page: eqldb_core::store::CreaturePage,
    pub(crate) portrait: Option<String>,
}

/// A quest, plus its giver's photograph.
#[derive(serde::Serialize)]
pub(crate) struct QuestBody {
    #[serde(flatten)]
    pub(crate) quest: api::QuestJson,
    pub(crate) giver_portrait: Option<String>,
}

/// One creature, by eqldb's own id.
///
/// Creatures never had a game id to choose against: nothing in a log carries
/// one. See [`eqldb_core::store::npc_id`].
pub(crate) async fn api_creature(
    State(app): State<App>,
    Path(id): Path<String>,
) -> std::result::Result<Response, AppError> {
    // Gated exactly as the page is. The API is the same data by another
    // door, and a section held back has to be held back at both.
    if !app.open("zones") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    let Some(name) = app.with(|s| s.npc_named_by_id(&id))? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "no creature with that id"})),
        )
            .into_response());
    };
    Ok(match app.with(|s| s.creature(&name, None, None, None))? {
        Some(p) => json_observed(p),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response(),
    })
}

/// Creatures by name. As [`api_item_named`].
pub(crate) async fn api_creature_named(
    State(app): State<App>,
    Query(q): Query<NameQuery>,
) -> std::result::Result<Response, AppError> {
    // The hover card passes whatever is in the link's path, which is now a
    // slug. Resolved to the key it addresses; a name still arrives from
    // anything that was written by hand, and falls through unchanged.
    let q = NameQuery {
        name: views::from_slug("npc", &q.name).unwrap_or(q.name),
    };
    if !app.open("zones") {
        return Ok((StatusCode::NOT_FOUND, "creatures are not open").into_response());
    }
    const MOST: i64 = 40;
    let names = app.with(|s| s.npc_names_matching(&q.name, MOST))?;
    let mut matches = Vec::with_capacity(names.len());
    for name in names {
        if let Some(p) = app.with(|s| s.creature(&name, None, None, None))? {
            let portrait = creature_picture(&app, &p);
            matches.push(NpcBody { page: p, portrait });
        }
    }
    Ok(json_observed(api::Matches {
        name: q.name.trim().to_string(),
        count: matches.len(),
        matches,
    }))
}

/// The drawing extent of a zone's map, read out of the SVG's own header.
///
/// `(viewBox, bounds)`. Both are in the same space the markers are, which is
/// what makes them worth serving: a consumer with a marker at (-86, 486) and
/// a picture has no way to place one on the other without them, and today the
/// only way to get them is to fetch the SVG and parse its first tag.
///
/// That is what hammackj.com does not want to do. It draws these maps into
/// posts and rings the thing being written about, and every ring is currently
/// a coordinate typed into the markdown by hand -- which is how Karam
/// Dragonforge's ended up in the wrong part of Rathe Mountains. A marker plus
/// an extent is the same information with nobody transcribing anything.
///
/// Read from the first 4 KiB. eqmaps writes both attributes on the opening
/// `<svg>` tag and every one of the 186 maps has them; a file that somehow
/// does not simply reports none, because a missing extent is a thing a
/// consumer can notice and a guessed one is not.
pub(crate) fn map_extent(app: &App, short: &str) -> Option<(String, String)> {
    // The same character check `zone_map_svg` makes, for the same reason.
    if short.is_empty()
        || short.len() > 32
        || !short
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return None;
    }
    let path = app.assets.join("maps").join(format!("{short}.svg"));
    let mut head = vec![0u8; 4096];
    let n = {
        use std::io::Read;
        let mut f = std::fs::File::open(path).ok()?;
        let mut got = 0;
        while got < head.len() {
            match f.read(&mut head[got..]).ok()? {
                0 => break,
                k => got += k,
            }
        }
        got
    };
    let head = String::from_utf8_lossy(&head[..n]);
    let attr = |name: &str| -> Option<String> {
        let at = head.find(&format!("{name}=\""))? + name.len() + 2;
        let end = head[at..].find('"')? + at;
        Some(head[at..end].to_string())
    };
    Some((attr("viewBox")?, attr("data-bounds")?))
}

pub(crate) async fn api_zone(
    State(app): State<App>,
    Path(name): Path<String>,
) -> std::result::Result<Response, AppError> {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("zone", &name).unwrap_or(name);
    // Gated exactly as the page is. The API is the same data by another
    // door, and a section held back has to be held back at both.
    if !app.open("zones") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    // The shortname resolves too, as it does for the page. It did not, and
    // that made `/maps` a dead end: the index hands out `"shortname":
    // "rathemtn"` and the obvious next call, `/api/zone/rathemtn`, answered
    // 404. `befallen` hid it -- that zone's display name and shortname are
    // the same word, so the one anybody tests with worked.
    let name = app.with(|s| s.zone_by_short(&name))?.unwrap_or(name);
    Ok(match app.with(|s| s.zone(&name))? {
        Some(p) => {
            // The map, where the zone has one this site can name. Enough to
            // place a marker without fetching the picture and parsing it:
            // the markers, the viewBox and the bounds are all one space.
            let map = p.zone_short.as_deref().and_then(|short| {
                map_extent(&app, short).map(|(view_box, bounds)| {
                    serde_json::json!({
                        "url": format!("/maps/{short}.svg"),
                        "view_box": view_box,
                        "bounds": bounds,
                    })
                })
            });
            let mut body = serde_json::to_value(&p).unwrap_or(serde_json::json!({}));
            if let Some(obj) = body.as_object_mut() {
                // Null rather than absent where there is no map: a consumer
                // asking whether a zone has one gets an answer either way.
                obj.insert("map".into(), map.unwrap_or(serde_json::Value::Null));
            }
            json_observed(body)
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response(),
    })
}

/// Whether a request may see draft guides: an editor's session, or the
/// bearer token Norrlog already sends to `/api/shots`.
fn sees_draft_guides(app: &App, viewer: &Viewer, headers: &axum::http::HeaderMap) -> bool {
    if crate::pages::guide_drafts(app, viewer) {
        return true;
    }
    let offered = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or_default();
    !offered.is_empty() && matches!(app.state(|s| s.contributor_for_token(offered)), Ok(Some(_)))
}

/// The guide files' JSON. A draft is only for an editor or a token holder,
/// so an answer that may include one is not for a shared cache.
fn guide_json(body: String, drafts: bool) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (
                header::CACHE_CONTROL,
                if drafts {
                    "private, no-store"
                } else {
                    "public, max-age=300"
                },
            ),
        ],
        body,
    )
        .into_response()
}

/// `GET /api/guides`: the quest guides this caller may see, for Norrlog's
/// trackers. `sha256` is of the file, so a client can skip a refetch.
pub(crate) async fn api_guides(
    State(app): State<App>,
    viewer: Viewer,
    headers: axum::http::HeaderMap,
) -> Response {
    use sha2::{Digest, Sha256};
    if !app.open("quests") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response();
    }
    let drafts = sees_draft_guides(&app, &viewer, &headers);
    let list: Vec<serde_json::Value> = crate::guides::visible(drafts)
        .map(|g| {
            serde_json::json!({
                "slug": g.slug,
                "name": g.name,
                "series": g.series,
                "classes": g.classes,
                "steps": g.steps(),
                "published": g.published,
                "sha256": eqldb_core::hex(&Sha256::digest(crate::guides::text(&g.slug).as_bytes())),
            })
        })
        .collect();
    guide_json(serde_json::json!({ "guides": list }).to_string(), drafts)
}

/// `GET /api/guides/{slug}`: one guide file, exactly as committed.
pub(crate) async fn api_guide(
    State(app): State<App>,
    viewer: Viewer,
    headers: axum::http::HeaderMap,
    Path(slug): Path<String>,
) -> Response {
    if !app.open("quests") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response();
    }
    let drafts = sees_draft_guides(&app, &viewer, &headers);
    let slug = slug.trim_end_matches(".json");
    match crate::guides::visible(drafts).find(|g| g.slug == slug) {
        Some(g) => guide_json(crate::guides::text(&g.slug).to_string(), drafts),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "no such guide"})),
        )
            .into_response(),
    }
}
