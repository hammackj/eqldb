//! Raids: the list, the editors' review of them, and the raid builder.
//! Moved out of views/item.rs by EQLDB-204.

use super::*;

/// The raids, by expansion.
// Each argument is a separate thing the page shows; a struct holding them
// would be this signature under another name.
#[allow(clippy::too_many_arguments)]
pub fn raids(
    rows: &[eqldb_core::store::RaidView],
    expansions: &[String],
    want: &str,
    classes: &[String],
    all_classes: &[String],
    editable: bool,
    // Show the gems and components too. Off by default: they are worth
    // having and not worth a row in a table somebody is reading for an
    // upgrade.
    show_all: bool,
    // Whether the leaderboard is open on this server. A link to a page the
    // gate will refuse is a link to a 404, so the caller passes the same
    // answer the handler acts on rather than this page assuming it.
    leaderboard: bool,
) -> Markup {
    html! {
        h1 { "Raids" }
        @if editable {
            p.sub {
                a href="/admin/raids" { "Raid review" }
                " — a stated raid is not a published one."
                " · "
                a href="/admin/raid-builder" { "Raid builder" }
                " — state which creatures a raid is made of."
            }
        }
        // The page's own total, said first.
        //
        // The front page prints a Raids card and `check-counts` opens every
        // card onto the number it claims -- so a card leading to a page that
        // states no total is a number nothing can check, which is how the
        // tradeskill tile came to disagree with its own list by twelve.
        //
        // The count is of what is shown: unfiltered that is every released
        // raid, which is what the card counts, and filtered it is what the
        // filter left, which is what a reader is looking at.
        p.sub {
            (fmt::count(rows.len() as u64))
            @if rows.len() == 1 { " raid" } @else { " raids" }
            " · "
            (fmt::count(rows.iter().map(|r| r.encounters.len()).sum::<usize>() as u64))
            " encounters"
            @if leaderboard {
                " · "
                a href="/raids/leaderboard" { "Leaderboard" }
            }
        }
        // No note here about raids being stated rather than derived. Why the
        // list exists is a fact about how the site is built, and a reader
        // came for the raids. `assets/raids.json` says it, and so does the
        // review page, which is where somebody acts on it.
        .rows {
            // The sidebar, as a row of expansions. One today, and the
            // structure costs nothing until there are more.
            p.sub.wayout {
                @if want.is_empty() { strong { "All" } } @else { a href="/raids" { "All" } }
                @for e in expansions {
                    " · "
                    @if want.eq_ignore_ascii_case(e) { strong { (e) } }
                    @else { a href=(format!("/raids?expansion={}", enc(e))) { (e) } }
                }
            }
        }
        form.filters method="get" action="/raids" {
            @if !want.is_empty() {
                input type="hidden" name="expansion" value=(want);
            }
            (class_selects(classes, all_classes))
            span.break {}
            button type="submit" { "Filter" }
            @if !classes.is_empty() { a.clear href="/raids" { "clear" } }
        }

        @if rows.is_empty() {
            (empty("No raid on file drops anything those classes can use."))
        }
        @for r in rows {
            h2 { (r.raid) }
            p.sub {
                (zone_link(&r.zone))
                " · " (fmt::count(r.encounters.len() as u64))
                @if r.encounters.len() == 1 { " encounter" } @else { " encounters" }
                " · "
                (fmt::count(r.loot.iter().filter(|l| show_all || !l.cash_loot).count() as u64))
                " items"
                // Never dropped silently. A class filter that hides what it
                // could not judge tells a Cleric a raid has nothing for them
                // when half its loot has never been photographed.
                @if r.unread > 0 {
                    " "
                    span.unknown {
                        "(" (fmt::count(r.unread as u64)) " more whose classes
                         nobody has read)"
                    }
                }
            }
            .wrap {
                table {
                    thead { tr {
                        th { "Encounter" } th { "Where" }
                        th { "Health" } th.num { "Biggest hit" }
                    } }
                    tbody {
                        @for e in &r.encounters {
                            tr {
                                td { (npc_link(&e.name)) }
                                td {
                                    // The tier shown rather than folded --
                                    // hammackj, 24 Aug 2026: "let's see them
                                    // and see how it looks".
                                    // The busiest few, not all eleven. Every
                                    // tier in stated order is a wall of tags
                                    // that says nothing about where the fight
                                    // actually happens — and the tail is
                                    // mostly ones and twos.
                                    @for (i, pl) in e.places.iter().take(4).enumerate() {
                                        @if i > 0 { " " }
                                        span.tag {
                                            (pl.mode)
                                            @if pl.difficulty > 0 { " T" (pl.difficulty) }
                                            " ×" (pl.kills)
                                        }
                                    }
                                    @if e.places.len() > 4 {
                                        " "
                                        span.unknown {
                                            "+" (e.places.len() - 4) " more"
                                        }
                                    }
                                    @if e.places.is_empty() { span.unknown { "—" } }
                                }
                                td {
                                    // Per mode, because one figure for all
                                    // of them is a figure for none: Lady Vox
                                    // reads 31,753 at solo tier 0 and
                                    // 445,426 at group tier 4, and the single
                                    // number printed here was the second.
                                    @for h in &e.health {
                                        span.tag {
                                            (h.mode) " ~" (fmt::count(h.average))
                                        }
                                        // No range where there is nothing to
                                        // range over: one reading printed as
                                        // "(37,117–37,117)" says the same
                                        // thing twice and reads as a spread.
                                        @if h.high > h.low || h.highest_tier > h.lowest_tier {
                                            " "
                                            span.unknown {
                                                "("
                                                @if h.high > h.low {
                                                    (fmt::count(h.low)) "–" (fmt::count(h.high))
                                                }
                                                @if h.high > h.low && h.highest_tier > h.lowest_tier {
                                                    ", "
                                                }
                                                @if h.highest_tier > h.lowest_tier {
                                                    "T" (h.lowest_tier) "–T" (h.highest_tier)
                                                }
                                                ")"
                                            }
                                        }
                                        " "
                                    }
                                    @if e.health.is_empty() {
                                        span.unknown { "nobody has read its health" }
                                    }
                                }
                                td.num {
                                    @if e.max_hit == 0 { span.unknown { "—" } }
                                    @else { (fmt::count(e.max_hit)) }
                                }
                            }
                        }
                    }
                }
            }
            @let shown: Vec<&eqldb_core::store::RaidLoot> =
                r.loot.iter().filter(|l| show_all || !l.cash_loot).collect();
            @let folded = r.loot.len() - shown.len();
            @if folded > 0 {
                p.sub {
                    span.unknown {
                        (fmt::count(folded as u64))
                        " cash loot item(s) are not shown. "
                    }
                    a href=(format!("/raids?all=1{}",
                                    if classes.is_empty() { String::new() }
                                    else { format!("&{}", carried_classes(classes)) })) {
                        "show everything"
                    }
                }
            }
            @if !shown.is_empty() {
                .wrap {
                    table {
                        thead { tr {
                            th { "Item" } th { "From" } th { "Slot" }
                            th { "Classes" } th.num { "Rate" }
                        } }
                        tbody {
                            @for l in &shown {
                                tr {
                                    td { (item_link(&l.item)) }
                                    td { (npc_link(&l.from)) }
                                    // "not read" only where nobody has read
                                    // it. An empty slot has two causes and
                                    // the store already tells them apart:
                                    // nobody has photographed the item, or
                                    // somebody has and it has no slot because
                                    // it is not equipment. Printing "not
                                    // read" for both blamed the photography
                                    // for a fact about the item, and made a
                                    // page nobody could use to decide what
                                    // still wants photographing.
                                    td {
                                        @if !l.slot.is_empty() { (l.slot) }
                                        @else if l.unread { span.unknown { "not read" } }
                                        @else { span.unknown { "no slot" } }
                                    }
                                    td {
                                        @if !l.classes.is_empty() {
                                            (l.classes.replace('|', " "))
                                        } @else if l.unread {
                                            span.unknown { "not read" }
                                        } @else { span.unknown { "—" } }
                                    }
                                    // A rate, not a tally. How many times
                                    // somebody looted it says how often they
                                    // went, not how often it drops -- and it
                                    // is normalised over every mode and tier
                                    // rather than being one character's
                                    // afternoon.
                                    td.num {
                                        span.floor { (fmt::drop_floor(l.looted, l.kills)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The raid review worklist.
pub fn raid_review(csrf: &Csrf, rows: &[eqldb_core::store::RaidMarks]) -> Markup {
    let waiting = rows.iter().filter(|m| !m.released()).count();
    html! {
        h1 { "Raid review" }
        p.sub {
            "A raid is stated — somebody writes down which creatures are its
             encounters, because nothing in a log or a client file says so.
             Stating it and publishing it are different acts, and this is the
             second one."
        }
        p.sub {
            (fmt::count(waiting as u64)) " of " (fmt::count(rows.len() as u64))
            " waiting. Both marks before it shows: "
            strong { "Publish" } " says it is worth showing, "
            strong { "Verify" } " says the encounter list has been read back
             against the game."
        }
        @if rows.is_empty() {
            (empty("No raids on file."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Raid" } th { "Expansion" } th { "Zone" }
                        th.num { "Encounters" } th { "State" } th { "Marks" }
                    } }
                    tbody {
                        @for m in rows.iter().filter(|m| !m.released())
                            .chain(rows.iter().filter(|m| m.released()))
                        {
                            tr {
                                td { (m.raid) }
                                td { (m.expansion) }
                                td { (zone_link(&m.zone)) }
                                td.num { (fmt::count(m.encounters as u64)) }
                                td {
                                    @if m.released() {
                                        span.tag style="border-color:var(--gold);color:var(--gold)" {
                                            "on the site"
                                        }
                                    } @else {
                                        span.unknown { "held back" }
                                    }
                                    @if m.draft { " " span.tag { "draft" } }
                                    // The one thing worth catching before
                                    // release: an encounter naming a creature
                                    // the bestiary has never met shows as an
                                    // empty row rather than as an error.
                                    @if !m.missing.is_empty() {
                                        " "
                                        span.tag style="border-color:var(--gold);color:var(--gold)" {
                                            (m.missing.len()) " unknown"
                                        }
                                    }
                                }
                                td {
                                    .rows {
                                        (raid_mark_button(csrf, m, "publish", "unpublish",
                                                          m.published, "Publish", "Hold back"))
                                        (raid_mark_button(csrf, m, "verify", "unverify",
                                                          m.verified, "Verify", "Un-verify"))
                                        (raid_mark_button(csrf, m, "draft", "undraft",
                                                          m.draft, "Mark draft", "Not a draft"))
                                    }
                                }
                            }
                            @if !m.missing.is_empty() {
                                tr.place {
                                    td colspan="6" {
                                        span.unknown {
                                            "↳ no creature on file called "
                                            @for (i, n) in m.missing.iter().enumerate() {
                                                @if i > 0 { ", " }
                                                strong { (n) }
                                            }
                                            ". The bestiary files a creature under the
                                             client's own spelling — `Innoruuk, the Prince
                                             of Hate`, not `Innoruuk` — so a near miss
                                             joins to nothing and draws an empty row."
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn raid_mark_button(
    csrf: &Csrf,
    m: &eqldb_core::store::RaidMarks,
    on: &str,
    off: &str,
    is_on: bool,
    label_on: &str,
    label_off: &str,
) -> Markup {
    html! {
        form method="post" action="/admin/raids" style="display:inline" {
            (csrf.field())
            input type="hidden" name="raid" value=(m.raid);
            input type="hidden" name="action" value=(if is_on { off } else { on });
            button { @if is_on { (label_off) } @else { (label_on) } }
        }
    }
}

/// How many encounter slots the raid builder offers.
///
/// The Plane of Fear has five and is the longest on file, so eight is room
/// with no way to run out mid-raid.
pub const RAID_ENCOUNTER_ROWS: usize = 8;

/// The raid builder: the one fact about a raid nothing can be read to find.
pub fn raid_builder(
    csrf: &Csrf,
    store: &Stated,
    stated: &[eqldb_core::store::StatedRaid],
    creatures: &[String],
    prefill: Option<&eqldb_core::store::StatedRaid>,
    unknown: &[String],
) -> Markup {
    // Not `enc`: that is the URL encoder, and shadowing it here made the
    // edit link try to percent-encode an index.
    let slot = |n: usize| {
        prefill
            .and_then(|r| r.encounters.get(n))
            .map(String::as_str)
    };
    html! {
        h1 { "Raid builder" }
        p.sub {
            "Nothing in a log or a client file says a creature is a raid
             encounter, and health is a proxy rather than the thing — eleven
             creatures clear 100,000 and they are not all encounters. So a
             raid is written down."
        }
        (stated_note(store, "raid"))
        datalist #creature-names {
            @for n in creatures { option value=(n); }
        }
        form.filters method="post" action="/admin/raid-builder" {
            (csrf.field())
            // The name the form opened on. A raid is keyed on its name, so
            // renaming one without this would leave the old name standing.
            input type="hidden" name="was"
                  value=(prefill.map(|r| r.raid.as_str()).unwrap_or(""));
            label {
                "Raid "
                input type="text" name="raid" required style="min-width:24ch"
                      value=(prefill.map(|r| r.raid.as_str()).unwrap_or(""))
                      placeholder="what people call the trip";
            }
            label {
                "Zone "
                input type="text" name="zone" required style="min-width:22ch"
                      value=(prefill.map(|r| r.zone.as_str()).unwrap_or(""));
            }
            label {
                "Expansion "
                input type="text" name="expansion" style="min-width:12ch"
                      value=(prefill.map(|r| r.expansion.as_str()).unwrap_or("Classic"));
            }
            label {
                "Order "
                input type="number" name="order" min="1" max="99" style="width:6ch"
                      value=(prefill.map(|r| r.order).unwrap_or(1).to_string());
            }
            span.break {}
            .wrap {
                table {
                    thead { tr { th { "Encounters, in the order you meet them" } } }
                    tbody {
                        @for n in 0..RAID_ENCOUNTER_ROWS {
                            tr {
                                td {
                                    input type="text" list="creature-names"
                                          name=(format!("enc{}", n + 1))
                                          value=(slot(n).unwrap_or(""))
                                          style="min-width:34ch";
                                }
                            }
                        }
                    }
                }
            }
            span.break {}
            @if unknown.is_empty() {
                button type="submit" { "State it" }
            } @else {
                button type="submit" name="anyway" value="1" { "State it anyway" }
            }
        }
        @if !unknown.is_empty() {
            p.sub style="color:var(--gold)" {
                "No creature on file is called "
                @for (i, n) in unknown.iter().enumerate() {
                    @if i > 0 { ", " }
                    strong { (n) }
                }
                ". The bestiary files a creature under the client's own
                 spelling — "
                em { "Innoruuk, the Prince of Hate" }
                ", not " em { "Innoruuk" }
                " — so a near miss joins to nothing and the encounter simply
                 does not appear. Nothing has been written; press "
                strong { "State it anyway" }
                " if the creature is real and nobody has met it yet."
            }
        }

        h2 { "Stated so far" }
        @if stated.is_empty() {
            (empty("No raids stated yet."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Raid" } th { "Expansion" } th { "Zone" }
                        th { "Encounters" } th { }
                    } }
                    tbody {
                        @for r in stated {
                            tr {
                                td { (r.raid) }
                                td { (r.expansion) }
                                td { (zone_link(&r.zone)) }
                                td {
                                    @for (i, e) in r.encounters.iter().enumerate() {
                                        @if i > 0 { " · " }
                                        (npc_link(e))
                                    }
                                }
                                td {
                                    a.tag href=(format!("/admin/raid-builder?raid={}", enc(&r.raid))) {
                                        "edit"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
