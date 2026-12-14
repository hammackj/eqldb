//! Focus effects: the catalogue, and one effect.
//!
//! # Why these are not the `/focus` page
//!
//! `/focus` is a shopping list — which items carry a focus I can wear, in
//! this slot, for my class. It answers with items, and the effect is a column
//! on them. That is the right shape for "what should I equip" and the wrong
//! shape for "what is Affliction Efficiency, and what has it". The second
//! question had no address at all; these two pages are it.
//!
//! # Why not a spell page
//!
//! Every focus effect on file resolves to a row in `spells`, so `/spell/<id>`
//! nearly answers — and the way it misses is instructive. A spell page is
//! built for a thing you cast, so it leads with `no class can cast it`,
//! `Mana: none` and `Cast time: —`. All true, all useless, and the first one
//! reads as a defect rather than as a category. The raw slots still live
//! there and this links to them; what it does not do is make a reader who
//! wanted "what does this do for me" read a casting table first.

use super::*;
use eqldb_core::store::{FocusEffectPage, FocusFamily, FocusHosts, FocusMechanics};

/// The address of one effect.
fn effect_url(slug: &str) -> String {
    format!("/focus-effect/{slug}")
}

/// The rank, as the game writes it: `I`, `II`, `13`.
///
/// Taken off the end of the effect's own name rather than re-derived from the
/// number, because the game uses two schemes — roman for most, arabic for the
/// Resonance lines — and printing `XIII` where the client says `13` would be
/// a name nobody can search for.
fn rank_label(name: &str, family: &str) -> String {
    name.strip_prefix(family)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "—".into())
}

/// Every focus effect on file, grouped by the family it belongs to.
pub fn focus_catalog(families: &[FocusFamily]) -> Markup {
    let effects: usize = families.iter().map(|f| f.ranks.len()).sum();
    html! {
        h1 { "Focus effects" }
        p.sub {
            (fmt::count(effects as u64)) " effect"
            (if effects == 1 { "" } else { "s" })
            " in " (fmt::count(families.len() as u64)) " famil"
            (if families.len() == 1 { "y" } else { "ies" })
        }

        p.note {
            "A focus does nothing on its own: it modifies a spell you already "
            "cast. Ranks within a family do the same thing by more — "
            strong { "II" } " where there is a " strong { "I" } " is the one "
            "worth hunting. Looking for something to wear instead? "
            a href="/focus" { "Focus items" } " searches by slot and class."
        }

        @if families.is_empty() {
            (empty("No focus effects on file. They arrive with item readings —
                    a tooltip naming one is what puts it here."))
        } @else {
            .wrap {
                table {
                    thead {
                        tr {
                            th { "Family" }
                            th { "Ranks" }
                            th.num { "Items" }
                        }
                    }
                    tbody {
                        @for f in families {
                            // An unranked family is a family of one, and the
                            // rank chip for it was an em dash -- a link whose
                            // whole label is a punctuation mark, and the only
                            // way into the page. The name carries the link
                            // instead, and the ranks column says plainly that
                            // there is one of it.
                            @let lone = f.ranks.len() == 1 && f.ranks[0].rank == 0;
                            tr {
                                td {
                                    @if lone {
                                        a href=(effect_url(&f.ranks[0].slug)) { (f.family) }
                                    } @else {
                                        (f.family)
                                    }
                                }
                                td.ranks {
                                    @if lone {
                                        span.dim { "one, unranked" }
                                    } @else {
                                        @for r in &f.ranks {
                                            a.rank href=(effect_url(&r.slug))
                                              title=(r.name) {
                                                (rank_label(&r.name, &f.family))
                                            }
                                            " "
                                        }
                                    }
                                }
                                // The family's own count, not the sum of its
                                // ranks: one item carrying two ranks is one
                                // item, and adding them would overstate how
                                // much is out there.
                                td.num { (fmt::count(f.items.max(0) as u64)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One focus effect: what it does, and what carries it.
///
/// `detail` is the spell row behind it, where the spells section is open and
/// the effect resolves to one. Absent, the page still stands: the ranks and
/// the carriers are item data and answer to the items lock alone.
/// Where to put it: the augment, and the best hosts for it.
///
/// # Why this is not the carriers table
///
/// "What carries it" answers *what has this effect on file*, and for an
/// augment that is the wrong half of the answer. An augment is not a thing
/// you wear — it is a thing you put in something you wear, and the item it
/// was read on is merely where somebody happened to see it. The carriers
/// table said `Bone-Clasped Girdle (Exaltation)` and stopped; the belt a
/// Shaman should actually be wearing that effect on is a different item
/// entirely, and nothing on the site joined the two up.
///
/// # The socket is only on a graded item
///
/// Every one of the 393 ungraded items on file with any augment slot has
/// exactly `Ornamentation` — not one of them has a Focus socket. Every graded
/// item with slots has one, at all ten grades on file. So the ranking below
/// names the item and the reader still has to find it at `+1` or better,
/// which is not a caveat about our data: it is the rule the game is playing.
fn where_to_put_it(
    h: &FocusHosts,
    classes: &[String],
    all_classes: &[String],
    slug: &str,
) -> Markup {
    html! {
        h2 { "Where to put it" }
        p.sub {
            (item_link(&h.aug.item)) " is an augment worn in "
            strong { (h.aug.slot) } ", so it goes in a "
            (h.aug.slot.to_lowercase()) " item — and the best "
            (h.aug.slot.to_lowercase()) " is not the one it was read on."
        }

        p.note {
            strong { "The host has to be " span.tag { "+1" } " or better." }
            " No ungraded item on file has a Focus socket — every one of the "
            "393 with any slot at all has only " span.tag { "Ornamentation" }
            ". Every graded one has the Focus socket. The ranking below scores "
            "base readings, because that is the only way to rank items against "
            "each other, so it names the item and you still have to find it "
            "upgraded."
        }

        // The augment's own class line, which is a second gate and an easy
        // one to miss: a belt the character can wear carrying an augment that
        // refuses them is not an answer to the question they asked.
        p.sub.dim {
            "The augment itself is usable by "
            @if h.aug.classes.eq_ignore_ascii_case("all") { "ALL" }
            @else if h.aug.classes.is_empty() { span.unknown { "nobody on file" } }
            @else { (h.aug.classes.replace('|', " ")) }
            "."
        }
        @if !classes.is_empty() && !h.usable {
            p.note.bad {
                "A " (classes.join("/")) " cannot use that augment, so none of "
                "these is an answer for them. The hosts are below anyway — the "
                "question was asked and an empty page answers it worse than "
                "naming the obstacle does."
            }
        }

        // Same three selects as /best-in-slot, submitting back to this page.
        // A GET form carries its own fields and nothing else, so the class
        // pick is the whole query string here and needs no hidden carriers.
        form.filters method="get" action=(effect_url(slug)) {
            (class_selects(classes, all_classes))
            span.break {}
            button type="submit" { "Rank" }
            @if !classes.is_empty() {
                a.clear href=(effect_url(slug)) { "clear" }
            }
        }

        @if classes.is_empty() {
            // The same refusal /best-in-slot makes, for the same reason: the
            // unfiltered ranking is not a superset, it is a different one.
            // Every class weight is off, and the list leads with items no
            // single class can wear.
            p.sub {
                "Pick a class above. Which " (h.aug.slot.to_lowercase())
                " is best is a question about a character — what they can "
                "wear, and what a point of it is worth to them."
            }
        } @else if h.hosts.is_empty() {
            (empty("Nothing on file that those classes can wear takes it."))
        } @else {
            p.sub {
                "Best of the " (fmt::count(h.considered as u64)) " "
                (h.aug.slot.to_lowercase()) " item"
                @if h.considered != 1 { "s" }
                " a " (classes.join("/")) " can wear, ranked on everything "
                "they carry. The score is the "
                a href=(format!("/best-in-slot?{}", carried_classes(classes))) {
                    "best-in-slot"
                }
                " score and cannot disagree with it."
            }
            .wrap {
                table {
                    @let weaponish = h.hosts.iter().any(|i| i.weapon);
                    thead { tr {
                        th { "Item" }
                        @if weaponish { th.num { "Ratio" } }
                        th.num { "Score" }
                        th { "What it scored on" }
                        th { "Usable by" }
                    } }
                    tbody {
                        @for i in &h.hosts {
                            tr {
                                td {
                                    (item_link(&i.name))
                                    @if i.two_handed { " " span.tag { "2H" } }
                                }
                                @if weaponish {
                                    td.num {
                                        @if i.weapon { (format!("{:.2}", i.ratio)) }
                                        @else { span.unknown { "—" } }
                                    }
                                }
                                td.num { (format!("{:.2}", i.score)) }
                                td {
                                    @for (n, (name, value, share)) in
                                        i.parts.iter().take(4).enumerate() {
                                        @if n > 0 { span.unknown { " · " } }
                                        (name) " "
                                        @if name == "Ratio" { (format!("{value:.2}")) }
                                        @else { (format!("{value:.0}")) }
                                        " " span.unknown { "(" (format!("{share:.2}")) ")" }
                                    }
                                    @if i.parts.len() > 4 {
                                        span.unknown { " · +" (i.parts.len() - 4) " more" }
                                    }
                                }
                                td.whole {
                                    @if i.classes.eq_ignore_ascii_case("all") { "ALL" }
                                    @else { (i.classes.replace('|', " ")) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn focus_effect(
    p: &FocusEffectPage,
    detail: Option<&eqldb_core::store::SpellPage>,
    hosts: Option<&FocusHosts>,
    classes: &[String],
    all_classes: &[String],
) -> Markup {
    // Derived here rather than handed in, the same way `spell_tooltip` does
    // it: the handler's job is to decide whether the reader may see the spell
    // row at all, and this is what the page makes of it once they may.
    let mech: FocusMechanics = detail
        .map(|s| eqldb_core::store::focus_mechanics(&s.effects))
        .unwrap_or_default();
    let described = detail
        .map(|s| {
            let d = spells::duration(s.duration_formula, s.duration_ticks);
            spells::render_full(&s.description, &s.effects, d, &s.refs, quoted(s))
        })
        .unwrap_or_default();
    html! {
        h1 { (p.name) }
        // Not the full name again -- the h1 is directly above it. The rank
        // alone is what the heading does not already say.
        p.sub {
            "focus effect"
            @if p.rank > 0 { " · rank " (rank_label(&p.name, &p.family)) }
        }

        @if !described.is_empty() {
            p.lead { (client_markup(&described)) }
        }

        // The shape of it, from the slots. Only the rows that have an answer:
        // a grid of dashes is a promise the data cannot keep.
        @if mech.modifies.is_some()
            || mech.level_cap.is_some()
            || mech.beneficial.is_some()
            || mech.min_duration_secs.is_some()
        {
            .tt-grid.focus-facts {
                @if let Some(w) = mech.modifies {
                    span.l { "Modifies:" } span.v { (w) }
                }
                @if let Some(b) = mech.beneficial {
                    span.l { "Applies to:" }
                    span.v { (if b { "beneficial spells" } else { "detrimental spells" }) }
                }
                @if let Some(s) = mech.min_duration_secs {
                    span.l { "Lasting at least:" }
                    span.v { (eqldb_core::fmt::duration(s.max(0) as u64)) }
                }
                @if let Some(l) = mech.level_cap {
                    span.l { "Full strength to level:" }
                    span.v {
                        (l)
                        // Not "and then nothing". The bonus decays above the
                        // cap rather than stopping, and the description says
                        // at what rate -- so this says which of the two it is
                        // and leaves the number to the prose.
                        " " span.dim.small { "(it decays above this, not stops)" }
                    }
                }
            }
        }

        @if p.siblings.len() > 1 {
            h2 { "Ranks" }
            p.sub.dim {
                "Same effect, more of it. "
                @if let Some(best) = p.siblings.last() {
                    @if best.name == p.name {
                        "This is the best rank on file."
                    } @else {
                        "The best on file is "
                        a href=(effect_url(&best.slug)) { (best.name) } "."
                    }
                }
            }
            .wrap {
                table {
                    thead {
                        tr { th { "Rank" } th { "Effect" } th.num { "Items" } }
                    }
                    tbody {
                        @for r in &p.siblings {
                            tr {
                                td { (rank_label(&r.name, &p.family)) }
                                td {
                                    @if r.name == p.name {
                                        strong { (r.name) }
                                        " " span.tag { "this one" }
                                    } @else {
                                        a href=(effect_url(&r.slug)) { (r.name) }
                                    }
                                }
                                td.num { (fmt::count(r.items.max(0) as u64)) }
                            }
                        }
                    }
                }
            }
        }

        h2 { "What carries it" }
        @if p.carriers.is_empty() {
            (empty("Nothing on file carries this."))
        } @else {
            @let any_ac = p.carriers.iter().any(|c| c.ac.is_some());
            .wrap {
                table {
                    thead {
                        tr {
                            th { "Item" }
                            th { "Slot" }
                            th { "Classes" }
                            @if any_ac { th.num { "AC" } }
                            th { "Detail" }
                        }
                    }
                    tbody {
                        @for c in &p.carriers {
                            tr {
                                td {
                                    (item_link(&c.item))
                                    @if c.augment {
                                        " " span.tag title="An augment: a focus you \
                                            have once it is socketed into something \
                                            with a free slot" { "augment" }
                                    }
                                }
                                td { @if c.slot.is_empty() { span.unknown { "not read" } }
                                     @else { (c.slot) } }
                                td { @if c.classes.is_empty() { span.unknown { "not read" } }
                                     @else { (c.classes) } }
                                @if any_ac {
                                    td.num {
                                        @match c.ac {
                                            Some(v) => (v),
                                            // Not a zero. Nobody has read a
                                            // base tooltip for this one, which
                                            // is a different fact from an item
                                            // with no AC.
                                            None => span.unknown { "—" },
                                        }
                                    }
                                }
                                td { @if c.detail.is_empty() { span.unknown { "—" } }
                                     @else { (c.detail) } }
                            }
                        }
                    }
                }
            }
        }

        @if let Some(h) = hosts {
            (where_to_put_it(h, classes, all_classes, &p.slug))
        }

        // The raw slots stay on the spell page. This is the link to them
        // rather than a second copy: one table, one place it can go stale.
        @if let Some(s) = detail {
            p.sub.dim {
                "The client records this as spell " (s.id) ". "
                a href=(format!("/spell/{}", s.id)) { "Its effect slots" }
                " are on the spell page."
            }
        }

        p.sub.dim {
            a href="/focus-effects" { "All focus effects" }
            " · " a href="/focus" { "Focus items by slot and class" }
        }
    }
}

/// Items that carry a focus effect.
pub fn focus_items(
    rows: &[eqldb_core::store::FocusItem],
    families: &[String],
    slot: &str,
    family: &str,
    classes: &[String],
    all_classes: &[String],
    unread: usize,
) -> Markup {
    html! {
        h1 { "Focus items" }
        p.sub {
            "A focus does nothing on its own: it modifies a spell you already
             cast. So the question is not which item is best in a slot, but
             which slot can carry "
            em { "Improved Damage" }
            " at all, and the best rank of it you can wear. "
            a href="/focus-effects" { "The effects themselves" }
            " are catalogued separately."
        }
        form.filters method="get" action="/focus" {
            label {
                "Slot "
                select name="slot" {
                    option value="" { "any" }
                    @for s in eqldb_core::store::SLOTS {
                        option value=(s) selected[slot == *s] { (s) }
                    }
                }
            }
            label {
                "Focus "
                select name="focus" {
                    option value="" { "any" }
                    @for f in families {
                        option value=(f) selected[family == f] { (f) }
                    }
                }
            }
            (class_selects(classes, all_classes))
            span.break {}
            button type="submit" { "Filter" }
            @if !slot.is_empty() || !family.is_empty() || !classes.is_empty() {
                a.clear href="/focus" { "clear" }
            }
        }

        p.sub {
            (fmt::count(rows.len() as u64))
            @if rows.len() == 1 { " item" } @else { " items" }
            @if !slot.is_empty() || !family.is_empty() || !classes.is_empty() { " match" }
            "."
            // Said whether or not it bites, so the number means the same
            // thing on every view of this page. An item known only from a
            // graded copy has no slot on file -- which is not the same as
            // having no slot, and a slot filter cannot speak for it.
            @if unread > 0 && !slot.is_empty() {
                " "
                span.unknown {
                    (fmt::count(unread as u64)) " more carry a focus and have no
                     base tooltip on file, so nobody has read their slot. A
                     slot filter leaves those out rather than guess."
                }
            }
        }

        @if rows.is_empty() {
            (empty("Nothing on file carries that focus in that slot."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Item" } th { "Slot" } th { "Focus" } th { "Classes" }
                    } }
                    tbody {
                        @for f in rows {
                            tr {
                                td {
                                    (item_link(&f.item))
                                    @if f.augment { " " span.tag { "augment" } }
                                }
                                td {
                                    @if f.slot.is_empty() {
                                        span.unknown { "not read" }
                                    } @else { (f.slot) }
                                }
                                td {
                                    @for (n, (id, spell, detail)) in
                                        f.effects.iter().enumerate()
                                    {
                                        @if n > 0 { " · " }
                                        @match id {
                                            // No page, so no link. It stays
                                            // named rather than hidden: the
                                            // item does carry it.
                                            Some(i) => (spell_link(*i, spell)),
                                            None => (spell.as_str()),
                                        }
                                        @if !detail.is_empty() {
                                            " " span.unknown { (detail) }
                                        }
                                    }
                                }
                                td {
                                    @if f.classes.is_empty() {
                                        span.unknown { "not read" }
                                    } @else { (f.classes.replace('|', " ")) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The Clickies page: every item that carries a click effect.
///
/// # Why the columns are what they are
///
/// A reader arriving here is asking one of two questions --- "what can I
/// click for X" and "what should I be carrying" --- and the second turns
/// almost entirely on **Must Equip vs Can Equip**. A must-equip click costs
/// you a slot; a can-equip one costs you a bag square. That is the column
/// this page exists for, and it is the reason the equip requirement is a
/// filter as well as a column.
///
/// Cast, level and cooldown are read out of the tooltip's own words by
/// `read_click` --- the stored string stays verbatim. Sorting them is left to
/// the table's own header sort, which every table on the site already has, so
/// no column here has to guess which one a reader wants first.
pub fn click_items(
    rows: &[eqldb_core::store::ClickItem],
    granted: &[eqldb_core::store::GrantedClick],
    effects: &[String],
    spell: &str,
    equip: &str,
    classes: &[String],
    all_classes: &[String],
) -> Markup {
    use eqldb_core::store::Equip;
    html! {
        h1 { "Clickies" }
        p.sub {
            "An item with a click effect casts a spell you may not have --- a
             port, a gate, a heal, an illusion. The line to read is "
            em { "must equip" }
            " against "
            em { "can equip" }
            ": the first costs you the slot you are wearing it in, and the
             second is something you carry in a bag and click."
        }
        form.filters method="get" action="/clickies" {
            label {
                "Effect "
                select name="click" {
                    option value="" { "any" }
                    @for e in effects {
                        option value=(e) selected[spell == e] { (e) }
                    }
                }
            }
            label {
                "Equip "
                select name="equip" {
                    option value="" { "any" }
                    @for e in [Equip::Can, Equip::Must] {
                        option value=(e.slug()) selected[equip == e.slug()] { (e.label()) }
                    }
                    // The tooltips that say neither, offered as its own
                    // answer rather than folded into "can equip". Silence is
                    // not permission, and a reader filtering for what they can
                    // click out of a bag should not be handed a guess.
                    option value=(Equip::Unsaid.slug()) selected[equip == Equip::Unsaid.slug()] {
                        "not stated"
                    }
                }
            }
            (class_selects(classes, all_classes))
            span.break {}
            button type="submit" { "Filter" }
            @if !spell.is_empty() || !equip.is_empty() || !classes.is_empty() {
                a.clear href="/clickies" { "clear" }
            }
        }

        p.sub {
            (fmt::count(rows.len() as u64))
            @if rows.len() == 1 { " item" } @else { " items" }
            @if !spell.is_empty() || !equip.is_empty() || !classes.is_empty() { " match" }
            "."
        }

        @if rows.is_empty() {
            (empty("Nothing on file carries that click."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Item" } th { "Click" } th { "Equip" }
                        th { "Cast" } th { "Level" } th { "Cooldown" }
                        th { "Slot" } th { "Classes" }
                    } }
                    tbody {
                        @for c in rows {
                            @let first = &c.effects[0];
                            tr {
                                td {
                                    (item_link(&c.item))
                                    @if c.augment { " " span.tag { "augment" } }
                                }
                                td { (click_names(&c.effects)) }
                                td {
                                    @match first.read.equip {
                                        Some(e) => (e.label()),
                                        // Said rather than left blank: an
                                        // empty cell reads as "no", and the
                                        // tooltip did not say no, it said
                                        // nothing.
                                        None => span.unknown { "not stated" },
                                    }
                                }
                                // The three read columns say what they sort
                                // by, because none of them sorts as its own
                                // text: "Instant" carries no number, "any"
                                // is not a level, and 20m reads as 20 beside
                                // 3m's 3. `data-sort` is seconds throughout.
                                td.num data-sort=(sort_key(first.read.cast_seconds)) {
                                    (or_unread(&first.read.cast))
                                }
                                td.num data-sort=(sort_key(first.read.level.map(|l| l as f64))) {
                                    @match first.read.level {
                                        Some(l) => (l.to_string()),
                                        // No level requirement is a fact
                                        // worth stating and not a gap: it
                                        // means anybody can click it.
                                        None => span.unknown { "any" },
                                    }
                                }
                                td.num data-sort=(sort_key(first.read.cooldown.map(|c| c as f64))) {
                                    @match first.read.cooldown {
                                        Some(0) | None => span.unknown { "—" },
                                        Some(s) => (fmt::duration(s as u64)),
                                    }
                                    @if let Some(g) = first.read.cooldown_group {
                                        " " span.unknown { "(group " (g) ")" }
                                    }
                                }
                                td {
                                    @if c.slot.is_empty() {
                                        span.unknown { "not read" }
                                    } @else { (c.slot) }
                                }
                                td {
                                    @if c.classes.is_empty() {
                                        span.unknown { "not read" }
                                    } @else { (c.classes.replace('|', " ")) }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Not part of the count above, and it must not be. A granted click is
        // a fact about the copy somebody photographed --- their augment, in
        // their socket --- in the same category as a buffed stat or an
        // attuned flag. Listing it as an item that clicks would say the game
        // grants something it does not.
        @if !granted.is_empty() {
            h2 { "Clicks that came from an augment" }
            p.sub {
                (fmt::count(granted.len() as u64))
                @if granted.len() == 1 { " reading shows" } @else { " readings show" }
                " a click that arrived from an augment socketed into the item,
                 not from the item itself. It is here because somebody read it
                 off a real window, and apart because it is a fact about that
                 copy rather than about the item."
            }
            .wrap {
                table {
                    thead { tr { th { "Item" } th { "Click" } th { "From" } } }
                    tbody {
                        @for g in granted {
                            @let (spell, detail) = split_granted(&g.effect);
                            tr {
                                td { (item_link(&g.item)) }
                                td {
                                    (spell)
                                    @if !detail.is_empty() {
                                        " " span.unknown { (detail) }
                                    }
                                }
                                td { (item_link(&g.by)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The clicks on one item, linked where a spell page answers to them.
pub(crate) fn click_names(effects: &[eqldb_core::store::ClickEffect]) -> Markup {
    html! {
        @for (n, e) in effects.iter().enumerate() {
            @if n > 0 { " · " }
            @match e.spell_id {
                // No page, so no link. Named rather than hidden: the item
                // does carry it.
                Some(i) => (spell_link(i, &e.spell)),
                None => (e.spell.as_str()),
            }
            // Anything the parse did not recognise, rather than dropped. A
            // clause that was read, stored and silently not shown is
            // indistinguishable from one that was never there.
            @for extra in &e.read.rest {
                " " span.unknown { "(" (extra) ")" }
            }
        }
    }
}

/// A value the tooltip gave, or a mark saying it did not.
pub(crate) fn or_unread(s: &str) -> Markup {
    html! {
        @if s.is_empty() { span.unknown { "not stated" } } @else { (s) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eqldb_core::store::{FocusAug, FocusCarrier, FocusRank, ScoredItem};

    fn rank(name: &str, n: u32, items: i64) -> FocusRank {
        FocusRank {
            slug: eqldb_core::slug::slug(name),
            name: name.into(),
            rank: n,
            spell_id: Some(1),
            items,
        }
    }

    /// The game writes ranks two ways and the page must not normalise them.
    ///
    /// Most families count in roman -- `Improved Damage III` -- and the
    /// Resonance lines count in arabic, up to `Wind Resonance 14`. Deriving
    /// the label from the rank number would print `XIV` on a line the client
    /// calls `14`, which is a name nobody can search for and a number nobody
    /// recognises.
    #[test]
    fn a_rank_label_is_taken_from_the_name_and_not_the_number() {
        assert_eq!(
            rank_label("Affliction Efficiency II", "Affliction Efficiency"),
            "II"
        );
        assert_eq!(rank_label("Brass Resonance 13", "Brass Resonance"), "13");
        // An unranked effect is a family of one and has no label to take.
        assert_eq!(rank_label("Minion of Hate", "Minion of Hate"), "—");
    }

    #[test]
    fn the_catalogue_groups_ranks_under_one_family() {
        let families = vec![FocusFamily {
            family: "Affliction Efficiency".into(),
            ranks: vec![
                rank("Affliction Efficiency I", 1, 2),
                rank("Affliction Efficiency II", 2, 1),
            ],
            items: 3,
        }];
        let html = focus_catalog(&families).into_string();
        assert!(
            html.contains("2 effects in 1 family"),
            "counts effects, not families"
        );
        assert!(html.contains("/focus-effect/affliction_efficiency_i"));
        assert!(html.contains("/focus-effect/affliction_efficiency_ii"));
        // The family total, not the sum of its ranks. 2 + 1 = 3 by accident
        // here; what matters is that the row prints the family's own figure.
        assert!(html.contains(">3<"), "the family's distinct item count");
    }

    /// An unranked family's link is its name, not a dash.
    ///
    /// `Minion of Hate` has no rank, so the rank chip for it read `—` — a
    /// link whose entire label is a punctuation mark, and the only way into
    /// the page. Nothing about it says where it goes, and it is a 12px
    /// target.
    #[test]
    fn an_unranked_family_is_reached_by_its_name() {
        let families = vec![FocusFamily {
            family: "Minion of Hate".into(),
            ranks: vec![rank("Minion of Hate", 0, 1)],
            items: 1,
        }];
        let html = focus_catalog(&families).into_string();
        assert!(
            html.contains(r#"<a href="/focus-effect/minion_of_hate">Minion of Hate</a>"#),
            "the name carries the link"
        );
        assert!(
            html.contains("one, unranked"),
            "and the column says so in words"
        );
        assert!(
            !html.contains(r#"class="rank""#),
            "no chip whose whole label is an em dash"
        );
    }

    #[test]
    fn an_empty_catalogue_says_where_they_come_from() {
        let html = focus_catalog(&[]).into_string();
        assert!(html.contains("arrive with item readings"));
    }

    /// With the spells section closed the page keeps its item half.
    ///
    /// The alternative considered and rejected: 404. The effect does exist --
    /// item readings are what put it here -- and a reader who followed a link
    /// from an item page would be told the thing they just saw named does not
    /// exist. So the prose and the slot-derived facts go, and the ranks and
    /// the carriers stay.
    #[test]
    fn an_effect_page_stands_without_its_spell_row() {
        let p = FocusEffectPage {
            name: "Affliction Efficiency I".into(),
            slug: "affliction_efficiency_i".into(),
            family: "Affliction Efficiency".into(),
            rank: 1,
            spell_id: Some(2363),
            siblings: vec![
                rank("Affliction Efficiency I", 1, 1),
                rank("Affliction Efficiency II", 2, 1),
            ],
            carriers: vec![FocusCarrier {
                item: "Diamondine Earring".into(),
                slug: "diamondine_earring".into(),
                slot: "Ear".into(),
                classes: "ALL".into(),
                ac: Some(7),
                detail: String::new(),
                augment: false,
            }],
        };

        let html = focus_effect(&p, None, None, &[], &[]).into_string();
        assert!(
            html.contains("focus effect · rank I"),
            "the sub names the rank; the h1 above it already has the name"
        );
        assert!(html.contains("Diamondine Earring"), "the carriers survive");
        assert!(html.contains("Ear"));
        assert!(html.contains("What carries it"));
        assert!(
            !html.contains("Its effect slots"),
            "no spell row, so no link to slots that cannot be shown"
        );
        assert!(
            html.contains("Affliction Efficiency II"),
            "the ranks are item data and stay"
        );
        assert!(
            html.contains("The best on file is"),
            "and the page still says which rank to hunt"
        );
    }

    /// The AC column appears only when some carrier has one.
    ///
    /// A column of dashes is a promise the data cannot keep -- the same rule
    /// the deaths panel follows for its post-mortem column.
    #[test]
    fn the_ac_column_appears_only_where_there_is_an_ac() {
        let carrier = |ac: Option<i64>| FocusCarrier {
            item: "Green Silken Drape".into(),
            slug: "green_silken_drape".into(),
            slot: "Back".into(),
            classes: "NEC".into(),
            ac,
            detail: String::new(),
            augment: false,
        };
        let mut p = FocusEffectPage {
            name: "Minion of Hate".into(),
            slug: "minion_of_hate".into(),
            family: "Minion of Hate".into(),
            rank: 0,
            spell_id: None,
            siblings: vec![rank("Minion of Hate", 0, 1)],
            carriers: vec![carrier(None)],
        };
        let html = focus_effect(&p, None, None, &[], &[]).into_string();
        assert!(!html.contains(">AC<"), "nobody has an AC, so no column");

        p.carriers = vec![carrier(Some(12))];
        let html = focus_effect(&p, None, None, &[], &[]).into_string();
        assert!(
            html.contains(">AC<"),
            "one figure is enough to earn the column"
        );
        assert!(html.contains(">12<"));

        // A single unranked effect has no ranks table to show.
        assert!(!html.contains("Same effect, more of it"));
    }

    fn hosts(usable: bool, top: Vec<ScoredItem>) -> FocusHosts {
        FocusHosts {
            effect: "Burning Affliction III".into(),
            aug: FocusAug {
                item: "Bone-Clasped Girdle (Exaltation)".into(),
                slug: "bone_clasped_girdle_exaltation".into(),
                slot: "Waist".into(),
                classes: "CLR|DRU|SHM|NEC".into(),
            },
            usable,
            hosts: top,
            considered: 22,
        }
    }

    fn scored(name: &str, score: f64) -> ScoredItem {
        ScoredItem {
            name: name.into(),
            classes: "ALL".into(),
            score,
            ratio: 0.0,
            weapon: false,
            two_handed: false,
            parts: vec![("AC".into(), 12.0, 0.44)],
        }
    }

    fn page_with_aug() -> FocusEffectPage {
        FocusEffectPage {
            name: "Burning Affliction III".into(),
            slug: "burning_affliction_iii".into(),
            family: "Burning Affliction".into(),
            rank: 3,
            spell_id: None,
            siblings: vec![rank("Burning Affliction III", 3, 1)],
            carriers: vec![FocusCarrier {
                item: "Bone-Clasped Girdle (Exaltation)".into(),
                slug: "bone_clasped_girdle_exaltation".into(),
                slot: "Waist".into(),
                classes: "CLR|DRU|SHM|NEC".into(),
                ac: None,
                detail: String::new(),
                augment: true,
            }],
        }
    }

    /// Nothing is ranked until somebody says who they are.
    ///
    /// The same refusal `/best-in-slot` makes, and for the same reason: the
    /// class-less ranking is not a superset of the class one. Every weight
    /// that makes an attribute prime is off, and the list leads with items no
    /// single class can wear. The augment and its slot are class-independent
    /// facts, so those still print -- the reader learns *where it goes* even
    /// before they say who they are.
    #[test]
    fn the_hosts_are_not_ranked_until_a_class_is_picked() {
        let p = page_with_aug();
        let h = hosts(true, vec![scored("Skinner's Belt", 5.29)]);
        let html = focus_effect(&p, None, Some(&h), &[], &["SHM".into()]).into_string();

        assert!(html.contains("Where to put it"));
        assert!(
            html.contains("Bone-Clasped Girdle"),
            "the augment is a fact about the effect"
        );
        assert!(html.contains("Waist"), "and so is the slot it goes in");
        assert!(html.contains("Pick a class above"));
        assert!(
            !html.contains("Skinner"),
            "the ranking is withheld, not merely unfiltered"
        );
    }

    /// The host has to be upgraded, and the page has to say so.
    ///
    /// Every one of the 393 ungraded items on file with an augment slot has
    /// only `Ornamentation`; every graded one has the Focus socket. The
    /// ranking scores base readings, so without this line it names a belt
    /// that, as read, cannot take the thing the reader came here for.
    #[test]
    fn a_host_is_named_ungraded_and_has_to_be_found_upgraded() {
        let p = page_with_aug();
        let h = hosts(true, vec![scored("Skinner's Belt", 5.29)]);
        let html = focus_effect(&p, None, Some(&h), &["SHM".into()], &["SHM".into()]).into_string();

        assert!(
            html.contains("Skinner"),
            "a class is picked, so the ranking shows"
        );
        assert!(html.contains("5.29"));
        assert!(
            html.contains("+1"),
            "the socket is only on a graded item and the page says which grade"
        );
        assert!(
            html.contains("Ornamentation"),
            "and what the ungraded one has instead"
        );
    }

    /// An augment the classes cannot use names the obstacle.
    ///
    /// Two gates stand between a reader and an answer -- the host's class
    /// line and the augment's own -- and only one of them is visible in the
    /// ranking. A Warrior ranking belts for an augment no Warrior may socket
    /// gets a list of correct answers to a question they cannot ask.
    #[test]
    fn an_augment_that_refuses_the_classes_says_so() {
        let p = page_with_aug();
        let h = hosts(false, vec![scored("Skinner's Belt", 5.29)]);
        let html = focus_effect(&p, None, Some(&h), &["WAR".into()], &["WAR".into()]).into_string();

        assert!(html.contains("cannot use that augment"));
        assert!(
            html.contains("Skinner"),
            "and still answers: an empty page answers worse than naming the obstacle"
        );
    }

    /// No augment carries it, so there is no section.
    ///
    /// Twelve effects on file sit on items directly. There is nothing to
    /// socket, so "Where to put it" would be a heading over an apology.
    #[test]
    fn an_effect_no_augment_carries_has_nowhere_to_put_it() {
        let p = page_with_aug();
        let html = focus_effect(&p, None, None, &["SHM".into()], &["SHM".into()]).into_string();
        assert!(!html.contains("Where to put it"));
    }
}
