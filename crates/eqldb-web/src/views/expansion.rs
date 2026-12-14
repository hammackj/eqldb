//! Expansions and servers.
//! Moved out of views.rs by EQLDB-204.

use super::*;

pub fn expansions(rows: &[eqldb_core::store::ExpansionView]) -> Markup {
    let total: u64 = rows.iter().map(|e| e.zones).sum();
    html! {
        h1 { "Expansions" }
        p.sub {
             (rows.len())
            @if rows.len() == 1 { " expansion, " } @else { " expansions, " }
            (total) " zones"
        }
        // No table. One expansion makes a three-column list of one row, and
        // the note under it explained a "Known here" column that a reader can
        // see the whole of in the subtitle above. The page that has something
        // to say is the expansion's own.
        @for e in rows {
            p {
                (section_link("expansions", expansion_url(&e.name),
                              expansion_label(&e.name)))
                // Separated the way every other subtitle on the site is. This
                // read "Classic — 80 zones, 39 with something on file.
                // Released 2026-07-28." — an em dash, a comma, and two full
                // stops doing the work of one separator, and none of it the
                // idiom the expansion's own page uses two lines away.
                " · " (e.zones) " zones"
                @if !e.released.is_empty() {
                    @if e.out { " · released " } @else { " · releases " }
                    (e.released)
                }
            }
        }
    }
}

/// One expansion, and the zones that came with it.
pub fn expansion(p: &eqldb_core::store::ExpansionPage) -> Markup {
    let base = p.name == "EverQuest";
    html! {
        h1 { (expansion_label(&p.name)) }
        p.sub {
             (p.zones.len()) " zones"
            // The day it launched. Stated rather than observed — no log
            // could tell you this — so it sits with the other facts about
            // the expansion rather than among the counts.
            @if !p.released.is_empty() {
                @if p.out { " · released " } @else { " · releases " }
                (p.released)
            }
        }
        // What Classic is here, which is not what it is in the other game.
        // A reader arriving from a spell filter or an AA row has been shown
        // the word and deserves to know it covers everything rather than
        // being one era among many -- until the first expansion is out, when
        // it is the original world and nothing more.
        @if base && p.later_out {
            p {
                "The original world, as " (SITE_GAME.label()) " launched it. \
                 The " (p.zones.len()) " zones below are the game's own roster, \
                 taken from its "
                (section_link("achievements", "/achievements".into(), "Traveler achievements"))
                ", less those a later expansion brought."
            }
        }
        @if base && !p.later_out {
            p {
                "Everything in " (SITE_GAME.label()) " is Classic. The game runs \
                 the original world and has released no expansion since, so \
                 every zone, creature, item and spell on this site belongs to \
                 it. The word marks a beginning rather than a division."
            }
            p {
                "The " (p.zones.len()) " zones below are the game's own roster, \
                 taken from its "
                (section_link("achievements", "/achievements".into(), "Traveler achievements"))
                ". The same list, grouped by continent, is on "
                (section_link("zones", "/zones".into(), "the zones page"))
                "."
            }
        }
        // A later expansion, from its announcement. The facts the publisher
        // stated, and the zones: the ones it named first, and the rest as the
        // game's own roster files them under the expansion's continent.
        @if p.name == "Rulers of Kunark" {
            p {
                (expansion_label(&p.name)) " is " (SITE_GAME.label()) "'s first \
                 expansion: 27 zones for levels 1 to 55, every one revamped, \
                 with Chardok rebuilt as a raid and Karnor's Castle a new one."
            }
        }
        ul.zonelist {
            @for z in &p.zones {
                li {
                    @if z.known {
                        (zone_link(&z.zone))
                    } @else {
                        span.unknown { (z.zone) }
                    }
                }
            }
        }
        // No note. It explained a catalogue this page no longer reads: the
        // zones are the game's own roster now, not eqrng.com's list, so the
        // Commonlands mismatch it warned about is not a thing that can happen
        // here. A greyed name means nothing has been seen there, which the
        // page shows without saying.
    }
}

pub fn servers(rows: &[eqldb_core::store::ServerView]) -> Markup {
    html! {
        h1 { "Servers" }
        p.sub {
             (rows.len()) " servers"
        }

        .wrap {
            table {
                thead {
                    tr {
                        th { "Server" }
                        th { "Ruleset" }
                        th { "Expansion" }
                        th { "Loot" }
                        th { "Trade" }
                        th { "True Box" }
                        th { "Subscription" }
                    }
                }
                tbody {
                    @for s in rows {
                        tr {
                            // Not a link. It used to point at `?s=<server>`,
                            // a filter this page does not implement, so every
                            // name on it led back to the same list.
                            td { (s.display) " " span.unknown { (s.server) } }
                            td { (s.client_ruleset) }
                            td { (s.expansion) }
                            td {
                                @if s.random_loot { span.tag { "randomised" } }
                                @else { span.unknown { "standard" } }
                            }
                            td {
                                @if s.free_trade { span.tag { "free trade" } }
                                @else { span.unknown { "—" } }
                            }
                            td { @if s.true_box { "yes" } @else { span.unknown { "no" } } }
                            td { @if s.all_access { "yes" } @else { span.unknown { "no" } } }
                        }
                    }
                }
            }
        }

        h2 { "What the rulesets mean" }
        // Only the ones this game runs. The list used to carry EverQuest's
        // whole set — Timelocked, PoP-Locked, Level Locked, Evolving,
        // Players' Choice, Resource Hunter, Randomized Loot, Roleplaying
        // Preferred, PvP — which are rulesets of the other game that shares
        // this client, and none of which any Legends server has. Explaining
        // Frostreaver's voting rules on a site that holds eight classic
        // servers was answering a question nobody reading it could ask.
        //
        // The subscription column is headed "Subscription", not "All Access".
        // That is the brand name of EverQuest's subscription and this game
        // does not use it — the column asks whether a server is subscribers
        // only, which is a real question about a server whatever the product
        // is called. The glossary entry that explained the other game's
        // product is what went, not the column.
        dl.rulesets {
            dt { "Standard" }
            dd { "The game's own loot tables: this creature drops these things. \
                  Every Legends server runs them, so their sightings pool: a \
                  drop seen on one is evidence about all of them." }
            dt { "True Box" }
            dd { "One client per machine. It is a rule about how many characters \
                  a player can run at once and changes nothing about what drops, \
                  but it is the rule every server here plays by and the client \
                  states it, so the column says so." }
            dt { "European" }
            dd { "A server hosted for European play. Same rules, same loot; the \
                  difference is where it is and who is awake on it." }
            // The column that used to be headed "All Access", which is the
            // brand name of the other game's product. What the column asks is
            // a real question about a server whatever the product is called.
            dt { "Subscription" }
            dd { "Whether the server is for subscribers only. It is about who \
                  may enter rather than about anything that drops there, and \
                  no Legends server is marked for it today." }
        }

    }
}
