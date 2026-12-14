//! Links to every kind of page, and the gate that decides whether a link is offered.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// The class order the game itself uses, for a stable filter list.
/// How many classes a character can be at once, and so how many pickers
/// the filter offers. Three, in EverQuest Legends.
pub const CLASS_SLOTS: usize = 3;

pub const CLASSES: &[&str] = &[
    "Warrior",
    "Cleric",
    "Paladin",
    "Ranger",
    "Shadowknight",
    "Druid",
    "Monk",
    "Bard",
    "Rogue",
    "Shaman",
    "Necromancer",
    "Wizard",
    "Magician",
    "Enchanter",
    "Beastlord",
    "Berserker",
];

/// An item's icon, as a window onto the sheet it lives in.
///
/// The same trick the spell icons use — the sheet is served whole and slid
/// behind a 40×40 hole — so a page of fifty items pulls a handful of images
/// rather than fifty. Nothing is rendered for an item the catalogue has no
/// icon for, which is most of them until somebody meets the item.
pub(crate) fn item_icon(icon: i64) -> Markup {
    let Some(slot) = u32::try_from(icon).ok().and_then(items::IconSlot::of) else {
        return html! {};
    };
    let (x, y) = slot.offset();
    html! {
        span.icon
            style=(format!(
                "background-image:url(/static/items/{:03}.png);\
                 background-position:{}px {}px",
                slot.sheet, x, y))
            title=(format!("icon {icon}")) {}
    }
}

/// The trail back out of an editing page.
///
/// # Why the site needs one here and nowhere else
///
/// Every other page on eqldb is reached from the nav bar, which is always on
/// screen and always says where you are. The editing pages are not in it ---
/// deliberately, since almost nobody who visits can open them --- so once you
/// are three deep in `/admin/reviews/{id}` the only way back was the browser
/// button. `review_one` had grown its own hand-written `← Item review` link
/// for exactly this reason, and it was the only page that had.
///
/// `Editing` is always the first crumb and always links to `/admin`. Each
/// entry after it is `(label, href)`, and an entry with an empty `href` is
/// drawn as plain text --- which is what the page you are on should be, so
/// the trail does not offer a link to itself.
///
/// The separator is `/` rather than `›` or `»`: these are paths, the crumbs
/// are the segments, and the character the URL already uses is the one that
/// needs no explaining.
pub fn crumbs(trail: &[(&str, &str)]) -> Markup {
    html! {
        nav.crumbs aria-label="Breadcrumb" {
            a href="/admin" { "Editing" }
            @for (label, href) in trail {
                span.sep aria-hidden="true" { "/" }
                @if href.is_empty() {
                    span.here aria-current="page" { (label) }
                } @else {
                    a href=(href) { (label) }
                }
            }
        }
    }
}

pub(crate) fn spell_url(id: u32) -> String {
    format!("/spell/{id}")
}

/// A spell in the same card the item pages use.
///
/// Deliberately the same idiom as `item_facts_block`: gold name, dim
/// qualifiers, a rule, then a label/value grid. A reader who has learned to
/// read one should not have to learn the other, and the two are the same kind
/// of object — the game's own description of a thing, quoted rather than
/// summarised.
///
/// Where it differs from an item's card is what it refuses to do. An item
/// tooltip is a transcription somebody typed off a screenshot; this is read
/// straight out of the client's own file, so there is no "as read at" line
/// and no observer to attribute it to.
/// Every server the game has, the way its own select screen lists them.
///
/// Population is not here. The client shows Low/Med/High and it is true for
/// about a minute; a figure that goes stale between the page being written
/// and being read is worse than no figure.
///
/// Two ruleset columns, because they are two different questions. The client
/// names the *progression* rules — Standard, Randomized Loot, PvP — and says
/// nothing about trade or loot tables. What this site pools evidence by is
/// whether the loot tables are shuffled, which cuts across those labels:
/// Frostreaver reads "Players' Choice Progression" and its players voted
/// randomized loot in, so its drops belong with Mischief's and Teek's.
/// The expansions, in release order.
pub fn skill_url(name: &str) -> String {
    url("skill", "/skill", name)
}

/// Which sections are released, for the pages that mention one in passing.
///
/// A weapon's tooltip says `Skill: 2H Slashing` and a spell's card says
/// `Alteration`, and both should link to the skill — but items can be open
/// while skills is shut, and a link to a held-back section is a link to a
/// 404. The page rendering it has no view of the release config, so it is
/// learned once at startup, the same way the zone shortnames are.
pub(crate) static OPEN_SECTIONS: std::sync::OnceLock<std::collections::HashSet<String>> =
    std::sync::OnceLock::new();

/// Tell the views which sections answer. Called once, before serving.
pub fn learn_open_sections(open: Vec<String>) {
    let _ = OPEN_SECTIONS.set(open.into_iter().collect());
}

pub(crate) fn section_open(name: &str) -> bool {
    // Nothing learned means nothing is gated — the default build releases
    // everything, and a test rendering a page in isolation should link.
    OPEN_SECTIONS.get().is_none_or(|open| open.contains(name))
}

/// A name that links only while the section behind it answers.
///
/// The site is released a section at a time, so any page can end up naming
/// something whose page is still held back. Linking anyway is how an
/// unfinished section damages a finished one: releasing spells alone put 41
/// dead links on the site, and opening items and zones adds 32 more into
/// factions and quests. A held-back section is invisible by design, so
/// nothing reports it — the way to find out is to click a link on the live
/// site.
///
/// The name is still printed either way. Knowing that `Spell: Superior
/// Healing` scribes a spell, or that a ghoul is on `Frogloks of Guk`, is
/// worth having without somewhere to click.
///
/// Every cross-section link on a page should go through one of the wrappers
/// below rather than building an `a href` directly. `tools/check-released-links.py`
/// is what catches the ones that do not.
pub(crate) fn section_link(section: &str, url: String, name: &str) -> Markup {
    html! {
        @if section_open(section) {
            a href=(url) { (name) }
        } @else {
            (name)
        }
    }
}

pub(crate) fn skill_link(name: &str) -> Markup {
    section_link("skills", skill_url(name), name)
}

/// An item's name, linked where the item has a page.
///
/// The section being open is not enough, for the reason [`faction_link`]
/// gives: [`url`] falls back to the percent-encoded name when the slug index
/// has no entry, and that fallback is a 404 whenever the page genuinely does
/// not exist rather than merely being addressed another way.
///
/// A name can reach a page here without the item having one. `recipes` holds
/// what a combine *makes*, and the site's items are what somebody has seen —
/// a tooltip, a drop, a merchant's price. Nobody has photographed
/// `Distillate of Celestial Healing I`; the Alchemy recipe that makes it is
/// the only evidence it exists at all. So `/search?q=heal` offered eleven
/// distillates and every one of them 404'd, which is the shape this catches:
/// the name is real, the page is not.
///
/// The name is still printed. That the recipe makes something called that is
/// worth knowing without somewhere to click.
pub(crate) fn item_link(name: &str) -> Markup {
    // `item_url` addresses the *base* item -- `Fangol +10` is on `Fangol`'s
    // page -- so the existence test has to fold the grade the same way, or a
    // graded name would come back unknown and lose a link it should have.
    if !is_page("item", &eqldb_core::store::base_key(name)) {
        return html! { (name) };
    }
    item_link_known(name)
}

/// The same link, for a caller that has already established the page exists.
///
/// Several views are handed the set of item page keys and check it themselves
/// — `quest_item` does, and the turn-in and gear rows carry a `known` flag
/// the store filled. They are asking the same question [`is_page`] answers,
/// from the same page keys, so asking it twice buys nothing.
///
/// It also costs something. [`is_page`] reads an index filled once at startup
/// by `learn_slugs`, which no unit test calls, so it answers false in every
/// test render — and a view that has been handed a page set is exactly the
/// kind that gets rendered in one. Gating those callers a second time made
/// `a_random_reward_links_the_pieces_that_have_pages` fail against a set that
/// named the page.
pub(crate) fn item_link_known(name: &str) -> Markup {
    section_link("items", item_url(name), name)
}

/// A faction's name, linked where the faction has a page.
///
/// The section being open is not enough. [`url`] falls back to the encoded
/// name when the slug index has no entry, and that fallback is a 404 whenever
/// the page genuinely does not exist rather than merely being addressed
/// another way — which is how `/factions` came to link `/faction/Oracle%20of%20Marud`
/// from its own index.
///
/// A faction can be named by a hit and have no page of its own: `faction_hits`
/// records what the client printed, and the faction table it is joined against
/// is the client's, which does not list every name a message can carry.
pub(crate) fn faction_link(name: &str) -> Markup {
    if is_page("faction", name) {
        return section_link("factions", faction_url(name), name);
    }
    // The game's other name for it, where it has one. The label stays as the
    // caller wrote it -- an achievement asking for `New Sebilis Expedition`
    // is quoted, not corrected -- and only the destination is resolved.
    if let Some(real) = eqldb_core::store::Store::faction_also_called(name) {
        if is_page("faction", real) {
            return section_link("factions", faction_url(real), name);
        }
    }
    html! { (name) }
}

/// An achievement linked under words other than its own name, for where the
/// name would only repeat the page it is sitting on.
///
/// Gated on the achievement having a page, the same way [`npc_link`] and the
/// faction links are, and for the reason [`is_page`] gives: a dead link in a
/// sentence is worse than no link at all.
///
/// The patch page is what needs it. It names every achievement the client's
/// table gained, lost or changed, and that table is not the list of what
/// this game gives -- the window is, and an achievement the window does not
/// name is not published. So one patch page linked six achievements that
/// have no page and never will: two the catalogue holds but the window does
/// not, and four that appear in neither. Every one of them 404'd.
pub(crate) fn achievement_link_labelled(name: &str, label: &str) -> Markup {
    if !is_page("achievement", name) {
        return html! { (label) };
    }
    section_link("achievements", achievement_url(name), label)
}

/// A quest's name, where the label shown differs from the name in the URL —
/// quests are stored with a class prefix that the page titles strip.
pub(crate) fn quest_link(name: &str, label: &str) -> Markup {
    section_link("quests", quest_url(name), label)
}

/// A creature's name, linked where the creature has a page.
///
/// Both spellings are tried, the same pair [`npc_url`] tries: the bestiary
/// stores `undead knight` where a consider says `An undead knight`, and most
/// creatures keep their article. This is the test already used for a creature
/// named in an item's lore; the difference is that a faction table names far
/// more creatures than the bestiary holds.
///
/// A faction hit is recorded for a creature nobody has killed — Aldren's
/// Rivervale log put `Fippy Darkpaw`, `Grarrax Darkpaw` and `Zigg Flin` on
/// four faction pages each, none of them in the bestiary — so this is not an
/// edge case that a released section fixes. It is what a faction page is for.
pub(crate) fn npc_link(name: &str) -> Markup {
    let folded = eqldb_core::store::creature_key(name);
    if !is_page("npc", &folded) && !is_page("npc", name) {
        return html! { (name) };
    }
    section_link("zones", npc_url(name), name)
}

pub(crate) fn zone_link(name: &str) -> Markup {
    section_link("zones", zone_url(name), name)
}

/// The same gate where what is shown is not simply the name — a product in
/// bold, a tab, a phrase like "what is filed under it".
pub(crate) fn section_wrap(section: &str, url: String, body: Markup) -> Markup {
    html! {
        @if section_open(section) {
            a href=(url) { (body) }
        } @else {
            (body)
        }
    }
}

/// A spell is linked by id and labelled by name, so it never fits
/// [`section_link`]. Item and creature pages both name spells.
pub(crate) fn spell_link(id: u32, label: &str) -> Markup {
    section_wrap("spells", spell_url(id), html! { (label) })
}

/// An ability answers to the skills lock, not one of its own — `/ability/` is
/// gated on `skills` in the router.
pub(crate) fn ability_link(name: &str) -> Markup {
    section_link("skills", ability_url(name), name)
}

pub(crate) fn aa_link(name: &str) -> Markup {
    section_link("aa", aa_url(name), name)
}

pub(crate) fn tradeskill_link(name: &str) -> Markup {
    section_link("tradeskills", tradeskill_url(name), name)
}

/// The same link, said in the sentence's own words.
///
/// A skill page linking to its tradeskill page with the skill's name in it
/// reads as the page repeating itself: "Jewelry Making ... Jewelry Making".
pub(crate) fn tradeskill_link_labelled(name: &str, label: &str) -> Markup {
    section_link("tradeskills", tradeskill_url(name), label)
}

pub(crate) fn character_link(server: &str, name: &str) -> Markup {
    section_link("characters", character_url(server, name), name)
}

/// An ability's own address.
///
/// Separate from `/skill/` because most of these are not skills: an
/// invocation and a stance are things you press, and filing `Arcane Mastery`
/// under a URL that says "skill" would be the site asserting something the
/// client does not. Where a name is both — Bash, Kick — the skill page is the
/// fuller one and this links across to it.
pub fn ability_url(name: &str) -> String {
    url("ability", "/ability", name)
}
