//! Achievements, and the checklists under them.
//!
//! The client announces an achievement when it is earned and says
//! nothing about what it required, so everything structural here came
//! out of the achievement window rather than out of play. Whether any
//! character has finished one is deliberately not carried: that is
//! progress rather than a fact about the game.

use super::*;

/// One requirement, linked where it names something with a page.
///
/// The optional mark is a tag rather than words in the line, because the
/// client's own "(Optional) " prefix is what the importer strips off: leaving
/// it in the text stopped `Freeport Sewers Traveler` linking to the
/// achievement it names, which is the thing a reader wants from that line.
fn requirement(
    r: &eqldb_core::store::AchievementRequirement,
    links: &[(String, String)],
) -> Markup {
    html! {
        (link_named(&r.text, links))
        @if r.optional {
            " " span.tag title="The client marks this requirement as not needed" {
                "optional"
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn achievement_list(
    rows: &[AchievementView],
    shown: &[AchievementView],
    matched: usize,
    page: usize,
    per_page: usize,
    category: &str,
    q: &str,
    // Name to URL for the things a component's prose might mention. Empty
    // for a section the reader cannot reach, so no link ever 404s.
    links: &[(String, String)],
    // Achievements the game has taken out of its own table, from the patch
    // that took them: `(name, points it was worth, the day it went)`.
    withdrawn: &[(String, i64, String)],
) -> Markup {
    // One page's worth of links, built once so the two ends of the list
    // cannot disagree about where they point.
    let link = |n: usize| -> String {
        let mut parts = vec![format!("page={n}")];
        if !category.is_empty() {
            parts.push(format!("category={}", enc(category)));
        }
        if !q.is_empty() {
            parts.push(format!("q={}", enc(q)));
        }
        format!("/achievements?{}", parts.join("&"))
    };
    let last = if matched == 0 {
        0
    } else {
        (matched - 1) / per_page
    };
    // The withdrawn ones arrive from the patch record rather than being
    // worked out here. The inference — observed, but not in the catalogue —
    // held only while somebody's window dump still remembered them, and a
    // fresh dump on 1 Sep 2026 stopped listing the four that patch withdrew.
    // They are on no list this site holds now except the patch's own.
    html! {
        h1 { "Achievements" }

        form.filters action="/achievements" method="get" {
            input type="search" name="q" value=(q) placeholder="achievement name…";
            " "
            button type="submit" {
                "Search"
            }
            @if !category.is_empty() || !q.is_empty() {
                " " a.sub href="/achievements" { "all categories" }
            }
        }

        @if rows.is_empty() {
            (empty("None on file yet."))
        } @else if category.is_empty() && q.is_empty() {
            // The index. Six and a half thousand achievements at once is a
            // three megabyte page nobody can read, so the categories are the
            // way in and a category is what fetches rows.
            // The client's own tree, which is two deep: a root — an
            // expansion, or one of the standing groups like General and
            // Slayer — and the categories under it. Listing the leaves alone
            // merges them, since Exploration is 33 different categories
            // under 33 different roots.
            @for (root, branches) in by_root(rows) {
                h2 {
                    // Not "known only from a log line": the one achievement
                    // here is in the client's own table and simply carries no
                    // category. A log-only one would land here too, and is
                    // equally uncategorised.
                    @if root.is_empty() { "Uncategorised" }
                    @else { (expansion_label(&root)) }
                }
                .wrap {
                    table {
                        thead { tr { th { "Category" } th.num { "Achievements" }
                                     th.num { "Points" } } }
                        tbody {
                            @for (path, leaf, members) in branches {
                                tr {
                                    td {
                                        // With no path there is no category to
                                        // filter on, and an empty one means
                                        // "no filter" — which is how this row
                                        // came to link to the whole list. The
                                        // name finds it instead.
                                        // An uncategorised row is a single
                                        // achievement rather than a category,
                                        // so it links to its own page rather
                                        // than to a search for its name.
                                        @if path.is_empty() {
                                            (achievement_link_labelled(&leaf, &leaf))
                                        } @else {
                                            a href={ "/achievements?category=" (enc(&path)) } {
                                                @if leaf.is_empty() { "—" } @else { (leaf) }
                                            }
                                        }
                                    }
                                    td.num { (fmt::count(members as u64)) }
                                    td.num {
                                        @if points_of(rows, &path) == 0 { span.unknown { "—" } }
                                        @else { (fmt::count(points_of(rows, &path) as u64)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } @else if shown.is_empty() {
            (empty("Nothing matches."))
        } @else {
            p.sub {
                (fmt::count(matched as u64))
                @if !category.is_empty() { " in " strong { (category) } }
                @if !q.is_empty() { " matching “" (q) "”" }
                @if last > 0 {
                    " · showing " (page * per_page + 1) "–"
                    (page * per_page + shown.len())
                }
            }
            (pager(&link, page, last))
            // Grouped here rather than in the template: a maud @let is scoped
            // to one iteration, so "did the category change" cannot be
            // tracked across the loop.
            @for (name, members) in by_category(shown) {
                @if category.is_empty() {
                    h2 {
                        @if name.is_empty() { "Known only from a log line" }
                        @else { (name) }
                    }
                }
                @for a in members { (achievement_row(a, links)) }
            }
            (pager(&link, page, last))
        }

        @if !withdrawn.is_empty() {
            h2 { "Withdrawn" }
            .wrap {
                table {
                    thead { tr {
                        th { "Achievement" } th.num { "Was worth" } th { "Withdrawn" }
                    } }
                    tbody {
                        @for (name, points, date) in withdrawn {
                            tr {
                                td { (name) }
                                td.num {
                                    @if *points == 0 { span.unknown { "—" } }
                                    @else { (points) " pts" }
                                }
                                td.whole {
                                    a href=(format!("/patch/{date}")) { (date) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
/// One achievement and its checklist.
/// One achievement's own page.
///
/// Takes a slice rather than one, because a name is not a key: sixteen
/// classes share "An Epic Retelling" and each has its own five steps. They
/// are shown together with their steps side by side, which is the only
/// rendering that does not claim one class's epic is everybody's.
pub fn achievement(
    found: &[AchievementView],
    links: &[(String, String)],
    by_quest: &[QuestView],
) -> Markup {
    let a = &found[0];
    html! {
        h1 { (a.name) }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            @if a.points > 0 {
                @let _: () = parts.push(html! { (a.points) " points" });
            }
            @if found.len() > 1 {
                @let _: () = parts.push(html! {
                    (found.len()) " achievements share this name"
                });
            }
            (dotted(parts))
        }
        // The way back. Reaching an achievement means clicking through the
        // index, picking a category and then a row, and the only route back
        // to that category was the browser's back button — which a reader who
        // arrived by search or by a link from a faction page does not have.
        //
        // Every segment is a real filter on the list, the root included, so
        // this returns somebody to the shelf rather than the front door.
        @if !a.path.is_empty() {
            p.sub.crumbs {
                a href="/achievements" { "Achievements" }
                @for (i, part) in a.path.iter().enumerate() {
                    " › "
                    // The link keeps the client's own word so the filter
                    // still matches; only the label changes.
                    a href=(format!("/achievements?category={}", enc(&a.path[..=i].join("/")))) {
                        (expansion_label(part))
                    }
                }
            }
        }
        @if !a.description.is_empty() { p { (a.description) } }

        // A standing achievement names a faction and the description is the
        // only thing that says which. Without this the two halves of the same
        // fact sit on separate pages with nothing between them.
        @if !a.faction.is_empty() {
            p { "Faction: " (faction_link(&a.faction)) }
        }

        // ...and the same for a walkthrough. The quest page has linked here
        // for a while; this is the way back, which is the direction somebody
        // arriving from the achievement list is travelling.
        @if !by_quest.is_empty() {
            p {
                // Not "finished by". A quest named here raises faction the
                // achievement wants, and how much of it one giver can carry
                // is not something this side knows -- Joogl Honeybugger's
                // bandage moves five Rivervale lines and unlocks nothing on
                // its own. Saying "finished by" made a walkthrough look like
                // the whole route.
                "Quests that can improve faction: "
                @for (i, quest) in by_quest.iter().enumerate() {
                    @if i > 0 { ", " }
                    (quest_link(&quest.name, &quests::split_unless_task(&quest.name, quest.task).title))
                }
            }
        }

        @for (i, one) in found.iter().enumerate() {
            @if found.len() > 1 {
                h2 { "Set " (i + 1) }
            } @else if !one.requirements.is_empty() {
                h2 { "Steps" }
            }
            @if one.requirements.is_empty() {
                (empty("No steps recorded. The client's table lists the \
                        achievement and not what it asks for."))
            } @else {
                ul {
                    @for r in &one.requirements { li { (requirement(r, links)) } }
                }
            }
        }

        @if !a.in_catalogue {
            .note {
                strong { "Known only from a log line. " }
                "The client's own table does not list this one, so its points \
                 and its steps are whatever the log happened to say."
            }
        }
    }
}
pub(super) fn achievement_row(a: &AchievementView, links: &[(String, String)]) -> Markup {
    html! {
        details.loot {
            summary {
                a href=(achievement_url(&a.name)) { (a.name) }
                @if a.points > 0 { " " span.tag { (a.points) " pts" } }
                @if a.requirements.is_empty() {
                    " " span.unknown { "no requirements recorded" }
                } @else {
                    " " span.unknown {
                        (a.requirements.len()) " step"
                        @if a.requirements.len() != 1 { "s" }
                    }
                }
                @if !a.in_catalogue {
                    " " span.unknown { "· seen, not in the client's table" }
                }
            }
            @if !a.description.is_empty() { p.sub { (a.description) } }
            @if a.path.len() > 1 {
                p.sub { (a.path.join(" › ")) }
            }
            @if !a.requirements.is_empty() {
                ul { @for r in &a.requirements { li { (requirement(r, links)) } } }
            }
        }
    }
}
