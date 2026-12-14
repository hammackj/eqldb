//! One page that knows where the editing happens.
//!
//! # Why this exists
//!
//! The editor surface grew a page at a time and each one was reachable only
//! by knowing its address. `/flagged`, `/item-tags`, `/recipes/review`,
//! `/raids/review`, `/reviews`, `/recipe-builder`, `/raid-builder` and
//! `/tokens` are eight paths with nothing linking them, and every one of them
//! 404s for a reader — which is right, and which also means nothing on the
//! site can point at them. An editor's own site was a set of URLs they had to
//! remember.
//!
//! Worse than the inconvenience: a queue nobody can see is a queue nobody
//! works. The item review queue had 33 windows waiting and the only way to
//! learn that was to type the address.
//!
//! # Why the pages did not move
//!
//! They are the same pages at the same addresses. This links them and counts
//! what is waiting behind each. Moving them under `/admin/*` would break
//! every bookmark and every link already written, and would buy nothing: the
//! gate is the role, not the path, and it is enforced by each handler rather
//! than by a prefix. A path is not a permission.
//!
//! # What the counts are
//!
//! What each page would show, asked the same way that page asks. Not a
//! summary table maintained beside them — that is a second place for the same
//! number to be wrong, and it would be the place a person trusts.

use super::*;

/// One thing waiting to be done, and where.
pub struct Task {
    pub href: &'static str,
    pub label: &'static str,
    /// How many are waiting, or `None` where the page is a tool rather than a
    /// queue and a count would mean nothing.
    pub waiting: Option<i64>,
    pub blurb: &'static str,
    /// Admin rather than editor. Shown to an editor as absent, not as denied:
    /// a door that says "not for you" is a door.
    pub admin_only: bool,
}

/// The editor's front page.
pub fn admin(who: &str, tasks: &[Task], is_admin: bool) -> Markup {
    let queues: Vec<&Task> = tasks.iter().filter(|t| t.waiting.is_some()).collect();
    let tools: Vec<&Task> = tasks.iter().filter(|t| t.waiting.is_none()).collect();
    let total: i64 = queues.iter().filter_map(|t| t.waiting).sum();
    html! {
        h1 { "Editing" }
        p.sub {
            @if who.is_empty() {
                "This server has no accounts, so everything here is open."
            } @else {
                "Signed in as " (who) "."
            }
            @if total > 0 {
                " " (fmt::count(total as u64)) " waiting."
            } @else {
                " Nothing is waiting."
            }
        }

        h2 { "Queues" }
        .adminlist {
            @for t in &queues {
                @if !t.admin_only || is_admin {
                    a.adminrow href=(t.href) {
                        span.n {
                            @match t.waiting {
                                Some(0) => span.done { "0" },
                                Some(n) => (fmt::count(n as u64)),
                                None => "",
                            }
                        }
                        span.t { (t.label) }
                        span.b { (t.blurb) }
                    }
                }
            }
        }

        h2 { "Tools" }
        .adminlist {
            @for t in &tools {
                @if !t.admin_only || is_admin {
                    a.adminrow href=(t.href) {
                        span.n { "" }
                        span.t { (t.label) }
                        span.b { (t.blurb) }
                    }
                }
            }
        }

        p.sub {
            "These all live under " code { "/admin" } " now, and every one of \
             them carries a trail back here. This page links them and says \
             what is waiting; it does not stand in front of \
             them, and it is not what keeps a reader out — each one checks \
             the role itself."
        }
    }
}

/// The flagged-item worklist.
pub fn flagged(rows: &[eqldb_core::store::ItemFlag]) -> Markup {
    html! {
        h1 { "Flagged" }
        p.sub {
            "Items somebody looking at the site thought were wrong. This page
             is only on a server that can set them — a reader has no use for a
             list of things the site is unsure about."
        }
        @if rows.is_empty() {
            (empty("Nothing is flagged."))
        } @else {
            .wrap {
                table {
                    thead { tr { th { "Item" } th { "What looks wrong" } th { "Flagged" } } }
                    tbody {
                        @for f in rows {
                            tr {
                                td { (item_link(&f.item)) }
                                td {
                                    @if f.note.is_empty() {
                                        span.unknown { "no note — which is the least useful kind" }
                                    } @else { (f.note) }
                                }
                                td { (fmt::date(f.flagged_at)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The item tag page: cash loot and tradeskill, as EverQuest Live prints
/// them and Legends does not.
pub fn item_tags(csrf: &Csrf, rows: &[eqldb_core::store::ItemTagRow]) -> Markup {
    let tagged = rows.iter().filter(|r| r.cash_loot || r.tradeskill).count();
    html! {
        h1 { "Item tags" }
        p.sub {
            "EverQuest Live prints " strong { "Cash loot" } " and "
            strong { "Tradeskill" } " on an item and Legends prints neither.
             Its server still sends the Tradeskill byte, so an item whose
             record has been read is tagged Tradeskill from that; cash loot,
             and Tradeskill on anything unread, are judgements somebody
             makes. Tagging keeps an item out
             of the views that are about gear — the raid loot tables first —
             without hiding it anywhere it matters."
        }
        p.sub {
            (fmt::count(tagged as u64)) " tagged, "
            (fmt::count((rows.len() - tagged) as u64)) " suggested."
        }
        p.sub {
            span.unknown {
                "The three suggestions are not equally strong, in this
                 order. "
                strong { "Faction" }
                " is the firmest: somebody handed the item to an NPC and a
                 standing moved, which was watched rather than worked out. "
                strong { "Tradeskill" }
                " is evidence too: a stated recipe names it, or it has been
                 seen going into a combine. "
                strong { "Cash loot" }
                " is a guess — read, no slot, no effect — and a gem could
                 perfectly well carry an effect. Items nobody has read at all
                 are left out of that guess entirely: “no slot” from an
                 unread item means nobody has looked."
            }
        }
        @if rows.is_empty() {
            (empty("Nothing tagged, and nothing suggests itself."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Item" } th { "Cash loot" } th { "Tradeskill" }
                        th { "Faction" } th.num { "Looted" }
                    } }
                    tbody {
                        @for r in rows {
                            tr {
                                td { (item_link(&r.item)) }
                                td {
                                    (tag_cell(csrf, &r.item, "cash-loot", r.cash_loot,
                                              r.looks_like_cash, "looks like it"))
                                }
                                td {
                                    (tag_cell(csrf, &r.item, "tradeskill", r.tradeskill,
                                              r.used_in_a_combine, "goes into a combine"))
                                }
                                td {
                                    (tag_cell(csrf, &r.item, "faction", r.faction,
                                              r.handed_in_for_faction, "handed in for faction"))
                                }
                                td.num { (fmt::count(r.looted)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The items with no icon, most-looted first.
///
/// # Why a list and not a picker per row
///
/// The picker is 380 sheet images and a script. Drawing one per row would be
/// half a million images on a page of 1,476 items, so this page says which
/// items want an icon and the item page --- where you can see what the thing
/// is --- does the picking. The write is the same `\/admin/item-icon` either
/// way; only the door differs.
///
/// # Why the item id column
///
/// A loot filter states an icon per item id, and that path is not a guess:
/// on 9 September it accounted for 1,283 of production's 2,077 icons, every
/// one at a score of 1.0, against 365 the matcher chose off a crop. So a row
/// carrying an id is a row a future `worker.sh --client` may fill in for
/// nothing, and the rows worth a person's minute are the ones with no id ---
/// nothing on file is going to state those.
pub fn item_icons(
    csrf: &Csrf,
    rows: &[eqldb_core::store::IconWantRow],
    // What the matcher made of each item's crop, keyed on base key. Empty
    // until a workstation has run `pipeline/rank_icons.py` and the answer has
    // been imported, and the page then reads as it did before this existed.
    ranked: &std::collections::BTreeMap<String, eqldb_core::site::icons::Suggestion>,
) -> Markup {
    let with_id = rows.iter().filter(|r| r.item_id.is_some()).count();
    let shot = rows.iter().filter(|r| r.photographed).count();
    let sure = rows
        .iter()
        .filter(|r| ranked.get(&r.base_key).is_some_and(|s| s.is_certain()))
        .count();
    let offered = rows
        .iter()
        .filter(|r| ranked.contains_key(&r.base_key))
        .count();
    html! {
        h1 { "Items with no icon" }
        p.sub {
            "Every item the site publishes that has no sprite against it. An
             icon is not something anybody can be sent to photograph — the
             sheets ship with the game and are already installed here — so
             this is a list of decisions rather than a list of errands."
        }
        p.sub {
            (fmt::count(rows.len() as u64)) " with no icon · "
            (fmt::count(with_id as u64)) " have an item id · "
            (fmt::count(shot as u64)) " have a photographed tooltip · "
            (fmt::count(offered as u64)) " have a ranked suggestion, "
            (fmt::count(sure as u64)) " of them clear enough to take on sight."
        }
        p.sub {
            span.unknown {
                "Start at the bottom of the "
                strong { "item id" }
                " column. A loot filter states an icon per id, so an item that
                 has one may well get its icon from the next client export
                 without anybody choosing it; an item with no id will not.
                 A "
                strong { "photograph" }
                " is what gives the picker its shortlist — without one it can
                 offer the number box and the 380 sheets and nothing narrower."
            }
        }
        @if rows.is_empty() {
            (empty("Everything published has an icon."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Item" } th.num { "Looted" }
                        th.num { "Item id" } th { "Photographed" }
                        th { "The matcher says" }
                    } }
                    tbody {
                        @for r in rows {
                            tr {
                                // `item_link_known`, not `item_link`. Every
                                // row here came out of the item-page gate, so
                                // testing whether the page exists would be
                                // asking the question this list is the answer
                                // to --- and getting it wrong on a build
                                // where the page-key set is not loaded, which
                                // silently drops the only link on the row.
                                td { (super::item_link_known(&r.item)) }
                                td.num { (fmt::count(r.looted)) }
                                td.num {
                                    @match r.item_id {
                                        Some(n) => (n),
                                        // Said, not left blank. A blank cell
                                        // reads as "not looked up"; this is a
                                        // looked-up answer of no.
                                        None => span.unknown { "none" },
                                    }
                                }
                                td {
                                    @if r.photographed {
                                        "yes"
                                    } @else {
                                        span.unknown { "no window" }
                                    }
                                }
                                td { (suggestion_cell(csrf, r, ranked.get(&r.base_key), "/admin/item-icons")) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What the matcher offers for one row, and the button that takes it.
///
/// The whole point of the worklist. Before this the column did not exist and
/// the only way to settle a row was to open the item, then choose from 13,644
/// sprites by eye --- so the list named 1,476 jobs and made none of them
/// quicker.
///
/// The sprite is drawn rather than described. A number is not something a
/// person can check, and checking is the entire task: the matcher reads a
/// blurred crop as scenery often enough that its confident answers still have
/// to be looked at, and looking at a picture next to the item's name takes
/// about a second.
///
/// `is_certain` decides the wording, not whether the button appears. Below the
/// bar it is still the best guess anybody has, and one click to the item page
/// is where the shortlist and the sheets are.
pub(crate) fn suggestion_cell(
    csrf: &Csrf,
    row: &eqldb_core::store::IconWantRow,
    ranked: Option<&eqldb_core::site::icons::Suggestion>,
    // Where taking it returns to: this list, or the review queue.
    back: &str,
) -> Markup {
    // Every row gets a way in, ranked or not.
    //
    // This cell used to be the only control on the page, and it only appeared
    // where the matcher had something to say --- so the 1,449 rows it had
    // nothing to say about ended at "not ranked yet", and the item link beside
    // them went to the item page, where the picker is a folded `<details>`
    // below the fold. The list read as a list of items with no way to give any
    // of them an icon, which is what it was.
    let choose = html! {
        a.choose href=(format!("{}#icon", super::item_url(&row.item))) { "choose…" }
    };
    let Some(s) = ranked else {
        return html! {
            span.unknown {
                @if row.photographed { "not ranked yet" } @else { "no window to rank" }
            }
            " "
            (choose)
        };
    };
    html! {
        // Posts the same form the picker does, so there is one write and one
        // place for it to be wrong. `back` returns here rather than to the
        // item, because somebody working a list wants the list.
        (take_icon(csrf, &row.item, s.icon, s.score,
                   s.gap, &s.evidence, back))
        " "
        @if s.is_certain() {
            span.sub { "clear" }
        } @else {
            span.unknown { (format!("{:.2} clear of the next", s.gap)) }
            // Below the bar the runner-up is often the answer, and one click
            // here beats opening the item for its shortlist.
            @for &(icon, score) in s.candidates.iter().skip(1).take(4) {
                " " (take_icon(csrf, &row.item, icon, score, 0.0, &s.evidence, back))
            }
        }
        " "
        (choose)
    }
}

/// One button that makes `icon` the item's icon.
///
/// Posts the same form the item-page picker does, so there is one write and
/// one place for it to be wrong. The matcher's score and margin travel with
/// it, so the pick says it came off a ranking rather than by eye.
pub(crate) fn take_icon(
    csrf: &Csrf,
    item: &str,
    icon: i64,
    score: f64,
    gap: f64,
    evidence: &str,
    back: &str,
) -> Markup {
    html! {
        form.pickone method="post" action="/admin/item-icon" {
            (csrf.field())
            input type="hidden" name="item" value=(item);
            input type="hidden" name="back" value=(back);
            input type="hidden" name="icon" value=(icon);
            input type="hidden" name="score" value=(score);
            input type="hidden" name="gap" value=(gap);
            input type="hidden" name="evidence" value=(evidence);
            button type="submit"
                   title=(format!("icon {icon} — {score:.4}, {gap:.4} clear of the runner-up")) {
                (super::item_icon(icon))
                span.sub { (format!("{score:.2}")) }
            }
        }
    }
}

/// One tag's state and its button.
pub(crate) fn tag_cell(
    csrf: &Csrf,
    item: &str,
    kind: &str,
    on: bool,
    suggested: bool,
    why: &str,
) -> Markup {
    html! {
        @if on {
            span.tag style="border-color:var(--gold);color:var(--gold)" { "tagged" }
            " "
        } @else if suggested {
            span.unknown { (why) }
            " "
        }
        form method="post" action="/admin/item-tags" style="display:inline" {
            (csrf.field())
            input type="hidden" name="item" value=(item);
            input type="hidden" name="tag" value=(kind);
            input type="hidden" name="mark" value=(if on { "0" } else { "1" });
            button { @if on { "remove" } @else { "tag" } }
        }
    }
}
