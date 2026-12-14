//! Factions: what moves them, and how far they run.
//!
//! The starting standing is a fact about the game — race, class and
//! deity each shift it and the three add together — while everything
//! below it is what somebody has actually done. A faction nobody has
//! moved still has a page, because the client's own table says it
//! exists.

use super::*;

/// A table of faction movements, from either side.
///
/// `by_creature` picks which column leads: a creature's page names the
/// factions its death moves, a faction's page names the creatures that move
/// it. The rest is the same table because it is the same fact.
pub(super) fn faction_block(rows: &[FactionRow], by_creature: bool) -> Markup {
    html! {
        h2 { @if by_creature { "Faction" } @else { "What moves it" } }
        .wrap {
            table {
                thead { tr {
                    th { @if by_creature { "Faction" } @else { "Creature" } }
                    th { "Where" }
                    th.num { "Adjustment" }
                    // No kills column. It counts how often whoever was
                    // logging killed the thing, which is a fact about them
                    // rather than about the faction the kill moves -- and
                    // the adjustment beside it already carries how many
                    // times each figure was seen, where it varies.
                } }
                tbody {
                    @for r in rows {
                        tr {
                            td {
                                @if by_creature {
                                    (faction_link(&r.faction))
                                } @else {
                                    // The row carries the zone the hit was
                                    // taken in, so it links to that creature
                                    // rather than to the pooled name.
                                    (npc_in_zone_link(&r.zone, &r.creature))
                                }
                            }
                            td.whole {
                                @if r.zone.is_empty() { span.unknown { "—" } }
                                @else { (zone_link(&r.zone)) }
                            }
                            td.num {
                                @for (i, a) in r.adjustments.iter().enumerate() {
                                    @if i > 0 { span.unknown { " / " } }
                                    span style=(if a.amount < 0 { "color:var(--red)" }
                                                else { "color:var(--green)" }) {
                                        @if a.amount > 0 { "+" } (a.amount)
                                    }
                                    @if r.varies() { span.unknown { " ×" (a.times) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
pub fn faction_list(rows: &[FactionSummary]) -> Markup {
    html! {
        // The category is the faction window's tab. This client gives exactly
        // one, named "EverQuest", so the column would carry no information and
        // would read on a Legends page as "this faction is the other game's" —
        // the confusion the shared client causes everywhere else here. Shown
        // only if the client ever ships real tabs, rather than deleted.
        @let tabs = rows.iter().filter(|f| !f.category.is_empty())
                        .map(|f| f.category.as_str())
                        .collect::<std::collections::BTreeSet<_>>();
        @let show_tab = tabs.len() > 1;
        h1 { "Factions" }
        @if rows.is_empty() {
            (empty("No factions on file for this game."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Faction" }
                        @if show_tab { th { "Where" } }
                        th.num { "Start varies by" }
                        th.num { "Creatures" } th.num { "Turn-ins" }
                        th.num { "Raise it" } th.num { "Lower it" }
                    } }
                    tbody {
                        @for f in rows {
                            tr {
                                td {
                                    // No mark for a faction the client's own
                                    // table does not list. `Clan Grikbar` and
                                    // `Frogloks of Kunark` are named by the
                                    // client itself, in the line that says
                                    // your standing with them moved, and the
                                    // catalogue simply does not carry them.
                                    // A faction the game adjusted is a
                                    // faction; the tag said otherwise on the
                                    // only two rows it ever appeared on.
                                    (faction_link(&f.name))
                                }
                                @if show_tab {
                                    td {
                                        @if f.category.is_empty() { span.unknown { "—" } }
                                        @else { (expansion_label(&f.category)) }
                                    }
                                }
                                // How many races, classes and deities the
                                // client gives a starting figure for. A high
                                // number means who you are matters here.
                                td.num { @if f.starts == 0 { span.unknown { "—" } }
                                         @else { (f.starts) } }
                                td.num { @if f.creatures == 0 { span.unknown { "—" } }
                                         @else { (f.creatures) } }
                                td.num { @if f.items == 0 { span.unknown { "—" } }
                                         @else { (f.items) } }
                                td.num { @if f.raises == 0 { span.unknown { "—" } }
                                         @else { span style="color:var(--green)" { (f.raises) } } }
                                td.num { @if f.lowers == 0 { span.unknown { "—" } }
                                         @else { span style="color:var(--red)" { (f.lowers) } } }
                            }
                        }
                    }
                }
            }
        }
    }
}
/// A standing figure, coloured by which way it points. Zero is left uncoloured
/// because it is the absence of a modifier rather than a neutral one.
pub(super) fn standing(n: i64) -> Markup {
    html! {
        @if n == 0 { span.unknown { "0" } }
        @else {
            span style=(if n < 0 { "color:var(--red)" } else { "color:var(--green)" }) {
                (fmt::signed(n))
            }
        }
    }
}
pub fn faction(
    name: &str,
    rows: &[FactionRow],
    quests: &[QuestView],
    turnins: &[TurnInRow],
    profile: Option<&FactionProfile>,
) -> Markup {
    // Both halves, so the count above the page agrees with the tables on it.
    let raise = rows.iter().filter(|r| r.peak() > 0).count()
        + turnins.iter().filter(|t| t.peak() > 0).count();
    let lower = rows.iter().filter(|r| r.peak() < 0).count()
        + turnins.iter().filter(|t| t.peak() < 0).count();
    html! {
        h1 { (name) }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            @if let Some(p) = profile {
                @let _: () = parts.push(html! {
                    "standing runs " (fmt::signed(p.floor)) " to " (fmt::signed(p.ceiling))
                });
            }
            @let _: () = parts.push(html! {
                (raise) " raise it, " (lower) " lower it"
            });
            (dotted(parts))
        }

        // What maxing it is worth. 82 of the 185 have one, and for 53 of
        // those the faction page has nothing observed on it at all — so this
        // is the only thing on the page that says the standing leads anywhere.
        @if let Some(p) = profile {
            @if let Some((ach, points)) = &p.achievement {
                // Not by name. All 82 are titled exactly after the faction
                // whose page this is, so printing it gives "Maxing it earns
                // Bloodsabers" on the Bloodsabers page — which reads as
                // nonsense the moment the achievements section is not
                // released and the link goes away. What is worth saying is
                // that one exists and what it pays.
                p {
                    "Maxing it earns " (achievement_link_labelled(ach, "an achievement"))
                    @if *points > 0 { " · " (points) " points" }
                }
            }
        }

        // Where a character stands before playing at all. The client states
        // it and no log ever could: a log carries the one row belonging to
        // the character who wrote it, and this is all sixteen of each.
        @if let Some(p) = profile {
            @if !p.starting.is_empty() {
                h2 { "Where you start" }
                p.sub {
                    "Before any kill or hand-in. Race, class and deity each "
                    "shift it, and the three add together."
                }
                @for (kind, label) in [("race", "By race"), ("class", "By class"),
                                       ("deity", "By deity"), ("unknown", "Unplaced")] {
                    @let band: Vec<&FactionStart> =
                        p.starting.iter().filter(|s| s.kind == kind).collect();
                    @if !band.is_empty() {
                        h3 { (label) }
                        p {
                            @for (i, s) in band.iter().enumerate() {
                                @if i > 0 { " · " }
                                (s.who) " " (standing(s.adjust))
                            }
                        }
                    }
                }
            }
        }

        @if !quests.is_empty() {
            h2 { "Quests that touch it" }
            ul {
                @for q in quests {
                    li {
                        (quest_link(&q.name, &quests::split_unless_task(&q.name, q.task).title))
                        @if !q.reward.is_empty() { " " span.unknown { "for " (q.reward) } }
                    }
                }
            }
        }

        @if !turnins.is_empty() { (turnin_block(turnins, TurnInBy::Faction)) }

        @if rows.is_empty() && turnins.is_empty() {
            (empty("Nothing on file moves this faction."))
        } @else if !rows.is_empty() {
            (faction_block(rows, false))
        }
    }
}
