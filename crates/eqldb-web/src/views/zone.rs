//! The zone page, the zone list, and the maps drawn on them.
//!
//! A map is client geometry rather than anybody's observation, so a
//! zone can have a map and nothing else, or everything else and no
//! map. The markers on it are the observations, and a hollow one is a
//! thing nobody has recorded anything about.

use super::*;

/// The zone's map with its markers laid over it.
///
/// The SVG arrives from eqmaps with a viewBox already in EQ map coordinates,
/// which is the whole reason this is a handful of lines rather than a
/// projection: a marker at map (x, y) is drawn at (x, y) and nothing else has
/// to agree about anything. EQ map space is already screen space — x
/// east-positive rightward, y south-positive downward — so nothing is flipped
/// on the way in. Negating y here, on the reflex that SVG y grows downward,
/// stands the zone on its head.
///
/// Markers are injected before the closing tag rather than drawn in a second
/// overlaid SVG, because two elements would have to be kept in registration
/// by CSS and would come apart the moment either was scaled.
/// A zone's geometry with a set of markers drawn on it.
///
/// Takes the markers rather than the page so a quest can draw the same map
/// with only its giver on it. A quest page showing every merchant in the
/// Oasis would be answering a question nobody asked; showing the one person
/// the walkthrough tells you to find is the whole point.
///
/// `zone` is the place being drawn, so a marker can link to the creature *in
/// this zone* rather than to the page pooling every creature of that name. A
/// map marker is the one link on the site that certainly knows where it
/// means, and it was the last one still addressing a creature by its encoded
/// display name — `/npc/Klok%20Koglin` rather than `/npc/newsebexp/klok_koglin`.
pub(super) fn zone_map(
    markers: &[eqldb_core::store::ZoneMarkerView],
    svg: &str,
    zone: &str,
) -> Markup {
    let Some((body, _)) = svg.rsplit_once("</svg>") else {
        return html! {};
    };
    let r = view_box_of(svg).map(marker_radius).unwrap_or(8.0);
    html! {
        figure.zonemap {
            (PreEscaped(body.to_string()))
            g.markers {
                @for m in markers {
                    @let cls = format!("mk mk-{}", m.kind);
                    // `aria-label` rather than a `<title>` child. A title is
                    // the accessible name *and* a tooltip the browser draws
                    // itself, so with the page drawing its own label the two
                    // appeared together — one styled, one black. An
                    // aria-label names the marker for a screen reader and
                    // renders nothing.
                    @if let Some(page) = &m.page {
                        a.(cls) href=(super::npc_in_zone_url(zone, page))
                          aria-label=(m.name)
                          data-name=(m.name) data-kind=(m.kind) data-role=(m.role) {
                            circle cx=(m.x) cy=(m.y) r=(format!("{r:.1}")) {}
                        }
                    } @else {
                        g.(cls) role="img" aria-label=(m.name)
                          data-name=(m.name) data-kind=(m.kind) data-role=(m.role) {
                            circle cx=(m.x) cy=(m.y) r=(format!("{r:.1}")) {}
                        }
                    }
                }
            }
            (PreEscaped("</svg>".to_string()))
            .maptip hidden {}
        }
        .mapctl {
            .zoombar {
                button type="button" data-in title="Zoom in" { "+" }
                button type="button" data-out title="Zoom out" { "−" }
                button type="button" data-reset title="Fit the whole zone" { "Reset" }
                span.hint { "scroll to zoom, drag to pan" }
            }
            // Filled in from the SVG's own layers, and hidden until then so
            // a browser running no script never shows an empty control.
            .maplayers hidden { span.hint { "Elevations" } }
        }
        p.sub.mapkey {
            span.k.mk-npc {} " creature "
            span.k.mk-craft {} " crafting station "
            span.k.mk-zone {} " zone line "
            span.unknown { "hollow: nothing recorded" }
        }
        script { (PreEscaped(MAP_JS)) }
    }
}
pub fn zone(p: &ZonePage, svg: Option<&str>) -> Markup {
    html! {
        h1 { (p.name) }

        // Foldable, and open. A zone's map is most of what its page is
        // for, so hiding it by default would be answering a question with a
        // click; the fold is there for a reader who wants the tables and has
        // seen the map already.
        @if let Some(svg) = svg {
            details.mapfold open {
                summary { "Map" @if !p.markers.is_empty() { span.count { (p.markers.len()) } } }
                (zone_map(&p.markers, svg, &p.name))
            }
        }

        // Radio inputs rather than buttons: the whole site ships as one
        // binary with no script, and a checked radio can drive the panels
        // from CSS alone. They stay focusable — hidden with opacity, not
        // display:none — so arrow keys move between tabs the way they do in
        // any radio group.
        .tabs {
            input #zt-creatures type="radio" name="zonetab" checked;
            input #zt-loot type="radio" name="zonetab";
            .tabbar role="tablist" {
                label for="zt-creatures" {
                    "Creatures" @if !p.creatures.is_empty() { span.count { (p.creatures.len()) } }
                }
                label for="zt-loot" {
                    "Loot" @if !p.drops.is_empty() { span.count { (p.drops.len()) } }
                }
            }

            .panel.panel-creatures {
                @if p.creatures.is_empty() {
                    (empty("No creatures filed here."))
                } @else {
                    .loot-head.zone-creatures {
                        span { "Creature" }
                        span { "Where and how hard" }
                    }
                    @for c in &p.creatures { (zone_creature_row(&p.name, c)) }
                }
            }

            .panel.panel-loot {
                @if p.drops.is_empty() {
                    (empty("Nothing has been looted here."))
                } @else {
                    .loot-head {
                        span { "Item" }
                        span.num { "Times looted" }
                        span.num { "Items" }
                        span { "From" }
                    }
                    @for d in &p.drops { (zone_loot_row(&p.name, d)) }
                }
            }
        }

        // The reward chest, one group per mode and difficulty (EQLDB-251).
        // Rows arrive sorted by mode then hardest first, so a group is a run.
        @if !p.chest.is_empty() {
            h2 { "Reward chest" }
            @for (i, c) in p.chest.iter().enumerate() {
                @let first = i == 0
                    || p.chest[i - 1].mode != c.mode
                    || p.chest[i - 1].difficulty != c.difficulty;
                @if first {
                    h3 {
                        span.tag {
                            (c.mode)
                            @if c.difficulty > 0 { " T" (c.difficulty) }
                        }
                    }
                }
                .loot-row {
                    span { (item_link(&c.item)) }
                    span.num { (fmt::count(c.looted)) }
                    span.num { (fmt::count(c.quantity)) }
                    span { }
                }
            }
        }

        @if !p.quests.is_empty() {
            h2 { "Quests given here" }
            ul {
                @for q in &p.quests {
                    li {
                        (quest_link(&q.name, &q.name))
                        @if !q.giver.is_empty() { " " span.unknown { "from " (q.giver) } }
                    }
                }
            }
        }

        @if !p.merchants.is_empty() {
            h2 { "Merchants" }
            ul {
                @for (m, n) in &p.merchants {
                    li { (m) " " span.unknown { "(" (n) " items seen for sale)" } }
                }
            }
        }

        // Shown whenever anybody has *tried* here, not only when they
        // succeeded: a zone that gave nothing in four attempts is a finding,
        // and hiding the section would make it indistinguishable from a zone
        // nobody has foraged in.
        @if p.forage.attempts() > 0 {
            h2 { "Forage" }
            @if p.forage.items.is_empty() {
                p.unknown {
                    "Foraged in " (fmt::count(p.forage.attempts()))
                    " time" @if p.forage.attempts() != 1 { "s" }
                    " and nothing was found."
                }
            } @else {
                ul {
                    @for f in &p.forage.items {
                        li {
                            (item_link(&f.item))
                            " " span.unknown { "×" (fmt::count(f.times)) }
                        }
                    }
                }
                // The denominator travels with the rate, always: one success
                // in one attempt and one in forty are the same list above and
                // very different advice.
                p.unknown {
                    (fmt::count(p.forage.hits)) " of "
                    (fmt::count(p.forage.attempts())) " attempt"
                    @if p.forage.attempts() != 1 { "s" }
                    " yielded something."
                }
            }
        }
    }
}
/// One item's line in a zone's loot, expanding to the creatures behind it.
///
/// A `<details>` rather than a scripted toggle: the disclosure is native, so
/// it works with JavaScript off, keyboard-operates for free, and the page
/// stays a document. An item with a single source is rendered flat instead —
/// there is nothing to reveal, and a control that opens to show one line the
/// summary could have held is a control that wastes a click.
pub(super) fn zone_loot_row(zone: &str, d: &eqldb_core::store::ZoneLoot) -> Markup {
    let single = d.sources.len() == 1;
    html! {
        @if single {
            .loot-row {
                span { (item_link(&d.item)) }
                span.num { (fmt::count(d.looted)) }
                span.num { (fmt::count(d.quantity)) }
                span { (npc_in_zone_link(zone, &d.sources[0].npc)) }
            }
        } @else {
            details.loot {
                summary {
                    span { (item_link(&d.item)) }
                    span.num { (fmt::count(d.looted)) }
                    span.num { (fmt::count(d.quantity)) }
                    span.from { (d.sources.len()) " creatures" }
                }
                .loot-sources {
                    @for s in &d.sources {
                        .loot-source {
                            span { (npc_in_zone_link(zone, &s.npc)) }
                            span.num { (fmt::count(s.looted)) }
                            span.num { (fmt::count(s.quantity)) }
                            span.unknown { (fmt::date(s.last_seen)) }
                        }
                    }
                }
            }
        }
    }
}
/// How much of a zone the level range was read from, for the hover.
///
/// Not printed on the row. A level comes only from a consider line, so the
/// range covers the creatures somebody thought to consider and not the zone's
/// whole population -- 9 of Solusek's Eye's 49 at the moment, which is why
/// its ceiling reads 30 for a zone that goes higher. The count is the honest
/// answer to "how much is this range worth", and it belongs where somebody
/// asking that question will look rather than in every row.
fn levels_from(l: &eqldb_core::store::ZoneLevels) -> String {
    match l.creatures {
        1 => "From 1 creature considered".to_string(),
        n => format!("From {n} creatures considered"),
    }
}

pub fn zone_list(zones: &[ZoneSummary], sort: &str, desc: bool) -> Markup {
    // The same header the item and quest lists use, so a column behaves the
    // way a reader has already learnt it does: first click ascending, second
    // the other way, and an arrow on the one in force.
    //
    // No page number rides along because this list has none — every zone is
    // on it, which is the point of a roster.
    let head = |col: &str, label: &str| -> Markup {
        let on = sort == col;
        let next = if on && !desc { "desc" } else { "asc" };
        let href = format!("/zones?sort={}&dir={next}", enc(col));
        html! {
            a href=(href) { (label) @if on { @if desc { " ▼" } @else { " ▲" } } }
        }
    };
    html! {
        h1 { "Zones" }
        // Two numbers, because they answer different questions and only one
        // of them used to be here. The roster is the game's own — every zone
        // it gives a Traveler achievement for — and how many of those anybody
        // has walked into is the thing worth knowing.
        @let visited = zones.iter().filter(|z| z.visited).count();
        p.sub {
             (zones.len()) " zones · "
            (visited) " with anything on file"
        }
        @if zones.is_empty() {
            (empty("No zones yet. A zone appears once a parsed log has looted something \
                    there or filed a creature against it."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { (head("zone", "Zone")) }
                        th.num { (head("levels", "Levels")) }
                        th.num { (head("average", "Average")) }
                        th.num { (head("creatures", "Creatures")) }
                        th.num { (head("items", "Items")) }
                    } }
                    tbody {
                        @for (group, rows) in by_continent(zones) {
                            tr.zonegroup {
                                th colspan="5" {
                                    (group) " "
                                    span.unknown {
                                        (rows.len()) " zones · "
                                        (rows.iter().filter(|z| z.visited).count())
                                        " with anything on file"
                                    }
                                }
                            }
                            @for z in rows {
                            tr {
                                td { (zone_link(&z.name)) }
                                // What is standing there and how hard it
                                // hits, before how much of it there is: the
                                // reader scanning this list is choosing
                                // somewhere to hunt, and level is the first
                                // thing that rules a zone in or out.
                                td.num {
                                    @match &z.levels {
                                        None => span.unknown { "—" },
                                        Some(l) => span title=(levels_from(l)) {
                                            @if l.high > l.low { (l.low) "–" (l.high) }
                                            @else { (l.low) }
                                        },
                                    }
                                }
                                td.num {
                                    @match &z.levels {
                                        None => span.unknown { "—" },
                                        Some(l) => (format!("{:.0}", l.mean)),
                                    }
                                }
                                td.num {
                                    @if z.creatures == 0 { span.unknown { "—" } }
                                    @else { (fmt::count(z.creatures as u64)) }
                                }
                                td.num {
                                    @if z.items == 0 { span.unknown { "—" } }
                                    @else { (fmt::count(z.items as u64)) }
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

#[cfg(test)]
mod tests {
    use eqldb_core::store::ZoneMarkerView;

    fn mark(name: &str) -> ZoneMarkerView {
        ZoneMarkerView {
            name: name.to_string(),
            x: 1.0,
            y: 2.0,
            z: 3.0,
            kind: "npc".to_string(),
            role: String::new(),
            page: Some(name.to_string()),
        }
    }

    /// A map marker links to the creature in the zone being drawn.
    ///
    /// It was `/npc/Klok%20Koglin` — the display name, encoded, with the zone
    /// thrown away. Two things wrong with that and the second is the worse
    /// one: the site had moved every other link to a slug, and a marker is
    /// the one link that certainly knows which zone it means, so it was
    /// pooling a creature with same-named creatures on other continents while
    /// standing on a picture of where this one is.
    #[test]
    fn a_map_marker_links_into_the_zone_it_is_drawn_on() {
        let html = super::zone_map(
            &[mark("Klok Koglin")],
            "<svg></svg>",
            "New Sebilis Expedition",
        )
        .into_string();
        assert!(
            html.contains("/npc/new_sebilis_expedition/klok_koglin"),
            "the marker did not address the creature in this zone: {html}"
        );
        assert!(
            !html.contains("Klok%20Koglin"),
            "still the encoded display name: {html}"
        );
    }

    /// And the article comes off, the way every creature address folds it.
    ///
    /// `creature_key` strips a leading article because the parser strips it
    /// when it records a consider, so `/npc/.../a_guard` is a 404 and
    /// `/npc/.../guard` is the page.
    #[test]
    fn a_marker_named_with_an_article_folds_it_like_every_other_link() {
        let html = super::zone_map(&[mark("a guard")], "<svg></svg>", "Befallen").into_string();
        assert!(html.contains("/npc/befallen/guard"), "{html}");
    }
}
