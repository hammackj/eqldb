//! The front page, search, and the about page.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// The game's front page: what is on file, and what the site is about.
///
/// It used to reprint the first twenty zones and every quest underneath the
/// counts. Both are a whole section's list on a page whose job is to say
/// which sections exist — the "80 Zones" and "104 Quests" cards lead to the
/// real ones, kept sorted and filtered, so the copies were a second, worse
/// version of a page one click away and pushed everything after them down.
pub fn game_home(
    sections: &Sections,
    recent: &[(String, i64)],
    filled: &[(String, i64)],
    patches: &[eqldb_core::store::PatchSummary],
    // How many AAs /reincarnation lists; 0 hides its card. /artes has no
    // card: it is linked from the patch pages alone until artes ship.
    reincarnation: i64,
) -> Markup {
    html! {
        h1 { (SITE_GAME.label()) }

        @if sections.is_empty() {
            (empty("Nothing on file for this game yet."))
        } @else {
            // Every count is a way in. They were plain boxes, so a reader
            // looking at "258 AAs" had nothing to click and the only door on
            // the page was a sentence underneath about spells.
            .cards {
                // The third field is where the card leads, in full, rather
                // than a section name with a slash put in front of it:
                // Patches leads down this page and not to one of its own.
                @for (n, label, href) in [
                    (sections.items, "Items", "/items"),
                    // Beside Items, as in the bar. The count is released
                    // raids rather than stated ones, so this card appears
                    // when there is something behind it and not before.
                    (sections.raids, "Raids", "/raids"),
                    (sections.creatures, "Creatures", "/npcs"),
                    (sections.zones, "Zones", "/zones"),
                    // "Recipes" until 0.8. The number is what a skill has
                    // on file, and most of that is not a recipe: the client
                    // never says what went into a combine. The card carries
                    // the section's own name, as every other card does.
                    (sections.recipes, "Tradeskills", "/tradeskills"),
                    (sections.quests, "Quests", "/quests"),
                    (sections.aa, "AAs", "/aa"),
                    (sections.achievements, "Achievements", "/achievements"),
                    (sections.factions, "Factions", "/factions"),
                    (sections.spells, "Spells", "/spells"),
                    // Beside Spells: every row of it is a spell or an AA,
                    // and it counts the AAs. Released 22 Oct 2026.
                    (reincarnation, "Reincarnation AAs", "/reincarnation"),
                    // `#patches` until 0.16, which jumped to the list at
                    // the foot of this same page. There is a `/patches` now,
                    // and it says more than the footer can: strings and
                    // achievements as well as spells and files, so a patch
                    // that renamed a skill and moved no spell is not five
                    // zeroes. The footer stays -- it is the answer to "what
                    // changed lately", which is a front-page question.
                    (sections.patches, "Patches", "/patches"),
                ] {
                    @if n > 0 {
                        // Every card leads somewhere now. The empty arm stays
                        // for the next count that does not.
                        @if href.is_empty() {
                            .card { .n { (fmt::count(n as u64)) } .l { (label) } }
                        } @else {
                            a.card href=(href) {
                                .n { (fmt::count(n as u64)) } .l { (label) }
                            }
                        }
                    }
                }
            }
            @if sections.searchable() {
                p.sub { "Search above, or start from one of the counts." }
            }
        }

        // Items whose window was read, which is a page filling in rather
        // than a name appearing. Above "Recently added" because it is the
        // more interesting of the two: a key arrives off a loot log and puts
        // a name on an empty page, and this is the day that page became
        // worth opening. Hidden until something lands, which on a database
        // migrated to this column means the next batch --- nothing recorded
        // when the existing items were read, so nothing here claims to know.
        @if !filled.is_empty() {
            h2 { "Recently filled in" }
            p.sub { "Items whose stats arrived, from a screenshot of the \
                     window or from the game's own item record. Most were \
                     named here earlier, off a loot log, with nothing on the \
                     page but the name." }
            .wrap {
                table {
                    thead { tr { th { "Item" } th { "Read" } } }
                    tbody {
                        @for (name, at) in filled {
                            tr {
                                td { (item_link(name)) }
                                td { span.unknown { (fmt::date(*at)) } }
                            }
                        }
                    }
                }
            }
        }

        // What arrived most recently, which is the one thing a returning
        // reader cannot get from a count. The tradeskill list stood here and
        // said the same three skills every visit.
        @if !recent.is_empty() {
            h2 { "Recently added" }
            .wrap {
                table {
                    thead { tr { th { "Item" } th { "Added" } } }
                    tbody {
                        @for (name, at) in recent {
                            tr {
                                td { (item_link(name)) }
                                td { span.unknown { (fmt::date(*at)) } }
                            }
                        }
                    }
                }
            }
        }

        // Last on the page, and the only part of it about what the game did
        // rather than what it holds. One row a patch day, so a section of
        // its own in the bar was a lot of furniture for a short list — but
        // each row still leads to that patch's own page, which is where a
        // spell's history points.
        @if !patches.is_empty() {
            h2 id="patches" { "Patches" }
            .wrap {
                table {
                    thead { tr {
                        th { "Patch" }
                        th.num { "Spells added" }
                        th.num { "Spells changed" }
                        th.num { "Spells removed" }
                        th.num { "Files moved" }
                    } }
                    tbody {
                        @let twice = repeated_dates(patches.iter().map(|p| p.date.as_str()));
                        @for p in patches {
                            tr {
                                td {
                                    (patch_link(&p.label, &p.date,
                                                twice.contains(p.date.as_str())))
                                }
                                // Through `patch_count`, so a zero prints as
                                // the dash it does on /patches rather than as
                                // a figure. Three of these four columns are
                                // usually empty, and the patches with no
                                // client snapshot are empty in all four.
                                (patch_count(p.spells_added))
                                (patch_count(p.spells_changed))
                                (patch_count(p.spells_removed))
                                (patch_count(p.files_changed as usize))
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn search(q: &str, hits: &[Hit], pages: &[eqldb_core::store::PageHit]) -> Markup {
    html! {
        h1 { "Search" }
        p.sub { (hits.len()) " result" @if hits.len() != 1 { "s" } " for “" (q) "”" }

        @if hits.is_empty() && pages.is_empty() {
            (empty("Nothing on file by that name. A name only appears here once a parsed \
                    log has mentioned it."))
        } @else if !hits.is_empty() {
            .wrap {
                table {
                    thead { tr { th { "Name" } th { "Kind" } th.num { "Seen" } } }
                    tbody {
                        @for h in hits {
                            tr {
                                td {
                                    @match h.kind.as_str() {
                                        "item" => (item_link(&h.name)),
                                        "creature" => (npc_link(&h.name)),
                                        "zone" => (zone_link(&h.name)),
                                        // A spell is reached by id, since two
                                        // can share a name. Without one there
                                        // is no page to point at, so the name
                                        // is shown plainly rather than linked
                                        // somewhere it might not go.
                                        "spell" => @match h.id {
                                            Some(id) => (spell_link(id as u32, &h.name)),
                                            None => (h.name),
                                        },
                                        _ => (h.name),
                                    }
                                }
                                td { span.tag { (h.kind) } }
                                td.num { (fmt::count(h.weight.max(0) as u64)) }
                            }
                        }
                    }
                }
            }
        }
        (super::pages_found(pages))
    }
}

pub fn about(census: &Census, contributors: &[ContributorRecord], takes_uploads: bool) -> Markup {
    html! {
        h1 { "About the data" }
        p.sub { "Where it comes from, and what it does not mean." }

        // Only where there is somewhere to send one. Otherwise this is an
        // invitation to a page that answers 404, which is worse than no
        // invitation at all.
        @if takes_uploads {
            p.note {
                strong { "Played it yourself?" }
                " Your log has facts in it this site does not have. "
                a href="/upload" { "Send one" }
                " if you have an upload key."
            }
        }

        h2 { "Where it comes from" }
        p {
            "Logs and the game's own item data, read by "
            // Not a link: the parser is not published anywhere a reader could
            // follow to, and a link to nothing is worse than a name. It was
            // eqlparser until Dec 2026.
            strong { "Norrlog" }
            ", and screenshots of the game's own windows. Nothing is \
             inferred: a creature is here because somebody saw it, a drop \
             because somebody looted it."
        }
        p {
            "Two things are not read from logs. "
            strong { "Spells" }
            " come from the file the client ships, so a spell page is that \
             table's own numbers. It holds every spell the engine has ever \
             had, so the list shows only the ones a character here can reach \
             and says how many it left out."
        }
        p {
            strong { "Item stats" }
            " come two ways. Screenshots of the client's own tooltip, read \
             one item at a time by somebody who had the item in front of them; \
             and the item record the game server sends when an item is seen, \
             which Norrlog keeps. Where both exist the screenshot wins, except \
             on what the record states outright and a later patch can change: \
             slot, size, weight, damage, delay, classes, races and stats. A \
             record carries no lore and no value, and only a screenshot shows \
             them."
        }
        p {
            "So an item can be here with no stats at all. Something dropped \
             it, sold it, made it or carried it, which is how the site knows \
             it exists, and nobody has photographed it yet. A page with no \
             tooltip on it is that: not an item with nothing on it."
        }

        h2 { "What a drop count is" }
        p {
            "A loot line names the corpse, so a sighting is solid. The \
             denominator is not: kills are counted whether or not the corpse \
             was looted, so sightings over kills is a "
            strong { "floor" }
            ". Both numbers are shown and no rate is published as measured."
        }

        h2 { "What is kept apart" }
        ul {
            li {
                strong { "Test servers." }
                " A different game: costs, drops and tuning all move before \
                 they go live. Excluded at export."
            }
            li {
                strong { "The two games." }
                " EverQuest and EverQuest Legends share a client and a log \
                 format, so two logs are indistinguishable line by line. The \
                 tag comes from the install being followed and cannot be \
                 recovered later, so a log parsed without one is filed as "
                em { "unattributed" }
                " rather than guessed at."
            }
            li {
                strong { "Merchants." }
                " Prices are per vendor, never averaged: faction and location \
                 change what you pay."
            }
            li {
                strong { "Instances." }
                " A group instance at tier 3 is a different fight from the \
                 open world one."
            }
            li {
                strong { "Contributors." }
                " Re-uploading replaces that contributor's data rather than \
                 adding to it, so nobody's counts drift upward by exporting \
                 twice."
            }
        }

        h2 { "What is deliberately absent" }
        ul {
            li { "Log file paths. A log is identified by a hash." }
            li {
                "Anything typed in chat. Tells, guild and group chat are \
                 parsed locally and never leave the machine."
            }
            li {
                "Derived rates. Counts and their denominators travel; the \
                 division is left to whoever can say what they mean by it."
            }
        }

        h2 { "Who contributed" }
        @if contributors.is_empty() {
            (empty("Nobody yet."))
        } @else {
            // One row each, not one per bundle. This was every bundle on
            // file — 118 rows, 115 of them one person's, each with a hash and
            // two timestamps — which is an audit log rather than a credit,
            // and a reader wanting to know where the data came from had to
            // count. A bundle is replaced wholesale on every export, so the
            // number of them measures how often somebody refreshed and not
            // how much they gave.
            .wrap {
                table {
                    thead { tr { th { "Contributor" } th { "Since" } th { "Latest" } } }
                    tbody {
                        @for c in contributors {
                            tr {
                                td {
                                    (c.contributor)
                                    // Not a person. Saying so here is the
                                    // difference between crediting somebody
                                    // and crediting the game's own files.
                                    @if c.is_client {
                                        " " span.unknown { "the game's own files" }
                                    }
                                }
                                td { (fmt::date(c.first_at)) }
                                td { (fmt::date(c.last_at)) }
                            }
                        }
                    }
                }
            }
            p.sub {
                "eqldb " (env!("CARGO_PKG_VERSION")) ". A contributor sends one \
                 bundle holding everything they assert, and it replaces what \
                 they sent before, so this is who the site stands on rather \
                 than a list of deliveries."
            }
        }

        @if census.drop_sightings > 0 || census.kills > 0 {
            p.sub {
                "Holding " (fmt::count(census.drop_sightings as u64)) " drop sightings against "
                (fmt::count(census.kills as u64)) " recorded kills, from "
                (census.logs) " log" @if census.logs != 1 { "s" } "."
            }
        } @else {
            p.sub { "Holding " (census.logs) " log" @if census.logs != 1 { "s" } "." }
        }
    }
}
