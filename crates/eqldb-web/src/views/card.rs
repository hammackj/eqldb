//! The hover cards, rendered here rather than in the browser.
//!
//! A card used to be built twice. The page's version was maud, compiled and
//! type-checked against the store's own types; the card's version was string
//! concatenation in `hover.js`, reading a JSON shape by hand. Two renderers
//! for one fact, and they drifted exactly as you would expect:
//!
//!   * the item card printed `DMG: / Delay: / Ratio: / WT: / Size:` where the
//!     page printed `Base Dmg: / Delay: / Weight: / Size: / Skill:`;
//!   * the spell card always said `Mana:`, so all 3,475 disciplines were
//!     reported as costing no mana instead of the endurance they do cost —
//!     the page had learned that and the card had not;
//!   * the creature card read `deaths_to_it`, `max_hit` and `health_median`,
//!     three fields `/api/npc` has never returned, so those three rows had
//!     never once appeared;
//!   * and renaming `spots` to `markers` broke the card silently, because
//!     nothing checks that the JSON field names in a `.js` file still match
//!     the struct they came from.
//!
//! None of those are hard bugs to fix. They are hard bugs to *notice*, which
//! is the argument: one renderer cannot disagree with itself.
//!
//! # What the browser still does
//!
//! Fetch, cache, position, show and hide. That is genuinely client work and
//! it stays client work. What left is the layout.
//!
//! # Why these are fragments and not pages
//!
//! `/api/card/{kind}/{key}` answers with HTML rather than JSON, which is an
//! unusual thing for something under `/api`. The alternative is to keep
//! shipping the data and let the client lay it out, which is the arrangement
//! that produced the four bugs above. The endpoint has one consumer and its
//! contract is "what this card looks like", so the card is what it sends.
//!
//! JSON for the same objects is still there and unchanged. Anybody building
//! on the data wants `/api/item` and `/api/npc`; this is not for them.

use super::*;

/// An item's card: the client's own window, exactly as the item page draws it.
///
/// `item_tooltip` is the page's own markup, so the two cannot drift again.
/// What the page adds around it — the grade slider, the lore blockquote, the
/// provenance line — stays on the page. A hover card is a look at the item,
/// not somewhere to operate a slider.
pub fn item_card(p: &eqldb_core::store::ItemPage, known: &[(String, i64, String)]) -> Markup {
    // The base reading where somebody photographed one, the lowest grade
    // otherwise — `ItemStats::of` picks the same for the same reason, and the
    // page picks it here too.
    let Some(f) = eqldb_core::store::shown_reading(&p.facts) else {
        // Named by a loot filter or a drop and never photographed. Worth
        // saying so: an empty box reads as "still loading".
        return html! {
            .tt.tt-spell {
                .tt-title { (p.name) }
                .tt-body {
                    .tt-desc { span.unknown { "No tooltip read for this one yet." } }
                }
            }
        };
    };
    html! {
        (item_tooltip(&f, known))
        // The grade these numbers were read at, where it is not the base
        // item. On the page this is a paragraph under the whole block; here
        // it is the last line of the card, because a reader who hovered a
        // link needs to know the numbers are not the base ones before they
        // use them.
        @if f.tier > 0 {
            p.sub style="margin:4px 0 0" {
                span.unknown { "read at " (grade(f.tier)) }
            }
        }
    }
}

/// A creature's card. Thin on purpose: what it is, roughly how hard, and
/// where — not the whole page.
pub fn creature_card(p: &eqldb_core::store::CreaturePage, portrait: Option<&str>) -> Markup {
    let levels: Vec<String> = p
        .considered
        .as_ref()
        .map(|c| c.levels.iter().map(|l| l.level.to_string()).collect())
        .unwrap_or_default();
    let where_seen: Vec<&str> = p.places.iter().map(|pl| pl.zone.as_str()).collect();
    let rare = p.considered.as_ref().is_some_and(|c| c.rare);
    let raid = p.considered.as_ref().is_some_and(|c| c.raid);

    html! {
        .tt.tt-spell {
            .tt-title { (p.name) }
            .tt-body {
                // Drawn like an item's icon, which is what makes a bestiary
                // legible at a glance. Bigger than 40px because a creature is
                // a figure rather than a symbol, and most have none.
                @if let Some(src) = portrait {
                    .tt-head {
                        span.portrait style={"background-image:url(" (src) ")"} {}
                        div { .tt-name { (p.name) } }
                    }
                }

                @if !levels.is_empty() || p.kills > 0 {
                    .tt-grid {
                        @if !levels.is_empty() {
                            span.l { "Level:" } span.v { (levels.join(" / ")) }
                        }
                        @if p.kills > 0 {
                            span.l { "Killed:" } span.v { (p.kills) "×" }
                        }
                    }
                }

                @if !where_seen.is_empty() {
                    .tt-line {
                        span.l { "Seen in:" } " "
                        (where_seen.iter().take(4).copied().collect::<Vec<_>>().join(", "))
                        @if where_seen.len() > 4 {
                            " " span.unknown { "and " (where_seen.len() - 4) " more" }
                        }
                    }
                }

                // Where it stands, for the ones somebody walked to. This is
                // the whole card for a quest giver: no kills, no levels,
                // because a giver is the thing you do not fight — so without
                // it the card came out empty and drew nothing at all, which
                // is what "the NPC has no tooltip in the quest list" was.
                //
                // `markers`, not `spots`. A marker is the curated pin with a
                // role on it; `spots` is where the thing was standing when it
                // died, which is a different fact and belongs to the page.
                @for m in p.markers.iter().take(2) {
                    .tt-line {
                        span.l { "Stands in:" } " "
                        @if m.zone.is_empty() { "somewhere" } @else { (m.zone) }
                        @if !m.role.is_empty() { " " span.unknown { (m.role) } }
                    }
                    .tt-line {
                        span.l { "/loc:" } " "
                        // Back into the client's own numbers. A marker is
                        // stored in map space — map(x, y, z) = (-locY, -locX,
                        // locZ) — and a reader comparing this against their
                        // own /loc needs it the way the client prints it.
                        (format!("{:.2}, {:.2}, {:.2}", -m.y, -m.x, m.z))
                    }
                }

                @if rare || raid {
                    p.sub style="margin:6px 0 0" {
                        @if rare { span.tag { "rare" } " " }
                        @if raid { span.tag { "raid" } }
                    }
                }
            }
        }
    }
}

/// A quest's card: a summary, not the page.
///
/// What somebody wants before deciding to click: who gives it, where, what it
/// asks for and what it pays. The reward is the reason the card exists, so it
/// leads and says so plainly when there is none — an empty space would read
/// as "not loaded yet".
pub fn quest_card(q: &eqldb_core::store::QuestView, giver_portrait: Option<&str>) -> Markup {
    html! {
        .tt.tt-spell {
            .tt-title { (q.name) }
            .tt-body {
                // The giver's face where an item card puts its icon. A
                // quest's first instruction is to find somebody, and a name
                // is a poorer answer than a picture.
                @if let Some(src) = giver_portrait {
                    .tt-head {
                        span.portrait style={"background-image:url(" (src) ")"} {}
                        div {
                            .tt-name {
                                @if q.giver.is_empty() { "unknown" } @else { (q.giver) }
                            }
                            @if !q.zone.is_empty() { .tt-sub { (q.zone) } }
                        }
                    }
                }

                .tt-grid {
                    span.l { "Given by:" }
                    span.v {
                        @if q.giver.is_empty() { "unknown" } @else { (q.giver) }
                        @if !q.zone.is_empty() { " " span.unknown { (q.zone) } }
                    }
                    @if !q.classes.is_empty() {
                        span.l { "Classes:" } span.v { (q.classes.join(", ")) }
                    }
                    span.l { "Reward:" }
                    span.v {
                        @if q.reward.is_empty() { span.unknown { "none recorded" } }
                        @else { (q.reward) }
                    }
                }

                @if !q.items.is_empty() {
                    hr.tt-rule;
                    // Full width. Item names are long — "Small Piece of High
                    // Quality Ore" — and a grid value cell is half the card,
                    // so a list of four wrapped into eight lines with the
                    // other half blank.
                    .tt-line { span.l { "Wants:" } }
                    ul.tt-list { @for i in &q.items { li { (i) } } }
                }

                @if q.weekly || !q.steps.is_empty() {
                    hr.tt-rule;
                    p.sub style="margin:0" {
                        @if q.weekly { span.tag { "weekly" } " " }
                        // A step count where there are steps, and nothing
                        // where there are not. "no walkthrough yet" was a
                        // pill saying the card had nothing to say, which a
                        // reader can see for themselves.
                        @if !q.steps.is_empty() {
                            span.tag {
                                (q.steps.len())
                                @if q.steps.len() == 1 { " step" } @else { " steps" }
                            }
                        }
                    }
                }
            }
        }
    }
}
