//! Alternate advancement, and the abilities beside it.
//!
//! Two sources that rarely agree in full: a wiki catalogue that has
//! every ability and often not its costs, and the client's own listing
//! which prices only the ranks a character can still buy. Where they
//! differ the page shows both and picks neither, because nothing here
//! can say which is right.

use super::*;

/// The AA browser: catalogue rows, filtered by tab and name.
#[allow(clippy::too_many_arguments)]
pub fn aa_list(
    categories: &[(String, i64)],
    classes: &[(String, i64)],
    expansions: &[(String, i64)],
    active: &str,
    class: &str,
    expansion: &str,
    q: &str,
    rows: &[AaSummary],
) -> Markup {
    // Every filter but the one being drawn, so a link sets its own and keeps
    // the rest. Written once because four controls that each rebuild the
    // query string by hand are four chances to drop one.
    let keep = |skip: &str| -> String {
        let mut parts: Vec<String> = Vec::new();
        for (name, value) in [
            ("category", active),
            ("class", class),
            ("expansion", expansion),
            ("q", q),
        ] {
            if name != skip && !value.is_empty() {
                parts.push(format!("{name}={}", enc(value)));
            }
        }
        parts.join("&")
    };
    let url = |skip: &str, set: &str, value: &str| -> String {
        let mut qs = keep(skip);
        if !value.is_empty() {
            if !qs.is_empty() {
                qs.push('&');
            }
            qs.push_str(&format!("{set}={}", enc(value)));
        }
        if qs.is_empty() {
            "/aa".to_string()
        } else {
            format!("/aa?{qs}")
        }
    };

    html! {
        h1 { "Alternate Advancement" }
        p.sub {
             (rows.len()) " abilities"
            @if !class.is_empty() { " a " (class) " can buy" }
        }

        .cards style="gap:8px" {
            @let all = if active.is_empty() { "tag active" } else { "tag" };
            a.(all) href=(url("category", "category", "")) style="padding:6px 12px" { "All" }
            @for (c, n) in categories {
                @let cls = if active == c { "tag active" } else { "tag" };
                a.(cls) href=(url("category", "category", c))
                  style="padding:6px 12px" { (c) " " span.unknown { "(" (n) ")" } }
            }
        }

        form.filters action="/aa" method="get" {
            @if !active.is_empty() { input type="hidden" name="category" value=(active); }
            input type="search" name="q" value=(q) placeholder="ability name…";
            " "
            @if !classes.is_empty() {
                select name="class" {
                    option value="" selected[class.is_empty()] { "any class" }
                    @for (c, n) in classes {
                        option value=(c) selected[class == c] { (c) " (" (n) ")" }
                    }
                }
                " "
            }
            @if !expansions.is_empty() {
                select name="expansion" {
                    option value="" selected[expansion.is_empty()] { "any expansion" }
                    @for (x, n) in expansions {
                        option value=(x) selected[expansion == x] {
                            (expansion_label(x)) " (" (n) ")"
                        }
                    }
                }
                " "
            }
            button type="submit" {
                "Filter"
            }
            @if !class.is_empty() || !expansion.is_empty() || !q.is_empty() {
                " " a.sub href=(url("", "", "")) { "clear" }
            }
        }

        @if rows.is_empty() {
            (empty("No abilities match."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Ability" } th { "Where" } th { "Expansion" }
                        th.num { "Ranks" } th { "Cost per rank" } th { "What it does" }
                    } }
                    tbody {
                        @for a in rows {
                            tr {
                                td { (aa_link(&a.name)) }
                                td {
                                    @if a.category.is_empty() {
                                        span.tag { "uncatalogued" }
                                    } @else {
                                        span.tag { (a.category) }
                                        @for c in &a.classes { " " span.tag { (c) } }
                                    }
                                }
                                td {
                                    @if a.expansion.is_empty() { span.unknown { "—" } }
                                    @else { (expansion_label(&a.expansion)) }
                                }
                                td.num { @if a.ranks == 0 { span.unknown { "—" } }
                                         @else { (a.ranks) } }
                                td { (cost_line(&a.costs)) }
                                td.unknown { (truncate(&a.description, 90)) }
                            }
                        }
                    }
                }
            }
        }
    }
}
pub fn aa(p: &AaPage) -> Markup {
    let conflicts = p
        .rows
        .iter()
        .filter(|r| r.agreement == Agreement::Conflict)
        .count();
    let fills = p
        .rows
        .iter()
        .filter(|r| r.agreement == Agreement::FillsGap)
        .count();
    html! {
        h1 { (p.name) }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            @if !p.category.is_empty() {
                @let _: () = parts.push(html! {
                    span.tag { (p.category) }
                    @for c in &p.classes { " " span.tag { (c) } }
                });
            }
            @if p.ranks > 0 {
                @let _: () = parts.push(html! {
                    (p.ranks) " rank" @if p.ranks != 1 { "s" }
                });
            }
            @if !p.expansion.is_empty() {
                @let _: () = parts.push(html! { (expansion_label(&p.expansion)) });
            }
            @if let Some(id) = p.ability_id {
                @let _: () = parts.push(html! { span.unknown { "ability " (id) } });
            }
            (dotted(parts))
        }

        // The command that fires it, for an ability that fires.
        //
        // Only where the client's own wording says the ability is activated.
        // A passive has an id too and `/alt act` on one does nothing, so
        // printing it would put a dead command on somebody's hotbar. Where
        // the description says neither, nothing is shown: no command is a
        // smaller error than a wrong one.
        @if let Some(id) = p.ability_id {
            @if eqldb_core::aa::activated(&p.rank_descriptions) {
                p {
                    code.altact data-copy=(format!("/alt act {id}")) { "/alt act " (id) }
                    " " span.sub { "click to copy" }
                }
            }
        }

        @if !p.description.is_empty() { p.prose { (p.description) } }
        @if !p.requirements.is_empty() {
            p.sub { strong { "Requirements: " } (p.requirements) }
        }

        @if !p.in_catalogue {
            .note {
                strong { "Not in the catalogue. " }
                "This ability was seen being bought in play, but the wiki's AA page does not \
                 list it. Everything below is observation only: there is no published \
                 rank count or price to check it against, and the rank shown is the \
                 highest anybody on file has reached, not the cap."
            }
        }

        h2 { "Ranks" }
        // How much of the ladder is actually known, said before the table
        // rather than left to be counted off it. A sixty-one row table with
        // four prices in it looks like a full answer at a glance, and the
        // gap is the whole reason more dumps are worth taking.
        @let priced = p.rows.iter().filter(|r| r.cost.is_some()).count();
        @if p.ranks > 0 && priced < p.ranks as usize {
            p.sub { (priced) " of " (p.ranks) " ranks have a price on file." }
        }
        .wrap {
            table {
                thead { tr {
                    th.num { "Rank" }
                    th.num { "Cost" }
                    th.num { "Total by then" }
                    th.num { "Observed total" }
                    @if !p.rank_descriptions.is_empty() { th { "What it does" } }
                    th { "" }
                } }
                tbody {
                    @for r in &p.rows {
                        tr {
                            td.num { (r.rank) }
                            td.num { @match r.cost {
                                Some(c) => span { (c) },
                                None => span.unknown { "?" },
                            } }
                            td.num { @match r.cumulative {
                                Some(c) => span { (fmt::count(c as u64)) },
                                None => span.unknown { "—" },
                            } }
                            td.num {
                                @if r.observed.is_empty() { span.unknown { "—" } }
                                @else {
                                    @for (i, (invested, count)) in r.observed.iter().enumerate() {
                                        @if i > 0 { span.unknown { " · " } }
                                        span { (fmt::count(*invested as u64)) }
                                        @if *count > 1 { span.unknown { " ×" (count) } }
                                    }
                                }
                            }
                            @if !p.rank_descriptions.is_empty() {
                                td.prose {
                                    // The client describes each rank
                                    // separately; the ranks it never listed
                                    // simply have nothing to show.
                                    @match p.rank_descriptions.get(r.rank as usize - 1) {
                                        Some(d) => span { (d) },
                                        None => span.unknown { "—" },
                                    }
                                }
                            }
                            td {
                                @match r.agreement {
                                    Agreement::Consistent =>
                                        span.floor { (r.agreement.label()) },
                                    Agreement::Conflict =>
                                        span style="color:var(--red)" { (r.agreement.label()) },
                                    Agreement::FillsGap =>
                                        span style="color:var(--gold)" { (r.agreement.label()) },
                                    _ => span.unknown { (r.agreement.label()) },
                                }
                            }
                        }
                    }
                }
            }
        }

        // Only where there is something to say about *this* ability. The
        // paragraph that used to stand here explained the three columns to
        // every reader on every page, which is a caption's job and not a
        // note's — and its last sentence had gone stale besides, still saying
        // a client listing outranks the catalogue where they disagree. It no
        // longer does: a listing cannot say which rank it is describing, so
        // it fills gaps and never repositions a stated price.
        @if conflicts > 0 || fills > 0 {
            .note {
                @if conflicts > 0 {
                    strong { "This ability disagrees at " (conflicts) " rank"
                             @if conflicts != 1 { "s" } "." }
                    " Both figures are shown and neither is picked."
                }
                @if fills > 0 {
                    @if conflicts > 0 { br; }
                    strong { "Fills " (fills) " gap" @if fills != 1 { "s" } "." }
                }
            }
        }
    }
}
/// One ability's page.
pub fn ability(a: &AbilityView, is_skill: bool) -> Markup {
    html! {
        h1 { (a.name) }
        p.sub {
            @if !a.category.is_empty() { (a.category) }
        }
        (ability_block(a))
        @if is_skill {
            p {
                "This is a skill as well as an ability. "
                (section_wrap("skills", skill_url(&a.name), html! { "What is filed under it" }))
                " is on the skill's page."
            }
        }
    }
}
/// The abilities that are not also skills.
///
/// A page of its own rather than a second table under the skills index. The
/// two answer different questions — a skill is what a spell is filed under
/// and what a weapon is swung with, an ability is a thing on the Actions bar
/// — and 43 rows of stances and invocations under 75 rows of skills made the
/// index read as one long list of two unrelated kinds.
///
/// An ability that shares a name with a skill is on that skill's page instead,
/// which is where somebody looking it up would land.
pub fn abilities(rows: &[AbilityView], skills: &[SkillRow]) -> Markup {
    let named: std::collections::HashSet<String> =
        skills.iter().map(|s| s.name.to_lowercase()).collect();
    let rest: Vec<&AbilityView> = rows
        .iter()
        .filter(|a| !named.contains(&a.name.to_lowercase()))
        .collect();
    html! {
        h1 { "Abilities" }
        p.sub {
             (rest.len()) " abilities that are not skills"
        }
        p {
            "Stances, invocations, and the commands the client lists beside \
             them. An ability that shares a name with a skill is on "
            (section_link("skills", "/skills".into(), "that skill's page"))
            " instead."
        }
        @if rest.is_empty() {
            (empty("No abilities on file. They are read from a screenshot of the \
                    Actions window, which nobody has contributed yet."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Ability" } th { "Category" } th { "Classes" } th.num { "Reuse" }
                    } }
                    tbody {
                        @for a in &rest {
                            tr {
                                td {
                                    @if let Some(i) = a.icon { (spell_icon(i)) " " }
                                    (ability_link(&a.name))
                                }
                                td { @if a.category.is_empty() { span.unknown { "—" } }
                                     @else { (a.category) } }
                                td { @if a.classes.is_empty() { span.unknown { "—" } }
                                     @else { (a.classes.join(" ")) } }
                                td.num { @if a.reuse_column.is_empty() { span.unknown { "—" } }
                                         @else { (a.reuse_column) } }
                            }
                        }
                    }
                }
            }
        }
    }
}
/// What the Actions window says about an ability.
///
/// Shown on a skill's page where the two share a name, and on the skills
/// index for the ones that are abilities and nothing else — stances,
/// invocations, and the small commands like Camp and Origin.
pub(super) fn ability_block(a: &AbilityView) -> Markup {
    html! {
        .tt {
            .tt-title { (a.name) }
            .tt-body {
                .tt-name {
                    @if let Some(i) = a.icon { (spell_icon(i)) " " }
                    (a.name)
                }
                // The tooltip's own heading, where it is a different word
                // rather than a longer one: the list says `Melee` and the
                // tooltip says `Attack`. Both are the client's, so both stay.
                @if !a.tooltip_title.is_empty() && a.tooltip_title != a.name {
                    .tt-sub { "the tooltip heads this “" (a.tooltip_title) "”" }
                }
                @if !a.classes.is_empty() { .tt-sub { (a.classes.join(" ")) } }
                @if !a.reuse_text.is_empty() { .tt-sub { (a.reuse_text) } }
                @if !a.category.is_empty() { .tt-sub { "Category: " (a.category) } }
                @if !a.description.is_empty() {
                    hr.tt-rule;
                    @for line in &a.description { p.tt-desc { (line) } }
                }
                @if !a.macro_command.is_empty() {
                    hr.tt-rule;
                    .tt-sub { code.altact { (a.macro_command) } }
                }
                @if !a.note.is_empty() { .tt-sub { span.unknown { (a.note) } } }
            }
        }
    }
}
