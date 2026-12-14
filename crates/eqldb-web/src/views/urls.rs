//! Slugs and URLs: how a name becomes a link, and a link becomes a name again.
//! Moved out of views.rs by EQLDB-204.

use super::*;

pub fn enc(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

/// Slug to the key it addresses, for every kind of page that has one.
///
/// Filled once at startup, for the same reason `ZONE_SHORTNAMES` below is:
/// the set only changes when a bundle is ingested, and `eqldb-ingest` is a
/// separate binary, so there is nothing this process could invalidate.
///
/// Derived rather than stored. A `slug` column would be a second copy of
/// something the name already determines, and this project has spent enough
/// time on copies that drift from what they were derived from — a table is
/// only worth it if the derivation is expensive, and 3,843 keys is not.
/// # Why a lock rather than a `OnceLock`
///
/// It was a `OnceLock`, set once before serving, and that was right while a
/// reading only reached `game` through `--promote-content` --- a job run by
/// hand beside a deploy, and a deploy restarts the process, so the index was
/// rebuilt by the restart that was going to happen anyway.
///
/// `Accepting a reading puts it on the page, not in a queue` ended that. The
/// accept button lays the reading down in `game` there and then, in this
/// process, and a `OnceLock` cannot be told. So the item existed, its own
/// page answered, and every mention of it anywhere on the site rendered as
/// plain text --- because [`is_page`] asks this index and the index had never
/// heard of it. Found on production within minutes of 0.18.0 by somebody
/// reading the front page: "recently added items without links".
///
/// Read on every link rendered and written when a reading is accepted, so
/// `RwLock` rather than a mutex.
pub(crate) static SLUGS: std::sync::RwLock<
    Option<std::collections::HashMap<(&'static str, String), String>>,
> = std::sync::RwLock::new(None);

/// Teach the router the slugs.
///
/// Called before serving, and again whenever a page is added to a running
/// site. It replaces the index rather than adding to it: the caller hands
/// over what the store holds now, which is the whole answer, and a merge
/// would leave a withdrawn page linkable.
pub fn learn_slugs(keys: Vec<(&'static str, String)>) {
    let built = slug_index(keys);
    // A poisoned lock still holds a usable index, and a panic in a request
    // handler is not a reason to stop linking. Same reasoning on every read
    // below.
    match SLUGS.write() {
        Ok(mut g) => *g = Some(built),
        Err(p) => *p.into_inner() = Some(built),
    }
}

/// The index [`learn_slugs`] installs, built without installing it, so a
/// test can look at it without changing what every other test links.
pub(crate) fn slug_index(
    keys: Vec<(&'static str, String)>,
) -> std::collections::HashMap<(&'static str, String), String> {
    // The quest guides are compiled in rather than stored, so the store's
    // keys never name them, and without this every link to one was the
    // encoded name: `/quest/Fiery%20Defender`.
    let guides = crate::guides::all()
        .iter()
        .map(|g| ("quest", g.name.clone()));
    keys.into_iter()
        .chain(guides)
        .map(|(kind, key)| ((kind, eqldb_core::slug(&key)), key))
        .collect()
}

/// Ask the slug index a question, with an empty index if it has not been
/// filled or the lock is poisoned.
///
/// `None` and "filled but does not hold it" are deliberately the same answer
/// to every caller: no link rather than a wrong one. Unit tests never call
/// `learn_slugs`, so they all take the first branch.
pub(crate) fn with_slugs<T>(
    f: impl FnOnce(&std::collections::HashMap<(&'static str, String), String>) -> Option<T>,
) -> Option<T> {
    let guard = match SLUGS.read() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    f(guard.as_ref()?)
}

/// What a path segment addresses, if it addresses anything.
///
/// Returns the key, which every page function then treats exactly as it
/// treats a name: `key()` and `base_key()` are idempotent over their own
/// output, so nothing downstream has to know a slug was involved.
///
/// `None` where the segment is not a slug this kind knows, and the caller
/// falls back to using it as a name. That fallback is what keeps a link
/// somebody wrote down by hand working, and what let this change land one
/// page at a time rather than all at once.
pub fn from_slug(kind: &'static str, segment: &str) -> Option<String> {
    // Slugged on the way in, because the index is keyed on `slug` output and
    // `slug` lower-cases. Comparing the raw segment made the published form
    // of an address the case-sensitive one: `/npc/orc_centurion` answered and
    // `/npc/Orc_Centurion` did not, while `/npc/Orc%20Centurion` did — the
    // encoded name falls through to `creature_key`, which folds case, and the
    // slug had nothing to fold it.
    //
    // So the form this site puts in every link was the one that broke when
    // somebody capitalised it, and the legacy form was fine. Slugging here
    // costs nothing: `slug` is idempotent over its own output, so a segment
    // that is already one is unchanged.
    with_slugs(|m| m.get(&(kind, eqldb_core::slug(segment))).cloned())
}

/// Whether a name has a page of this kind, as far as the slug index knows.
///
/// The index is filled once at startup from the keys the store holds, so this
/// answers "is there something at that address" without a query. Used where a
/// link is optional -- prose that names a creature should link where the
/// creature has a page and stay plain where it does not, because a dead link
/// in a sentence is worse than no link at all.
///
/// Answers false before `learn_slugs` has run, which is every unit test. That
/// is the safe direction: no link rather than a wrong one.
pub(super) fn is_page(kind: &'static str, name: &str) -> bool {
    let s = eqldb_core::slug(name);
    !s.is_empty() && with_slugs(|m| m.contains_key(&(kind, s)).then_some(())).is_some()
}

/// The address for a page of `kind` named `name`.
///
/// Falls back to the encoded name when the slug index has not been filled —
/// which is every unit test, none of which call `learn_slugs`.
pub(crate) fn url(kind: &'static str, prefix: &str, name: &str) -> String {
    let s = eqldb_core::slug(name);
    if !s.is_empty() && with_slugs(|m| m.contains_key(&(kind, s.clone())).then_some(())).is_some() {
        return format!("{prefix}/{s}");
    }
    format!("{prefix}/{}", enc(name))
}

pub fn item_url(name: &str) -> String {
    // The grade is not part of an item's address: `Fangol` and `Fangol +10`
    // are one page, and `base_key` is what says so.
    url("item", "/item", &eqldb_core::store::base_key(name))
}

/// A creature at its address inside one zone.
///
/// `/npc/{zone}/{creature}`. Used by every link that knows where it means —
/// a zone's own creature list, an item's drop rows, a faction row — so the
/// reader lands on the creature they were reading about rather than on a
/// page pooling it with a same-named creature three continents away.
pub fn npc_in_zone_url(zone: &str, name: &str) -> String {
    let z = eqldb_core::slug(&key(zone));
    let n = eqldb_core::slug(&eqldb_core::store::creature_key(name));
    if z.is_empty() || n.is_empty() {
        return npc_url(name);
    }
    format!("/npc/{z}/{n}")
}

/// The same, as a link, gated like every other creature link.
pub fn npc_in_zone_link(zone: &str, name: &str) -> Markup {
    let folded = eqldb_core::store::creature_key(name);
    if !is_page("npc", &folded) && !is_page("npc", name) {
        return html! { (name) };
    }
    section_link("zones", npc_in_zone_url(zone, name), name)
}

pub fn npc_url(name: &str) -> String {
    // The client writes "An undead knight" and the bestiary holds "undead
    // knight", because the parser strips the article when it records a
    // consider. So the article-less form is tried first — but only if it is
    // actually a page, since the stored keys are not consistent about this
    // and most creatures keep their "a ". Falling through to the name is
    // what keeps `a guard captain` working.
    let folded = eqldb_core::store::creature_key(name);
    let s = eqldb_core::slug(&folded);
    if !s.is_empty() && with_slugs(|m| m.contains_key(&("npc", s.clone())).then_some(())).is_some()
    {
        return format!("/npc/{s}");
    }
    url("npc", "/npc", name)
}

/// Display name to the client's own shortname, for the zones that have one.
///
/// Filled once at startup. The pairs are learned from logs and only change
/// when a bundle is ingested, which this process does not do — eqldb-ingest is
/// a separate binary — so there is nothing to invalidate.
pub(crate) static ZONE_SHORTNAMES: std::sync::OnceLock<std::collections::HashMap<String, String>> =
    std::sync::OnceLock::new();

/// Teach the URL builder the shortnames. Called once, before serving.
pub fn learn_zone_shortnames(rows: Vec<(String, String)>) {
    let _ = ZONE_SHORTNAMES.set(
        rows.into_iter()
            .map(|(zone, short)| (zone.to_lowercase(), short))
            .collect(),
    );
}

/// A zone's URL, by shortname where one is known.
///
/// `/zone/gukbottom` rather than `/zone/The%20Ruins%20of%20Old%20Guk`. The
/// shortname is what the client calls the zone and what its map file is named,
/// and it survives being pasted into a chat window, which the encoded form
/// does not.
///
/// Falls back to the display name, because shortnames are learned from logs
/// and most zones have none. Both forms resolve, so an old link still works
/// and a page whose shortname is learned later simply starts linking better.
pub fn zone_url(name: &str) -> String {
    if let Some(map) = ZONE_SHORTNAMES.get() {
        if let Some(short) = map.get(&name.to_lowercase()) {
            return format!("/zone/{}", enc(short));
        }
    }
    url("zone", "/zone", name)
}

/// A tradeskill's URL.
///
/// `/tradeskill/`, not `/skill/`. The two kinds of skill in this game share a
/// word and nothing else — Smithing is a recipe list, Kick is a combat skill —
/// and the short name is left for the second, which has 54 pages waiting and
/// is what a reader means by "skill".
pub fn tradeskill_url(name: &str) -> String {
    url("tradeskill", "/tradeskill", name)
}

pub fn quest_url(name: &str) -> String {
    url("quest", "/quest", name)
}

pub fn achievement_url(name: &str) -> String {
    url("achievement", "/achievement", name)
}

pub fn faction_url(name: &str) -> String {
    url("faction", "/faction", name)
}

pub fn expansion_url(name: &str) -> String {
    url("expansion", "/expansion", name)
}

pub fn aa_url(name: &str) -> String {
    url("aa", "/aa", name)
}

/// The pieces of a subtitle, joined with the site's separator.
///
/// Every one of these used to open with the game's name, so each piece could
/// carry `" · "` in front of it and be sure something preceded it. Dropping
/// the name left the first piece leading with a separator — and putting the
/// separator on the *last* piece instead only moves the problem. Which piece
/// is first depends on which conditions hold, so it has to be decided after
/// they are, which is what this does.
pub(crate) fn dotted(parts: Vec<Markup>) -> Markup {
    html! {
        @for (i, part) in parts.iter().enumerate() {
            @if i > 0 { " · " }
            (part)
        }
    }
}

/// Nothing to show, said in words rather than as an empty table.
pub(crate) fn empty(what: &str) -> Markup {
    html! { p.empty { (what) } }
}

/// An item's grade, with the ungraded base named rather than shown as "+0" —
/// the game does not write "+0", and neither should the page.
pub(crate) fn grade(tier: u8) -> String {
    if tier == 0 {
        "base".to_string()
    } else {
        format!("+{tier}")
    }
}
