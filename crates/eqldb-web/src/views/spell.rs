//! The spell page and the spell list.
//!
//! The list shows what a character on this server could reach and says
//! underneath how many it left out and why. That sentence is the
//! section: the client's file holds every spell the engine has ever
//! had, so a page that did not say so would look like a catalogue of
//! this game rather than a filtered view of another one's.

use super::*;

/// A spell's icon, as a window onto the sheet it lives in.
///
/// The sheets are served whole rather than cut up, so this is a 40×40 hole
/// with the sheet slid behind it. A list of fifty spells then pulls three or
/// four images instead of fifty.
pub(super) fn spell_icon(icon: u32) -> Markup {
    let slot = spells::IconSlot::of(icon);
    let (x, y) = slot.offset();
    html! {
        // The game is no longer in the URL, but it is still in the directory
        // this reads from: the two clients draw different art, and
        // `tools/extract-spell-icons.py` writes each installation's sheets
        // under its own game. The handler supplies that segment, so a site
        // that has already extracted its icons does not have to do it again.
        span.icon
            style=(format!(
                "background-image:url(/static/spells/spells/{:02}.png);\
                 background-position:{}px {}px",
                slot.sheet, x, y))
            title=(format!("icon {icon}")) {}
    }
}
/// The line under a spell's name: what it costs and what it is.
pub(super) fn spell_facts(r: &SpellRow) -> Markup {
    let d = spells::duration(r.duration_formula, r.duration_ticks);
    html! {
        @if r.mana > 0 { span.tag { (r.mana) " mana" } " " }
        @if let Some(t) = spells::target(r.target) { span.tag { (t) } " " }
        @if let Some(s) = spells::skill(r.skill) { span.tag { (skill_link(s)) } " " }
        @if let Some(res) = spells::resist(r.resist) {
            @if r.resist != 0 { span.tag { (res) } " " }
        }
        @if d != spells::Duration::Instant { span.tag { (d.text()) } }
    }
}
#[allow(clippy::too_many_arguments)]
pub fn spell_list(
    q: &str,
    classes: &[&str],
    castable: bool,
    sort: SpellSort,
    page: i64,
    per_page: i64,
    rows: &[SpellRow],
    total: usize,
    level: &str,
    dir: &str,
    refs: &[spells::SpellRef],
    granted: &std::collections::HashSet<u32>,
    granted_only: bool,
) -> Markup {
    let base = "/spells".to_string();
    let qs = |p: i64| -> String {
        let mut s = format!("{base}?page={p}");
        if !q.is_empty() {
            s.push_str(&format!("&q={}", enc(q)));
        }
        for c in classes {
            s.push_str(&format!("&class={}", enc(c)));
        }
        if !castable {
            s.push_str("&all=1");
        }
        if granted_only {
            s.push_str("&granted=1");
        }
        if sort != SpellSort::default() {
            s.push_str(&format!("&sort={}", sort.as_str()));
        }
        if !level.is_empty() {
            s.push_str(&format!("&level={}&dir={}", enc(level), enc(dir)));
        }
        s
    };
    let last = if total == 0 {
        0
    } else {
        (total as i64 - 1) / per_page
    };

    html! {
        h1 { "Spells" }
        p.sub {
             (fmt::count(total as u64)) " spell"
            @if total != 1 { "s" }
            @if !classes.is_empty() {
                " a " (fmt::list(classes)) " can cast"
            }
            @if !level.is_empty() {
                " at level " (level) @if dir == "up" { " and above" } @else { " and below" }
            }
            @if !q.is_empty() { " matching “" (q) "”" }
        }

        // What the list is leaving out, said out loud.
        //
        // It leaves out most of the file — the spell file is the modern
        // EverQuest one and this server stops at 50 — and a list that quietly
        // The era note that stood here explained, on every load, that the
        // list stops at the level cap and why the rest are not offered. That
        // is a standing property of the site rather than news about this
        // page, and the About page carries it. What is still true and still
        // in the code is the reason there is no control to bring them back:
        // nothing establishes that a spell above the cap will ever exist on
        // this server, so offering it to browse would publish a guess about
        // content that may never arrive.

        form.filters action=(base) method="get" {
            input type="search" name="q" value=(q) placeholder="spell name…";
            " "
            // Three ordinary selects, one per class a character can be, rather
            // than one multi-select.
            //
            // A `<select multiple>` is chosen with ctrl-click, which does not
            // exist on a phone — the control is technically operable there and
            // practically not. Three single selects are a tap each on any
            // device, and they say the limit out loud instead of leaving a
            // reader to discover it.
            //
            // All three carry the same name, so the form submits
            // `class=Cleric&class=Druid` exactly as the multi-select did and
            // nothing behind this changes. An empty slot submits an empty
            // value, which `repeated` drops along with duplicates — so
            // choosing the same class twice is the same query, not an error.
            @for slot in 0..CLASS_SLOTS {
                select name="class" {
                    option value="" {
                        @if slot == 0 { "any class" } @else { "and…" }
                    }
                    @for c in CLASSES {
                        option value=(c)
                               selected[classes.get(slot) == Some(c)] { (c) }
                    }
                }
            }
            select name="sort" {
                @for (v, label) in [
                    ("level-desc", "highest level first"),
                    ("level", "lowest level first"),
                    ("name", "by name (A–Z)"),
                    ("name-desc", "by name (Z–A)"),
                    ("mana", "by mana"),
                    ("duration", "longest first"),
                    ("cast", "slowest to cast"),
                ] {
                    option value=(v) selected[sort.as_str() == v] { (label) }
                }
            }
            " "
            // A level and which side of it. Two controls rather than a range,
            // because the question a reader has is "what can I cast now" or
            // "what is still ahead", not "what sits between 42 and 47".
            select name="dir" {
                option value="down" selected[dir != "up"] { "level and below" }
                option value="up" selected[dir == "up"] { "level and above" }
            }
            " "
            input type="number" name="level" value=(level) min="1" max="249"
                  placeholder="level";
            " "
            label.sub {
                input type="checkbox" name="all" value="1" checked[!castable];
                " include what no class can cast"
            }
            " "
            // The list a reader wants after a change of invocation hands them
            // a pile of spells at once, which is what prompted it.
            label.sub {
                input type="checkbox" name="granted" value="1" checked[granted_only];
                " only what the game gives you"
            }
            " "
            button type="submit" {
                "Search"
            }
        }

        @if rows.is_empty() {
            (empty("No spells match."))
        } @else {
            ul.spells {
                @for r in rows {
                    li {
                        (spell_icon(r.icon))
                        .body {
                            (spell_link(r.id, &r.name))
                            // Proof from play that the game hands this one
                            // over. Worth a word in the list rather than only
                            // on the page: "do I have to go and find this"
                            // is the question a list of spells is being read
                            // to answer.
                            @if granted.contains(&r.id) {
                                " " span.tag title="The game grants this spell" { "granted" }
                            }
                            @if r.class_count == 0 {
                                " " span.unknown { "no class can cast this" }
                            } @else if r.min_level > 0 {
                                " " span.unknown {
                                    // With classes named the number is the
                                    // earliest *those* classes reach it, so
                                    // the label names them rather than
                                    // claiming a level for one of them.
                                    @if classes.is_empty() { "from level " }
                                    (r.min_level)
                                }
                            }
                            // The same renderer the spell page uses, given the
                            // same columns. Handed only the skill, it left
                            // every other token as written: "up to %T nearby
                            // enemies" in the list against "up to 8" on the
                            // page, which is one spell described two ways by
                            // one site.
                            //
                            // References included. They are resolved for the
                            // whole page in one query rather than one per row
                            // — see the handler — because the alternative was
                            // printing `*#8%N` where the page printed the name
                            // of the spell it triggers.
                            @let text = spells::render_full(
                                &r.description, &r.effects,
                                spells::duration(r.duration_formula, r.duration_ticks),
                                refs, quoted_row(r));
                            @if !text.is_empty() { p.desc { (client_markup(&text)) } }
                            p.meta { (spell_facts(r)) }
                        }
                    }
                }
            }

            @if last > 0 {
                p.sub style="margin-top:14px" {
                    @if page > 0 { a href=(qs(page - 1)) { "← previous" } " · " }
                    "page " (page + 1) " of " (last + 1)
                    @if page < last { " · " a href=(qs(page + 1)) { "next →" } }
                }
            }
        }

        // The paragraph that used to sit here explained where the spell data
        // comes from, which the About page also does and now does alone. It
        // had gone stale besides: it said the list was complete and that the
        // unreachable spells were "hidden unless you ask for them", and
        // neither is true since the cap, the expansion filter and the
        // unobtainable list. The note above the list already says what this
        // page is leaving out.
        @if matches!(sort, SpellSort::Level | SpellSort::LevelDesc) && classes.is_empty() {
        }
    }
}
pub fn spell_tooltip(p: &SpellPage) -> Markup {
    let d = spells::duration(p.duration_formula, p.duration_ticks);
    let described = spells::render_full(&p.description, &p.effects, d, &p.refs, quoted(p));
    html! {
        .tt.tt-spell {
            .tt-title { (p.name) }
            .tt-body {
                .tt-head {
                    (spell_icon(p.icon))
                    div {
                        .tt-name { (p.name) }
                        .tt-sub {
                            @if p.classes.is_empty() {
                                span.unknown { "no class can cast it" }
                            } @else {
                                @for (i, (c, lv)) in p.classes.iter().enumerate() {
                                    @if i > 0 { " · " }
                                    (c) " " span.unknown { (lv) }
                                }
                            }
                        }
                    }
                }

                @if !described.is_empty() {
                    hr.tt-rule;
                    .tt-desc { (client_markup(&described)) }
                }

                hr.tt-rule;
                .tt-grid {
                    // A discipline spends endurance and reads mana zero, so
                    // the row said "Mana: none" for all 3,475 of them and
                    // never mentioned what they actually cost.
                    @if p.endurance > 0 || p.discipline > 0 {
                        span.l { "Endurance:" }
                        span.v {
                            @if p.endurance > 0 { (fmt::count(p.endurance.max(0) as u64)) }
                            @else { span.unknown { "none" } }
                        }
                    } @else {
                        span.l { "Mana:" }
                        span.v {
                            @if p.mana > 0 { (fmt::count(p.mana.max(0) as u64)) }
                            @else { span.unknown { "none" } }
                        }
                    }
                    span.l { "Cast time:" } span.v { (spells::seconds(p.cast_ms)) }
                    @if p.recast_ms > 0 {
                        span.l { "Recast:" } span.v { (spells::seconds(p.recast_ms)) }
                    }
                    span.l { "Duration:" } span.v { (d.text()) }
                    span.l { "Target:" }
                    span.v { (decoded(spells::target(p.target), p.target)) }
                    @if p.range > 0 {
                        span.l { "Range:" }
                        span.v {
                            (p.range)
                            @if p.aoe_range > 0 { " · area " (p.aoe_range) }
                        }
                    }
                    span.l { "Resisted by:" }
                    span.v { (decoded(spells::resist(p.resist), p.resist)) }
                    @if let Some(sk) = spells::skill(p.skill) {
                        span.l { "Skill:" } span.v { (skill_link(sk)) }
                    }
                }
            }
        }
    }
}
pub fn spell(
    p: &SpellPage,
    granted: &[GrantedAt],
    // What patches have done to it. Empty until a patch has been compared,
    // and for every spell no patch has touched.
    history: &[eqldb_core::store::SpellChange],
    // A render of the creature this spell turns you or your pet into, or
    // summons, where one is on disk. See `spell_model_url`.
    model: Option<&str>,
) -> Markup {
    html! {
        // Before the heading, so it floats beside everything below it: the
        // creature portrait's figure, for the same kind of picture.
        @if let Some(src) = model {
            figure.portrait {
                img src=(src) alt=(format!("The model {} uses", p.name)) loading="lazy";
                figcaption { "Rendered from the client's own model." }
            }
        }
        h1 { (p.name) }
        p.sub { "spell " (p.id) }

        // Said before the numbers, not after them.
        //
        // The page is otherwise indistinguishable from a spell somebody can
        // actually learn, and a reader who arrived from a link — or from an
        // id they typed — would have no way to tell. It keeps its page rather
        // than answering 404, because an id that resolved should keep
        // resolving and because the judgement is about the game as it stands
        // rather than about the record.
        @if !p.obtainable {
            p.note {
                strong { "Nobody can get this one." }
                " It is in the client's spell file, which holds every spell the \
                 engine has ever had, including entries cut before release, \
                 replaced later, or never attached to a trainer, a merchant or a \
                 drop. It is left out of the spell list and the search for that \
                 reason. The page stays, in case it is ever wired up."
            }
        }

        // The same card the item pages use, in place of a table of the same
        // nine facts. A reader who has learned to read one tooltip should not
        // have to learn a second layout for the same kind of object.
        (spell_tooltip(p))

        @if !p.items.is_empty() || !granted.is_empty() {
            h2 { "How you get it" }
            // First, because it outranks everything under it: a spell the
            // game hands over is one nobody has to find, buy or be taught.
            @if !granted.is_empty() {
                p.note {
                    strong { "The game gives you this one." }
                    " "
                    @for (i, g) in granted.iter().enumerate() {
                        @if i > 0 { " " }
                        @if g.level > 0 {
                            "Granted on reaching level " (g.level) "."
                        } @else {
                            // Not "sometime". The game stops handing spells
                            // over after level 20, so a grant that names no
                            // level of its own still puts the spell inside
                            // the first twenty.
                            "Granted somewhere in the first " (GRANT_CEILING) " levels. \
                             The moment was not recorded, because it came with a \
                             change of invocation, which hands over every spell the \
                             new classes already qualify for. The game stops granting \
                             after level " (GRANT_CEILING) ", so it is no later \
                             than that."
                        }
                    }
                    " "
                    span.unknown {
                        "Seen "
                        (fmt::count(granted.iter().map(|g| g.observations as u64).sum()))
                        " time"
                        (if granted.iter().map(|g| g.observations).sum::<i64>() == 1 { "" } else { "s" })
                        " in parsed logs."
                    }
                }
            }
            @if !p.items.scrolls.is_empty() {
                ul {
                    @for item in &p.items.scrolls {
                        li {
                            (item_link(item))
                            " " span.unknown { "scribes it" }
                        }
                    }
                }
            }
            @if !p.items.effects.is_empty() {
                ul {
                    @for e in &p.items.effects {
                        li {
                            (item_link(&e.item))
                            " " span.tag { (e.kind) }
                            @if !e.detail.is_empty() { " " span.unknown { (e.detail) } }
                        }
                    }
                }
            }
        }

        @if !p.reagents.is_empty() {
            h2 { "Components" }
            ul {
                @for (r, name) in p.reagents.iter().zip(p.reagent_names.iter()) {
                    li {
                        @if r.count > 1 { (r.count) " × " }
                        @match name {
                            // The id is only a name once an inventory dump has
                            // taught eqldb what it is. Until then it stays a
                            // number rather than becoming a guess.
                            Some(n) => (item_link(n)),
                            None => span.unknown { "item " (r.item_id) },
                        }
                        @if !r.consumed { " " span.tag { "not consumed" } }
                    }
                }
            }
        }

        @if !p.effects.is_empty() {
            h2 { "Effects" }
            .wrap {
                table {
                    thead { tr {
                        th.num { "Slot" } th { "Affect" } th.num { "Base" }
                        th.num { "Max" } th.num { "Formula" }
                    } }
                    tbody {
                        @for e in &p.effects {
                            tr {
                                td.num { (e.slot) }
                                td { (affect_cell(e, &p.refs)) }
                                td.num { (e.base) }
                                td.num { @if e.max == 0 { span.unknown { "—" } }
                                         @else { (e.max) } }
                                td.num { span.unknown { (e.calc) } }
                            }
                        }
                    }
                }
            }
        }

        // The progression this belongs to. The thing a reader actually wants
        // from a spell page after the numbers: what comes before it and what
        // replaces it.
        @if p.line_members.len() > 1 {
            h2 { "Spell line" }
            p.sub {
                (p.line_members.len()) " ranks, in the order the game numbers them"
            }
            ul.spells {
                @for (id, name, level) in &p.line_members {
                    li {
                        span {
                            @if *id == p.id {
                                strong { (name) }
                            } @else {
                                (spell_link(*id, name))
                            }
                            " "
                            @if *level > 0 {
                                span.unknown { "level " (level) }
                            } @else {
                                span.unknown { "no class learns it" }
                            }
                        }
                    }
                }
            }
        }

        // Every item that carries this spell, behind the catalogue's own
        // gate: an item nobody here has met does not appear, so a spell page
        // cannot be used to enumerate items the item pages will not show.
        @if !p.on_items.is_empty() {
            h2 { "Items with this effect" }
            p.sub {
                @if p.on_items_total as usize > p.on_items.len() {
                    "Showing " (p.on_items.len()) " of "
                    (fmt::count(p.on_items_total.max(0) as u64)) " items"
                } @else {
                    (fmt::count(p.on_items.len() as u64)) " item"
                    @if p.on_items.len() != 1 { "s" }
                }
                " on file carrying it."
            }
            ul.spells {
                @for (name, kind) in &p.on_items {
                    li {
                        span {
                            (item_link(name))
                            " " span.unknown { (kind) }
                        }
                    }
                }
            }
        }

        @if !p.messages.is_empty() {
            h2 { "What you see" }
            .wrap {
                table {
                    tbody {
                        @for (k, v) in &p.messages {
                            (fact(message_label(k), html! { (v) }))
                        }
                    }
                }
            }
        }
        // What patches have done to it. Last, because it is the spell's
        // past and everything above is its present.
        (spell_history(history))
    }
}
/// A spell's own history, for its page.
/// An effect slot's affect, and the spell it casts, procs or triggers by
/// name: "trigger spell: Denon's Desperate Echo" rather than a bare 100.
pub(super) fn affect_cell(
    e: &eqldb_core::spells::Effect,
    refs: &[eqldb_core::spells::SpellRef],
) -> Markup {
    html! {
        @if e.known() { (e.name()) }
        @else { span.unknown { (e.name()) } }
        @if let Some(r) = e.spell().and_then(|id| refs.iter().find(|r| r.id == id)) {
            ": " (spell_link(r.id, &r.name))
        }
    }
}

pub(super) fn spell_history(rows: &[eqldb_core::store::SpellChange]) -> Markup {
    html! {
        @if !rows.is_empty() {
            h2 { "History" }
            .wrap {
                table {
                    thead { tr { th { "Patch" } th { "Field" } th { "What moved" } } }
                    tbody {
                        @let twice = super::repeated_dates(rows.iter().map(|r| r.date.as_str()));
                        @for r in rows {
                            tr {
                                td {
                                    (super::patch_link(&r.label, &r.date,
                                                       twice.contains(r.date.as_str())))
                                }
                                td { span.unknown { (r.field) } }
                                td { (r.said) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One class's Reincarnation AA, from `assets/reincarnation.json`.
#[derive(serde::Deserialize)]
pub struct ReincarnationClass {
    pub class: String,
    /// `None` while the client still calls it `Reincarnation <Class>`.
    pub ability: Option<String>,
    pub spell: Option<u32>,
    pub passive: String,
    #[serde(default)]
    pub activated: String,
    pub released: Option<String>,
    /// The ability's spell, joined in by the handler.
    #[serde(skip)]
    pub page: Option<SpellPage>,
    /// Its passive's numbers, from `assets/reincarnation-ranks.json`.
    #[serde(skip)]
    pub ranks: Option<RankValues>,
}

/// What the AA window showed for one Reincarnation AA: how many ranks it
/// has, and the numbers its passive's `#1`, `#2` .. take at each rank read.
///
/// The client holds only the sentence. The numbers come from the server
/// with the AA, so they are transcribed, into a file of their own.
#[derive(serde::Deserialize, Clone, Debug, Default)]
pub struct RankValues {
    /// The window's Cur/Max.
    pub max: u32,
    /// Rank -> placeholder number -> value.
    #[serde(default)]
    pub ranks: std::collections::BTreeMap<u32, std::collections::BTreeMap<u8, i64>>,
}

/// The expansion a character must own to Reincarnate, as the client says it.
#[derive(serde::Deserialize)]
pub struct ReincarnationRequirement {
    pub expansion: String,
    pub message: String,
    pub added: Option<String>,
}

/// One race's Reincarnation AA: a passive and nothing to activate.
#[derive(serde::Deserialize)]
pub struct ReincarnationRace {
    pub race: String,
    pub passive: String,
    pub added: Option<String>,
    pub changed: Option<String>,
    #[serde(skip)]
    pub ranks: Option<RankValues>,
}

/// An AA's text with its `#1`, `#2` .. filled from the ranks read, and
/// drawn as X, Y, Z where none has been.
///
/// They are per-rank values the server sends with the AA, and the client
/// holds only the sentence they go into. Several ranks read are written in
/// rank order, `3/6/9`; the title says which ranks they are.
fn rank_text(text: &str, ranks: Option<&RankValues>) -> Markup {
    const NAMES: [&str; 3] = ["X", "Y", "Z"];
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('#') {
        let n = rest[at + 1..]
            .bytes()
            .next()
            .filter(|b| (b'1'..=b'3').contains(b));
        let Some(n) = n else {
            parts.push((rest[..=at].to_string(), None));
            rest = &rest[at + 1..];
            continue;
        };
        parts.push((rest[..at].to_string(), Some(n - b'0')));
        rest = &rest[at + 2..];
    }
    parts.push((rest.to_string(), None));
    let read = |n: u8| -> Vec<(u32, i64)> {
        ranks
            .map(|r| {
                r.ranks
                    .iter()
                    .filter_map(|(rank, vals)| vals.get(&n).map(|v| (*rank, *v)))
                    .collect()
            })
            .unwrap_or_default()
    };
    html! {
        @for (s, n) in &parts {
            (s)
            @if let Some(n) = n {
                @let seen = read(*n);
                @if seen.is_empty() {
                    var title="set by the AA's rank" { (NAMES[(*n - 1) as usize]) }
                } @else {
                    @let which = seen.iter().map(|(r, _)| r.to_string()).collect::<Vec<_>>().join(", ");
                    @let of = ranks.map_or(0, |r| r.max);
                    strong title={ (if seen.len() == 1 { "rank " } else { "ranks " }) (which) " of " (of) } {
                        (seen.iter().map(|(_, v)| v.to_string()).collect::<Vec<_>>().join("/"))
                    }
                }
            }
        }
    }
}

/// An AA's rank count, or a dash where the window has not been read.
fn rank_count(ranks: Option<&RankValues>) -> Markup {
    html! {
        @match ranks {
            Some(r) if r.max > 0 => (r.max),
            _ => span.unknown { "—" },
        }
    }
}

fn patch_day(label: &Option<String>) -> Markup {
    html! {
        @match label {
            Some(l) => (section_wrap("patches", format!("/patch/{}", enc(l)),
                                     html! { (l.get(..10).unwrap_or(l)) })),
            None => span.unknown { "—" },
        }
    }
}

/// `/reincarnation`: the Class and Race Reincarnation AAs.
pub fn reincarnation(
    classes: &[ReincarnationClass],
    others: &[ReincarnationClass],
    races: &[ReincarnationRace],
    requires: Option<&ReincarnationRequirement>,
) -> Markup {
    let named = classes.iter().filter(|c| c.ability.is_some()).count();
    html! {
        h1 { "Reincarnation" }
        p.sub {
            (named) " of " (classes.len()) " class abilities named, and "
            (races.len()) " race passives. Each class AA is a passive that "
            "becomes an activated ability. A figure in a passive is the rank it "
            "was read at; " var { "X" } ", " var { "Y" } " and " var { "Z" } " are "
            "figures not yet read."
        }
        @if let Some(r) = requires {
            p {
                "Requires " strong { (r.expansion) } ". Without it the client says "
                q { (r.message) }
                @if r.added.is_some() { " (since " (patch_day(&r.added)) ")" }
                "."
            }
        }

        h2 { "Class Reincarnation" }
        .wrap {
            table {
                thead { tr { th { "Class" } (reincarnation_heads()) } }
                tbody {
                    @for c in classes {
                        tr { td { (c.class) } (reincarnation_cells(c)) }
                    }
                }
            }
        }

        // AAs titled `Reincarnation: <name>` that belong to no class or race:
        // Completionist, ranked up by finishing every Class Reincarnation.
        @if !others.is_empty() {
            h2 { (others.iter().map(|c| c.class.as_str()).collect::<Vec<_>>().join(", ")) }
            .wrap {
                table {
                    thead { tr { th { "AA" } (reincarnation_heads()) } }
                    tbody {
                        @for c in others {
                            tr { td { (c.class) } (reincarnation_cells(c)) }
                        }
                    }
                }
            }
        }

        h2 { "Race Reincarnation" }
        .wrap {
            table {
                thead { tr { th { "Race" } th { "Passive" } th.num { "Ranks" } th { "Added" } th { "Changed" } } }
                tbody {
                    @for r in races {
                        tr {
                            td { (r.race) }
                            td { @if r.passive.is_empty() { span.unknown { "no text yet" } }
                                 @else { (rank_text(&r.passive, r.ranks.as_ref())) } }
                            td.num { (rank_count(r.ranks.as_ref())) }
                            td { (patch_day(&r.added)) }
                            td { (patch_day(&r.changed)) }
                        }
                    }
                }
            }
        }
    }
}

/// The columns a Reincarnation ability's row has after its first.
fn reincarnation_heads() -> Markup {
    html! {
        th { "Ability" } th { "When activated" } th { "Passive" } th.num { "Ranks" }
        // No cast time, recast or mana: all ten spells read zero,
        // because the AA carries its own timer.
        th { "Target" } th.num { "Range" } th { "Duration" }
        th { "Released" }
    }
}

/// A Reincarnation ability's cells after its first: the ability, its two
/// texts, its spell's target, range and duration, and the patch it came in.
fn reincarnation_cells(c: &ReincarnationClass) -> Markup {
    html! {
        td {
            @match (&c.ability, &c.page) {
                (Some(a), Some(p)) => {
                    (spell_icon(p.icon)) " " (spell_link(p.id, a))
                }
                (Some(a), None) => (a),
                (None, _) => span.unknown { "not yet named" },
            }
        }
        td { @if c.activated.is_empty() { span.unknown { "—" } }
             @else { (c.activated) } }
        td { (rank_text(&c.passive, c.ranks.as_ref())) }
        td.num { (rank_count(c.ranks.as_ref())) }
        @if let Some(p) = &c.page {
            td { (decoded(spells::target(p.target), p.target)) }
            td.num { @if p.range > 0 { (p.range) }
                     @else { span.unknown { "—" } } }
            td { (spells::duration(p.duration_formula, p.duration_ticks).text()) }
        } @else {
            td.unknown { "—" } td.unknown { "—" } td.unknown { "—" }
        }
        td { (patch_day(&c.released)) }
    }
}

/// One stance, invocation or arte, from `assets/artes.json`.
#[derive(serde::Deserialize)]
pub struct Arte {
    /// `stance`, `invocation` or `arte`.
    pub kind: String,
    pub name: String,
    /// What the client prints when you take it up.
    pub message: String,
    pub added: Option<String>,
    /// The stance window's description, one string per paragraph.
    #[serde(default)]
    pub description: Vec<String>,
    /// Its hotbar button's spell icon. Chained has no button.
    #[serde(default)]
    pub icon: Option<u32>,
    /// The patch whose build first carried today's description; None when
    /// the first kept build already had it.
    #[serde(default)]
    pub description_changed: Option<String>,
}

/// A message about a kind as a whole: `You cannot change artes yet.`
#[derive(serde::Deserialize)]
pub struct ArteRule {
    pub text: String,
}

/// The kinds in the order the page shows them, newest first: artes arrived
/// on 4 Nov 2026, and stances and invocations were in the client before the
/// first snapshot that kept its strings.
const ARTE_KINDS: [(&str, &str); 3] = [
    ("arte", "Artes"),
    ("stance", "Stances"),
    ("invocation", "Invocations"),
];

/// `/artes`: the stances, invocations and artes the client names, and what
/// each one does.
///
/// The description is the stance window's, out of `eqgame.exe`. Nothing in
/// the client says who may use one, so there is no column for it rather
/// than a column of dashes.
pub fn artes(
    entries: &[Arte],
    rules: &std::collections::BTreeMap<String, Vec<ArteRule>>,
) -> Markup {
    let count = |k: &str| entries.iter().filter(|e| e.kind == k).count();
    html! {
        h1 { "Stances, invocations and artes" }
        p.sub {
            (count("stance")) " stances, " (count("invocation")) " invocations and "
            (count("arte")) " artes, and what each one does."
        }
        @for (kind, title) in ARTE_KINDS {
            @let rows: Vec<&Arte> = entries.iter().filter(|e| e.kind == kind).collect();
            @if !rows.is_empty() {
                h2 { (title) }
                .wrap {
                    table {
                        thead { tr {
                            th { "Name" } th { "What it does" } th { "What the client says" }
                            th { "Added" } th { "Changed" }
                        } }
                        tbody {
                            @for e in &rows {
                                tr {
                                    td.whole {
                                        @if let Some(i) = e.icon { (spell_icon(i)) " " }
                                        (e.name)
                                    }
                                    td {
                                        @for (i, para) in e.description.iter().enumerate() {
                                            @if i > 0 { br; br; }
                                            (para)
                                        }
                                    }
                                    td { (e.message) }
                                    td { (patch_day(&e.added)) }
                                    td { (patch_day(&e.description_changed)) }
                                }
                            }
                        }
                    }
                }
                @if let Some(rs) = rules.get(kind).filter(|r| !r.is_empty()) {
                    ul.plain {
                        @for r in rs {
                            li { (r.text) }
                        }
                    }
                }
            }
        }
    }
}
