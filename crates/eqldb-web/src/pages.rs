//! The public pages: the index, search, and every list and detail page a reader browses.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// The front page, which used to be a game picker offering one game.
pub(crate) async fn index(State(app): State<App>, sel: Sel) -> PageResult {
    // The counting nav: this is one of the two pages that prints a figure
    // rather than asking whether a section holds anything, so it pays for
    // `sections()` and derives the bar's `Present` from what it already has.
    let (nav, raw) = app.nav_sel_with_raw(&sel);
    let counts = app.gated_counts(&raw);
    // Gated on items, because every row links to an item page.
    let recent = if app.open("items") {
        app.with(|s| s.recent_items(10))?
    } else {
        Vec::new()
    };
    // The other half of "what is new here": an item whose window was read,
    // which is a page filling in rather than a name appearing.
    let filled = if app.open("items") {
        app.with(|s| s.recently_filled(10))?
    } else {
        Vec::new()
    };
    // Counts, not the rows behind them: this table shows four numbers a
    // patch and used to read five tables per patch to get them.
    let patches = if app.open("patches") {
        app.with(|s| s.patch_summaries())?
    } else {
        Vec::new()
    };
    // Under the spells lock, as the page itself is.
    let reincarnation = if app.open("spells") {
        reincarnation_aas(&app)
    } else {
        0
    };
    Ok(page(
        "Home",
        "",
        &nav,
        views::game_home(&counts, &recent, &filled, &patches, reincarnation),
    ))
}

/// The upload page, where the site takes uploads.
///
/// Absent where it does not, exactly as `POST /api/shots` is: a site that
/// accepts nothing should not show somebody a form that will refuse them, and
/// an endpoint that admits to existing invites attempts at it. The two are
/// gated on the same thing so they cannot disagree about whether uploads are
/// a thing here.
pub(crate) async fn upload(State(app): State<App>, sel: Sel) -> Response {
    let nav = app.nav_sel(&sel);
    if app.uploads.is_none() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    page(
        "Contribute",
        "",
        &nav,
        views::upload(MOST_SHOT_BYTES, MOST_SHOTS_PER_WINDOW),
    )
}

pub(crate) async fn about(State(app): State<App>, sel: Sel) -> PageResult {
    let (nav, raw) = app.nav_sel_with_raw(&sel);
    // The counts the nav just computed, rather than a second pass over the
    // whole corpus for the two fields the census takes from it. The ungated
    // copy, because that is the one `census()` was computing for itself.
    let census = app.census_from(Some(&raw));
    let contributors = app.with(|s| s.contributors())?;
    Ok(page(
        "About the data",
        "",
        &nav,
        views::about(&census, &contributors, app.uploads.is_some()),
    ))
}

#[derive(Deserialize)]
pub(crate) struct SearchQuery {
    #[serde(default)]
    pub(crate) q: String,
}

/// Search reads items, creatures and zones. With all three held back there is
/// nothing it could return but names of pages nobody can open, so it is shut
/// along with them — the box is already gone from the chrome, and this is the
/// URL somebody could still type.
pub(crate) async fn search(
    State(app): State<App>,
    Query(query): Query<SearchQuery>,
    sel: Sel,
) -> PageResult {
    // Shut only when nothing it could return is open. Spells belong in that
    // list now: gated on items and zones alone, a site releasing spells and
    // nothing else answered 404 here — on the one section it publishes.
    if !app.open("items") && !app.open("zones") && !app.open("spells") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let q = query.q.trim().to_string();
    let mut hits = if q.is_empty() {
        Vec::new()
    } else {
        app.with(|s| s.search(&q, app.level_cap, &app.live(), 200))?
    };
    // A partial release still needs filtering: with items open and zones held
    // back, an unfiltered search answers with creature and zone names whose
    // pages are shut. Each kind is dropped by the section its page belongs to,
    // which is the same mapping the handlers are gated on.
    hits.retain(|h| match h.kind.as_str() {
        "item" => app.open("items"),
        "creature" | "zone" => app.open("zones"),
        "spell" => app.open("spells"),
        _ => true,
    });
    // Words inside a book's pages. Books are items, so they answer only
    // where items do.
    let pages = if app.open("items") && !q.is_empty() {
        app.with(|s| s.search_book_pages(&q, 50))?
    } else {
        Vec::new()
    };
    Ok(page(
        "Search",
        "search",
        &nav,
        views::search(&q, &hits, &pages),
    ))
}

#[derive(Deserialize)]
pub(crate) struct ItemsQuery {
    #[serde(default)]
    pub(crate) q: String,
    #[serde(default)]
    pub(crate) having: String,
    #[serde(default)]
    pub(crate) page: i64,
    /// Which column to order by, and which way. Server-side, because the
    /// list is paginated: sorting the hundred rows on the page in the browser
    /// answers a question about the page rather than about the 1,794 items.
    #[serde(default)]
    pub(crate) sort: String,
    #[serde(default)]
    pub(crate) dir: String,
}

/// The repeated fields a GET form submits, which `Query<T>` cannot express.
///
/// A form with several checkboxes of one name sends `class=WAR&class=CLR`,
/// and three stat rows send `stat_name` and `stat_min` three times each —
/// empties included, which is what keeps a name paired with the number typed
/// beside it. Serde would take the last of each and silently drop the rest,
/// so the raw string is read instead.
///
/// A pair with no name, or a number that is not one, is dropped. A filter
/// nobody can have meant is better ignored than guessed at, and an empty row
/// is the ordinary case — two of the three usually are.
///
/// Three parallel lists per row now, not two: `stat_op` says which way to
/// compare, because Delay and Weight are only worth filtering downwards.
/// It rides alongside rather than being folded into the name so that the
/// three stay index-aligned even when a row is left blank — the same reason
/// the empty names are kept in the first place.
///
/// The figure is a float. Ratio runs 0.05 to 1.66, so parsing it as an
/// integer would round every useful threshold to 0 or 1 and quietly answer a
/// different question.
pub(crate) fn repeated_filters(raw: &str) -> ItemFilters {
    let mut classes = Vec::new();
    let mut slots = Vec::new();
    let mut kinds = Vec::new();
    let mut flags = Vec::new();
    let (mut names, mut mins, mut ops) = (Vec::new(), Vec::new(), Vec::new());
    for pair in raw.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let v = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_default()
            .into_owned();
        match k {
            "class" if !v.trim().is_empty() => classes.push(v.trim().to_string()),
            "slot" if !v.trim().is_empty() => slots.push(v.trim().to_string()),
            "kind" if !v.trim().is_empty() => kinds.push(v.trim().to_string()),
            "flag" if !v.trim().is_empty() => flags.push(v.trim().to_string()),
            "stat_name" => names.push(v.trim().to_string()),
            "stat_min" => mins.push(v.trim().to_string()),
            "stat_op" => ops.push(v.trim().to_string()),
            _ => {}
        }
    }
    let stats = names
        .into_iter()
        .zip(mins.into_iter().chain(std::iter::repeat(String::new())))
        .zip(ops.into_iter().chain(std::iter::repeat(String::new())))
        .filter_map(|((n, m), op)| {
            if n.is_empty() {
                return None;
            }
            let value = m.parse::<f64>().ok()?;
            (value.is_finite()).then_some(eqldb_core::store::StatFilter {
                name: n,
                at_most: op.eq_ignore_ascii_case("max"),
                value,
            })
        })
        .collect();
    ItemFilters {
        classes,
        slots,
        kinds,
        flags,
        stats,
    }
}

/// The figures the item table draws, for a given Type filter.
///
/// Type-led rather than fixed, because there is no set of columns that suits
/// both a sword and a belt. With no Type picked there is nothing to guess at,
/// so the table shows names and whatever the list is sorted by.
///
/// The sort field is appended when it is a figure and not already there: a
/// list ordered by Strength has to show the Strength, or it is asking to be
/// taken on trust.
pub(crate) fn item_columns(kinds: &[String], sort: &str) -> Vec<String> {
    let is = |name: &str| kinds.iter().any(|k| k.eq_ignore_ascii_case(name));
    let weaponish = kinds.iter().any(|k| {
        let k = k.to_lowercase();
        k.starts_with("weapon")
            || k.starts_with("1h ")
            || k.starts_with("2h ")
            || k == "hand to hand"
            || k == "archery"
            || k == "throwing"
    });
    let mut out: Vec<String> = if weaponish {
        ["Damage", "Delay", "Ratio"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else if is("Armour") {
        ["AC", "Weight"].iter().map(|s| s.to_string()).collect()
    } else {
        Vec::new()
    };
    if eqldb_core::store::Store::is_figure(sort)
        && !out.iter().any(|c| c.eq_ignore_ascii_case(sort))
    {
        out.push(sort.to_string());
    }
    out
}

/// Everything the item list's filter form can say.
///
/// A struct rather than a tuple: it was four lists of the same type and is now
/// five, and a call site that mixed slots with skills would compile and be
/// wrong in a way only a reader would notice.
#[derive(Default)]
pub(crate) struct ItemFilters {
    pub(crate) classes: Vec<String>,
    pub(crate) slots: Vec<String>,
    pub(crate) kinds: Vec<String>,
    pub(crate) flags: Vec<String>,
    pub(crate) stats: Vec<eqldb_core::store::StatFilter>,
}

/// The zones a bestiary query names, in the order they were given.
///
/// Its own function rather than another arm on `repeated_filters`, because
/// that one returns a triple the item list wants and the bestiary wants none
/// of it. A fourth element nobody reads is how a signature stops describing
/// what it is for.
pub(crate) fn repeated_zone_filter(raw: &str) -> Vec<String> {
    let mut zones = Vec::new();
    for pair in raw.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k != "zone" {
            continue;
        }
        let v = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_default()
            .into_owned();
        if !v.trim().is_empty() {
            zones.push(v.trim().to_string());
        }
    }
    zones
}

/// The furthest into a list a reader may ask to start.
///
/// A hundred thousand pages is past the end of every list this site has --
/// spells is the longest at about forty thousand rows, which is four hundred
/// pages -- so no reachable page is refused. What it bounds is the
/// arithmetic below it.
pub(crate) const MAX_PAGE: i64 = 100_000;

/// Which page was asked for, and the offset it starts at.
///
/// `page` arrives from the query string as an `i64` and was multiplied by a
/// page size in five handlers, each clamping only the *lower* bound. There
/// is no upper bound on a number in a URL, and `i64::MAX * 100` does not
/// fit in an `i64`.
///
/// Measured on the test box against the release build, `?page=9223372036854775807`:
///
/// ```text
///   /items         -> 500      /achievements  -> 200
///   /npcs          -> 500      /quests        -> 200
///   /spells        -> 500
/// ```
///
/// The three that answer 500 pass the product to SQL as an `OFFSET`, and the
/// product wraps to exactly -100, which no database will accept. The two
/// that answer 200 cast to `usize` and `skip` that many, so the wrap is
/// invisible in release -- and a debug build panics on all five. A page
/// nobody can see is not the problem; a page that answers 500 to anyone who
/// types a big number is.
///
/// One function because there were five copies of this line and the finding
/// that prompted it listed four. `/npcs` was the fifth.
///
/// Out of range returns the empty page it already returned, rather than the
/// last page: a reader who asks for page 900 of a three-page list gets
/// nothing today, and quietly moving them somewhere else is a different
/// change from fixing an overflow.
pub(crate) fn page_offset(page: i64, per: i64) -> (i64, i64) {
    let n = page.clamp(0, MAX_PAGE);
    // `saturating_mul` after the clamp is belt and braces: the clamp already
    // makes the product at most ten million. It is here so that raising a
    // page size can never quietly reintroduce this.
    (n, n.saturating_mul(per.max(1)))
}

/// How many items a page of the browser shows.
pub(crate) const ITEMS_PER_PAGE: i64 = 100;

/// How many items each slot's ranking shows.
///
/// Five, because that is what was asked for and because the tail gets thin
/// fast: Ammo has four items with a base reading and Feet has nine, so a
/// longer list would mostly be printing the whole slot and calling it a
/// ranking.
pub(crate) const BEST_PER_SLOT: usize = 5;

/// How many hosts a focus effect's "Where to put it" shows.
///
/// Five, like the slot rankings, and for the stronger reason: one slot is a
/// short list to begin with, and a reader here has already decided which
/// effect they want. Ten belts would be a different page.
pub(crate) const HOSTS_PER_EFFECT: usize = 5;

/// The bestiary as a list. Gated on zones, which is what `/npc/` answers to.
pub(crate) async fn creature_list(
    State(app): State<App>,
    Query(query): Query<ItemsQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("zones") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let q = query.q.trim().to_string();
    let having = query.having.trim().to_string();
    let (n, offset) = page_offset(query.page, ITEMS_PER_PAGE);
    let zones = repeated_zone_filter(raw.as_deref().unwrap_or(""));
    let all_zones = app.with(|s| s.creature_zone_vocabulary())?;
    let list = app.with(|s| s.creature_list(&q, &having, &zones, ITEMS_PER_PAGE, offset))?;
    Ok(page(
        "Creatures",
        // The nav highlights Creatures, and the lock is the zones lock. Those
        // are two different questions and this is the first page where they
        // differ.
        "npcs",
        &nav,
        views::creature_list(&q, &having, &zones, &all_zones, n, ITEMS_PER_PAGE, &list),
    ))
}

/// Best in slot: the highest-scoring items for every wearable slot.
///
/// Under the items section rather than a key of its own. It publishes no fact
/// the item pages do not already publish — it is an ordering of them — so
/// gating it separately would let the site show an item and refuse to say
/// where it ranks.
pub(crate) async fn best_in_slot(
    State(app): State<App>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let raw = raw.as_deref().unwrap_or("");
    let classes = repeated_filters(raw).classes;
    // A twink is geared by somebody handing things over, so No Trade is out.
    let twinked = raw
        .split('&')
        .any(|p| matches!(p, "twinked=1" | "twinked=on"));
    // Which figures are ranked. Read off the raw query like `twinked`,
    // because both are carried by the filter form and by the links between
    // the views, and reading one of them through a typed extractor and the
    // other by hand is how the two would come apart.
    //
    // Anything unrecognised is the ordinary ranking rather than a 404: a
    // mistyped `rank=` is somebody who wanted this page.
    let rank = raw
        .split('&')
        .find_map(|p| p.strip_prefix("rank="))
        .map(eqldb_core::store::Ranking::parse)
        .unwrap_or_default();
    let (all_classes, ..) = app.with(|s| s.item_filter_vocabulary())?;
    let slots = app.with(|s| s.best_in_slot(&classes, BEST_PER_SLOT, twinked, rank))?;
    Ok(page(
        &views::ranking_title(rank, twinked),
        "items",
        &nav,
        views::best_in_slot(&classes, &all_classes, &slots, twinked, rank),
    ))
}

/// Every book somebody has transcribed a page of.
///
/// Gated on `items`, not on a section of its own. A book is an item -- it has
/// a tooltip, a weight and a price -- and its pages are drawn on the item's
/// own page. This is the index into them, which otherwise exists only for
/// somebody who already knows the book's name.
pub(crate) async fn book_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let books = app.with(|s| s.books())?;
    Ok(page("Books", "items", &nav, views::books(&books)))
}

pub(crate) async fn item_list(
    State(app): State<App>,
    viewer: Viewer,
    Query(query): Query<ItemsQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let q = query.q.trim().to_string();
    let having = query.having.trim().to_string();
    let (n, offset) = page_offset(query.page, ITEMS_PER_PAGE);
    let f = repeated_filters(raw.as_deref().unwrap_or(""));
    let sort = query.sort.trim().to_string();
    // Descending by default: every numeric column here is more interesting
    // at its top end, and the two worklist columns are the exception the
    // store's ordering handles.
    let desc = !query.dir.eq_ignore_ascii_case("asc");
    let (all_classes, all_stats, all_slots, _all_skills) =
        app.with(|s| s.item_filter_vocabulary())?;
    let all_flags = app.with(|s| s.item_flag_vocabulary())?;
    // Which figures the table draws, decided by what kind of thing is being
    // looked for. A weapon search wants damage, delay and ratio; an armour
    // search wants AC. Showing all of them always would be a table of dashes,
    // and showing none was the old behaviour — a list of names.
    let columns = item_columns(&f.kinds, &sort);
    let vocab = views::ItemVocabulary {
        classes: all_classes,
        stats: all_stats,
        slots: all_slots,
        flags: all_flags,
    };
    let list = app.with(|s| {
        s.items_where(
            &q,
            &having,
            &f.classes,
            &f.slots,
            &f.kinds,
            &f.flags,
            &f.stats,
            &columns,
            &sort,
            desc,
            ITEMS_PER_PAGE,
            offset,
        )
    })?;
    // What somebody has said each item is. Fetched whole rather than per row
    // -- three statements against a hundred and fifty round trips.
    let tags = app.with(|s| s.item_tag_map())?;
    Ok(page(
        "Items",
        "items",
        &nav,
        views::item_list(
            &q,
            &having,
            &f,
            &vocab,
            &columns,
            &sort,
            desc,
            n,
            ITEMS_PER_PAGE,
            &list,
            viewer.editor(),
            app.site.is_some(),
            &tags,
            // Whether the Books link leads anywhere. One cheap query rather
            // than a link that may come up empty.
            !app.with(|s| s.books())?.is_empty(),
        ),
    ))
}

pub(crate) async fn item(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    Query(q): Query<ServerQuery>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("item", &name).unwrap_or(name);
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rs = chosen_ruleset(&app, q.s.as_deref());
    // The catalogue's entry, where there is one and the item has been met.
    // Fetched here rather than inside item() so the gate stays in the store,
    // in one function, rather than being re-decided by every caller.
    let known = app.with(|s| s.catalogue_entry(&name))?;
    match app.with(|s| s.item(&name, rs.as_deref()))? {
        Some(p) => {
            // The spell a scroll scribes, so the page can print what it does
            // rather than only its name. Fetched here because rendering a
            // description needs the spell's effects and duration, which is
            // the spell page's own job and not something to reimplement.
            let taught = match p.teaches.as_ref().and_then(|(_, id, _)| *id) {
                Some(id) if app.open("spells") => app.with(|s| s.spell(id))?,
                _ => None,
            };
            // `Some(None)` is an editable server with no flag on this item,
            // which is a different thing from a server that cannot flag at
            // all -- the first renders the control empty, the second renders
            // nothing.
            let flag = if viewer.editor() {
                Some(app.with(|s| s.item_flag(&p.name))?)
            } else {
                None
            };
            // Shown to everybody, not only where it can be set. Knowing a
            // thing is vendor fodder is what a reader wants off this page.
            let cash = app.with(|s| s.has_item_tag(&p.name, "cash-loot"))?;
            let trade = app.with(|s| s.has_item_tag(&p.name, "tradeskill"))?;
            let faction = app.with(|s| s.has_item_tag(&p.name, "faction"))?;
            // The recipes this item states, where it is a book. Empty for
            // everything that is not one, which is all but one item today.
            let states = app.with(|s| s.recipes_stated_by(&p.name))?;
            // The book's own text, where somebody has photographed it. Empty
            // for everything that is not a book, which is almost everything.
            let pages = app.with(|s| s.book_pages(&p.name))?;
            let book_tags = if pages.is_empty() {
                None
            } else {
                app.with(|s| s.book_tags(&p.name))?
            };
            let attributed = if viewer.editor() && !pages.is_empty() {
                app.with(|s| s.book_recipes(&p.name))?
            } else {
                Vec::new()
            };
            // What a pasted link shows. The icon is only offered where the
            // item has one recorded — `/og/item/…` would 404 otherwise, and
            // an unfurler that asks for a picture and gets a 404 draws a
            // broken box rather than falling back gracefully.
            let on_file = app.with(|s| s.item_icon(&p.name))?;
            let has_icon = on_file.is_some();
            // The picker, for an editor only, and on every item rather than
            // only the ones with no icon: a wrong sprite is as much a thing to
            // fix as a missing one, and this is the page where you can see
            // that it is wrong. Until now it rendered in exactly one place,
            // inside the review queue -- which only ever holds items somebody
            // photographed, so the 1,476 items with no window had no door to
            // an icon at all. `/admin/item-icons` is the list of those.
            // What the matcher made of this item's crop, where a workstation
            // has ranked one. Until 10 September this was `None` with a
            // comment saying a score belongs to a reading rather than to an
            // item --- true of the *review queue's* score, and it left the
            // picker on an item page offering a number box over 13,644
            // sprites, which is not a picker. `site.icon_suggestions` is that
            // gap closed: the ranking is carried in from the tree that has
            // the crops, and this is where it is spent.
            let ranked = viewer
                .editor()
                .then(|| app.site(|s| s.icon_suggestion(&p.name)).ok().flatten())
                .flatten();
            let icons = viewer.editor().then(|| views::review::Icons {
                on_file,
                chosen: app.with(|s| s.chosen_icon(&p.name)).unwrap_or(None),
                sheets: sheets_installed(&app),
                // Shown only below the bar, which is the picker's own rule: a
                // certain match is a thing to apply, not a thing to hedge
                // about, and it arrives as the top of the shortlist either
                // way.
                suggested: ranked
                    .as_ref()
                    .filter(|r| !r.is_certain())
                    .map(|r| (r.icon, r.score)),
            });
            let shortlist: Vec<(i64, f64)> = ranked.map(|r| r.candidates).unwrap_or_default();
            let preview = views::Preview {
                title: p.name.clone(),
                description: views::item_preview(&p),
                image: if has_icon {
                    // The *base* name, the way `item_url` addresses the page.
                    // The grade is not part of an item's address, and an item
                    // photographed only at a grade has no ungraded spelling
                    // anywhere on file -- so its display name is the graded
                    // one, and slugging that asked for `…_7.png`, which is a
                    // 404 and an unfurler drawing a broken box. The same five
                    // rows `/api/items/wanted` got wrong.
                    views::absolute(&format!(
                        "/og/item/{}.png",
                        eqldb_core::slug(&eqldb_core::store::base_key(&p.name)),
                    ))
                } else {
                    String::new()
                },
            };
            Ok(page_previewed(
                &p.name,
                "",
                &nav,
                Some(&preview),
                views::item(
                    &p,
                    known.as_ref(),
                    taught.as_ref(),
                    &states,
                    &pages,
                    book_tags.as_ref(),
                    &attributed,
                    flag.as_ref().map(|f| f.as_ref()),
                    cash,
                    trade,
                    faction,
                    icons,
                    &shortlist,
                    &views::Csrf(viewer.csrf.as_deref()),
                ),
            ))
        }
        None => Ok(missing(&nav, &format!("No item called “{name}”."))),
    }
}

#[derive(Deserialize)]
pub(crate) struct TierQuery {
    /// Narrow a creature's loot to one difficulty tier.
    pub(crate) d: Option<u8>,
    /// Which server's rules to read the evidence under.
    ///
    /// A query parameter rather than a path segment so that one server choice
    /// does not fork twenty routes, and still rides in the URL — a link to a
    /// Mischief loot table has to show the same thing to whoever opens it,
    /// which a cookie could not promise.
    pub(crate) s: Option<String>,
}

/// Just the server, for pages that have no other parameters.
#[derive(Deserialize)]
pub(crate) struct ServerQuery {
    pub(crate) s: Option<String>,
}

/// Resolve a chosen server to the ruleset its evidence should be read under.
///
/// `None` means no filtering: either nobody chose, or the choice names a
/// server we have no rules for. Showing everything is the honest answer to
/// "which rules?" when nobody has said — and the picker makes the choice
/// available rather than guessing one.
pub(crate) fn chosen_ruleset(app: &App, server: Option<&str>) -> Option<String> {
    let server = server?;
    if server.is_empty() {
        return None;
    }
    app.with(|st| st.ruleset_of(server)).ok().flatten()
}

/// `/npc/{name}` — the creature, wherever it stands.
///
/// Kept, and not a redirect. Most links to a creature have no zone in hand: a
/// walkthrough's prose names a giver, a faction row names what moved the
/// line, an achievement names what to hunt. Those resolve here, and here
/// decides — one zone means this *is* that creature's page, and several means
/// the reader is asked which, because in that case the site does not know
/// that they are one creature and neither does anybody else.
pub(crate) async fn creature(
    State(app): State<App>,
    Path(name): Path<String>,
    Query(q): Query<TierQuery>,
    sel: Sel,
) -> PageResult {
    let name = views::from_slug("npc", &name).unwrap_or(name);
    if !app.open("zones") {
        return Ok(locked(&app));
    }
    // A reward chest is not a creature (EQLDB-251). Its loot is on each
    // zone's page, by difficulty, and a bestiary page for it would be one
    // with no kills, no level and every zone's rewards in one list.
    if eqldb_core::store::is_reward_chest(&name) {
        let nav = app.nav_sel(&sel);
        return Ok(missing(
            &nav,
            "A reward chest is not a creature. What it gives is on each zone's page.",
        ));
    }
    // Where it stands, most-killed first. One entry is the ordinary case --
    // 1,067 of 1,152 creatures are in exactly one zone -- and the page then
    // behaves exactly as it always did, at its own address.
    let zones = app.with(|s| s.creature_zones(&name))?;
    if zones.len() > 1 {
        let nav = app.nav_sel(&sel);
        return Ok(page_previewed(
            &name,
            "zones",
            &nav,
            None,
            views::creature_zones(&name, &zones),
        ));
    }
    creature_page(app, name, zones.first().map(|(z, _)| z.clone()), q, sel).await
}

/// `/npc/{zone}/{name}` — the creature as it stands in one zone.
pub(crate) async fn creature_in_zone(
    State(app): State<App>,
    Path((zone, name)): Path<(String, String)>,
    Query(q): Query<TierQuery>,
    sel: Sel,
) -> PageResult {
    let name = views::from_slug("npc", &name).unwrap_or(name);
    // Either form resolves, the same two the zone page accepts: the shortname
    // the links carry and the display name a bookmark might. Without this the
    // header read "In najena" — the slug, printed as though it were a name.
    let zone = views::from_slug("zone", &zone).unwrap_or(zone);
    let zone = app.with(|s| s.zone_by_short(&zone))?.unwrap_or(zone);
    if !app.open("zones") {
        return Ok(locked(&app));
    }
    creature_page(app, name, Some(zone), q, sel).await
}

pub(crate) async fn creature_page(
    app: App,
    name: String,
    zone: Option<String>,
    q: TierQuery,
    sel: Sel,
) -> PageResult {
    let nav = app.nav_sel(&sel);
    let rs = chosen_ruleset(&app, q.s.as_deref());
    match app.with(|s| s.creature(&name, zone.as_deref(), q.d, rs.as_deref()))? {
        Some(p) => {
            // Looked for rather than recorded. The filename is the creature's
            // name, so a picture is added by dropping it in the directory and
            // nothing has to be told about it -- or attached on `/npc-editor`,
            // which is the same picture without the shell.
            let portrait = creature_picture(&app, &p);
            let preview = views::Preview {
                title: p.name.clone(),
                description: views::creature_preview(&p),
                // The portrait where somebody has taken one. It is already a
                // whole picture at a usable size, so it needs no cutting.
                image: portrait.as_deref().map(views::absolute).unwrap_or_default(),
            };
            Ok(page_previewed(
                &p.name,
                "zones",
                &nav,
                Some(&preview),
                views::creature(&p, portrait.as_deref()),
            ))
        }
        None => Ok(missing(&nav, &format!("No creature called “{name}”."))),
    }
}

pub(crate) async fn zone(State(app): State<App>, Path(name): Path<String>, sel: Sel) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("zone", &name).unwrap_or(name);
    if !app.open("zones") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    // Either form resolves: the shortname the links now use, and the display
    // name every link used before and every old bookmark still carries.
    let name = app.with(|s| s.zone_by_short(&name))?.unwrap_or(name);
    match app.with(|s| s.zone(&name))? {
        Some(p) => {
            // The picture is an asset, not a row: it comes from the client's
            // geometry and is the same for everybody, so it travels the way
            // the spell icon sheets do rather than through a bundle. A site
            // with no maps installed simply has no map section.
            let svg = p.zone_short.as_deref().and_then(|s| zone_map_svg(&app, s));
            // The level spread, read the same way the zone list reads it, so
            // a preview and the row a reader came from cannot disagree.
            let levels = app
                .with(|s| s.zones())?
                .into_iter()
                .find(|z| z.name == p.name)
                .and_then(|z| z.levels)
                .map(|l| (l.low, l.high));
            let preview = views::Preview {
                title: p.name.clone(),
                description: views::zone_preview(&p, levels),
                image: String::new(),
            };
            let body = views::zone(&p, svg.as_deref());
            Ok(page_previewed(&p.name, "zones", &nav, Some(&preview), body))
        }
        None => Ok(missing(&nav, &format!("No zone called “{name}”."))),
    }
}

/// Today, `YYYY-MM-DD` in UTC: the day an announced expansion stops being an
/// editor's preview and becomes the public's.
pub(crate) fn today() -> String {
    eqldb_core::fmt::date(time::OffsetDateTime::now_utc().unix_timestamp())
}

pub(crate) async fn expansion_list(State(app): State<App>, sel: Sel, viewer: Viewer) -> PageResult {
    if !app.open("expansions") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    // Ungated for an editor, so an announced expansion can be checked before
    // its day. Everybody else gets it on the release date with no deploy.
    let today = today();
    let rows = app.with_gate(viewer.editor(), |s| s.expansions(&today))?;
    if rows.is_empty() {
        return Ok(missing(&nav, "No expansions are on file yet."));
    }
    Ok(page(
        "Expansions",
        "expansions",
        &nav,
        views::expansions(&rows),
    ))
}

pub(crate) async fn expansion(
    State(app): State<App>,
    Path(name): Path<String>,
    sel: Sel,
    viewer: Viewer,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("expansion", &name).unwrap_or(name);
    if !app.open("expansions") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let today = today();
    match app.with_gate(viewer.editor(), |s| s.expansion(&name, &today))? {
        // The browser tab gets the reader's word for it too.
        Some(p) => Ok(page(
            eqldb_core::store::expansion_label(&p.name),
            "expansions",
            &nav,
            views::expansion(&p),
        )),
        None => Ok(missing(&nav, &format!("No expansion called “{name}”."))),
    }
}

pub(crate) async fn server_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("servers") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.servers_all())?;
    if rows.is_empty() {
        return Ok(missing(&nav, "No servers are on file yet."));
    }
    Ok(page("Servers", "servers", &nav, views::servers(&rows)))
}

#[derive(serde::Deserialize)]
pub(crate) struct ZonesQuery {
    #[serde(default)]
    pub(crate) sort: String,
    #[serde(default)]
    pub(crate) dir: String,
}

pub(crate) async fn zone_list(
    State(app): State<App>,
    Query(query): Query<ZonesQuery>,
    sel: Sel,
) -> PageResult {
    if !app.open("zones") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let mut zones = app.with(|s| s.zones())?;

    let sort = query.sort.trim().to_string();
    let desc = query.dir.eq_ignore_ascii_case("desc");
    sort_zones(&mut zones, &sort, desc);

    Ok(page(
        "Zones",
        "zones",
        &nav,
        views::zone_list(&zones, &sort, desc),
    ))
}

/// Put the zone list in the order a clicked column asks for.
///
/// In Rust rather than in SQL. The list is not paginated, so the whole set is
/// already in hand and there is no page to cut wrongly — and an empty `sort`
/// leaves the store's own ordering, busiest place first, which is the default
/// for somebody who has not asked for anything else.
///
/// The continent grouping is not disturbed: `by_continent` reads this order
/// and keeps it inside each landmass. A sort that flattened the groups would
/// answer "which zone is highest" and lose "where is it", and the second
/// question is why the list is grouped at all.
pub(crate) fn sort_zones(zones: &mut [eqldb_core::store::ZoneSummary], sort: &str, desc: bool) {
    if sort.is_empty() {
        return;
    }
    // What the column holds, or nothing where the zone has no answer.
    let rank = |z: &eqldb_core::store::ZoneSummary| -> Option<i64> {
        match sort {
            "levels" => z.levels.as_ref().map(|l| l.low as i64),
            // Two decimal places kept, so 34.5 and 34.4 do not tie.
            "average" => z.levels.as_ref().map(|l| (l.mean * 100.0) as i64),
            "creatures" => (z.creatures > 0).then_some(z.creatures),
            "items" => (z.items > 0).then_some(z.items),
            _ => None,
        }
    };
    let name = |z: &eqldb_core::store::ZoneSummary| z.name.to_lowercase();
    zones.sort_by(|a, b| {
        // A zone with nothing in the column sinks to the bottom of it in
        // *both* directions. Reversing the whole list instead would float
        // rows of "—" to the top the moment somebody asked for the deepest
        // zones, which is the one thing the click cannot have meant — and
        // half the roster is a zone nobody has walked into yet.
        let primary = if sort == "zone" {
            let o = name(a).cmp(&name(b));
            if desc {
                o.reverse()
            } else {
                o
            }
        } else {
            match (rank(a), rank(b)) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(x), Some(y)) => {
                    let o = x.cmp(&y);
                    if desc {
                        o.reverse()
                    } else {
                        o
                    }
                }
            }
        };
        primary.then_with(|| name(a).cmp(&name(b)))
    });
}

pub(crate) async fn ability_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("skills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let skills = app.with(|s| s.skills(&app.live()))?;
    let abilities = app.abilities()?;
    // "abilities", not "skills". The second argument is which nav entry to
    // mark as current, and it is not the same question as which lock the page
    // answers to — this page is gated on skills and is its own entry, so
    // naming the gate here lit up Skills while you were on Abilities.
    Ok(page(
        "Abilities",
        "abilities",
        &nav,
        views::abilities(&abilities, &skills),
    ))
}

pub(crate) async fn skill_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("skills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.skills(&app.live()))?;
    let abilities = app.abilities()?;
    Ok(page(
        "Skills",
        "skills",
        &nav,
        views::skill_list(&rows, &abilities),
    ))
}

pub(crate) async fn skill(
    State(app): State<App>,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("skill", &name).unwrap_or(name);
    if !app.open("skills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    match app.with(|s| s.skill(&name, app.level_cap, &app.live()))? {
        Some(p) => {
            let ability = app.ability(&p.name)?;
            Ok(page(
                &p.name,
                "skills",
                &nav,
                views::skill(&p, ability.as_ref()),
            ))
        }
        // A name the wiki uses and the client does not. Sent on rather than
        // answered here, so the skill keeps one address; see
        // `spells::skill_alias`.
        None => match eqldb_core::spells::skill_alias(&name) {
            Some(client) => Ok(Redirect::permanent(&views::skill_url(client)).into_response()),
            None => Ok(missing(&nav, &format!("No skill called {name}."))),
        },
    }
}

pub(crate) async fn ability(
    State(app): State<App>,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("ability", &name).unwrap_or(name);
    if !app.open("skills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    match app.ability(&name)? {
        Some(a) => {
            // Whether the same name is also a skill, so the page can point at
            // the fuller one rather than duplicating it.
            let is_skill = app
                .with(|s| s.skills(&app.live()))?
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&a.name));
            Ok(page(&a.name, "skills", &nav, views::ability(&a, is_skill)))
        }
        None => Ok(missing(&nav, &format!("No ability called {name}."))),
    }
}

pub(crate) async fn tradeskill_list(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
) -> PageResult {
    if !app.open("tradeskills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let skills = app.with(|s| s.tradeskills())?;
    Ok(page(
        "Tradeskills",
        "tradeskills",
        &nav,
        views::tradeskill_list(&skills, viewer.editor()),
    ))
}

#[derive(Deserialize)]
pub(crate) struct SnapshotQuery {
    /// Which snapshot to show. Absent means the most recent.
    #[serde(default)]
    pub(crate) snapshot: Option<i64>,
}

pub(crate) async fn character_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("characters") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.characters())?;
    Ok(page(
        "Characters",
        "characters",
        &nav,
        views::characters(&rows),
    ))
}

/// One character's profile.
///
/// The server is in the path rather than the query because it is part of the
/// character's identity: two servers can hold a Corwin and they are different
/// people wearing different gear.
pub(crate) async fn character(
    State(app): State<App>,
    Path((server, name)): Path<(String, String)>,
    Query(q): Query<SnapshotQuery>,
    sel: Sel,
) -> PageResult {
    if !app.open("characters") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let snaps = app.with(|s| s.character_snapshots(&name, &server))?;
    let Some(shown) = q
        .snapshot
        .and_then(|id| snaps.iter().find(|s| s.id == id))
        .or_else(|| snaps.first())
    else {
        return Ok(missing(&nav, &format!("{name} of {server}")));
    };

    // One tab per loadout, pointing at the most recent snapshot taken while
    // running it. Snapshots come back newest first, so the first of each build
    // is the one to link.
    let mut builds: Vec<(String, i64)> = Vec::new();
    for s in &snaps {
        if !builds.iter().any(|(b, _)| *b == s.build) {
            builds.push((s.build.clone(), s.id));
        }
    }
    let others: Vec<_> = snaps.iter().filter(|s| s.id != shown.id).cloned().collect();
    let gear = app.with(|s| s.character_gear(shown.id))?;

    Ok(page(
        &format!("{} of {}", shown.character, shown.server),
        "characters",
        &nav,
        views::character(shown, &builds, &others, &gear),
    ))
}

pub(crate) async fn tradeskill(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("tradeskill", &name).unwrap_or(name);
    if !app.open("tradeskills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let recipes = app.with(|s| s.tradeskill(&name))?;
    let observed = app.with(|s| s.observed_for_skill(&name))?;
    // What the skill is called, asked of the store rather than read off the
    // rows: with recipes held back for review there may be no rows, and the
    // heading was falling back to the URL segment.
    let name = app.with(|s| s.skill_display_name(&name))?.unwrap_or(name);
    Ok(page(
        &name,
        "skills",
        &nav,
        views::tradeskill(&name, &recipes, &observed, viewer.editor()),
    ))
}

#[derive(Deserialize)]
pub(crate) struct AaQuery {
    #[serde(default)]
    pub(crate) q: String,
    #[serde(default)]
    pub(crate) category: String,
    #[serde(default)]
    pub(crate) class: String,
    #[serde(default)]
    pub(crate) expansion: String,
}

pub(crate) async fn aa_list(
    State(app): State<App>,
    Query(query): Query<AaQuery>,
    sel: Sel,
) -> PageResult {
    if !app.open("aa") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let category = query.category.trim().to_string();
    let q = query.q.trim().to_string();
    let class = query.class.trim().to_string();
    let expansion = query.expansion.trim().to_string();
    let categories = app.with(|s| s.aa_categories())?;
    let classes = app.with(|s| s.aa_classes())?;
    let expansions = app.with(|s| s.aa_expansions())?;
    let rows = app.with(|s| s.aa_list(&category, &q, &class, &expansion))?;
    Ok(page(
        "Alternate Advancement",
        "aa",
        &nav,
        views::aa_list(
            &categories,
            &classes,
            &expansions,
            &category,
            &class,
            &expansion,
            &q,
            &rows,
        ),
    ))
}

pub(crate) async fn aa(State(app): State<App>, Path(name): Path<String>, sel: Sel) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("aa", &name).unwrap_or(name);
    if !app.open("aa") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    match app.with(|s| s.aa(&name))? {
        Some(p) => Ok(page(&p.name, "aa", &nav, views::aa(&p))),
        None => Ok(missing(&nav, &format!("No AA called “{name}”."))),
    }
}

pub(crate) async fn faction_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("factions") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.factions())?;
    Ok(page(
        "Factions",
        "factions",
        &nav,
        views::faction_list(&rows),
    ))
}

pub(crate) async fn faction(
    State(app): State<App>,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("faction", &name).unwrap_or(name);
    if !app.open("factions") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.faction(&name))?;
    // A quest whose reward mentions the faction by name is a quest that
    // touches it; the client never states this as structured data, so the
    // reward text is the only handle there is.
    let needle = name.to_lowercase();
    let quests: Vec<_> = app
        .with(|s| s.quests())?
        .into_iter()
        .filter(|q| {
            q.reward.to_lowercase().contains(&needle) || q.notes.to_lowercase().contains(&needle)
        })
        .collect();
    // The client's own table is enough for a page. 122 of the 185 factions
    // have never been observed moving, and answering 404 for them made the
    // list link to nothing four times in five — while the client had the
    // range and the 3,677 relationships all along.
    let profile = app.with(|s| s.faction_profile(&name))?;
    // Fetched before the guard, because a hand-in is evidence a faction
    // exists just as much as a kill is. `Oracle of Marud` is named by no
    // faction file the client ships and by no kill anybody has logged --
    // only by what Marud's oracles accept -- and the guard ran before this
    // line, so the list linked to it and the link answered 404.
    let turnins = app.with(|s| s.turnins_for_faction(&name))?;
    if rows.is_empty() && quests.is_empty() && profile.is_none() && turnins.is_empty() {
        return Ok(missing(
            &nav,
            &format!("No faction called \u{201c}{name}\u{201d} here."),
        ));
    }
    // The client's spelling where it has one, and the log's where it does
    // not. `name` at this point is the key -- lowercased, and with the slug's
    // underscores turned back into spaces -- so falling straight to it put
    // "clan grikbar" at the head of the page. The observations carry the
    // client's own capitalisation, because the line that named the faction
    // is where the name came from.
    let title = profile
        .as_ref()
        .map(|p| p.name.clone())
        .or_else(|| rows.first().map(|r| r.faction.clone()))
        .or_else(|| turnins.first().map(|t| t.faction.clone()))
        .unwrap_or_else(|| name.clone());
    Ok(page(
        &title,
        "factions",
        &nav,
        views::faction(&title, &rows, &quests, &turnins, profile.as_ref()),
    ))
}

#[derive(Deserialize)]
pub(crate) struct AchievementQuery {
    #[serde(default)]
    pub(crate) category: String,
    #[serde(default)]
    pub(crate) q: String,
    #[serde(default)]
    pub(crate) page: i64,
}

/// How many achievements a page shows.
///
/// Skills alone has 1,070, and rendering them with their descriptions and
/// component lists came to 800KB — readable by a browser, not by a person,
/// and a long wait on a phone.
pub(crate) const ACHIEVEMENTS_PER_PAGE: usize = 100;

/// What a component's prose can be linked to.
///
/// Only sections the reader can actually open contribute: an achievement that
/// names a faction still reads the same with factions held back, it just does
/// not link. Built once and shared by the list and the single-achievement
/// page, so the two cannot disagree about where a name points.
pub(crate) fn prose_links(app: &App) -> Result<Vec<(String, String)>, AppError> {
    let mut links: Vec<(String, String)> = Vec::new();
    if app.open("factions") {
        for name in app.with(|s| s.faction_names())? {
            let url = views::faction_url(&name);
            links.push((name, url));
        }
    }
    if app.open("items") {
        for name in app.with(|s| s.met_item_names())? {
            let url = views::item_url(&name);
            links.push((name, url));
        }
    }
    // Exploration achievements are almost entirely "Visit <zone>", which is a
    // zone name sitting in prose with nothing linking it. Only zones the site
    // has a page for: 25 of the 140 Visit steps name one, and the rest are in
    // expansions this server does not run.
    if app.open("zones") {
        // The names alone. This asked `zones()`, which is the whole zone
        // rollup -- distinct creatures per zone, summed kills, and a level
        // band joined out of `consider_levels` -- and then read `.name` off
        // each row and dropped the rest: 90ms of a 158ms page on eqldb-dev
        // for a list of eighty strings. `zone_names` is the same set.
        for name in app.with(|s| s.zone_names())? {
            let url = views::zone_url(&name);
            links.push((name, url));
        }
        // And the creatures, which is what the Hunter achievements are made
        // of: 46 of them naming 268 creatures between them, none of which
        // linked while this list held factions, items and zones only.
        // `/npc/` answers to the zones lock, so they are added with the
        // zones.
        for name in app.with(|s| s.creature_names())? {
            let url = views::npc_url(&name);
            links.push((name, url));
        }
    }
    // A quest an achievement asks for by name. "Deity Unlock - Agnostic"
    // says: Complete the 'Renouncing Your Faith' task for a mysterious
    // Emissary — and eqldb has that quest, its giver and its zone, with
    // nothing pointing at it from the achievement that sends you there.
    //
    // Linked on the title rather than the stored name, because the title is
    // what the prose says: a quest is filed with its class prefix and an
    // achievement writes "Epic 1.0", not "Warrior — Epic 1.0". `s.quests()`
    // is already filtered to the published ones, so this cannot link to a
    // quest whose page is held back.
    if app.open("quests") {
        for q in app.with(|s| s.quests())? {
            let title = eqldb_core::quests::split_unless_task(&q.name, q.task).title;
            if !title.is_empty() {
                links.push((title, views::quest_url(&q.name)));
            }
        }
    }
    Ok(links)
}

/// One achievement, with everything it names linked.
///
/// The list has categories, a search and pagination and is genuinely usable,
/// but an achievement had no address of its own — so nothing outside the
/// section could point at one, and a creature saying "Counts toward Hunter of
/// Najena" had to link to a filtered list instead of the thing itself.
pub(crate) async fn achievement(
    State(app): State<App>,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("achievement", &name).unwrap_or(name);
    if !app.open("achievements") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let found = app.with(|s| s.achievement(&name, &app.live()))?;
    if found.is_empty() {
        return Ok(missing(&nav, &format!("No achievement called {name}.")));
    }
    let links = prose_links(&app)?;
    let title = found[0].name.clone();
    // A walkthrough that says it finishes this one. Gated on quests, since a
    // quest held back should not be advertised from an achievement page.
    let by_quest = if app.open("quests") {
        app.with(|s| s.quests_completing(&title))?
    } else {
        Vec::new()
    };
    Ok(page(
        &title,
        "achievements",
        &nav,
        views::achievement(&found, &links, &by_quest),
    ))
}

pub(crate) async fn achievement_list(
    State(app): State<App>,
    Query(query): Query<AchievementQuery>,
    sel: Sel,
) -> PageResult {
    if !app.open("achievements") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let all = app.with(|s| s.achievements(&app.live()))?;
    // Filtered on the whole path, not the leaf. "Exploration" is 33
    // different categories under 33 different expansions, and matching the
    // leaf name gathered all of them into one heap: 245 categories were
    // showing as 34.
    let category = query.category.trim().to_string();
    let q = query.q.trim().to_lowercase();

    // Everything at once is 6,574 achievements and a 3.3MB page. The
    // categories are the way in, so the landing page is the index and a
    // category or a search is what fetches rows.
    let matched: Vec<_> = if category.is_empty() && q.is_empty() {
        Vec::new()
    } else {
        all.iter()
            // Either a whole path — "Tradeskill/Baking" — or just the root,
            // which takes everything under it. The root form is what the
            // breadcrumb on an achievement page points at: a reader who came
            // from Tradeskill wants Tradeskill back, not the index.
            .filter(|a| {
                category.is_empty()
                    || a.path.join("/") == category
                    || a.path.first().is_some_and(|r| *r == category)
            })
            .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q))
            .cloned()
            .collect()
    };
    let (n, offset) = page_offset(query.page, ACHIEVEMENTS_PER_PAGE as i64);
    let (n, offset) = (n as usize, offset as usize);
    let shown: Vec<_> = matched
        .iter()
        .skip(offset)
        .take(ACHIEVEMENTS_PER_PAGE)
        .cloned()
        .collect();
    let links = prose_links(&app)?;
    // What the game has stopped listing, from the patches that stopped
    // listing it. Only where the patch section is open: a withdrawal is a
    // fact about a patch, and its row links to one.
    let withdrawn = if app.open("patches") {
        app.with(|s| s.withdrawn_achievements())?
    } else {
        Vec::new()
    };
    Ok(page(
        "Achievements",
        "achievements",
        &nav,
        views::achievement_list(
            &all,
            &shown,
            matched.len(),
            n,
            ACHIEVEMENTS_PER_PAGE,
            &category,
            &query.q,
            &links,
            &withdrawn,
        ),
    ))
}

/// How many quests a page of the list shows.
pub(crate) const QUESTS_PER_PAGE: usize = 40;

#[derive(serde::Deserialize)]
pub(crate) struct QuestsQuery {
    #[serde(default)]
    pub(crate) q: String,
    #[serde(default)]
    pub(crate) page: i64,
    #[serde(default)]
    pub(crate) sort: String,
    #[serde(default)]
    pub(crate) dir: String,
    /// `?draft=1` narrows to the quests marked draft — written from a log and
    /// not yet walked. An editorial mark, so it answers to the editor gate
    /// and is ignored for everybody else rather than refused: a reader who
    /// finds the link in a bookmark gets the quest list, not a door.
    #[serde(default)]
    pub(crate) draft: i64,
}

/// Whether draft guides show: for an editor, and everywhere on a dev server,
/// the same two ways `with_gate` opens a drafted quest.
pub(crate) fn guide_drafts(app: &App, viewer: &Viewer) -> bool {
    viewer.editor() || app.store.show_unpublished
}

pub(crate) async fn quest_list(
    State(app): State<App>,
    viewer: Viewer,
    Query(query): Query<QuestsQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("quests") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    // Ungated for an editor. Everything below -- the class picker, the search,
    // the draft filter -- narrows this set, so a quest missing from it cannot
    // be found by any of them.
    let all = app.with_gate(viewer.editor(), |s| s.quests())?;
    // Only where they can be acted on. In production every quest a reader can
    // see is released, so the column would say the same thing on every row.
    let marks = if viewer.editor() {
        app.with(|s| s.all_quest_marks())?
    } else {
        Default::default()
    };

    // Every class any quest names, for the picker. Taken from the quests
    // rather than from a list of the game's classes: a class nobody has a
    // quest for is a checkbox that can only ever return nothing.
    let mut classes: Vec<String> = all
        .iter()
        .flat_map(|q| q.classes.iter().cloned())
        .chain(
            crate::guides::visible(guide_drafts(&app, &viewer))
                .flat_map(|g| g.classes.iter().cloned()),
        )
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    classes.sort();

    let picked = repeated_filters(raw.as_deref().unwrap_or("")).classes;
    let needle = query.q.trim().to_lowercase();
    let drafts_only = query.draft != 0 && viewer.editor();
    let matched: Vec<QuestView> = all
        .into_iter()
        .filter(|quest| {
            // A quest with no class is for everybody, so it survives a class
            // filter rather than being hidden by one — the Iksar unlock is
            // not a Paladin quest and is not not-a-Paladin-quest either.
            picked.is_empty()
                || quest.classes.is_empty()
                || quest.classes.iter().any(|c| picked.iter().any(|p| p == c))
        })
        .filter(|quest| {
            needle.is_empty()
                || quest.name.to_lowercase().contains(&needle)
                || quest.giver.to_lowercase().contains(&needle)
                || quest.reward.to_lowercase().contains(&needle)
        })
        .filter(|quest| !drafts_only || quest.draft)
        .collect();

    // Sorted before the page is cut, or the order would describe the page
    // rather than the list.
    //
    // The default is the title a reader sees, not the name it is stored
    // under: a quest is filed with its series in front — "Paladin — Soulfire"
    // — and the list shows "Soulfire · Paladin", so storage order put it
    // under P while the eye looked under S.
    let mut matched = matched;
    let title_of = |quest: &QuestView| {
        let n = eqldb_core::quests::split_unless_task(&quest.name, quest.task);
        (
            n.title.to_lowercase(),
            n.series.unwrap_or_default().to_lowercase(),
        )
    };
    let sort = query.sort.trim().to_string();
    let desc = query.dir.eq_ignore_ascii_case("desc");
    match sort.as_str() {
        "giver" => matched.sort_by_key(|x| (x.giver.to_lowercase(), title_of(x))),
        "zone" => matched.sort_by_key(|x| (x.zone.to_lowercase(), title_of(x))),
        "reward" => matched.sort_by_key(|x| (x.reward.to_lowercase(), title_of(x))),
        // Verified first when descending, which is the way round somebody
        // asking about it wants: "what has been checked".
        // "verified" is the column's old name, kept for links already out.
        "status" | "verified" => matched.sort_by_key(|x| (views::QuestStatus::of(x), title_of(x))),
        _ => matched.sort_by_key(title_of),
    }
    if desc {
        matched.reverse();
    }

    let (n, offset) = page_offset(query.page, QUESTS_PER_PAGE as i64);
    let (n, offset) = (n as usize, offset as usize);
    let shown: Vec<QuestView> = matched
        .iter()
        .skip(offset)
        .take(QUESTS_PER_PAGE)
        .cloned()
        .collect();

    // What the giver, zone and reward columns may link, asked about the fifty
    // quests on this page and not about the whole corpus.
    //
    // After the pagination on purpose: the three sets used to be built before
    // any of the filtering, which meant three unions over every item,
    // creature and zone on the site -- 54ms of an 80ms page -- to answer a
    // few hundred questions about one screenful. `wanted_keys` says which
    // keys those questions are, and it is held to that by a test that renders
    // the page both ways.
    // The class quest lines, on the first page and through the same class
    // and text filters. Not under the draft filter: that page is the logged
    // quests waiting for a walk-through.
    let guides: Vec<&crate::guides::Guide> = if n == 0 && !drafts_only {
        crate::guides::visible(guide_drafts(&app, &viewer))
            .filter(|g| {
                picked.is_empty() || g.classes.iter().any(|c| picked.iter().any(|p| p == c))
            })
            .filter(|g| {
                needle.is_empty()
                    || g.name.to_lowercase().contains(&needle)
                    || g.series.to_lowercase().contains(&needle)
                    || g.giver.to_lowercase().contains(&needle)
            })
            .collect()
    } else {
        Vec::new()
    };
    let guides = views::guide_list(&guides, guide_drafts(&app, &viewer));

    let wanted = views::quest_wanted_keys(&shown, views::Rendered::List);
    let item_pages = app.with(|s| s.item_pages_among(&wanted.items))?;
    let npc_pages = app.with(|s| s.npc_pages_among(&wanted.npcs))?;
    let zone_pages = app.with(|s| s.zone_pages_among(&wanted.zones))?;

    Ok(page(
        "Quests",
        "quests",
        &nav,
        views::quest_list(
            &shown,
            matched.len(),
            &picked,
            &classes,
            &query.q,
            &sort,
            desc,
            n,
            QUESTS_PER_PAGE,
            &item_pages,
            &npc_pages,
            &zone_pages,
            &marks,
            drafts_only,
            guides,
        ),
    ))
}

/// The raids, by expansion, with their encounters and loot.
///
/// A raid is stated rather than derived — nothing in a log says a creature is
/// a raid boss — and released the way recipes and quests are, so a stated
/// raid is not a published one.
pub(crate) async fn raids(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<RaidQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let picked = repeated_filters(raw.as_deref().unwrap_or("")).classes;
    let all = app.with(|s| s.raids(&picked))?;
    let expansions = app.with(|s| s.raid_expansions())?;
    let want = q.expansion.trim().to_string();
    let shown: Vec<_> = all
        .iter()
        .filter(|r| want.is_empty() || r.expansion.eq_ignore_ascii_case(&want))
        .cloned()
        .collect();
    let (all_classes, ..) = app.with(|s| s.item_filter_vocabulary())?;
    Ok(page(
        "Raids",
        "raids",
        &nav,
        views::raids(
            &shown,
            &expansions,
            &want,
            &picked,
            &all_classes,
            viewer.editor(),
            !q.all.is_empty(),
            app.open("leaderboard"),
        ),
    ))
}

/// Which servers the leaderboard may show.
///
/// The `servers` table rather than `exclude_servers` from the config, which
/// this binary has never read: the table *is* the site's list of servers, and
/// a kill recorded on one that is not in it is a kill on a box that no other
/// page acknowledges. `test` is the case that matters here — 46 kills and four
/// builds that appear nowhere else — and the leaderboard says so rather than
/// dropping them without a word.
///
/// Empty means no filter, which is what `?all=1` asks for.
pub(crate) fn shown_servers(app: &App) -> anyhow::Result<Vec<String>> {
    Ok(app
        .with(|s| s.servers())?
        .into_iter()
        .map(|s| s.server)
        .collect())
}

/// The raid leaderboard: every build against every boss at every tier.
pub(crate) async fn raid_leaderboard(
    State(app): State<App>,
    Query(q): Query<RaidQuery>,
    sel: Sel,
) -> PageResult {
    // Its own section, not `raids` and not `characters`.
    //
    // `characters` was wrong because a raid kill is published on purpose and
    // a character profile is not; sharing that gate would have tied one
    // decision to the other. `raids` was wrong for the mirror reason: the
    // raid list is ordinary reference content that may well be opened before
    // this is, and sharing a gate would mean opening the encyclopaedia also
    // published one player's kill times. Two decisions, two switches.
    //
    // Note that `/raids` itself is ungated and answers today with `raids`
    // absent from the list, so the coupling would not even have been visible
    // as a locked page -- opening `raids` would simply have made the
    // leaderboard appear.
    if !app.open("leaderboard") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let all_servers = !q.all.is_empty();
    let scope = if all_servers {
        Vec::new()
    } else {
        shown_servers(&app)?
    };
    let board = app.with(|s| s.leaderboard(&scope))?;
    let kills = app.with(|s| s.raid_kills(&scope))?;
    Ok(page(
        "Raid leaderboard",
        "raids",
        &nav,
        views::leaderboard(&board, &kills, all_servers),
    ))
}

/// One attempt at one boss.
///
/// Addressed by character, server and the moment of the kill, so the link
/// survives a rebuild of the database, which is why it is not a row number.
pub(crate) async fn raid_kill(
    State(app): State<App>,
    Path((server, name, at)): Path<(String, String, i64)>,
    sel: Sel,
) -> PageResult {
    // The same switch as the grid it is a cell of. A detail page left open
    // behind a closed list is the shape EQLDB-196 already cost once.
    if !app.open("leaderboard") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let Some(k) = app.with(|s| s.raid_kill(&server, &name, at))? else {
        return Ok(missing(&nav, "No raid kill on file at that address."));
    };
    // The cohort is scoped to the kill's own server rather than to the site's
    // list: a page reached by its address should show what it is a member of,
    // even where that address is on a server the index does not list.
    let siblings = app.with(|s| s.raid_kills_of(&k.boss_key, std::slice::from_ref(&k.server)))?;
    Ok(page(
        &format!("{} — {}", k.boss, eqldb_core::fmt::date(k.at)),
        "raids",
        &nav,
        views::raid_kill(&k, &siblings),
    ))
}

#[derive(Deserialize, Default)]
pub(crate) struct RaidQuery {
    #[serde(default)]
    pub(crate) expansion: String,
    /// `?raid=` opens the builder on one that already exists.
    #[serde(default)]
    pub(crate) raid: String,
    /// `?all=1` shows the gems and components as well.
    #[serde(default)]
    pub(crate) all: String,
}

/// Items that carry a focus effect, by slot.
///
/// A focus is the one item property that does nothing on its own -- it
/// modifies a spell you already cast -- so it is asked about differently from
/// everything else on the site. Nobody wants the best item in a slot here;
/// they want the slot that can carry `Improved Damage` at all, and the best
/// rank of it they can wear.
#[derive(serde::Deserialize)]
pub(crate) struct ClassArmorQuery {
    #[serde(default)]
    pub(crate) class: String,
}

/// The planar armour sets, by class.
pub(crate) async fn class_armor(
    State(app): State<App>,
    Query(q): Query<ClassArmorQuery>,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let class = q.class.trim().to_uppercase();
    let only = if class.is_empty() {
        None
    } else {
        Some(class.as_str())
    };
    let sets = app.with(|s| s.class_armor(only))?;
    // The denominator comes from the same place the page draws its rows from,
    // rather than being counted off one set -- a filtered page must not be
    // able to disagree with an unfiltered one about how big a whole set is.
    let slots = app
        .with(|s| s.class_armor(None))?
        .first()
        .map(|s| s.pieces.len())
        .unwrap_or(0);
    Ok(page(
        "Class Armor",
        "items",
        &nav,
        views::class_armor(&sets, &class, slots),
    ))
}

pub(crate) async fn focus_items(
    State(app): State<App>,
    Query(q): Query<FocusQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let picked = repeated_filters(raw.as_deref().unwrap_or("")).classes;
    let slot = q.slot.trim().to_string();
    let family = q.focus.trim().to_string();
    let rows = app.with(|s| s.focus_items(&slot, &picked, &family))?;
    let families = app.with(|s| s.focus_families())?;
    let (all_classes, ..) = app.with(|s| s.item_filter_vocabulary())?;
    // How many the slot filter had to leave out because nobody has read a
    // base tooltip for them. Counted whether or not a slot was named, so the
    // page can say the same thing either way.
    let unread = app
        .with(|s| s.focus_items("", &[], &family))?
        .iter()
        .filter(|f| !f.base_reading)
        .count();
    Ok(page(
        "Focus items",
        "items",
        &nav,
        views::focus_items(
            &rows,
            &families,
            &slot,
            &family,
            &picked,
            &all_classes,
            unread,
        ),
    ))
}

/// The focus effect catalogue: every effect on file, grouped by family.
pub(crate) async fn focus_catalog(State(app): State<App>, sel: Sel) -> PageResult {
    // The items lock, not the spells one. Everything on the page is derived
    // from item readings -- an effect is here because a tooltip named it --
    // and releasing spells alone must not publish the item names under it.
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let families = app.with(|s| s.focus_catalog())?;
    Ok(page(
        "Focus effects",
        "items",
        &nav,
        views::focus_catalog(&families),
    ))
}

/// One focus effect: what it does, and what carries it.
pub(crate) async fn focus_effect(
    State(app): State<App>,
    Path(slug): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let Some(p) = app.with(|s| s.focus_effect(&slug))? else {
        return Ok(missing(&nav, "No focus effect answers to that name."));
    };
    // Read the same way `/best-in-slot` reads it -- repeated `class` off the
    // raw query -- because the two pages share the control and the ranking,
    // and two ways of reading one field is how they would come apart.
    let classes = repeated_filters(raw.as_deref().unwrap_or("")).classes;
    let (all_classes, ..) = app.with(|s| s.item_filter_vocabulary())?;
    // `None` when no augment carries the effect, which is the ordinary case
    // for the twelve that sit on items directly: there is nothing to socket,
    // so there is no section rather than an empty one.
    let hosts = app.with(|s| s.focus_hosts(&p.name, &classes, HOSTS_PER_EFFECT))?;
    // The mirror of the rule the spell page applies to item data: spell data
    // on this page answers to the spells lock. Held back, the page still
    // stands on its item half -- the ranks and what carries them -- rather
    // than 404ing, because the effect does exist and the reader asked for it.
    let detail = match p.spell_id {
        Some(id) if app.open("spells") => app.with(|s| s.spell(id))?,
        _ => None,
    };
    Ok(page(
        &p.name,
        "items",
        &nav,
        views::focus_effect(&p, detail.as_ref(), hosts.as_ref(), &classes, &all_classes),
    ))
}

/// The Clickies page.
///
/// Gated on `items`, like every other way into the items section: each row is
/// a link to an item page, so with items held back this is a list of links to
/// 404s. Same gate `/focus` and `/best-in-slot` answer to.
pub(crate) async fn click_items(
    State(app): State<App>,
    Query(q): Query<ClickQuery>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("items") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let picked = repeated_filters(raw.as_deref().unwrap_or("")).classes;
    let spell = q.click.trim().to_string();
    let equip = q.equip.trim().to_string();
    let rows = app.with(|s| s.click_items(&spell, &equip, &picked))?;
    let effects = app.with(|s| s.click_effects())?;
    let granted = app.with(|s| s.granted_clicks())?;
    let (all_classes, ..) = app.with(|s| s.item_filter_vocabulary())?;
    Ok(page(
        "Clickies",
        "items",
        &nav,
        views::click_items(
            &rows,
            &granted,
            &effects,
            &spell,
            &equip,
            &picked,
            &all_classes,
        ),
    ))
}

#[derive(Deserialize, Default)]
pub(crate) struct ClickQuery {
    /// The effect to narrow to. Named `click` rather than `spell` so the
    /// query string reads as the page does.
    #[serde(default)]
    pub(crate) click: String,
    #[serde(default)]
    pub(crate) equip: String,
}

#[derive(Deserialize, Default)]
pub(crate) struct FocusQuery {
    #[serde(default)]
    pub(crate) slot: String,
    #[serde(default)]
    pub(crate) focus: String,
}

pub(crate) async fn quest(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    sel: Sel,
) -> PageResult {
    // A slug addresses this page; a name still does too, so a link
    // written by hand keeps working.
    let name = views::from_slug("quest", &name).unwrap_or(name);
    if !app.open("quests") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    // As above: an editor may open what an editor may see. Without this the
    // draft list is 24 links to a 404.
    match app.with_gate(viewer.editor(), |s| s.quest(&name))? {
        Some(mut q) => {
            // Naming an achievement is achievement data on a quest page, so it
            // answers to the achievements lock and not the quests one.
            if !app.open("achievements") {
                q.achievement.clear();
            }
            // What the giver takes, so the page can say which of two
            // acceptable items is worth carrying back.
            let turnins = app.with(|s| s.turnins_for_npc(&q.giver))?;
            let title = eqldb_core::quests::split_unless_task(&q.name, q.task).title;
            // What the walkthrough's prose is allowed to link. Only names
            // with a page, so a step naming a god reaches it and a step
            // naming nothing stays plain text -- and only the names this one
            // quest actually contains, rather than every key on the site.
            let wanted = views::quest_wanted_keys(std::slice::from_ref(&q), views::Rendered::Page);
            let item_pages = app.with(|s| s.item_pages_among(&wanted.items))?;
            let npc_pages = app.with(|s| s.npc_pages_among(&wanted.npcs))?;
            let zone_pages = app.with(|s| s.zone_pages_among(&wanted.zones))?;
            // Only asked for on a server that may act on the answer. A
            // production run does not pay for a query whose result it would
            // throw away, and cannot render controls it never fetched.
            let marks = if viewer.editor() {
                app.with(|s| s.quest_marks(&q.name))?
            } else {
                None
            };
            // The zone's map, with the giver on it. Only the giver: a quest
            // page showing every merchant in the Oasis answers a question
            // nobody asked, and the walkthrough's first instruction is to
            // find one person.
            //
            // Both halves are ordinarily absent — most zones have no map
            // installed and most givers have never been walked to — so this
            // is None far more often than not, and the page simply has no
            // map section.
            let zone_page = if q.zone.is_empty() {
                None
            } else {
                app.with(|s| s.zone(&q.zone))?
            };
            let svg = zone_page
                .as_ref()
                .and_then(|z| z.zone_short.as_deref())
                .and_then(|s| zone_map_svg(&app, s));
            let here: Vec<_> = zone_page
                .as_ref()
                .map(|z| {
                    z.markers
                        .iter()
                        .filter(|m| m.name.eq_ignore_ascii_case(&q.giver))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let map = svg.as_deref().map(|s| (s, here.as_slice()));
            let preview = views::Preview {
                title: title.clone(),
                description: views::quest_preview(&q),
                image: String::new(),
            };
            Ok(page_previewed(
                &title,
                "quests",
                &nav,
                Some(&preview),
                views::quest(
                    &views::Csrf(viewer.csrf.as_deref()),
                    &q,
                    &turnins,
                    &item_pages,
                    &npc_pages,
                    &zone_pages,
                    map,
                    marks.as_ref(),
                ),
            ))
        }
        // Not a quest anybody logged: perhaps a researched guide by that
        // name, which is a file compiled in rather than a row (see guides.rs).
        None => match crate::guides::find(&name, guide_drafts(&app, &viewer)) {
            Some(g) => {
                let wanted = views::guide_wanted_keys(g);
                let item_pages = app.with(|s| s.item_pages_among(&wanted.items))?;
                let npc_pages = app.with(|s| s.npc_pages_among(&wanted.npcs))?;
                let zone_pages = app.with(|s| s.zone_pages_among(&wanted.zones))?;
                let preview = views::Preview {
                    title: g.name.clone(),
                    description: format!(
                        "{} · {} steps{}",
                        g.series,
                        g.steps(),
                        if g.story.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", g.story.split(". ").next().unwrap_or(""))
                        }
                    ),
                    image: String::new(),
                };
                Ok(page_previewed(
                    &g.name,
                    "quests",
                    &nav,
                    Some(&preview),
                    views::guide(
                        g,
                        guide_drafts(&app, &viewer),
                        &item_pages,
                        &npc_pages,
                        &zone_pages,
                    ),
                ))
            }
            None => Ok(missing(&nav, &format!("No quest called “{name}”."))),
        },
    }
}

pub(crate) async fn recipe(State(app): State<App>, Path(id): Path<String>, sel: Sel) -> PageResult {
    // The section first, as /tradeskill and /api/recipes check it: a recipe
    // by id was still served with tradeskills closed (EQLDB-323).
    if !app.open("tradeskills") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    match app.with(|s| s.recipe(&id))? {
        Some(r) => {
            let cites = app.with(|s| s.books_teaching(&r.product))?;
            Ok(page(
                &r.product,
                "tradeskills",
                &nav,
                views::recipe(&r, &cites),
            ))
        }
        None => Ok(missing(&nav, &format!("No recipe with id {id}."))),
    }
}
