//! Spells, reincarnation and artes: the spell list and pages, and the AA-backed pages
//! beside them.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// How many spells fit on one page of the list.
pub(crate) const SPELLS_PER_PAGE: i64 = 60;

/// The highest level a character reaches. Above this the spell file's level
/// column holds sentinels rather than levels, so a filter offering 254 would
/// be offering a number nobody is.
/// The expansions EverQuest Legends runs today, which is the base game.
///
/// Spelled as the client's own expansion column spells it. A default, not a
/// constant of the game: see [`App::live_expansions`].
pub(crate) const DEFAULT_EXPANSIONS: &str = "EverQuest";

/// The level EverQuest Legends caps characters at today.
///
/// A default, not a constant of the game: see [`App::level_cap`].
pub(crate) const DEFAULT_LEVEL_CAP: i64 = 50;

/// The highest number the level box accepts.
///
/// Not the level cap — that is [`App::level_cap`] and it moves. This is the
/// bound on what the spell file can meaningfully be asked about: 250 and up
/// are the sentinels that mean "no class reaches this", so 249 is the last
/// value that names a level at all. Typing 300 is a typo, and a typo is
/// dropped rather than answered with nothing.
///
/// It read 130 until the split, which was classic EverQuest's cap and never
/// this game's.
pub(crate) const HIGHEST_REAL_LEVEL: i64 = 249;

#[derive(Deserialize, Default)]
pub(crate) struct SpellQuery {
    #[serde(default)]
    pub(crate) q: String,
    // `class` is deliberately absent from this struct. It repeats — a
    // character is up to three classes — and serde_urlencoded keeps one
    // value per key, so declaring it here does not merely drop the extras:
    // the repeated key is a duplicate field and the whole request is a 400.
    // It is read off the raw query instead; see `repeated`.
    /// Present when the reader has asked to see the forty thousand rows no
    /// player class can cast.
    #[serde(default)]
    pub(crate) all: String,
    /// Present when the reader wants only the spells the game hands over.
    #[serde(default)]
    pub(crate) granted: String,
    #[serde(default)]
    pub(crate) sort: String,
    #[serde(default)]
    pub(crate) page: i64,
    /// A level to compare against, 1..130. Empty means no level filter.
    #[serde(default)]
    pub(crate) level: String,
    /// "up" for that level and above, anything else for that level and below.
    #[serde(default)]
    pub(crate) dir: String,
}

/// Every value a repeated query key carries.
///
/// `Query<T>` goes through serde_urlencoded, which reads a key once and has
/// nowhere to put the rest: `class=Cleric&class=Druid` arrives as one class
/// and the second is dropped without a word. A `<select multiple>` submits
/// exactly that shape, and dropping two thirds of a three-class character's
/// filter would look like the site simply not having their spells.
///
/// So this one key is read off the raw string. `urlencoding` is already here
/// for building URLs, and `+` is decoded as a space because that is what a
/// form submits for one.
pub(crate) fn repeated(raw: Option<&str>, want: &str) -> Vec<String> {
    let Some(raw) = raw else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for (k, v) in raw.split('&').filter_map(|p| p.split_once('=')) {
        if k != want {
            continue;
        }
        let spaced = v.replace('+', " ");
        let Ok(decoded) = urlencoding::decode(&spaced) else {
            continue;
        };
        let value = decoded.trim().to_string();
        // Deduplicated, and bounded by the number of classes that exist. A
        // hand-written URL naming the same class eight times is a longer query
        // for the same answer, not a different one.
        if !value.is_empty() && !out.contains(&value) && out.len() < views::CLASSES.len() {
            out.push(value);
        }
    }
    out
}

pub(crate) async fn spell_list(
    State(app): State<App>,
    Query(q): Query<SpellQuery>,
    RawQuery(raw): RawQuery,
    sel: Sel,
) -> PageResult {
    if !app.open("spells") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let (n, offset) = page_offset(q.page, SPELLS_PER_PAGE);
    let castable = q.all.is_empty();
    // "The game gives me these" -- the list a reader wants after a change of
    // invocation hands them a pile of spells at once.
    let granted_only = !q.granted.is_empty();
    // A character here can be three classes at once, and what they can cast
    // is the union of the three rather than anything narrower.
    let classes = repeated(raw.as_deref(), "class");
    let picked: Vec<&str> = classes.iter().map(String::as_str).collect();
    let sort = eqldb_core::store::SpellSort::parse(&q.sort);
    // A level outside what a character can be is not a filter, it is a typo,
    // and is dropped rather than returning nothing.
    let level = q
        .level
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|v| (1..=HIGHEST_REAL_LEVEL).contains(v))
        .map(|v| (v, q.dir == "up"));
    let (rows, total) = app.with(|s| {
        s.spells(
            &q.q,
            &picked,
            castable,
            granted_only,
            sort,
            &app.live(),
            level,
            // Always. There is no way to ask for the spells above the cap:
            // nothing establishes that any of them will exist on this server,
            // and a browse control offering them would publish that guess.
            Some(app.level_cap),
            SPELLS_PER_PAGE as usize,
            offset as usize,
        )
    })?;
    // The names of the spells these descriptions point at, for the whole page
    // in one query.
    //
    // A sentence can quote another spell by name — "a chance to trigger
    // *46243%N on striking" — and without the lookup the token is printed
    // raw. The page had them and the list did not, so one spell read two ways
    // depending on where you met it. `spell_refs` takes a batch precisely so
    // this costs one query rather than fifty.
    let refs = {
        let pairs: Vec<(&str, &[eqldb_core::spells::Effect])> = rows
            .iter()
            .map(|r| (r.description.as_str(), r.effects.as_slice()))
            .collect();
        let recourses: Vec<i64> = rows.iter().map(|r| r.recourse).collect();
        app.with(|s| s.spell_refs(&pairs, &recourses))?
    };
    // What the cap leaves out, so the page can say so rather than looking
    // like a database with 1,448 spells in it.
    // One query for the page, like the description references above.
    let granted = {
        let ids: Vec<u32> = rows.iter().map(|r| r.id).collect();
        app.with(|s| s.granted_among(&ids))?
    };
    Ok(page(
        "Spells",
        "spells",
        &nav,
        views::spell_list(
            &q.q,
            &picked,
            castable,
            sort,
            n,
            SPELLS_PER_PAGE,
            &rows,
            total,
            &q.level,
            &q.dir,
            &refs,
            &granted,
            granted_only,
        ),
    ))
}

pub(crate) async fn spell(State(app): State<App>, Path(id): Path<String>, sel: Sel) -> PageResult {
    if !app.open("spells") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let Ok(id) = id.parse::<u32>() else {
        return Ok(missing(&nav, "A spell is named by its number."));
    };
    match app.with(|s| s.spell(id))? {
        Some(mut p) => {
            // "Items with this effect" is item data on a spell page, so it
            // answers to the items lock and not the spells one. Releasing
            // spells alone would otherwise publish item names — most of what
            // an item page shows — each linking to a 404.
            if !app.open("items") {
                p.on_items.clear();
                p.on_items_total = 0;
            }
            let granted = app.with(|s| s.spell_grant(id))?;
            // Only where patches are released. A spell page showing what a
            // patch did is patch data on a spell page, and a section held
            // back has to be held back everywhere it surfaces — the same
            // reason /skills stopped linking /tradeskills unconditionally.
            let history = if app.open("patches") {
                app.with(|s| s.spell_history(p.id as i64))?
            } else {
                Vec::new()
            };
            let model = spell_model_url(&app, p.id);
            Ok(page(
                &p.name,
                "spells",
                &nav,
                views::spell(&p, &granted, &history, model.as_deref()),
            ))
        }
        None => Ok(missing(&nav, &format!("No spell {id} here."))),
    }
}

/// `assets/reincarnation.json`, written by `tools/import-reincarnation.py`.
#[derive(Deserialize)]
pub(crate) struct Reincarnation {
    pub(crate) classes: Vec<views::ReincarnationClass>,
    /// The AAs titled `Reincarnation: <name>` that are no class's or race's:
    /// Completionist.
    #[serde(default)]
    pub(crate) others: Vec<views::ReincarnationClass>,
    pub(crate) races: Vec<views::ReincarnationRace>,
    #[serde(default)]
    pub(crate) requires: Option<views::ReincarnationRequirement>,
    /// The patches whose page links here. Nothing else does.
    #[serde(default)]
    pub(crate) shown_on: Vec<String>,
}

impl Reincarnation {
    /// Give each row the figures the AA window showed for it, by the title
    /// the window lists it under. Returns how many rows found theirs.
    pub(crate) fn attach_ranks(
        &mut self,
        ranks: &std::collections::HashMap<String, views::RankValues>,
    ) -> usize {
        let mut found = 0;
        let mut take = |title: String| {
            let v = ranks.get(&title).cloned();
            found += usize::from(v.is_some());
            v
        };
        for c in self.classes.iter_mut() {
            c.ranks = take(format!("Class Reincarnation: {}", c.class));
        }
        for c in self.others.iter_mut() {
            c.ranks = take(format!("Reincarnation: {}", c.class));
        }
        for x in self.races.iter_mut() {
            x.ranks = take(format!("Race Reincarnation: {}", x.race));
        }
        found
    }
}

/// What the AA window showed for each Reincarnation AA, from
/// `assets/reincarnation-ranks.json`, keyed by the window's title
/// (`Class Reincarnation: Bard`, `Race Reincarnation: Iksar`,
/// `Reincarnation: Class Completionist`).
///
/// Its own file because it is transcribed: `reincarnation.json` is what the
/// client says and is rewritten by its importer. Missing or unreadable is no
/// figures, and the page draws X, Y and Z as before.
pub(crate) fn reincarnation_ranks(
    assets: &std::path::Path,
) -> std::collections::HashMap<String, views::RankValues> {
    #[derive(Deserialize)]
    struct File {
        aas: std::collections::HashMap<String, views::RankValues>,
    }
    std::fs::read_to_string(assets.join("reincarnation-ranks.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<File>(&t).ok())
        .map(|f| f.aas)
        .unwrap_or_default()
}

/// Which spell-sheet icon each ability shows, from `assets/ability-icons.json`.
///
/// Read per request, like `reincarnation.json`: 39 entries, and a file the
/// deploy replaces without a restart. A missing or unreadable file is no
/// icons rather than an error -- the page is still right without them.
pub(crate) fn ability_icons(assets: &std::path::Path) -> std::collections::HashMap<String, u32> {
    #[derive(Deserialize)]
    struct File {
        abilities: std::collections::HashMap<String, Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        icon: u32,
    }
    std::fs::read_to_string(assets.join("ability-icons.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<File>(&t).ok())
        .map(|f| f.abilities.into_iter().map(|(k, e)| (k, e.icon)).collect())
        .unwrap_or_default()
}

/// The file's key for an ability: `Over Channel` is `over_channel`. The
/// matcher names its crops this way, and the file keeps the crop's name.
pub(crate) fn ability_icon_key(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// How many AAs /reincarnation lists: every class's, the others', every
/// race's. 0 without the file.
pub(crate) fn reincarnation_aas(app: &App) -> i64 {
    std::fs::read_to_string(app.assets.join("reincarnation.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Reincarnation>(&t).ok())
        .map_or(0, |r| {
            (r.classes.len() + r.others.len() + r.races.len()) as i64
        })
}

/// Whether patch `label`'s page links to /reincarnation: listed in the
/// file's `shown_on`, and spells released.
pub(crate) fn reincarnation_on(app: &App, label: &str) -> bool {
    app.open("spells")
        && std::fs::read_to_string(app.assets.join("reincarnation.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Reincarnation>(&t).ok())
            .is_some_and(|r| r.shown_on.iter().any(|l| l == label))
}

/// `assets/artes.json`, written by `tools/import-artes.py`.
#[derive(Deserialize)]
pub(crate) struct Artes {
    pub(crate) entries: Vec<views::Arte>,
    #[serde(default)]
    pub(crate) rules: std::collections::BTreeMap<String, Vec<views::ArteRule>>,
    /// The patches whose page links here. Nothing else does.
    #[serde(default)]
    pub(crate) shown_on: Vec<String>,
}

pub(crate) fn load_artes(app: &App) -> Option<Artes> {
    std::fs::read_to_string(app.assets.join("artes.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// Whether patch `label`'s page links to /artes. Under the spells lock with
/// /reincarnation: both are class abilities the client half describes.
pub(crate) fn artes_on(app: &App, label: &str) -> bool {
    app.open("spells") && load_artes(app).is_some_and(|a| a.shown_on.iter().any(|l| l == label))
}

/// Every stance, invocation and arte the client names.
pub(crate) async fn artes(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("spells") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let Some(a) = load_artes(&app) else {
        return Ok(missing(
            &nav,
            "No table of stances, invocations and artes here.",
        ));
    };
    Ok(page(
        "Stances, invocations and artes",
        "spells",
        &nav,
        views::artes(&a.entries, &a.rules),
    ))
}

/// The Class and Race Reincarnation AAs, each class's ability joined to its
/// spell for its target, range and duration.
///
/// Under the spells lock: every row but the races is a spell.
pub(crate) async fn reincarnation(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("spells") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let text = std::fs::read_to_string(app.assets.join("reincarnation.json")).ok();
    let Some(mut r) = text.and_then(|t| serde_json::from_str::<Reincarnation>(&t).ok()) else {
        return Ok(missing(&nav, "No Reincarnation table here."));
    };
    r.attach_ranks(&reincarnation_ranks(&app.assets));
    for c in r.classes.iter_mut().chain(r.others.iter_mut()) {
        if let Some(id) = c.spell {
            c.page = app.with(|s| s.spell(id))?;
        }
    }
    Ok(page(
        "Reincarnation",
        "spells",
        &nav,
        views::reincarnation(&r.classes, &r.others, &r.races, r.requires.as_ref()),
    ))
}
