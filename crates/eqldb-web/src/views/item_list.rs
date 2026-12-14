//! The item list, its filters, and an item's link preview.
//! Moved out of views/item.rs by EQLDB-204.

use super::*;

/// Everything the filter form can offer, read out of the data.
///
/// Paired with `ItemFilters`, which is what the reader picked from it. Two
/// structs rather than ten arguments of the same type — the list took fifteen
/// before this and clippy had been saying so.
pub struct ItemVocabulary {
    pub classes: Vec<String>,
    pub stats: Vec<String>,
    pub slots: Vec<String>,
    pub flags: Vec<String>,
}

// Each argument is a separate thing the page shows; a struct holding them
// would be this signature under another name.
#[allow(clippy::too_many_arguments)]
pub fn item_list(
    q: &str,
    having: &str,
    picked: &crate::ItemFilters,
    all: &ItemVocabulary,
    columns: &[String],
    sort: &str,
    desc: bool,
    page: i64,
    per_page: i64,
    list: &eqldb_core::store::ItemList,
    // Whether flags can be set here, which is whether the worklist exists.
    editable: bool,
    // Whether there is an item review queue to link to. Not the same
    // question as `editable`: the queue lives in `site.content`, so a SQLite
    // server has none however many rights the reader has. Without this the
    // dev server drew a link to a page it answers 404 for -- which is the
    // broken promise the note on `/flagged` below is about, made again.
    reviewable: bool,
    // Base key to the tags on it. Cash loot, tradeskill, faction — the three
    // EverQuest Live prints and Legends does not.
    tags: &std::collections::HashMap<String, Vec<&'static str>>,
    // Whether anybody has transcribed a page of a book. Asked rather than
    // assumed for the reason the `/flagged` note below gives: a link to a
    // page that comes up empty is a broken promise, and books are the one
    // thing here that can genuinely be a section with nothing in it.
    books: bool,
) -> Markup {
    let (classes, slots, stats) = (&picked.classes, &picked.slots, &picked.stats);
    let (kinds, flags) = (&picked.kinds, &picked.flags);
    let (all_classes, all_stats, all_slots, all_flags) =
        (&all.classes, &all.stats, &all.slots, &all.flags);
    let base = "/items".to_string();
    // Emitted the way the form submits them, so a page link and a filter
    // press produce the same query and the handler reads one shape.
    let carried: String = classes
        .iter()
        .map(|c| format!("&class={}", enc(c)))
        .chain(slots.iter().map(|c| format!("&slot={}", enc(c))))
        .chain(kinds.iter().map(|c| format!("&kind={}", enc(c))))
        .chain(flags.iter().map(|c| format!("&flag={}", enc(c))))
        // The direction rides along, or a page link would silently turn
        // "delay at most 30" into "delay at least 30" on page two.
        .chain(stats.iter().map(|f| {
            format!(
                "&stat_name={}&stat_op={}&stat_min={}",
                enc(&f.name),
                if f.at_most { "max" } else { "min" },
                fmt::trim_float(f.value),
            )
        }))
        .collect();
    let qs = |h: &str, p: i64| -> String {
        let mut s = format!("{base}?page={p}");
        if !q.is_empty() {
            s.push_str(&format!("&q={}", enc(q)));
        }
        if !h.is_empty() {
            s.push_str(&format!("&having={}", enc(h)));
        }
        if !sort.is_empty() {
            s.push_str(&format!(
                "&sort={}&dir={}",
                enc(sort),
                if desc { "desc" } else { "asc" }
            ));
        }
        // Carried on every page link, or turning the page silently drops the
        // filter and shows a different list under the same heading.
        s.push_str(&carried);
        s
    };
    let last = if list.total == 0 {
        0
    } else {
        (list.total - 1) / per_page
    };

    // A column heading that reorders the whole list rather than the page.
    //
    // The browser can only sort what it was sent, and what it was sent is one
    // page of a hundred out of 1,794 — so "sort by times looted" answered a
    // question about the page. These are links, the store does the ordering,
    // and the arrow says which way.
    let head = |col: &str, label: &str, numeric: bool| -> Markup {
        let on = sort == col;
        // Clicking the sorted column turns it around; clicking a new one
        // starts at the end worth looking at, which is the top for a count.
        let next = if on && desc { "asc" } else { "desc" };
        let mut href = format!("{base}?page=0&sort={}&dir={next}", enc(col));
        if !q.is_empty() {
            href.push_str(&format!("&q={}", enc(q)));
        }
        if !having.is_empty() {
            href.push_str(&format!("&having={}", enc(having)));
        }
        href.push_str(&carried);
        html! {
            th.num[numeric] {
                a href=(href) {
                    (label)
                    @if on { @if desc { " ▼" } @else { " ▲" } }
                }
            }
        }
    };

    html! {
        h1 { "Items" }
        // Above the filters, not among them. It is not a filter — it leads
        // away from this page — and at the end of a row of controls it read
        // as one more of them.
        p.sub.wayout {
            a href="/best-in-slot" { "Best in slot" }
            // The twinked view was reachable only from inside the untwinked
            // one, which meant you had to already know it existed to find it.
            // Both are ways into the items section and both belong here.
            " · " a href="/best-in-slot?twinked=1" { "Best in slot (twinked)" }
            // The same page ranked on two figures instead of all of them.
            // Listed here rather than only linked from inside the ranking,
            // for the reason the twinked view was: a view reachable only
            // from the view beside it is a view you have to already know
            // about.
            " · " a href="/best-in-slot?rank=stamina" { "Most stamina and HP" }
            " · " a href="/focus" { "Focus items" }
            " · " a href="/focus-effects" { "Focus effects" }
            // Beside Focus, which is the page it is shaped after and the one
            // a reader who wants this has probably just come from.
            " · " a href="/clickies" { "Clickies" }
            " · " a href="/class-armor" { "Class Armor" }
            " · " a href="/raids" { "Raids" }
            @if books { " · " a href="/books" { "Books" } }
            // Only where flags can be set. On a server that cannot, the
            // worklist is a 404 and a link to it is a broken promise.
            @if editable {
                " · " a href="/admin/flagged" { "Flagged" }
            }
            @if editable && reviewable {
                " · " a href="/admin/reviews" { "Item review" }
            }
        }

        // The controls a reader uses on most visits stay on one line; the
        // banks of tick boxes fold away behind them.
        //
        // There were 56 checkboxes across seven bordered blocks and the form
        // was taller than the results — you scrolled past the question to
        // reach the answer. `<details>` folds them with no script, which
        // matters on a site whose CSP names every inline script by hash.
        //
        // A folded filter that is *doing* something has to say so, or the
        // list is narrowed and the page looks like it simply holds less. So
        // every summary prints what is picked, and an active one is marked.
        form.filters action=(base) method="get" {
            input type="search" name="q" value=(q) placeholder="name or id…";
            select name="having" {
                @for (v, label) in [
                    ("", "anything known"),
                    ("drops", "seen dropping"),
                    ("vendors", "sold by a merchant"),
                    ("recipes", "made by a recipe"),
                    ("stats", "tooltip recorded"),
                ] {
                    option value=(v) selected[having == v] { (label) }
                }
            }
            // Order by one of the item's own numbers, not just by how often
            // it has been seen. The chosen figure becomes a column, so the
            // list shows what it sorted on.
            // The counts are not here. Times looted, creatures, merchants and
            // recipes are all columns in the table below and every one of
            // their headers is a sort link, so offering them here as well was
            // the same control twice — and it put four phrases among a list
            // of stat names, which is what made "name" read as a stat.
            //
            // What is left is the two kinds of thing the table *cannot* sort
            // by: the item's name, and any figure on its tooltip.
            select name="sort" title="Order by. The counts sort from their own column headers." {
                option value="" selected[sort.is_empty()] { "—" }
                option value="name" selected[sort == "name"] { "Item name" }
                @for st in all_stats {
                    option value=(st) selected[sort == st] { (st) }
                }
            }
            // The labels follow the field. "Highest first" is meaningless
            // over a name and "Z to A" is meaningless over an AC, and the
            // control said the first of those whatever it was sorting. It is
            // rendered from the *current* sort, so it is right on every page
            // the reader lands on — a select cannot relabel itself as you
            // change the one beside it without a script, and the site has a
            // CSP that names every script by hash.
            @let alpha = sort == "name";
            select name="dir" {
                option value="desc" selected[desc] {
                    @if alpha { "Z to A" } @else { "highest first" }
                }
                option value="asc" selected[!desc] {
                    @if alpha { "A to Z" } @else { "lowest first" }
                }
            }

            // Who can use it. Any of the ticked classes, because that is the
            // question — "what can my ranger wear" does not become a harder
            // question when a druid is added to it. An item the client marks
            // ALL matches whatever is ticked.
            (class_selects(classes, all_classes))
            // Where it is worn. The choices are single slot words split out
            // of the stored strings: the client writes "Primary Secondary"
            // for a thing that goes in either hand, and offering those
            // compounds would be 25 choices most of which nobody would think
            // to tick. Ticking Primary finds them.
            @if !all_slots.is_empty() {
                (pick("Slot", "slot", slots, all_slots))
            }
            // Derived from the tooltip rather than stored: a ratio makes it a
            // weapon, the Augmentation flag makes it an augment, a slot and
            // no ratio makes it armour.
            (pick("Type", "kind", kinds,
                  &eqldb_core::store::ITEM_KINDS.iter()
                      .map(|k| (*k).to_string()).collect::<Vec<_>>()))
            // The client's own flags. All-of, unlike the pickers above: each
            // tick is a thing the reader wants to be true of the item, where
            // a class or a slot is one of several an item may have.
            @if !all_flags.is_empty() {
                (pick("Flagged", "flag", flags, all_flags))
            }

            // ...and what its numbers have to be. All of them, because
            // somebody asking for 10 Strength and 20 AC wants one item with
            // both rather than a list of things with either.
            //
            // Each row picks its own direction. "At least" is right for a
            // stat and for Damage and Ratio, and wrong for the two that
            // measure a cost rather than a benefit: the weapon worth having
            // is the one with the *lower* delay, and the bag worth having is
            // the lighter one.
            @if !all_stats.is_empty() {
                details.pick {
                    summary {
                        "Numbers"
                        @if !stats.is_empty() {
                            " " span.on {
                                @for (i, f) in stats.iter().enumerate() {
                                    @if i > 0 { ", " }
                                    (f.name) (if f.at_most { " ≤ " } else { " ≥ " })
                                    (fmt::trim_float(f.value))
                                }
                            }
                        }
                    }
                    .pickbody {
                        @for i in 0..3 {
                            @let picked_row = stats.get(i);
                            span.statrow {
                                select name="stat_name" {
                                    option value="" { "—" }
                                    @for st in all_stats {
                                        option value=(st)
                                               selected[picked_row.is_some_and(|f| &f.name == st)] {
                                            (st)
                                        }
                                    }
                                }
                                select name="stat_op" {
                                    option value="min"
                                           selected[picked_row.is_some_and(|f| !f.at_most)] {
                                        "at least"
                                    }
                                    option value="max"
                                           selected[picked_row.is_some_and(|f| f.at_most)] {
                                        "at most"
                                    }
                                }
                                // `any` rather than `1`: a ratio of 0.85 is a
                                // real threshold and a whole-number step
                                // would make the browser refuse it.
                                input type="number" name="stat_min" step="any"
                                      placeholder="value"
                                      value=(picked_row.map(|f| fmt::trim_float(f.value))
                                                       .unwrap_or_default());
                            }
                        }
                    }
                }
            }

            // Every control, not some of them. Slots were missing here before
            // skills were added: a reader who had narrowed to Primary and
            // nothing else was offered no way back out except unticking what
            // they had ticked.
            // A flex row wraps where it runs out of width, which is not
            // where the meaning breaks. This forces it: everything that
            // narrows the list, then the button that runs it.
            span.break {}
            button type="submit" { "Search" }
            @if !classes.is_empty() || !slots.is_empty()
                || !kinds.is_empty() || !flags.is_empty()
                || !stats.is_empty() || !q.is_empty() || !having.is_empty() {
                a.clear href=(base) { "clear" }
            }
        }

        @if list.rows.is_empty() {
            (empty("No items match."))
        } @else {
            .wrap {
                table {
                    // `data-sorted` keeps the client-side script off this
                    // table: two sorts fighting over one table would let the
                    // browser reorder a page the server had just ordered.
                    thead data-sorted="server" { tr {
                        (head("name", "Item", false))
                        // The numbers this kind of thing is judged by. Chosen
                        // from the Type filter — damage, delay and ratio for a
                        // weapon; AC and weight for armour — because there is
                        // no one set that suits a sword and a belt both.
                        @for c in columns {
                            th.num { (c) }
                        }

                        // No Recipes column and no Needs-screenshot column.
                        // Both said how well this site knows an item rather
                        // than anything about the item, which is not what a
                        // reader searching for a hat came to find out. The
                        // worklist they served is still reachable by sorting.
                    } }
                    tbody {
                        @for r in &list.rows {
                            tr {
                                td {
                                    (item_link(&r.name))
                                    // Beside the name rather than in a column
                                    // of their own: most items carry none, and
                                    // an empty column on every row costs more
                                    // than it tells anybody.
                                    @if let Some(ts) =
                                        tags.get(&eqldb_core::store::base_key(&r.name))
                                    {
                                        @for t in ts {
                                            " "
                                            span.tag style="border-color:var(--gold);\
                                                            color:var(--gold);\
                                                            font-size:0.8em" {
                                                (t)
                                            }
                                        }
                                    }
                                }
                                // No reading and a genuine zero are drawn the
                                // same, because to a reader they are: there is
                                // no number here. The ordering keeps them
                                // apart — an item with nothing on file sorts
                                // last either way round rather than as zero.
                                @for v in &r.figures {
                                    td.num {
                                        @match v {
                                            Some(v) => (fmt::trim_float(*v)),
                                            None => span.unknown { "—" },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            @if last > 0 {
                p.sub style="margin-top:14px" {
                    @if page > 0 {
                        a href=(qs(having, page - 1)) { "← previous" } " · "
                    }
                    "page " (page + 1) " of " (last + 1)
                    @if page < last {
                        " · " a href=(qs(having, page + 1)) { "next →" }
                    }
                }
            }

        }
    }
}
/// The one line a chat client shows when somebody pastes a link to an item.
///
/// Built from the base tooltip rather than from the page, because the page
/// opens with its caveats and a preview has room for none. The order is the
/// order the game's own window uses -- what it is, who can wear it, where it
/// goes, then the numbers -- so somebody who has read one item window can
/// read this.
///
/// Falls back to what the site knows about the item when nobody has
/// photographed it, which is four items in five: "dropped by 6 creatures in
/// 2 zones" is a smaller claim than a stat line and it is still the answer to
/// "what is this".
pub fn item_preview(p: &ItemPage) -> String {
    let mut parts: Vec<String> = Vec::new();

    // The base reading, not the highest grade: a +10 weapon's numbers are the
    // copy's, and a preview has no room to say so.
    if let Some(f) = p
        .facts
        .iter()
        .find(|f| f.tier == 0)
        .or_else(|| p.facts.first())
    {
        if !f.slot.is_empty() {
            parts.push(f.slot.clone());
        }
        // Who can wear it, but only where wearing is the question. A
        // tradeskill component reads ALL because everything reads ALL, and
        // the line then opens by saying nothing.
        if !f.classes.is_empty() && !f.slot.is_empty() {
            parts.push(if f.classes.len() >= 16 || f.classes == ["ALL"] {
                "all classes".to_string()
            } else {
                f.classes.join(" ")
            });
        }
        if let (Some(d), Some(delay)) = (f.base_dmg, f.delay) {
            parts.push(format!("{d}/{delay}"));
        }
        for (stat, value, _) in f.stats.iter().take(6) {
            parts.push(format!("{stat} {value:+}"));
        }
        for e in f.effects.iter().take(2) {
            parts.push(e.text.clone());
        }
        if let Some(v) = f.value_copper {
            parts.push(eqldb_core::fmt::copper(v));
        }
    }

    // What the site knows, which is a different kind of fact from the
    // tooltip and worth having beside it -- and is the whole line for an
    // item nobody has photographed.
    //
    // A reward chest is not a creature (EQLDB-251), so it is not counted as
    // one: "dropped by 2 creatures" for a creature and a chest was one wrong.
    let (chests, creatures): (Vec<_>, Vec<_>) = p
        .sources
        .iter()
        .partition(|s| eqldb_core::store::is_reward_chest(&s.npc));
    let zones: std::collections::BTreeSet<&str> = creatures
        .iter()
        .flat_map(|d| d.zones.iter().map(String::as_str))
        .collect();
    if !creatures.is_empty() {
        parts.push(match zones.len() {
            0 => format!("dropped by {}", creatures_phrase(creatures.len())),
            1 => format!(
                "dropped by {} in {}",
                creatures_phrase(creatures.len()),
                zones.iter().next().unwrap_or(&"")
            ),
            n => format!(
                "dropped by {} across {n} zones",
                creatures_phrase(creatures.len())
            ),
        });
    }
    if !chests.is_empty() {
        let chest_zones: std::collections::BTreeSet<&str> = chests
            .iter()
            .flat_map(|d| d.zones.iter().map(String::as_str))
            .collect();
        parts.push(match chest_zones.len() {
            1 => format!(
                "from the reward chest in {}",
                chest_zones.iter().next().unwrap_or(&"")
            ),
            _ => "from a reward chest".to_string(),
        });
    }
    if !p.wanted_by.is_empty() {
        parts.push(format!(
            "wanted by {}",
            if p.wanted_by.len() == 1 {
                "a quest".to_string()
            } else {
                format!("{} quests", p.wanted_by.len())
            }
        ));
    }
    if !p.vendors.is_empty() && p.sources.is_empty() {
        parts.push("sold by a merchant".to_string());
    }

    if parts.is_empty() {
        return format!(
            "{} — on file at eqldb, with nothing recorded about it yet.",
            p.name
        );
    }
    let mut line = parts.join(" · ");
    // Discord stops drawing somewhere past 300 and a cut mid-word reads as a
    // bug rather than as a limit.
    if line.chars().count() > 300 {
        let cut = line
            .char_indices()
            .nth(297)
            .map(|(i, _)| i)
            .unwrap_or(line.len());
        line.truncate(cut);
        if let Some(i) = line.rfind(" · ") {
            line.truncate(i);
        }
        line.push('…');
    }
    line
}

pub(crate) fn creatures_phrase(n: usize) -> String {
    if n == 1 {
        "1 creature".to_string()
    } else {
        format!("{n} creatures")
    }
}

pub(super) fn quest_item(
    entry: &str,
    quest: &str,
    item_pages: &std::collections::BTreeSet<String>,
) -> Markup {
    // The same cut the ingest makes, from the same function. Two readings of
    // one string is how a quest ends up wanting an item whose page it cannot
    // reach — which is what happened while the two were separate.
    let name = eqldb_core::store::trim_quest_item(entry);
    // Where the game gives two items one name, the quest decides which it
    // wants — the same call the ingest makes when it fills `quest_items`.
    // Without it the two disagreed: the table said `Bixie Stinger (Sky)` and
    // the page linked the other one.
    let split = eqldb_core::store::split_quest_item(name, quest);
    let name: &str = &split;
    // The count is kept and the parenthetical is not. "(7-SotS)" is where the
    // Sky chain's own notes say a thing drops and "(rune)" is what kind it is;
    // both are shorthand nobody outside that chain reads, and the item's page
    // says where it comes from anyway, from evidence rather than from a note.
    let count = entry[split_len(entry).min(entry.len())..].trim();
    let count = if count.starts_with('(') { "" } else { count };
    html! {
        @if item_pages.contains(&eqldb_core::store::base_key(name)) {
            // The set above is the same question `item_link` would ask, from
            // the same page keys, so the ungated form is used here.
            (item_link_known(name))
        } @else {
            (name)
        }
        @if !count.is_empty() { " " span.unknown { (count) } }
    }
}

/// How much of the entry the name took, before any split renamed it.
///
/// The count is whatever follows the name in the *original* string, so it has
/// to be measured against that rather than against a name a split may have
/// lengthened — `Bixie Stinger (Sky)` is longer than the `Bixie Stinger` the
/// entry actually contains, and slicing by the new length would cut into the
/// wrong place or panic.
pub(crate) fn split_len(entry: &str) -> usize {
    eqldb_core::store::trim_quest_item(entry).len()
}
