//! The creature editor: the three things nothing else can say.
//!
//! # What a log cannot state, and a photograph cannot either
//!
//! **The subtitle.** `Klok Rento` is what the merchant's window prints; that
//! he sells smithing supplies is not printed anywhere. The cartographer
//! convention had a slot for it and 11 of the 184 markers on file carry one --
//! the `-- EQLDB --` macros state a *kind* and have nowhere to write a role,
//! so 156 of the 167 creatures with a pin have no subtitle at all. This is
//! where somebody adds one afterwards.
//!
//! **Where it actually stands.** A marker's position is a `/loc` typed by
//! somebody standing next to the thing, so it is a body's width out by
//! construction and a few are further -- the reading is taken after the hail,
//! and the hail happens while you are still walking. Nothing downstream can
//! correct that, because nothing downstream knows where the creature was as
//! opposed to where the player was.
//!
//! **Which picture shows it.** There were seven creature portraits, each of
//! them a file somebody put in `assets/creatures/` over SSH.
//!
//! # A placement replaces, it does not join
//!
//! Saving a position hides every observation of that creature in that zone.
//! That is what "tweak the position" means: a second pin four feet from the
//! first is a duplicate, not a correction. The observations are untouched --
//! they are still the contributor's rows and still in the bundle they came
//! from -- and this page lists the ones a placement is standing in front of,
//! so it is a decision somebody can see rather than a disappearance.
//!
//! The cost of the simpler rule is that a spawn point photographed *after* a
//! placement is hidden too. That is why the list is here.

use super::*;
use eqldb_core::store::{NpcNote, NpcSpot};

/// How many positions the form offers.
///
/// Sized from the data: the most-marked creature on file has two pins, and
/// the generic spawns that would want more -- Befallen's five
/// `a shadowknight` -- are not what anybody writes a subtitle for. Six is
/// headroom, and a blank row costs nothing.
pub const NPC_SPOT_ROWS: usize = 6;

/// One creature an editor can write about.
pub struct NpcChoice {
    pub name: String,
    pub zone: String,
    /// Whether a note already exists, so the list can say which are done.
    pub noted: bool,
}

/// An observation this placement is standing in front of.
///
/// Listed rather than passed over: hiding a contributor's reading is a real
/// consequence of pressing save, and a page that did it silently would be
/// deciding on somebody's behalf.
pub struct Superseded {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub role: String,
}

/// What the editor is looking at.
pub struct NpcSubject<'a> {
    pub name: &'a str,
    pub zone: &'a str,
    /// The note as it stands, or a blank one.
    pub note: &'a NpcNote,
    /// Where the site places it now. Empty until somebody has.
    pub placed: &'a [NpcSpot],
    /// What a contributor observed, whether or not it is currently drawn.
    pub observed: &'a [Superseded],
    /// Whether `observed` is currently hidden by `placed`.
    pub hidden: bool,
    /// Pictures this site holds, by key and the name they were sent under.
    pub shots: &'a [(String, String)],
}

/// The creature editor.
pub fn npc_editor(csrf: &Csrf, subject: Option<&NpcSubject<'_>>, choices: &[NpcChoice]) -> Markup {
    let n = subject.map(|s| s.note);
    let txt = |f: fn(&NpcNote) -> &str| n.map(f).unwrap_or("");
    let spot = |i: usize| -> Option<NpcSpot> { subject.and_then(|s| s.placed.get(i)).copied() };
    html! {
        h1 { "Creature editor" }
        p.sub {
            "The subtitle a merchant's window never prints, where the thing
             actually stands, and a photograph of it. 156 of the 167 creatures
             with a pin on the map have no subtitle: the macro that marks them
             states what kind of thing it is and has nowhere to write what it
             is for."
        }

        @if let Some(s) = subject {
            form.filters method="post" action="/admin/npc-editor" {
                (csrf.field())
                // Which page this note belongs to. Hidden rather than
                // editable: renaming the creature here would file the note
                // against a page that does not exist, and the way to write
                // about a different creature is to open a different one.
                input type="hidden" name="name" value=(s.name);
                input type="hidden" name="zone" value=(s.zone);
                h2 { (s.name) @if !s.zone.is_empty() { " in " (s.zone) } }

                label {
                    "Subtitle "
                    input type="text" name="role" style="min-width:30ch"
                          value=(txt(|x| &x.role))
                          placeholder="Banker, Smithing Supplies, Berserker Guildmaster";
                }
                label {
                    "It is a "
                    select name="kind" {
                        @for (v, label) in [("npc", "creature you can talk to"),
                                            ("craft", "station you use — a forge, a loom")] {
                            option value=(v) selected[txt(|x| &x.kind) == v
                                                       || (v == "npc" && txt(|x| &x.kind).is_empty())] {
                                (label)
                            }
                        }
                    }
                }
                span.break {}
                label {
                    "Notes "
                    textarea name="note" rows="3" style="min-width:60ch" {
                        (txt(|x| &x.note))
                    }
                }
                span.break {}

                .wrap {
                    table {
                        thead { tr {
                            th { "Where it stands, in map coordinates" }
                            th { "x" } th { "y" } th { "z" }
                        } }
                        tbody {
                            @for i in 0..NPC_SPOT_ROWS {
                                tr {
                                    td.unknown { (format!("position {}", i + 1)) }
                                    @for (col, v) in [
                                        ("x", spot(i).map(|p| p.x)),
                                        ("y", spot(i).map(|p| p.y)),
                                        ("z", spot(i).map(|p| p.z)),
                                    ] {
                                        td {
                                            input type="text" inputmode="decimal"
                                                  name=(format!("{}{}", col, i + 1))
                                                  style="width:12ch"
                                                  value=(v.map(|f| format!("{f:.2}"))
                                                          .unwrap_or_default());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                p.sub {
                    "Leave every row blank and the observations below stay as
                     they are, which is what an edit that is only a subtitle
                     wants. Fill any in and they replace the observations for
                     this creature in this zone — a pin beside the one it
                     corrects is a duplicate, not a correction."
                }

                span.break {}
                .wrap {
                    table {
                        thead { tr { th { "Photographs, by the name they were sent under" } } }
                        tbody {
                            @for i in 0..3 {
                                tr { td {
                                    input type="text" name=(format!("shot{}", i + 1))
                                          list="shot-names" style="min-width:40ch"
                                          value=(n.and_then(|x| x.shots.get(i))
                                                  .map(String::as_str).unwrap_or(""));
                                } }
                            }
                        }
                    }
                }
                datalist #shot-names {
                    @for (key, name) in s.shots {
                        option value=(key) { (name) }
                    }
                }
                p.sub {
                    "The first is the portrait beside the heading; the rest go
                     under the page. "
                    strong { "Attaching a picture publishes it." }
                    " Nothing else this site has been sent is reachable without
                     a sign-in, and taking it off this list takes it back."
                }

                span.break {}
                button type="submit" { "State it" }
            }

            @if !s.observed.is_empty() {
                h2 { "What was observed" }
                p.sub {
                    @if s.hidden {
                        "Standing behind the placement above, and not drawn on
                         the map or the creature's page. Still on file, and
                         still in the bundle it came from — clearing every
                         position above brings them back."
                    } @else {
                        "What a contributor walked to and wrote down. This is
                         what the map draws today."
                    }
                }
                .wrap {
                    table {
                        thead { tr { th { "x" } th { "y" } th { "z" } th { "Recorded as" } } }
                        tbody {
                            @for o in s.observed {
                                tr {
                                    td { (format!("{:.2}", o.x)) }
                                    td { (format!("{:.2}", o.y)) }
                                    td { (format!("{:.2}", o.z)) }
                                    td {
                                        @if o.role.is_empty() { span.unknown { "—" } }
                                        @else { (o.role) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } @else {
            p.sub {
                "Pick a creature. These are the ones with a pin on a map, which
                 is what a subtitle and a position are about."
            }
        }

        h2 { @if subject.is_some() { "Other creatures with a pin" }
             @else { "Creatures with a pin" } }
        @if choices.is_empty() {
            (empty("Nothing on the map yet."))
        } @else {
            .wrap {
                table {
                    thead { tr { th { "Creature" } th { "Zone" } th { "Subtitle" } th { } } }
                    tbody {
                        @for c in choices {
                            tr {
                                td { (c.name) }
                                td { (zone_link(&c.zone)) }
                                td {
                                    @if c.noted { "written" }
                                    @else { span.unknown { "none" } }
                                }
                                td {
                                    a href=(format!("/admin/npc-editor?npc={}&zone={}",
                                                    enc(&c.name), enc(&c.zone))) {
                                        @if c.noted { "edit" } @else { "write one" }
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
