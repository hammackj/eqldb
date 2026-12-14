//! A quest guide as a task list: parts, then numbered steps, each a thing to
//! do with the who, where and what beside it, and a box to tick.
//!
//! The ticks live in the browser (`js/guide.js`, localStorage), not on the
//! server: where somebody is in their epic is theirs, and the page works
//! without an account. With no script the boxes are inert and the page is
//! still the whole walkthrough.

use super::*;
use crate::guides::{Guide, Step};
use std::collections::BTreeSet;

pub(crate) const GUIDE_JS: &str = include_str!("../../js/guide.js");

/// What a guide's prose could link, for the handler to ask the store about.
pub fn guide_wanted_keys(g: &Guide) -> WantedKeys {
    let mut prose = BTreeSet::new();
    prose_candidates(&g.story, &mut prose);
    for p in &g.parts {
        prose_candidates(&p.story, &mut prose);
        for s in &p.steps {
            prose_candidates(&s.action, &mut prose);
            prose_candidates(&s.note, &mut prose);
        }
    }
    WantedKeys {
        npcs: prose.clone(),
        zones: prose.clone(),
        items: prose,
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "talk" => "Talk",
        "give" => "Hand in",
        "kill" => "Kill",
        "loot" => "Loot",
        "forage" => "Forage",
        "ground" => "Pick up",
        "craft" => "Combine",
        "buy" => "Buy",
        "travel" => "Travel",
        "camp" => "Camp",
        "spawn" => "Spawn",
        "wait" => "Wait",
        _ => "Do",
    }
}

fn zone_chip(z: &str) -> Markup {
    html! {
        @if is_page("zone", z) { (zone_link(z)) } @else { (z) }
    }
}

/// An item entry as written, `Name x2`, with the name linked where it can be.
fn item_chip(entry: &str) -> Markup {
    let (name, count) = match entry.rsplit_once(" x") {
        Some((n, c)) if !c.is_empty() && c.chars().all(|ch| ch.is_ascii_digit()) => (n, Some(c)),
        _ => (entry, None),
    };
    html! {
        (item_link(name))
        @if let Some(c) = count { " " span.unknown { "×" (c) } }
    }
}

fn list<'a>(label: &str, xs: &'a [String], chip: impl Fn(&'a str) -> Markup) -> Markup {
    html! {
        @if !xs.is_empty() {
            span.gstep-f {
                span.gstep-k { (label) }
                @for (i, x) in xs.iter().enumerate() {
                    @if i > 0 { ", " }
                    (chip(x))
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step(
    id: &str,
    n: usize,
    s: &Step,
    zone: &str,
    item_pages: &BTreeSet<String>,
    npc_pages: &BTreeSet<String>,
    zone_pages: &BTreeSet<String>,
) -> Markup {
    let optional = s.action.starts_with("Optional");
    html! {
        li.gstep id={ "step-" (id) } data-step=(id) data-kind=(s.kind) .optional[optional] {
            label.gstep-box {
                // A copied step is ticked where it came from, so the tick
                // outlives a rebuild of the route and shows on the epic's
                // own page too -- as Norrlog's tracker keeps it.
                @if let Some(f) = &s.from {
                    input type="checkbox" data-step=(f.step) data-store=(f.guide)
                        aria-label={ "Step " (n) " done" };
                } @else {
                    input type="checkbox" data-step=(id) aria-label={ "Step " (n) " done" };
                }
            }
            div.gstep-body {
                div.gstep-head {
                    span.gstep-n { (n) }
                    // In a combined guide the epic leads: it is whose step
                    // this is, and the first thing a reader looks for.
                    @if let Some(f) = &s.from {
                        @if let Some(src) = crate::guides::all().iter().find(|g| g.slug == f.guide) {
                            a.gstep-epic href={ (quest_url(&src.name)) "#step-" (f.step) }
                                title={ (src.name) ", step " (f.step) } {
                                (src.series.trim_end_matches(" Epic")) " epic"
                                span.gstep-epic-n { " " (f.step) }
                            }
                        }
                    }
                    span.tag.gstep-kind { (kind_label(&s.kind)) }
                    @if !zone.is_empty() { span.gstep-zone { (zone_chip(zone)) } }
                }
                p.gstep-do { (prose_links(&s.action, npc_pages, zone_pages, item_pages)) }
                @if !s.npc.is_empty() || !s.say.is_empty() || !s.give.is_empty()
                    || !s.get.is_empty() || !s.kill.is_empty() {
                    div.gstep-facts {
                        @if !s.npc.is_empty() {
                            span.gstep-f { span.gstep-k { "Who" } (npc_link(&s.npc)) }
                        }
                        (list("Say", &s.say, |k| html! { code { "[" (k) "]" } }))
                        (list("Kill", &s.kill, npc_link))
                        (list("Hand in", &s.give, item_chip))
                        (list("Get", &s.get, item_chip))
                    }
                }
                @if !s.note.is_empty() {
                    p.gstep-note { (prose_links(&s.note, npc_pages, zone_pages, item_pages)) }
                }
            }
        }
    }
}

/// Everything the guide has the reader collect or receive, once each, in the
/// order it is first met: the shopping list for the whole quest.
fn collected(g: &Guide) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for p in &g.parts {
        for s in &p.steps {
            for e in &s.get {
                if seen.insert(e.to_lowercase()) {
                    out.push(e.as_str());
                }
            }
        }
    }
    out
}

pub fn guide(
    g: &Guide,
    editor: bool,
    item_pages: &BTreeSet<String>,
    npc_pages: &BTreeSet<String>,
    zone_pages: &BTreeSet<String>,
) -> Markup {
    let total = g.steps();
    let mut n = 0;
    // A step that names no zone is where the one before it was.
    let mut here = g.zone.clone();
    let combined = g
        .parts
        .iter()
        .flat_map(|p| &p.steps)
        .any(|s| s.from.is_some());
    html! {
        @if !g.series.is_empty() { p.sub.series { (g.series) } }
        h1 { (g.name) }
        p.sub {
            @if !g.giver.is_empty() { (npc_link(&g.giver)) }
            @if !g.giver.is_empty() && !g.zone.is_empty() { " · " }
            @if !g.zone.is_empty() { (zone_chip(&g.zone)) }
            @for c in &g.classes { " " span.tag { (c) } }
            @if !g.level.is_empty() { " " span.tag { "level " (g.level) } }
            " " (QuestStatus::Researched.tag())
            @if editor && !g.published { " " span.tag.gdraft { "not published" } }
        }

        // Each epic's page names its own reward; twenty of them in a row is
        // a paragraph to scroll past.
        @if !g.reward.is_empty() && !combined {
            p.greward {
                "Reward: "
                @for (i, r) in g.reward.iter().enumerate() {
                    @if i > 0 { ", " }
                    strong { (item_chip(r)) }
                }
            }
        }

        @if !g.story.is_empty() {
            h2 { "The story" }
            @for para in g.story.split("\n\n") {
                p { (prose_links(para.trim(), npc_pages, zone_pages, item_pages)) }
            }
        }

        div.gprogress data-guide=(g.slug) data-total=(total) {
            div.gbar { div.gbar-fill {} }
            span.gcount { "0 of " (total) " steps done" }
            label.ghide { input type="checkbox" data-hide-done; " hide done" }
            button.greset type="button" { "Reset" }
        }

        // A combined guide is hundreds of stops: its route and its part
        // index would be pages of chrome before the first step, so it goes
        // straight to the steps (hammackj, 9 Dec 2026).
        @if !combined {
            @if let Some(r) = crate::guides::route(&g.slug) {
                (route(r))
            }

            nav.gparts {
                @for (i, p) in g.parts.iter().enumerate() {
                    a href={ "#part-" (i + 1) } { (i + 1) ". " (p.title) }
                }
            }
        }

        @for (i, p) in g.parts.iter().enumerate() {
            section.gpart id={ "part-" (i + 1) } {
                h2 { span.gpart-n { "Part " (i + 1) } " " (p.title) }
                @if !p.story.is_empty() {
                    p.gpart-story { (prose_links(&p.story, npc_pages, zone_pages, item_pages)) }
                }
                ol.gsteps start=(n + 1) {
                    @for (j, s) in p.steps.iter().enumerate() {
                        @let _ = { n += 1; };
                        @let shown = if s.zone.is_empty() || s.zone == here {
                            String::new()
                        } else {
                            here = s.zone.clone();
                            s.zone.clone()
                        };
                        (step(&format!("{}.{}", i + 1, j + 1), n, s, &shown, item_pages, npc_pages, zone_pages))
                    }
                }
            }
        }

        @let got = collected(g);
        @if !got.is_empty() {
            h2 { "Everything you will collect" }
            ul.gcollect { @for e in &got { li { (item_chip(e)) } } }
        }

        @if !g.notes.is_empty() {
            h2 { "Notes" }
            ul { @for x in &g.notes { li { (prose_links(x, npc_pages, zone_pages, item_pages)) } } }
        }

        @if editor && !g.unverified.is_empty() {
            h2 { "To check in game" }
            ul.gcheck { @for x in &g.unverified { li { (x) } } }
        }

        @if !g.sources.is_empty() {
            p.sub.gsources {
                "Written from "
                @for (i, s) in g.sources.iter().enumerate() {
                    @if i > 0 { ", " }
                    @if s.url.starts_with("https://") || s.url.starts_with('/') {
                        a href=(s.url) rel="noopener" { (s.title) }
                    } @else { (s.title) }
                }
                "."
            }
        }
        script { (maud::PreEscaped(GUIDE_JS)) }
    }
}

/// The class quest lines, for the top of the quest list.
pub fn guide_list(guides: &[&Guide], editor: bool) -> Markup {
    html! {
        @if !guides.is_empty() {
            h2 { "Class quest lines" }
            .wrap {
                table.glist {
                    thead { tr {
                        th { "Quest" } th { "Line" } th { "Class" } th { "Status" } th.num { "Steps" }
                    } }
                    tbody {
                        @for g in guides {
                            tr {
                                td {
                                    a href=(quest_url(&g.name)) { (g.name) }
                                    @if editor && !g.published { " " span.tag.gdraft { "not published" } }
                                }
                                td { (g.series) }
                                td { @for c in &g.classes { span.tag { (c) } " " } }
                                td { (status_cell(QuestStatus::Researched)) }
                                td.num { (g.steps()) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The guide's way from Cabilis as a line of stops: each zone, the steps
/// done there, and how to get there from the stop before: the trip at a
/// glance, above the steps. Open; a reader who wants only the steps folds it.
fn route(r: &crate::guides::Route) -> Markup {
    let ports = r
        .legs
        .iter()
        .flat_map(|l| &l.path)
        .filter(|p| p.starts_with("port to "))
        .count();
    html! {
        details.groute open {
            summary {
                "Route from " (crate::guides::travel().start) ": "
                (r.legs.len()) " stops, " (r.moves) " moves"
                @if ports > 0 { " (" (ports) " ports)" }
            }
            ol.groute-line {
                li.groute-stop.groute-start {
                    span.groute-zone { (zone_chip(&crate::guides::travel().start)) }
                }
                @for l in &r.legs {
                    li.groute-way {
                        @for (i, hop) in l.path.iter().enumerate().skip(1) {
                            @if i > 1 { " → " }
                            @if hop.starts_with("port to ") { span.groute-port { "port" } " to " (hop.trim_start_matches("port to ")) }
                            @else { (hop) }
                        }
                        span.sub { " · " (l.moves) @if l.moves == 1 { " move" } @else { " moves" } }
                    }
                    li.groute-stop {
                        span.groute-zone { (zone_chip(&l.zone)) }
                        span.groute-steps {
                            @for (i, id) in l.steps.iter().enumerate() {
                                @if i > 0 { " " }
                                a href={ "#step-" (id) } { (id) }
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
    use super::*;

    fn render(editor: bool) -> (&'static Guide, String) {
        let g = crate::guides::all()
            .iter()
            .find(|g| !g.unverified.is_empty())
            .expect("a guide with something to check");
        let none = BTreeSet::new();
        (g, guide(g, editor, &none, &none, &none).into_string())
    }

    /// The combined guide goes straight to its steps, each led by its
    /// epic; a single epic keeps its route and its part index.
    #[test]
    fn the_combined_guide_is_its_steps_each_tagged_with_its_epic() {
        let none = BTreeSet::new();
        let page = |slug: &str| {
            let g = crate::guides::all()
                .iter()
                .find(|g| g.slug == slug)
                .unwrap();
            (g, guide(g, false, &none, &none, &none).into_string())
        };
        let (g, all) = page("all-epics");
        assert!(!all.contains("groute"), "the combined guide drew its route");
        assert!(
            !all.contains("class=\"gparts\""),
            "the combined guide listed its parts"
        );
        assert_eq!(all.matches("class=\"gstep-epic\"").count(), g.steps());
        assert!(all.contains(">Bard epic<"));
        let (_, one) = page("epic-bard");
        assert!(one.contains("groute") && one.contains("class=\"gparts\""));
        assert!(!one.contains("gstep-epic"));
        assert!(!all.contains("class=\"greward\"") && one.contains("class=\"greward\""));
    }

    /// A route step's box is ticked under the epic step it copies, so a
    /// rebuild that renumbers the route keeps every tick.
    #[test]
    fn a_copied_step_is_ticked_where_it_came_from() {
        let g = crate::guides::all()
            .iter()
            .find(|g| g.slug == "all-epics")
            .expect("all-epics");
        let none = BTreeSet::new();
        let page = guide(g, false, &none, &none, &none).into_string();
        let first = &g.parts[0].steps[0];
        let f = first.from.as_ref().expect("from");
        let want = format!(
            "type=\"checkbox\" data-step=\"{}\" data-store=\"{}\"",
            f.step, f.guide
        );
        assert!(page.contains(&want), "{want}");
        assert_eq!(page.matches("data-store=").count(), g.steps());
    }

    #[test]
    fn every_step_is_a_box_with_the_trackers_id() {
        let (g, page) = render(false);
        assert_eq!(
            page.matches("type=\"checkbox\" data-step=").count(),
            g.steps()
        );
        // "<part>.<step>", 1-based: the id Norrlog's tracker reports under.
        assert!(page.contains("data-step=\"1.1\""));
        let last = g.parts.len();
        let n = g.parts[last - 1].steps.len();
        assert!(page.contains(&format!("data-step=\"{last}.{n}\"")));
        assert!(page.contains(&format!("data-guide=\"{}\"", g.slug)));
    }

    #[test]
    fn what_to_check_is_for_editors() {
        let (_, reader) = render(false);
        let (_, editor) = render(true);
        assert!(!reader.contains("To check in game"));
        assert!(editor.contains("To check in game"));
    }
}
