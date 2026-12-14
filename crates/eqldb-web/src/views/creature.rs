//! The creature page, and the bestiary list.
//!
//! Everything here is written to say what it does not know. A drop
//! rate is a floor because kills are counted whether or not the corpse
//! was looted; a health median disappears rather than mixing two
//! contributors' samples; a spawn note distinguishes "nobody has
//! timed this" from "it is the game's ordinary six minutes", which is
//! the whole reason the kind and the number are separate fields.

use super::*;

/// Which of them did you mean.
///
/// Shown where one name stands in more than one zone, which is 85 creatures
/// of 1,152. It is a question rather than a redirect because the site does
/// not know that they are the same creature, and where it has evidence the
/// evidence often says they are not: `a goblin warrior` measures 94-224
/// health in Misty Thicket and 995-1,340 in Najena, `Tentacle Terror` in
/// Najena casts spells `a tentacle terror` in Unrest never casts.
///
/// The kill counts are on the rows because they are how a reader picks: the
/// zone somebody has actually fought this in is the page with something on
/// it, and a zone with one kill is a sighting rather than a page.
pub fn creature_zones(name: &str, zones: &[(String, u64)]) -> Markup {
    html! {
        h1 { (name) }
        p.sub {
            "Filed in " (zones.len()) " zones. They share a name and the site "
            "has no evidence they are one creature — where two of these can be "
            "compared, they often are not."
        }
        .wrap {
            table {
                thead { tr { th { "Zone" } th.num { "Kills on file" } } }
                tbody {
                    @for (zone, kills) in zones {
                        tr {
                            td {
                                a href=(npc_in_zone_url(zone, name)) { (zone) }
                                span.unknown { " — " (name) " as filed there" }
                            }
                            td.num {
                                @if *kills == 0 { span.unknown { "—" } }
                                @else { (fmt::count(*kills)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One item a creature drops, expanding to the grades it was seen at.
///
/// The same shape as a zone's loot for the same reason: five grades of one
/// sword is one sword, and listing them flat buries everything else the
/// creature drops under repetitions of a single name.
pub(super) fn creature_drop_row(d: &eqldb_core::store::CreatureDrop, kills: u64) -> Markup {
    // One grade has nothing to reveal — the grade itself fits in the row, so
    // an expander would open only to repeat what the summary already said.
    html! {
        @if d.grades.len() <= 1 {
            .loot-row {
                span {
                    (item_link(&d.item))
                    @if let Some(g) = d.grades.first() {
                        @if g.tier > 0 { " " span.tag { (grade(g.tier)) } }
                    }
                }
                span.num { (fmt::count(d.looted)) }
                span.num { (fmt::count(d.quantity)) }
                span { span.floor { (fmt::drop_floor(d.looted, kills)) } }
            }
        } @else {
            details.loot {
                summary {
                    span { (item_link(&d.item)) }
                    span.num { (fmt::count(d.looted)) }
                    span.num { (fmt::count(d.quantity)) }
                    span {
                        span.floor { (fmt::drop_floor(d.looted, kills)) }
                        " " span.from { "· " (d.grades.len()) " grades" }
                    }
                }
                .loot-sources {
                    @for g in &d.grades {
                        .loot-source {
                            span { span.tag { (grade(g.tier)) } }
                            span.num { (fmt::count(g.looted)) }
                            // Zero is not none. The fold records how often
                            // each grade dropped and not how many items each
                            // drop was, and a grade cannot have been looted
                            // without an item — so nothing is claimed.
                            span.num {
                                @if g.quantity > 0 { (fmt::count(g.quantity)) }
                                @else { span.unknown { "—" } }
                            }
                            span.unknown { (fmt::date(g.last_seen)) }
                        }
                    }
                }
            }
        }
    }
}
/// What the page says about a creature coming back.
///
/// Four quite different statements, and the reason they do not share a
/// sentence is that three of them are not durations. An instanced target has
/// no respawn time at all, a static one never dies, and an unknown is a
/// question nobody has answered — printing "—" for all three would tell a
/// reader they are the same kind of absence.
///
/// The default timer says so out loud. A reader who is not told that six
/// minutes is the game's ordinary figure rather than a measurement of *this*
/// creature will quote it as one.
pub(super) fn spawn_note(s: &eqldb_core::store::SpawnView) -> Markup {
    use eqldb_core::bundle::SpawnKind;
    html! {
        .note {
            @match s.kind {
                SpawnKind::Timed => {
                    strong { "Respawns on a timer." }
                    @if let Some(secs) = s.seconds {
                        " "
                        // The two cases have to read differently. A reader
                        // told "6 minutes" and not told it is the game's
                        // ordinary figure will quote it as a measurement of
                        // this creature — which is the whole reason the kind
                        // and the number are separate fields.
                        @if s.seconds_is_default {
                            "About " (duration(secs)) ", the ordinary Legends \
                             respawn. Nobody has timed this one."
                        } @else {
                            strong { (duration(secs)) "." }
                            " Established for this creature."
                        }
                    }
                }
                SpawnKind::Instanced => {
                    strong { "Not on a respawn timer at all." }
                    " An instanced target on a lockout."
                    @if let Some(l) = &s.lockout {
                        " It resets " strong { "on " (weekday(l.resets_weekday)) }
                        @if l.daily_kills > 0 {
                            ", with " (l.daily_kills) " daily kill"
                            @if l.daily_kills != 1 { "s" }
                            " on top of it"
                        }
                        "."
                    }
                }
                SpawnKind::Static => {
                    strong { "Does not respawn." }
                    " It stands where it stands and is not killed."
                }
                SpawnKind::Unknown => {
                    strong { "Not established." }
                    " Nobody here has timed this one."
                }
            }
            // `note` and `evidence` no longer render. They are the
            // maintainer's provenance — "On the coverage list because
            // hammackj.com resolves it against eqlwiki", "Quest NPC,
            // friendly, never killed. EQLDB-46." — and the second put a
            // ticket number on eight public creature pages. The asset keeps
            // them; a reader has no use for either.
        }
    }
}
/// A creature's photograph, as a filename.
///
/// Deterministic from the name so nothing has to be indexed: the file is
/// either on disk under `assets/creatures` or the page has no picture. Case
/// and punctuation go, because "Innoruuk`s Chosen" has a backtick in it and a
/// filename with one is a filename somebody will fight with.
pub fn creature_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}
pub fn creature(p: &CreaturePage, portrait: Option<&str>) -> Markup {
    // One heading per zone with its spawn points behind it. Five separate
    // "Befallen" entries is what the rows literally say and reads as a
    // stutter; the zone is the fact worth repeating once.
    let mut pins: Vec<(&str, Vec<&eqldb_core::store::CreatureMarker>)> = Vec::new();
    for s in &p.markers {
        match pins.last_mut() {
            Some((z, group)) if *z == s.zone => group.push(s),
            _ => pins.push((&s.zone, vec![s])),
        }
    }
    // The same grouping for kill positions, which are a different fact and
    // get their own section rather than being mixed in. See
    // `CreatureKillSpot`: a marker is one curated pin per spawn point, a spot
    // is one row per kill that happened to have a `/loc` beside it.
    let mut deaths: Vec<(&str, Vec<&eqldb_core::store::CreatureKillSpot>)> = Vec::new();
    for s in &p.spots {
        match deaths.last_mut() {
            Some((z, group)) if *z == s.zone => group.push(s),
            _ => deaths.push((&s.zone, vec![s])),
        }
    }
    html! {
        // Before the heading so it floats alongside everything below it.
        // Nothing here says the picture exists — the handler looked on disk,
        // because the filename is the name and there is nothing to index.
        @if let Some(src) = portrait {
            figure.portrait {
                img src=(src) alt=(format!("{} as the client draws it", p.name))
                    loading="lazy";
                figcaption { "Photographed in game." }
            }
        }
        h1 {
            (p.name)
            // The same two marks the zone list carries, so a reader coming
            // from it is not left wondering whether they clicked the right
            // thing. The spawn note below says far more about a raid target;
            // this is the version you can see without reading.
            @if p.spawn.as_ref().is_some_and(|s| s.kind == eqldb_core::bundle::SpawnKind::Instanced)
                || p.considered.as_ref().is_some_and(|c| c.raid) {
                " " span.tag style="border-color:var(--red);color:var(--red)" { "raid" }
            }
            @if p.considered.as_ref().is_some_and(|c| c.rare) {
                " " span.tag style="border-color:var(--gold);color:var(--gold)" { "rare" }
            }
        }
        // Which one this is. A page scoped to a zone is a different page from
        // the one pooling every zone of that name, and the reader has to be
        // able to see which they are on -- otherwise the two are
        // indistinguishable and the split is invisible.
        @if let Some(z) = &p.zone {
            p.sub.series { "In " (zone_link(z)) }
        }
        // The subtitle, which is the one thing on this page nothing in the
        // game says. A merchant's window names the merchant and not the shop;
        // "Smithing Supplies" is somebody who went there writing it down.
        @if let Some(n) = &p.note {
            @if !n.role.is_empty() {
                p.sub.role { strong { (n.role) } }
            }
        }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            @if let Some(c) = &p.considered {
                @if !c.levels.is_empty() {
                    @let _: () = parts.push(html! {
                        "Level "
                        @for (i, l) in c.levels.iter().enumerate() {
                            @if i > 0 { span.unknown { " / " } }
                            (l.level)
                            @if c.levels.len() > 1 { span.unknown { " ×" (l.times) } }
                        }
                    });
                }
            }
            // A forge has never been killed and never will be, so counting
            // the kills is noise rather than a fact about it.
            @if !p.markers.iter().any(|s| s.kind == "craft") {
                @let _: () = parts.push(html! {
                    (fmt::count(p.kills)) " kill" @if p.kills != 1 { "s" } " on file"
                    // Said, because a reader who adds up the places below and
                    // gets a smaller number is otherwise looking at a bug.
                    // It is not one: a death recorded before the log named a
                    // zone has nowhere to be filed, and the tally still
                    // counted it.
                    @if p.unplaced > 0 {
                        span.unknown {
                            " — " (fmt::count(p.unplaced)) " of them with no place recorded"
                        }
                    }
                });
            }
            (dotted(parts))
        }

        @if !pins.is_empty() {
            p.sub.spots {
                @if p.markers.iter().any(|s| s.kind == "craft") { "Stands in " }
                @else { "Seen standing in " }
                @for (i, (zone, points)) in pins.iter().enumerate() {
                    @if i > 0 { "; " }
                    // `zone_url`, not a hand-built path: it knows the
                    // zone's shortname where one is on file and its slug
                    // otherwise, and this line knew neither.
                    a href=(zone_url(zone)) {
                        (zone)
                    }
                    " at "
                    @for (j, s) in points.iter().enumerate() {
                        @if j > 0 { " · " }
                        // The client's own numbers, as the kill positions
                        // below and the hover card both print them. A marker
                        // is stored in map space -- map(x, y, z) = (-locY,
                        // -locX, locZ) -- and this line printed that
                        // untranslated, so the one page a reader comes to for
                        // "where is it" gave them a pair they cannot type
                        // into the game, beside a second pair further down
                        // that they can.
                        span.loc { (format!("{:.0}, {:.0}", -s.y, -s.x)) }
                        // The role is the one part of a marker no log line
                        // supplies — somebody stood there and decided what
                        // the thing is for.
                        @if !s.role.is_empty() { " " span.tag { (s.role) } }
                    }
                }
                @if p.markers.len() > pins.len() {
                    ". One position per spawn point: a name can cover several, \
                     and they are separate places rather than repeat readings of one."
                }
            }
        }

        // Where it was standing when it died.
        //
        // Its own section rather than folded into the line above, because it
        // is a different kind of claim. A marker is somebody deciding a place
        // is worth writing down; this is wherever the corpse happened to be,
        // recorded because a `/loc` fell near a kill in the log. Mixing them
        // would put a judgement and an accident under one heading.
        //
        // Nothing here dedupes or averages. Two readings twenty units apart
        // are two sightings, and whether that is one wandering spawn or two
        // spawn points is a question this cannot answer -- the answer changes
        // as more arrive.
        @if !deaths.is_empty() {
            h2 { "Where it was killed" }
            table.grid {
                thead {
                    tr {
                        th { "Zone" }
                        th { "Position" }
                        // The gap is the row's whole reliability and is a
                        // column rather than a footnote. A one-second reading
                        // is a corpse; a nine-second one is where somebody
                        // had walked to by the time they typed. Hiding the
                        // difference would assert they are worth the same.
                        th { "Read" }
                    }
                }
                tbody {
                    @for (zone, points) in &deaths {
                        @for (j, sp) in points.iter().enumerate() {
                            tr {
                                td {
                                    // The zone once per run, as the markers
                                    // line does: five "Befallen" rows is what
                                    // the data says and reads as a stutter.
                                    @if j == 0 {
                                        a href=(zone_url(zone)) {
                                            (zone)
                                        }
                                    }
                                }
                                td {
                                    span.loc {
                                        // The client's own numbers. A
                                        // position is stored in map space --
                                        // map(x, y, z) = (-locY, -locX, locZ)
                                        // -- and a reader comparing this
                                        // against their own /loc needs it the
                                        // way the client prints it.
                                        (format!("{:.2}, {:.2}, {:.2}", -sp.y, -sp.x, sp.z))
                                    }
                                }
                                td {
                                    @if sp.gap == 0 { "same second" }
                                    @else { (sp.gap) "s after" }
                                }
                            }
                        }
                    }
                }
            }
            p.sub {
                // Plain, not in backticks. Those are markdown and mean
                // nothing in HTML; the site writes "/loc" as itself
                // everywhere else it appears in prose.
                "A position is a /loc typed within ten seconds of the kill, so it \
                 is where the player was standing rather than exactly where the \
                 corpse lay. The gap is how long after. Repeat readings at one \
                 place are kept as separate rows: several spawn points is the \
                 answer rather than noise to smooth away."
            }
        }

        // Nothing has ever been seen to kill it and nothing has ever dropped
        // from it, so the page is a marker and whatever the marker knew. Said
        // out loud, because a page with no numbers on it otherwise reads as a
        // creature nobody has fought rather than as a thing nobody fights.
        @if p.kills == 0 && p.drops.is_empty() && !p.markers.is_empty() {
            @let station = p.markers.iter().any(|s| s.kind == "craft");
            // The note's subtitle is already under the heading, so it is not
            // repeated here. This is the marker's own, from a cartographer
            // tag, for a creature nobody has written a note about.
            @let roles: Vec<&str> = p.markers.iter()
                .map(|s| s.role.as_str()).filter(|r| !r.is_empty()).collect();
            @let said = p.note.as_ref().is_some_and(|n| !n.role.is_empty());
            // The paragraph that used to stand here for anything that was not
            // a crafting station explained that a creature with no kills and
            // no drops had been walked up to rather than fought. It was four
            // lines saying the page has no numbers on it, which the page
            // already shows by having none. The role is what it was worth,
            // and it is a fact and one line — so a page with neither a
            // station nor a role now says nothing rather than an empty box.
            @if station || (!roles.is_empty() && !said) {
                .note {
                    @if station {
                        strong { "A crafting station, not a creature. " }
                        "A forge or an oven is an object that stands in a place. \
                         It is here because it has a position worth publishing \
                         and the map wants it, not because anybody could fight it."
                    }
                    @if !roles.is_empty() && !said {
                        @if station { " " }
                        "Recorded as " strong { (roles[0]) } "."
                    }
                }
            }
        }

        // What somebody wrote down that no window states and no log says.
        // Under the facts rather than over them: the page's first job is what
        // was observed, and this is a person's account of it.
        @if let Some(n) = &p.note {
            @if !n.note.is_empty() {
                .note {
                    @for para in n.note.split("\n\n") {
                        @if !para.trim().is_empty() { p { (para.trim()) } }
                    }
                }
            }
            // The first picture is the portrait, drawn beside the heading.
            // The rest are here, because a second photograph of a merchant is
            // evidence rather than decoration.
            @if n.shots.len() > 1 {
                h2 { "Photographs" }
                .shots {
                    @for k in n.shots.iter().skip(1) {
                        img src=(format!("/npc-shot/{k}")) loading="lazy"
                            alt=(format!("{} in game", p.name))
                            style="max-width:100%";
                    }
                }
            }
        }

        // The game's own answer to "is this one worth killing". 46 Hunter
        // achievements name 268 creatures between them and it is the only
        // enumeration of named mobs Legends has — so a creature that is on
        // one should say so, and the achievement section being shut is no
        // reason to hide the fact.
        @if !p.hunters.is_empty() {
            p.sub {
                "Counts toward "
                @for (i, h) in p.hunters.iter().enumerate() {
                    @if i > 0 { ", " }
                    (section_wrap("achievements", achievement_url(h),
                                  html! { strong { (h) } }))
                }
            }
        }

        @if let Some(s) = &p.spawn {
            (spawn_note(s))
        }

        @if !p.faction.is_empty() { (faction_block(&p.faction, true)) }
        @if !p.turnins.is_empty() { (turnin_block(&p.turnins, TurnInBy::Npc)) }

        h2 { "Where it was met" }
        @if p.places.is_empty() {
            // Two different silences. One creature has been fought and the
            // evidence for it does not record a place; another has never
            // been met at all, and is here because a Hunter achievement
            // names it. Telling the second it is "known from kill tallies
            // and loot" when it has neither is simply untrue, and it would
            // now be untrue on the 240 pages the bestiary roster adds.
            @if p.kills == 0 && p.drops.is_empty() {
                (empty("Nobody has met this one yet. It is here because the \
                        game's own bestiary asks for it, which is what says \
                        it exists and roughly where to look."))
            } @else {
                (empty("No creature profile on file. This creature is known only from \
                        kill tallies and loot, which do not record where it was fought."))
            }
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Place" }
                        th.num { "Kills" }
                        th.num { "Health" }
                        th.num { "Biggest hit" }
                        th { "Last seen" }
                    } }
                    tbody {
                        @for c in &p.places {
                            tr {
                                td { (section_wrap("zones", zone_url(&c.zone),
                                    html! { (fmt::place(&c.zone, &c.mode, c.difficulty)) })) }
                                td.num { (fmt::count(c.kills)) }
                                td.num {
                                    @if c.health_samples == 0 { span.unknown { "—" } }
                                    @else {
                                        (fmt::count(c.health_min)) "–" (fmt::count(c.health_max))
                                        // Nothing where there is no median.
                                        // Why one row has one and another
                                        // does not is a fact about how the
                                        // readings were pooled, not about the
                                        // creature, and it was printed on
                                        // every such row.
                                        @if let Some(m) = c.health_median {
                                            " " span.unknown { "(median " (fmt::count(m)) ")" }
                                        }
                                    }
                                }
                                td.num { @if c.max_hit == 0 { span.unknown { "—" } }
                                         @else { (fmt::count(c.max_hit)) } }
                                td { (fmt::date(c.last_seen)) }
                            }
                        }
                    }
                }
            }
        }

        h2 { "What it drops" }
        @if p.difficulties.len() > 1 {
            .cards style="gap:8px;margin:10px 0 14px" {
                @let all = if p.difficulty.is_none() { "tag active" } else { "tag" };
                a.(all) href=(npc_url(&p.name)) style="padding:6px 12px" {
                    "All tiers"
                }
                @for d in &p.difficulties {
                    @let on = p.difficulty == Some(*d);
                    @let cls = if on { "tag active" } else { "tag" };
                    a.(cls) href={ (npc_url(&p.name)) "?d=" (d) }
                      style="padding:6px 12px" { "d" (d) }
                }
            }
        }

        @if p.drops.is_empty() {
            @if p.difficulty.is_some() {
                (empty("Nothing looted from this creature at that difficulty."))
            } @else {
                (empty("Nothing has been looted from this creature."))
            }
        } @else {
            .loot-head {
                span { "Item" }
                span.num { "Times looted" }
                span.num { "Items" }
                span { "Rate" }
            }
            @for d in &p.drops { (creature_drop_row(d, p.kills)) }
        }

        h2 { "How it fights" }
        @if p.melee.is_empty() {
            (empty("No melee has been recorded against this creature."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Tier" } th { "Stance" }
                        th.num { "Swings" } th.num { "Hits" } th.num { "Landed" }
                        th.num { "Damage" } th.num { "Per swing" } th.num { "Biggest hit" }
                    } }
                    tbody {
                        @for m in &p.melee {
                            tr {
                                td { (tier_label(&m.mode, m.difficulty)) }
                                td { (m.stance) }
                                td.num { (fmt::count(m.swings)) }
                                td.num { (fmt::count(m.hits)) }
                                td.num {
                                    @if m.swings == 0 { span.unknown { "—" } }
                                    @else { (format!("{:.0}%", m.hits as f64 / m.swings as f64 * 100.0)) }
                                }
                                td.num { (fmt::count(m.damage)) }
                                // The average a landed hit did. The total is
                                // a fact about how long somebody stood there;
                                // this is a fact about the creature.
                                td.num {
                                    @if m.hits == 0 { span.unknown { "—" } }
                                    @else { (format!("{:.0}", m.damage as f64 / m.hits as f64)) }
                                }
                                td.num { (fmt::count(m.max_hit)) }
                            }
                        }
                    }
                }
            }
        }
        (casts_section(&p.casts, p.encounter))
    }
}

/// What a creature was seen to cast (EQLDB-197): announced casts, direct
/// hits and damage-over-time ticks, as three columns that are never added.
///
/// Left out for a creature nobody saw cast anything, unless a raid names it
/// as an encounter -- then "no casts recorded", never "casts nothing".
fn casts_section(casts: &[eqldb_core::store::CastRow], encounter: bool) -> Markup {
    if casts.is_empty() && !encounter {
        return html! {};
    }
    let tiers = casts
        .iter()
        .map(|c| (&c.mode, c.difficulty))
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    html! {
        h2 { "Spells it uses" }
        @if casts.is_empty() {
            (empty("No casts recorded."))
        } @else {
            p.sub {
                "Three counts, kept apart: a cast is the line announcing it, a
                 hit is damage landing, a tick is damage over time. Some
                 abilities are never announced and only land."
            }
            .wrap {
                table {
                    thead { tr {
                        @if tiers > 1 { th { "Tier" } }
                        th { "Spell" }
                        th.num { "Casts" } th.num { "Hits" } th.num { "Damage" }
                        th.num { "Ticks" } th.num { "Per tick" }
                    } }
                    tbody {
                        @for c in casts {
                            tr {
                                @if tiers > 1 { td { (tier_label(&c.mode, c.difficulty)) } }
                                td {
                                    @match c.spell_ids.as_slice() {
                                        [id] => (spell_link(*id as u32, &c.spell)),
                                        [] => (c.spell),
                                        many => {
                                            (c.spell) " "
                                            a.unknown href={ "/search?q=" (enc(&c.spell)) } {
                                                "(" (many.len()) " spells by this name)"
                                            }
                                        }
                                    }
                                }
                                td.num { (fmt::count(c.casts)) }
                                td.num { (fmt::count(c.hits)) }
                                td.num {
                                    @if c.hits == 0 { span.unknown { "—" } }
                                    @else {
                                        @if c.damage_min == c.damage_max { (fmt::count(c.damage_max)) }
                                        @else { (fmt::count(c.damage_min)) "–" (fmt::count(c.damage_max)) }
                                        @if !c.element.is_empty() { " " span.unknown { (c.element) } }
                                    }
                                }
                                td.num { (fmt::count(c.ticks)) }
                                td.num {
                                    @if c.ticks == 0 { span.unknown { "—" } }
                                    @else { (format!("{:.0}", c.tick_damage as f64 / c.ticks as f64)) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
pub(super) fn zone_creature_row(zone: &str, c: &eqldb_core::store::ZoneCreature) -> Markup {
    let health = |lo: u64, hi: u64| -> Markup {
        html! {
            @if hi == 0 { span.unknown { "—" } }
            @else { (fmt::count(lo)) "–" (fmt::count(hi)) }
        }
    };
    html! {
        @if c.tiers.len() <= 1 {
            .loot-row.zone-creatures {
                span {
                    (npc_in_zone_link(zone, &c.name))
                    " " (consider_marks(&c.levels, c.rare, c.raid))
                }
                span {
                    @match c.tiers.first() {
                        Some(t) if t.mode == "open" => span.unknown { "open world" },
                        Some(t) => span.tag { (tier_label(&t.mode, t.difficulty)) },
                        None => span.unknown { "—" },
                    }
                }
            }
        } @else {
            details.loot {
                summary.zone-creatures {
                    span {
                        (npc_in_zone_link(zone, &c.name))
                        " " (consider_marks(&c.levels, c.rare, c.raid))
                    }
                    span.from { (c.tiers.len()) " difficulties" }
                }
                .loot-sources {
                    @for t in &c.tiers {
                        .loot-source.zone-creatures {
                            span { span.tag { (tier_label(&t.mode, t.difficulty)) } }
                            span.unknown {
                                (health(t.health_min, t.health_max))
                                @if t.max_hit > 0 { " · hits " (fmt::count(t.max_hit)) }
                            }
                        }
                    }
                }
            }
        }
    }
}
/// The item browser.
///
/// The columns are deliberately about *evidence* rather than about the item:
/// how many creatures have been seen dropping it, how many merchants sell it,
/// how many recipes make it, and whether anybody has photographed its
/// tooltip. A name with three drop sources behind it and a name with only a
/// screenshot are both items, and the row says which you are looking at.
#[allow(clippy::too_many_arguments)]
/// The bestiary: every creature with a page, in one list.
///
/// Creatures were reachable from a zone, a quest, an achievement or the
/// search box, and from nowhere at all if you simply wanted to see what the
/// game has. The front page's Creatures count was a plain box for that
/// reason — there was nothing to link it to.
pub fn creature_list(
    q: &str,
    having: &str,
    zones: &[String],
    all_zones: &[String],
    page: i64,
    per_page: i64,
    list: &eqldb_core::store::CreatureList,
) -> Markup {
    let base = "/npcs".to_string();
    let qs = |h: &str, p: i64| -> String {
        let mut s = format!("{base}?page={p}");
        if !q.is_empty() {
            s.push_str(&format!("&q={}", enc(q)));
        }
        if !h.is_empty() {
            s.push_str(&format!("&having={}", enc(h)));
        }
        // Carried, so paging through a filtered bestiary stays filtered.
        for z in zones {
            s.push_str(&format!("&zone={}", enc(z)));
        }
        s
    };
    let last = if list.total == 0 {
        0
    } else {
        (list.total - 1) / per_page
    };

    html! {
        h1 { "Creatures" }
        p.sub {
            // Rows, not creatures. A row is a creature in one zone, so the
            // 85 names filed in more than one place have a row each -- and
            // calling 1,669 of those "creatures" would disagree with the
            // front page's 1,485, which counts the names. Both numbers are
            // true and they answer different questions, so this one says
            // which it is answering.
             (fmt::count(list.total.max(0) as u64)) " row"
            @if list.total != 1 { "s" }
            @if !q.is_empty() { " matching “" (q) "”" }
            @else { span.unknown { " — one per creature per zone" } }
        }

        form.filters action=(base) method="get" {
            input type="search" name="q" value=(q) placeholder="creature name…";
            select name="having" {
                @for (v, label) in [
                    ("", "anything with a page"),
                    ("killed", "somebody has killed"),
                    ("unmet", "nobody has met"),
                    ("named", "the game names"),
                    ("rare", "seen as rare"),
                ] {
                    option value=(v) selected[having == v] { (label) }
                }
            }
            // Where it lives. An any-of, like the item list's slots: Befallen
            // and Oggok together means either.
            //
            // Only zones something has actually been met in. The roster has
            // 98 and offering the 58 nobody has seen anything in would be a
            // list of choices that all answer nothing -- the same reason
            // `/maps` serves 25 rather than 186.
            //
            // The same folded control the item list uses. Eighty zone names
            // in a bordered block was the tallest filter on the site.
            @if !all_zones.is_empty() {
                (pick("Zone", "zone", zones, all_zones))
            }
            span.break {}
            button type="submit" { "Search" }
            @if !zones.is_empty() || !q.is_empty() || !having.is_empty() {
                a.clear href=(base) { "clear" }
            }
        }

        @if list.rows.is_empty() {
            (empty("Nothing by that name."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Creature" }
                        th { "Zone" }
                        th.num { "Level" }
                        th.num { "Items" }
                    } }
                    tbody {
                        @for c in &list.rows {
                            tr {
                                td {
                                    // Straight to the creature in *this*
                                    // zone. A row is one zone now, so the
                                    // pooled link would ask a question the
                                    // row has already answered.
                                    @if c.zone.is_empty() {
                                        (npc_link(&c.name))
                                    } @else {
                                        (npc_in_zone_link(&c.zone, &c.name))
                                    }
                                    // The client interjects this when you
                                    // consider one. Asymmetric: the mark
                                    // proves a rare exists, its absence
                                    // proves only that nobody has met one.
                                    @if c.rare { " " span.tag { "rare" } }
                                }
                                td.whole {
                                    @if c.zone.is_empty() {
                                        // Named by a kill line, a drop or a
                                        // Hunter achievement, and never
                                        // filed in a zone. Said rather than
                                        // dashed: the dash means "nothing
                                        // known" everywhere else on this row.
                                        span.unknown { "not placed" }
                                    } @else {
                                        (zone_link(&c.zone))
                                        // How many other places wear this
                                        // name. Only where there are any,
                                        // because on 1,067 of 1,152 rows it
                                        // would print "1 zone" and mean
                                        // nothing.
                                        @if c.zones > 1 {
                                            " " span.unknown {
                                                "+" (c.zones - 1) " more"
                                            }
                                        }
                                    }
                                }
                                // Blank rather than zero where nobody has
                                // considered it, which is most of them.
                                td.num { @match c.level {
                                    Some(l) => (l),
                                    None => span.unknown { "—" },
                                } }
                                td.num { @if c.items == 0 { span.unknown { "—" } }
                                         @else { (c.items) } }
                            }
                        }
                    }
                }
            }

            @if last > 0 {
                p.sub style="margin-top:14px" {
                    @if page > 0 {
                        a href=(qs(having, page - 1)) { "← previous" }
                        " · "
                    }
                    "page " (page + 1) " of " (last + 1)
                    @if page < last {
                        " · "
                        a href=(qs(having, page + 1)) { "next →" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eqldb_core::store::CastRow;

    fn row(spell: &str, ids: &[i64], hits: u64, ticks: u64) -> CastRow {
        CastRow {
            mode: "normal".into(),
            difficulty: 0,
            spell: spell.into(),
            spell_ids: ids.to_vec(),
            casts: 7,
            hits,
            damage_min: 100,
            damage_max: 250,
            element: "Fire".into(),
            ticks,
            tick_damage: ticks * 30,
        }
    }

    /// One spell by a name links to it; several do not pick, and send the
    /// reader to the search; the counts are shown apart, never summed.
    #[test]
    fn a_cast_links_only_where_its_name_is_one_spell() {
        let html = casts_section(
            &[
                row("Lava Breath", &[1234], 3, 0),
                row("Gaze", &[11, 12], 0, 4),
            ],
            false,
        )
        .into_string();
        assert!(html.contains("Spells it uses"), "{html}");
        assert!(html.contains("href=\"/spell/1234"), "{html}");
        assert!(html.contains("(2 spells by this name)"), "{html}");
        assert!(html.contains("/search?q=Gaze"), "{html}");
        assert!(!html.contains("/spell/11"), "{html}");
        assert!(html.contains("100–250"), "{html}");
        assert!(html.contains("Fire"), "{html}");
        assert!(html.contains(">30<"), "{html}");
        assert!(
            !html.contains(">10<") && !html.contains(">11<"),
            "summed: {html}"
        );
        // One tier: no tier column.
        assert!(!html.contains("<th>Tier</th>"), "{html}");
    }

    /// A raid encounter with no casts says so; anything else says nothing.
    #[test]
    fn no_casts_is_said_only_for_an_encounter() {
        let html = casts_section(&[], true).into_string();
        assert!(html.contains("No casts recorded."), "{html}");
        assert_eq!(casts_section(&[], false).into_string(), "");
    }
}
