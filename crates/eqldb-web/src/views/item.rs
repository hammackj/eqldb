//! The item page and the item list.
//!
//! An item page can hold two kinds of statement and the difference
//! matters more than anything else here. A tooltip reading was
//! photographed by somebody on this site and says which server it came
//! from; a catalogue entry was not observed here at all. Where they
//! disagree the reading wins, because it is the one somebody can vouch
//! for — `item_facts_block` against `catalogue_block`.
//!
//! Grades are a display concern, not a second item. The slider projects
//! a base item's numbers up the tiers, and only where the game grades
//! items at all, which classic EverQuest does not.

use super::*;

/// The window's Value line as a number, for comparing against the one that
/// was read off it.
///
/// Deliberately strict: anything it cannot parse returns `None` and the page
/// stays quiet, because the point is to catch a transcription that disagrees
/// with itself, not to second-guess wordings nobody has seen yet. "absolutely
/// nothing" is the client's way of printing no value and is zero.
pub(crate) fn copper_of(text: &str) -> Option<u64> {
    let t = text.trim().to_ascii_lowercase();
    if t == "absolutely nothing" {
        return Some(0);
    }
    let mut total = 0u64;
    let mut seen = false;
    let words: Vec<&str> = t.split_whitespace().collect();
    for pair in words.chunks(2) {
        let [n, unit] = pair else { return None };
        let n: u64 = n.parse().ok()?;
        total += n * match *unit {
            "platinum" | "p" => 1000,
            "gold" | "g" => 100,
            "silver" | "s" => 10,
            "copper" | "c" => 1,
            _ => return None,
        };
        seen = true;
    }
    seen.then_some(total)
}

/// Effects a slotted exaltation was granting, gathered across every reading.
///
/// Deduped on the effect and its source, carrying the grades it was seen at,
/// so one augment photographed at +4 and +6 is one line rather than two.
///
/// Across every reading rather than the one the page draws, which is the
/// whole reason this exists. The page draws the base reading; an exaltation
/// only ever sits in a graded copy; so 19 readings carried this and none of
/// them were ever going to be shown. Reporting it from a reading other than
/// the drawn one is only honest because the fact is explicitly the copy's
/// and not the item's — and the wording below has to say so, or the page
/// starts claiming a borrowed effect is the item's own.
pub(crate) fn granted_across(
    facts: &[eqldb_core::store::ItemFactsView],
) -> Vec<(eqldb_core::bundle::GrantedEffect, Vec<u8>)> {
    let mut out: Vec<(eqldb_core::bundle::GrantedEffect, Vec<u8>)> = Vec::new();
    for f in facts {
        for g in &f.granted_effects {
            match out
                .iter_mut()
                .find(|(h, _)| h.effect == g.effect && h.by == g.by && h.slot == g.slot)
            {
                Some((_, tiers)) => {
                    if !tiers.contains(&f.tier) {
                        tiers.push(f.tier);
                    }
                }
                None => out.push((g.clone(), vec![f.tier])),
            }
        }
    }
    for (_, tiers) in &mut out {
        tiers.sort_unstable();
    }
    out
}

// Each argument is a separate thing the page shows; a struct holding them
// would be this signature under another name.
#[allow(clippy::too_many_arguments)]
pub fn item(
    p: &ItemPage,
    known: Option<&CatalogueEntry>,
    taught: Option<&SpellPage>,
    // The recipes this item states, where it is a book.
    states: &[eqldb_core::store::BookRecipe],
    // What the book actually says, page by page, where somebody has
    // photographed it. Empty for everything that is not a book, which is
    // almost everything.
    pages: &[eqldb_core::store::BookPageView],
    // What an editor says the book is, shown to everybody; and the recipes
    // an editor attributed to it, which only the editor's forms need.
    tags: Option<&eqldb_core::store::BookTags>,
    attributed: &[eqldb_core::store::BookRecipeEdit],
    // The flag on this item, and whether this server may set one. `None`
    // where the server is not editable, so the control cannot render on a
    // build whose endpoint would refuse it.
    flag: Option<Option<&eqldb_core::store::ItemFlag>>,
    // What somebody has said this item is. Shown to every reader — "vendor
    // fodder" and "goes into a combine" are useful things to learn off an
    // item page — and only *set* on a server that can set things.
    cash_loot: bool,
    tradeskill: bool,
    faction: bool,
    // The icon picker's state, or `None` where the reader cannot pick. Gated
    // separately from `flag` even though both mean "an editor is looking",
    // because this one also carries how many sheets are installed and the
    // picker has to say so when the answer is none.
    icons: Option<super::review::Icons>,
    // `ranked` is the matcher's shortlist for this item, best first, or empty
    // where nothing has ranked it. Passed alongside `icons` rather than
    // folded into it because `icon_picker` already takes the two apart --- the
    // review queue hands it a reading's candidates the same way.
    ranked: &[(i64, f64)],
    csrf: &Csrf,
) -> Markup {
    // The grade column earns its width only when there is more than one grade
    // to distinguish; on a classic EverQuest item it would be a column of
    // "base" repeated down the page.
    let graded = p.tiers.iter().any(|t| *t > 0);
    // Only when the tooltip below is not already drawing it. An item nobody
    // has photographed has no tooltip at all, so its icon — which the loot
    // filter may well state — had nowhere to go and the page showed none.
    // Putting it beside the title on every page instead would print it twice
    // on the 1,500-odd that do have a reading.
    let title_icon = p
        .facts
        .iter()
        .all(|f| f.icon.is_none())
        .then_some(p.icon)
        .flatten();
    html! {
        h1 {
            @if let Some(n) = title_icon {
                span style="vertical-align:middle;margin-right:8px" { (item_icon(n)) }
            }
            (p.name)
            @for (on, label) in [(cash_loot, "CASH LOOT"), (tradeskill, "TRADESKILL"),
                                 (faction, "FACTION")] {
                @if on {
                    " "
                    span.tag style="border-color:var(--gold);color:var(--gold);\
                                    vertical-align:middle;font-size:0.6em" {
                        (label)
                    }
                }
            }
        }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            // Stamped when the item was first seen, not worked out now. It
            // reads as a constant today because the game has one expansion,
            // and it is recorded so that these stay Classic rather than
            // silently becoming whatever is current when the next one lands.
            @if !p.expansion.is_empty() {
                @let _: () = parts.push(html! {
                    (section_link("expansions", expansion_url(&p.expansion),
                                  expansion_label(&p.expansion)))
                });
            }
            @if p.is_tool {
                @let _: () = parts.push(html! {
                    span.tag { "tool" }
                    span.unknown { "a combine hands this back rather than consuming it" }
                });
            }
            (dotted(parts))
        }

        // One card, not two. An item somebody here photographed shows that
        // reading; one nobody has shows the catalogue's. Rendering both put
        // two tooltips of the same item on the page disagreeing about
        // nothing, and the reading is the one this site can vouch for.
        // What the tooltip's effect line can be linked against.
        //
        // This used to be the community catalogue's effect list, and that
        // catalogue has been 0 rows since `985e31e` dropped it — so the
        // tooltip has had nothing to match and every "Combat Effect: Fury of
        // the Chosen" printed as plain text, on a page that resolves the very
        // same spell in its own "What it casts" table two sections below.
        //
        // `p.spells` is that resolution: the parsed effect with the spell id
        // eqldb found for it. The catalogue's list is still folded in for a
        // site whose catalogue is not empty.
        @let from_spells: Vec<(String, i64, String)> = p.spells.iter()
            .filter_map(|e| e.spell_id.map(|id| {
                (e.spell.clone(), id as i64, e.spell.clone())
            }))
            .collect();
        @let effects: Vec<(String, i64, String)> = known
            .map(|k| k.effects.clone())
            .unwrap_or_default()
            .into_iter()
            .chain(from_spells)
            .collect();
        @let effects: &[(String, i64, String)] = &effects;
        // The other half of the pair. An item and its (Exaltation) augment
        // share the game's item id and are two different things -- the
        // augment is TINY, weighs nothing, has no stats and carries the
        // Augmentation flag, where its host is a wearable shield. Correctly
        // two pages, and until now with nothing linking them, so the obvious
        // next click did not exist on either.
        //
        // Said in the direction the reader is facing: an augment says what it
        // goes in, an item says what goes in it.
        @if let Some(twin) = &p.twin {
        @let is_augment = p.name.ends_with("(Exaltation)");
            p.sub style="margin:6px 0 0" {
                @if is_augment { "Fits " } @else { "Takes " }
            a href=(item_url(twin)) { (twin) }
                @if !is_augment { " in an exaltation socket" }
        }
    }

        // Only where the server is editable, which is the same switch quest
        // marking answers to. A flag is a note to whoever maintains the data,
        // so it renders nowhere a reader would see it.
        @if flag.is_some() {
            form.filters method="post" action="/admin/item-tags" {
                (csrf.field())
                @for (kind, on, yes, no) in [
                    ("cash-loot", cash_loot, "Mark cash loot", "Not cash loot"),
                    ("tradeskill", tradeskill, "Mark tradeskill", "Not tradeskill"),
                    ("faction", faction, "Mark faction", "Not faction"),
                ] {
                    button type="submit" name="tag" value=(kind) {
                        @if on { (no) } @else { (yes) }
                    }
                    " "
                }
                input type="hidden" name="item" value=(p.name);
                // No `mark` field: both buttons would send the same value.
                // Each says which tag instead, and the handler toggles from
                // the item's current state.
                input type="hidden" name="back" value=(item_url(&p.name));
            }
        }
        @if let Some(current) = flag {
            @let note = current.map(|f| f.note.clone()).unwrap_or_default();
            form.filters.itemflag method="post"
                 action=(format!("{}/flag", item_url(&p.name))) {
                (csrf.field())
                @if current.is_some() {
                    span.tag style="border-color:var(--gold);color:var(--gold)" {
                        "flagged"
                    }
                    " "
                }
                input type="text" name="note" value=(note)
                      placeholder="what looks wrong…" style="min-width:32ch";
                button type="submit" { @if current.is_some() { "Update" } @else { "Flag" } }
                @if current.is_some() {
                    button type="submit" name="clear" value="1" { "Clear" }
                }
            }
        }
        // No ranking to pass. The shortlist comes off a reading's crop and
        // this page has no crop, so the picker draws the number box and the
        // sheets --- which for an item nobody has photographed is the whole
        // of what can be offered, and is still more than the nothing that
        // was here before.
        @if let Some(icons) = icons {
            (super::review::icon_picker(csrf, &p.name, icons, ranked, &item_url(&p.name)))
        }

        @if p.facts.is_empty() {
            @if let Some(k) = known { (catalogue_block(k)) }
        } @else {
            // One reading, not every reading. Fangol has a base and a +10 on
            // file and drew both, which is the same item twice — the numbers
            // differ only by the grade, and the slider above already projects
            // that. The base is preferred where somebody photographed one,
            // and the lowest grade otherwise, which is what `ItemStats::of`
            // picks for the same reason.
            //
            // With no base on file, the base is worked back from the graded
            // readings where the client's grade rules pin every value
            // (`shown_reading`), so the slider has somewhere to start.
            @let shown = eqldb_core::store::shown_reading(&p.facts);
            @if let Some(f) = &shown {
                @if f.source == "grade rule" {
                    @let tiers: Vec<String> = p.facts.iter().map(|g| grade(g.tier)).collect();
                    p.sub style="margin:-8px 0 10px" {
                        "Base worked out from " (tiers.join(", "))
                    }
                }
                (item_facts_block(f, effects))
            }

            // Every other lore on file, where there is one.
            //
            // The block above draws a single reading, so a second lore under
            // the same name was invisible --- and two different lores under
            // one name is the strongest evidence there is that the name
            // covers two items. That is a real thing in this game: `Bixie
            // Stinger` is two items, and the split is made by giving one of
            // them a disambiguated name. This is how you find out a split is
            // needed rather than discovering it from a wrong icon.
            (other_lores(&p.facts))

            // A book states recipes, and until now the only place that fact
            // existed was eight pages of transcribed text nothing renders.
            // The recipes themselves are drafts on /recipes/review; this is
            // the link from the thing that says so to the thing it says.
            @if !states.is_empty() {
                h2 { "Recipes in this book" }
                ul.plain {
                    @for r in states {
                        li {
                            (item_link(&r.product))
                            span.unknown {
                                " — " (r.skill)
                                @if !r.page.is_empty() { ", page " (r.page) }
                            }
                        }
                    }
                }
            }

            // What an exaltation in a photographed copy was granting.
            //
            // Outside the tooltip on purpose. The tooltip is one reading and
            // this is gathered from all of them, and more importantly it is
            // not a fact about the item: the augment can be pulled out and
            // put in something else, so the effect goes with it. Printing it
            // in the stat block would say the item has it.
            @let granted = granted_across(&p.facts);
            @if !granted.is_empty() {
                .note {
                    strong { "An exaltation slotted into a photographed copy granted these." }
                    " Not the item's own: an exaltation can be taken out and put
                     into something else, so this describes the copy somebody
                     photographed rather than the item."
                    ul.plain {
                        @for (g, tiers) in &granted {
                            li {
                                (g.effect)
                                span.unknown {
                                    @if !g.by.is_empty() { " — from " (g.by) }
                                    @if !g.slot.is_empty() { " in the " (g.slot) " socket" }
                                    ", read at "
                                    @for (i, t) in tiers.iter().enumerate() {
                                        @if i > 0 { " and " }
                                        (grade(*t))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // What the book says, outside the tooltip branch above.
        //
        // It sat inside it, in the arm taken when the item *has* a
        // photographed tooltip -- so a book somebody had transcribed and
        // nobody had photographed the tooltip of rendered no pages at all,
        // which is most of them and is the whole point of transcribing one.
        // The two are independent evidence about the same object and neither
        // gates the other.
        @let edit = flag.is_some().then_some(BookEdit {
            csrf,
            item: p.name.as_str(),
            recipes: attributed,
        });
        (book_pages_block(pages, tags, edit.as_ref()))

        // The item id is not shown. It is the key everything here joins on
        // and it is in the API, but on the page it is a number for machines
        // sitting under a card for people. The one thing it was saying that
        // nothing else does is kept: that a name can be two items.
        // Two different items, one name, one page — and the page cannot be
        // split. Item identity here is the *name*, because 1,368 of 2,849
        // items have no game id at all and keying on one would leave them
        // homeless. So this says plainly what the reader is looking at.
        //
        // Nor can the halves be told apart. The ids come from an inventory
        // dump and the drops from a log, and nothing pairs them: we know two
        // items exist and not which creature dropped which. Saying so beats
        // splitting them on a guess — the Sky one and the Misty Thicket one
        // would be an obvious split and an unevidenced one.
        //
        // One name in 1,481 is in this state today. It was a grey aside under
        // the card, which is the wrong volume for "the numbers below are two
        // items mixed together".
        // One name, two items — and the halves are separated as far as the
        // evidence goes and no further.
        @if !p.scroll_copies.is_empty() {
            @let links = &p.scroll_copies;
            .note.ok {
                @if eqldb_core::store::scroll_base_name(&p.name).is_some() {
                    strong { "This is one class's copy of a scroll the game sells per class." }
                } @else {
                    strong { "The game sells this scroll as a separate item per class." }
                }
                " Each copy's window lists the classes it is for. See also "
                @for (i, c) in links.iter().enumerate() {
                    @if i > 0 { (if i + 1 == links.len() { " and " } else { ", " }) }
                    a href=(item_url(c)) { (c) }
                }
                "."
            }
        }
        @let twin = eqldb_core::store::split_twin(&p.name);
        @if p.item_ids.len() > 1 || twin.is_some() {
            .note.ok {
                @if let Some(other) = twin {
                    strong { "The game gives two different items this name." }
                    " The drops are told apart by what dropped them, so this
                     page is one of the two and "
                    a href=(item_url(other)) { (other) }
                    " is the other."
                } @else {
                    strong { (p.item_ids.len()) " different items share this name." }
                }
                @if p.item_ids.len() > 1 {
                    @let ids: Vec<String> = p.item_ids.iter().map(|id| id.to_string()).collect();
                    @let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                    // Spell: Bounce has three ids, and this read "The two
                    // game ids — 59622 and 59630 and 59646 — … both".
                    " The game ids "
                    (join_and(&ids))
                    " could not be told apart and are "
                    (if ids.len() == 2 { "both" } else { "all" })
                    " filed here. An id
                     comes from somebody's inventory and a drop from somebody's
                     log, and nothing on file joins the two, so which id
                     belongs to which item is not knowable from what is here."
                }
                @if p.facts.is_empty() && twin.is_some() {
                    " No tooltip has been read for this half yet. A reading
                     can be placed on one side or the other — the screenshot's
                     capture time against the log says which was photographed
                     — so this is a gap in the captures rather than something
                     unknowable."
                }
            }
        }

        // No grade explainer. The grades themselves are on the rows that
        // record them and on the slider, and four paragraphs of Item Upgrade
        // System arithmetic sat above every item that had ever been seen at
        // +1 — on a page that holds no stats to apply it to.


        @let (chests, creatures): (Vec<_>, Vec<_>) = p
            .sources
            .iter()
            .partition(|s| eqldb_core::store::is_reward_chest(&s.npc));
        @if !creatures.is_empty() {
            h2 { "Dropped by" }
            .wrap {
                table {
                    thead { tr {
                        th { "Creature" }
                        @if graded { th { "Grade" } }
                        th { "Zones" }
                        th.num { "Times looted" }
                        th.num { "Items" }
                        th.num { "Kills on file" }
                        th.num { "Rate" }
                        th { "Last seen" }
                    } }
                    tbody {
                        @for s in &creatures {
                            tr {
                                td { (npc_link(&s.npc)) }
                                @if graded { td { span.tag { (grade(s.tier)) } } }
                                td {
                                    // Separated. Six zone links run together
                                    // read as one long name — hammackj found
                                    // it on Bone Chips, whose decaying
                                    // skeleton drops in six places.
                                    @for (i, z) in s.zones.iter().enumerate() {
                                        @if i > 0 { ", " }
                                        (zone_link(z))
                                    }
                                    @if s.zones.is_empty() { span.unknown { "—" } }
                                }
                                td.num { (fmt::count(s.looted)) }
                                td.num { (fmt::count(s.quantity)) }
                                td.num {
                                    @if s.kills == 0 { span.unknown { "—" } }
                                    @else { (fmt::count(s.kills)) }
                                }
                                td.num { span.floor { (fmt::drop_floor(s.looted, s.kills)) } }
                                td { (fmt::date(s.last_seen)) }
                            }
                            // One line per place, under the creature it
                            // belongs to. The row above is the total; these
                            // say where it came from, and each carries the
                            // kills for that same place so the rate is a
                            // rate rather than a share of one.
                            //
                            // Shown when the breakdown says something the row
                            // above does not: more than one place, or places
                            // that do not account for every loot.
                            //
                            // One place covering the whole count is left off,
                            // because it would repeat its own row. One place
                            // covering part of it is not the same thing --
                            // Bloodmoon has six loots and one attributed
                            // place, because five came from contributors
                            // whose bundles predate drops carrying a place.
                            @if s.places.len() > 1 || (!s.places.is_empty() && s.unplaced > 0) {
                                @for pl in &s.places {
                                    tr.place {
                                        td { }
                                        @if graded { td { } }
                                        td {
                                            span.unknown { "↳ " }
                                            (zone_link(&pl.zone))
                                            " "
                                            span.tag {
                                                (pl.mode)
                                                @if pl.difficulty > 0 {
                                                    " T" (pl.difficulty)
                                                }
                                            }
                                        }
                                        td.num { (fmt::count(pl.looted)) }
                                        td.num { (fmt::count(pl.quantity)) }
                                        td.num {
                                            @if pl.kills == 0 { span.unknown { "—" } }
                                            @else { (fmt::count(pl.kills)) }
                                        }
                                        td.num {
                                            span.floor {
                                                (fmt::drop_floor(pl.looted, pl.kills))
                                            }
                                        }
                                        td { }
                                    }
                                }
                                // Said when it is short, never padded — and
                                // saying which of the two things is missing.
                                //
                                // A drop recorded before drops carried a
                                // place still names its zone; only the
                                // instance is unknown. Calling that "no zone
                                // recorded" threw away a fact the database
                                // was holding, on 11,156 rows of 11,267.
                                @if s.unplaced > 0 {
                                    tr.place {
                                        td { }
                                        @if graded { td { } }
                                        td colspan="6" {
                                            span.unknown {
                                                "↳ " (fmt::count(s.unplaced)) " looted "
                                                @if s.unplaced_zones.is_empty() {
                                                    "with no zone recorded"
                                                } @else {
                                                    "in "
                                                    @for (i, z) in
                                                        s.unplaced_zones.iter().enumerate()
                                                    {
                                                        @if i > 0 { " or " }
                                                        (zone_link(z))
                                                    }
                                                    ", instance not recorded"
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
        }

        @if !chests.is_empty() {
            (chest_table(&chests, graded))
        }

        @if !p.vendors.is_empty() {
            h2 { "Sold by" }
            .wrap {
                table {
                    thead { tr {
                        th { "Merchant" }
                        @if graded { th { "Grade" } }
                        th { "Zone" } th.num { "Price" }
                        th.num { "Bought" } th.num { "Quoted" } th { "Last seen" }
                    } }
                    tbody {
                        @for v in &p.vendors {
                            tr {
                                td { (v.merchant) }
                                @if graded { td { span.tag { (grade(v.tier)) } } }
                                td.whole {
                                    @if v.zone.is_empty() { span.unknown { "unrecorded" } }
                                    @else { (zone_link(&v.zone)) }
                                }
                                td.num { span.coin { (fmt::copper(v.unit_copper)) } }
                                td.num { @if v.bought == 0 { span.unknown { "—" } }
                                         @else { (fmt::count(v.bought)) } }
                                td.num { @if v.quoted == 0 { span.unknown { "—" } }
                                         @else { (fmt::count(v.quoted)) } }
                                td { (fmt::date(v.last_bought)) }
                            }
                        }
                    }
                }
            }
        }

        // "Made by" and "Seen being made" were two headings for one
        // question, and on an item with both they said the same recipe
        // twice — Banded Gorget listed its three components under each. The
        // same rule the tradeskill page uses: a stated recipe replaces the
        // observation it covers unless the product has alternates, in which
        // case the alternates are the only place they exist.
        @let stated_here = |o: &eqldb_core::store::ObservedView| {
            p.made_by.iter().filter(|b| b.skill == o.skill).count()
        };
        @let seen_made: Vec<&eqldb_core::store::ObservedView> =
            p.seen_made_by.iter().filter(|o| stated_here(o) <= 1).collect();
        @let book_made: Vec<&RecipeView> = p.made_by.iter()
            .filter(|b| {
                p.made_by.iter().filter(|x| x.skill == b.skill).count() > 1
                    || !p.seen_made_by.iter().any(|o| o.skill == b.skill)
            })
            .collect();
        @if !seen_made.is_empty() || !book_made.is_empty() {
            h2 { "Made by" }
            @for r in &seen_made { (observed_block(r, false, true, flag.is_some())) }
            @for r in &book_made { (recipe_block(r, false, true)) }
        }

        // The other direction, folded the same way.
        @let seen_into: Vec<&eqldb_core::store::ObservedView> =
            p.seen_used_in.iter()
                .filter(|o| !p.used_in.iter().any(|b| {
                    eqldb_core::store::base_key(&b.product)
                        == eqldb_core::store::base_key(&o.product)
                }))
                .collect();
        @if !p.used_in.is_empty() || !seen_into.is_empty() {
            h2 { "Used in" }
            @for r in &p.used_in { (recipe_block(r, true, true)) }
            @for r in &seen_into { (observed_block(r, true, true, flag.is_some())) }
        }

        // The six sections above each used to print a sentence when they had
        // nothing — "No merchant has been seen selling this", and three more
        // like it. On a quest reward that is four headed paragraphs saying
        // nothing about an item that was never going to be on a merchant,
        // and the page is mostly denials.
        //
        // Said once, and only where all six are empty. That case is the one
        // the sentence was for: an item somebody photographed and nobody has
        // yet seen come from anywhere. Where even one of them has something,
        // a reader can see what this site tracks and does not need telling
        // what the others would have held.
        // "Given by" counts. Void-Touched Potential is handed over by five
        // quests and drops from nothing, and telling a reader that nobody
        // has seen where it comes from — directly above the five places it
        // comes from — is the noise this was meant to remove.
        @let unsourced = p.sources.is_empty()
            && p.vendors.is_empty()
            && p.made_by.is_empty()
            && p.used_in.is_empty()
            && p.seen_made_by.is_empty()
            && p.seen_used_in.is_empty()
            && p.rewarded_by.is_empty();
        @if unsourced {
            (empty("Nothing on file yet about where this comes from: no drop, no \
                    merchant and no recipe. Absence here is nobody having seen it, \
                    not the game having no answer."))
        }

        // Where it comes from, which is what somebody looking an item up
        // most often wants and what the page did not say. The quest already
        // linked to the item it gives; this is the other direction.
        @if !p.rewarded_by.is_empty() {
            h2 { "Given by" }
            ul {
                @for q in &p.rewarded_by {
                    li {
                        (quest_link(&q.name, &quests::split_unless_task(&q.name, q.task).title))
                        @if !q.giver.is_empty() { " " span.unknown { "from " (q.giver) } }
                        @if !q.zone.is_empty() { " " span.unknown { "in " (q.zone) } }
                    }
                }
            }
        }

        @if !p.wanted_by.is_empty() {
            h2 { "Wanted for" }
            ul {
                @for q in &p.wanted_by {
                    li {
                        (quest_link(&q.name, &quests::split_unless_task(&q.name, q.task).title))
                        @if !q.giver.is_empty() { " " span.unknown { "from " (q.giver) } }
                    }
                }
            }
        }

        @if let Some((spell, id, rank)) = &p.teaches {
            h2 { "Scribes" }
            p {
                @match id {
                    Some(id) => {
                        (spell_link(*id, spell))
                        @if let Some(r) = rank {
                            " " span.unknown { "(the spell database holds the base; this
                                                copy is rank " (r) ")" }
                        }
                    },
                    // The name says which spell, but no spell on file answers
                    // to it. Shown as text rather than dropped: an unmatched
                    // name is usually a transcription difference worth
                    // noticing, not an absence.
                    None => span.unknown { (spell) " (no spell on file by that name)" },
                }
            }
            // What it actually does.
            //
            // The client's own file first, with its references resolved the
            // way a spell page resolves them. Where that leaves a template
            // standing — "causing between #1 and @1 damage", 18 of the 88
            // scrolls compared — the transcription is the record instead, and
            // the page says which it is showing. Both are kept precisely
            // because neither is complete on its own.
            @let transcribed = p.facts.iter()
                                .map(|f| f.description.trim())
                                .find(|d| !d.is_empty())
                                .unwrap_or_default();
            @let rendered = taught.map(|s| {
                let d = spells::duration(s.duration_formula, s.duration_ticks);
                spells::render_full(&s.description, &s.effects, d, &s.refs, quoted(s))
            });
            // Tested on the file's *raw* description, not on the rendered
            // output. Rendering always removes the placeholders; whether it
            // put the right numbers in their place is a different question,
            // and for Anarchy it does not — the file renders "between 200 and
            // 275 damage ... for 1000 second" where the window printed "264
            // and 275 ... for 1 second". That is a bug in the renderer and it
            // is on the spell page too, but it is exactly why this card's
            // rule says the transcription is the record wherever the file
            // holds a template.
            @let resolves = taught.is_some_and(|s| {
                !s.description.contains('#') && !s.description.contains('@')
            });
            @if resolves {
                p { (client_markup(&rendered.clone().unwrap_or_default())) }
            } @else if !transcribed.is_empty() {
                p { (transcribed) }
                p.sub {
                    @if taught.is_some() {
                        "Read off the scroll. The client's own file holds this \
                         description with its numbers left as placeholders, so \
                         the window is the record here."
                    } @else {
                        "Read off the scroll. The client's spell file does not \
                         have this one."
                    }
                }
            }
        }

        @if !p.spells.is_empty() {
            h2 { "What it casts" }
            .wrap {
                table {
                    thead { tr { th { "How" } th { "Spell" } th { "Detail" } } }
                    tbody {
                        @for e in &p.spells {
                            tr {
                                td { span.tag { (e.kind) } }
                                td {
                                    // A focus goes to its own page, not to the
                                    // spell row behind it. The spell page is
                                    // built for something you cast and opens
                                    // by saying no class can cast this -- true,
                                    // and the wrong first sentence for a thing
                                    // that is worn. The focus page answers what
                                    // it does and what else carries it, and
                                    // links the slots for anybody who wants
                                    // them.
                                    @if e.kind == "focus" {
                                        a href=(format!(
                                            "/focus-effect/{}",
                                            eqldb_core::slug::slug(&e.spell)
                                        )) { (e.spell) }
                                    } @else {
                                        @match e.spell_id {
                                            Some(id) => (spell_link(id, &e.spell)),
                                            None => span.unknown { (e.spell) },
                                        }
                                    }
                                    @if e.rank.is_some() {
                                        " " span.tag { "upgraded" }
                                    }
                                }
                                td { @if e.detail.is_empty() { span.unknown { "—" } }
                                     @else { (e.detail) } }
                            }
                        }
                    }
                }
            }
        }

        @if !p.turnins.is_empty() { (turnin_block(&p.turnins, TurnInBy::Item)) }
    }
}
/// Lore, with the two things it names turned into links.
///
/// A Plane of Sky key's lore says both of these, in the client's own words:
///
///   > This key unlocks the portal to the island of **Bazzt Zzzt** in the
///   > Plane of Sky. Once activated this key is saved as part of the
///   > achievement, **Islands of Sky Keys**, removing the need for you to
///   > store the physical key.
///
/// Both are pages here. The island is named by its owner and all eight owners
/// are creatures on file -- Noble Dojorn, Gorgalosk, the Sister of the Spire,
/// the Overseer of Air, the Hand of Veeshan, Bazzt Zzzt, the Spiroc Lord, the
/// Protector of Sky -- and the achievement is on file too. A reader holding a
/// key wants to know what it opens, and the answer was sitting in prose.
///
/// Deliberately not general prose markup. Two patterns, both from the same
/// sentence the client writes for every key, matched by their own wording:
/// "the island of X in the Plane of Sky", and "the achievement, Y,". Anything
/// else is left as it is, because guessing at names inside free text is how a
/// page starts linking the word "Guard" to a creature.
///
/// A name that is not a page stays plain rather than becoming a dead link,
/// which is what `known_pages` is for.
pub(super) fn lore_with_links(lore: &str) -> Markup {
    // "the island of NAME in the Plane of Sky"
    let island = lore
        .split_once("the island of ")
        .and_then(|(_, rest)| rest.split_once(" in the Plane of Sky"))
        .map(|(name, _)| name.trim().to_string())
        .filter(|n| !n.is_empty() && n.len() < 60);
    // "the achievement, NAME," -- the comma is the client's, not ours.
    let achievement = lore
        .split_once("the achievement, ")
        .and_then(|(_, rest)| rest.split_once(','))
        .map(|(name, _)| name.trim().to_string())
        .filter(|n| !n.is_empty() && n.len() < 60);

    let mut parts: Vec<(String, Markup)> = Vec::new();
    // A name with no page stays plain: a dead link inside a sentence is
    // worse than no link at all.
    if let Some(n) = island {
        let folded = eqldb_core::store::creature_key(&n);
        if super::is_page("npc", &folded) || super::is_page("npc", &n) {
            parts.push((n.clone(), npc_link(&n)));
        }
    }
    if let Some(n) = achievement {
        if super::is_page("achievement", &n) {
            parts.push((n.clone(), achievement_link_labelled(&n, &n)));
        }
    }

    if parts.is_empty() {
        return html! { (lore) };
    }
    // Substituted by walking the text once, so a name appearing twice is
    // linked twice and nothing is replaced inside an earlier replacement.
    let mut out: Vec<Markup> = Vec::new();
    let mut rest = lore;
    'outer: loop {
        let mut best: Option<(usize, &(String, Markup))> = None;
        for p in &parts {
            if let Some(at) = rest.find(p.0.as_str()) {
                if best.map(|(b, _)| at < b).unwrap_or(true) {
                    best = Some((at, p));
                }
            }
        }
        let Some((at, p)) = best else { break 'outer };
        out.push(html! { (rest[..at].to_string()) });
        out.push(p.1.clone());
        rest = &rest[at + p.0.len()..];
    }
    out.push(html! { (rest.to_string()) });
    html! { @for m in &out { (m) } }
}

/// The tooltip proper: what the client's own window shows for this item.
///
/// Split out of `item_facts_block` so the hover card and the page are one
/// piece of markup rather than two. They were two — this in maud and a
/// second builder in `hover.js` — and they had drifted: the card printed
/// `DMG: / Delay: / Ratio: / WT: / Size:` where the page printed
/// `Base Dmg: / Delay: / Weight: / Size: / Skill:`. Same facts, different
/// words, because the layout was written twice and only one copy was ever
/// updated. Reordering the card to match the client's window had to be done
/// twice for the same reason.
///
/// Everything `item_facts_block` adds around this — the grade slider, the
/// lore blockquote, the "read at +N" caveat — is page furniture and stays
/// there. A hover card is a look at the item, not a place to operate a
/// slider.
pub(super) fn item_tooltip(
    f: &eqldb_core::store::ItemFactsView,
    // The spell names an effect links to, where the site has the spell.
    known: &[(String, i64, String)],
) -> Markup {
    html! {
        .tt {
            .tt-title { (f.item) }
            .tt-body {
                .tt-head {
                    @if let Some(n) = f.icon { (item_icon(n)) }
                    div {
                        .tt-name { (f.item) }
                        @if !f.flags.is_empty() { .tt-sub { (f.flags.join(", ")) } }
                        @if !f.classes.is_empty() { .tt-sub { "Class: " (f.classes.join(" ")) } }
                        @if !f.races.is_empty() { .tt-sub { "Race: " (f.races.join(" ")) } }
                        @if !f.deities.is_empty() { .tt-sub { "Deity: " (f.deities.join(" ")) } }
                        @if !f.slot.is_empty() { .tt-sub { (f.slot) } }
                    }
                }

                // A bag has no damage, no stats and sometimes no weight, so
                // the old gate drew nothing for one and its capacity had
                // nowhere to appear. Widened rather than special-cased: the
                // question this asks is "is there anything to put in the
                // grid", and the answer grew.
                @if f.base_dmg.is_some() || !f.stats.is_empty() || f.weight.is_some()
                    || f.capacity.is_some() || f.range.is_some()
                    || f.backstab_dmg.is_some() || f.fire_dmg.is_some()
                    || f.cold_dmg.is_some() || f.weight_reduction.is_some()
                    || !f.type_line.is_empty() || !f.tier_progress.is_empty()
                    || !f.container.is_empty() || !f.level_needed.is_empty()
                {
                    hr.tt-rule;
                    .tt-grid {
                        @if !f.type_line.is_empty() {
                            span.l { "Type:" } span.v { (f.type_line) }
                        }
                        @if !f.size.is_empty() {
                            span.l { "Size:" } span.v { (f.size) }
                        }
                        @if let Some(d) = f.base_dmg {
                            span.l { "Base Dmg:" }
                            span.v { span.tt-num data-kind="dmg" data-base=(d) { (d) } }
                        }
                        @if let Some(w) = f.weight {
                            span.l { "Weight:" }
                            span.v { span.tt-num data-kind="weight" data-base=(w) { (w) } }
                        }
                        @if let Some(dl) = f.delay {
                            span.l { "Delay:" } span.v { (dl) }
                        }
                        @if !f.skill.is_empty() {
                            span.l { "Skill:" } span.v { (skill_link(&f.skill)) }
                        }
                        // A scroll's class and level, as the window prints
                        // it: `ENC(43)`. 566 readings carry one. The browser
                        // card drew it until the cards moved to the server
                        // (0b04e07), which left it out of both.
                        @if !f.level_needed.is_empty() {
                            span.l { "Level Needed:" } span.v { (f.level_needed) }
                        }
                        @if let Some(b) = f.backstab_dmg {
                            span.l { "Backstab Dmg:" } span.v { (b) }
                        }
                        @if let Some(v) = f.fire_dmg {
                            span.l { "Fire Dmg:" } span.v { (v) }
                        }
                        @if let Some(v) = f.cold_dmg {
                            span.l { "Cold Dmg:" } span.v { (v) }
                        }
                        @if let Some(v) = f.range {
                            span.l { "Range:" } span.v { (v) }
                        }
                        // A container's own three. Capacity is slots, size
                        // capacity is the largest item it takes, and the
                        // reduction is what it saves on what is in it.
                        // The window's own word. All 19 readings on file say
                        // CLOSED, so this row is the same on every bag today
                        // -- carried and shown anyway, because it is a line
                        // the window prints and the day one says something
                        // else is the day it becomes worth having.
                        @if !f.container.is_empty() {
                            span.l { "Container:" } span.v { (f.container) }
                        }
                        @if let Some(v) = f.capacity {
                            span.l { "Capacity:" } span.v { (v) }
                        }
                        @if !f.size_capacity.is_empty() {
                            span.l { "Size Capacity:" } span.v { (f.size_capacity) }
                        }
                        @if let Some(v) = f.weight_reduction {
                            span.l { "Weight Reduction:" } span.v { (v) "%" }
                        }
                        @if !f.tier_progress.is_empty() {
                            span.l { "Upgrades:" } span.v { (f.tier_progress) }
                        }
                        // Damage bonus is deliberately not shown.
                        //
                        // It is a function of the character's level and the
                        // weapon's delay, not a property of the weapon, so
                        // printing it here asserted something about the item
                        // that is really about whoever photographed it. Six
                        // of the seventy-one weapons with a reading have two
                        // that disagree -- Fangol +10 read 24 and 27 in the
                        // same batch, both crops checked, both faithful --
                        // and the row stores one per item and grade, so the
                        // last one ingested won and the page called it a fact.
                        //
                        // The readings are kept. They are real observations
                        // and they are what a computed bonus would be checked
                        // against; what they are not is the item's own number.
                        // `Ratio` is base damage over delay, carries no
                        // observer in it, and is already here.
                        @if let (Some(d), Some(dl)) = (f.base_dmg, f.delay) {
                            @if dl > 0 {
                                span.l {} span.v {}
                                span.l { "Ratio:" }
                                span.v {
                                    span.tt-num data-kind="ratio" data-base=(d) data-delay=(dl) {
                                        (format!("{:.3}", d as f64 / dl as f64))
                                    }
                                }
                            }
                        }
                    }
                }

                // SV Void is not on a base item at all. The client grows it
                // from nothing on an item with two positive stats, and +11
                // adds 2 to any item, so a projectable base carries the row
                // hidden and the slider shows it once it has a value.
                @let void_row = projectable(f)
                    && !f.stats.iter().any(|(n, _, _)| scale_kind(n) == "void");
                @let q = void_qualifiers(&f.stats);
                @if !f.stats.is_empty() || void_row {
                    hr.tt-rule;
                    .tt-grid {
                        @if void_row {
                            span.l.grade-only data-grade-row="void" hidden { "SV Void:" }
                            span.v.grade-only data-grade-row="void" hidden {
                                span.tt-num data-kind="void" data-base="0" data-q=(q) { "0" }
                            }
                        }
                        @for (i, (name, value, heroic)) in f.stats.iter().enumerate() {
                            span.l { (name) ":" }
                            span.v {
                                @let kind = scale_kind(name);
                                @let attr = ATTRIBUTES.contains(&name.as_str());
                                @if kind == "void" {
                                    span.tt-num data-kind="void" data-base=(value) data-q=(q) { (value) }
                                } @else if kind == "stat" && exalts_itself(name) {
                                    span.tt-num data-kind="stat" data-base=(value) data-ex=(value) { (value) }
                                } @else {
                                    span.tt-num data-kind=(kind) data-base=(value) { (value) }
                                }
                                // EverQuest's second number on the same line.
                                // Shown beside the base rather than added to
                                // it: the client keeps them apart because
                                // they cap and stack differently. It grows
                                // like a stat, and at +11 takes a fifth of
                                // the attribute beside it -- so a base with
                                // none carries one hidden for the slider.
                                @if let Some(h) = heroic {
                                    " " span.heroic title="heroic" {
                                        "+"
                                        @if attr {
                                            span.tt-num data-kind="heroic" data-base=(h) data-ex=(value) { (h) }
                                        } @else {
                                            (h)
                                        }
                                    }
                                } @else if attr && projectable(f) {
                                    " " span.heroic title="heroic" data-grade-row=(format!("h{i}")) hidden {
                                        "+" span.tt-num data-kind="heroic" data-base="0" data-ex=(value) { "0" }
                                    }
                                }
                            }
                        }
                    }
                }

                @if !f.augments.is_empty() {
                    hr.tt-rule;
                    .tt-sub style="color:var(--faint)" { "Slotted when photographed:" }
                    @for a in &f.augments {
                        .tt-sub {
                            (a.slot) " Exaltation: "
                            @if a.known {
                                (item_link(&a.item))
                            } @else {
                                span.tt-eff { (a.item) }
                            }
                        }
                    }
                }

                @if !f.effects.is_empty() {
                    hr.tt-rule;
                    @for e in &f.effects {
                        div.tt-eff {
                            (link_effect(&e.text, known))
                            @if let Some(src) = &e.from {
                                span.unknown { " from " (src) }
                            }
                        }
                    }
                }

                @if let Some(v) = f.value_copper {
                    hr.tt-rule;
                    .tt-sub {
                        "Value: "
                        @if v == 0 { "absolutely nothing" } @else { (fmt::copper(v)) }
                    }
                    // The window's own wording, where it does not agree with
                    // the number read off it. Both are transcribed from one
                    // line, so a disagreement is a transcription defect and
                    // the page is the only place anybody would notice: one
                    // reading on file states 0 copper against a printed 142
                    // platinum. Silent where they agree, which is 1,123 of
                    // 1,124.
                    @if !f.value_text.is_empty() && copper_of(&f.value_text) != Some(v) {
                        .tt-sub.unknown { "The window printed: " (f.value_text) }
                    }
                }

                // What is granting an effect, where a socket is. Kept apart
                // from the item's own effects for the reason `augments` is:
                // an exaltation can be taken out and put in something else,
                // so this is true of the copy photographed and not the item.
                @if !f.granted_effects.is_empty() {
                    hr.tt-rule;
                    @for g in &f.granted_effects {
                        .tt-sub {
                            (g.effect)
                            @if !g.by.is_empty() {
                                span.unknown {
                                    " — from " (g.by)
                                    @if !g.slot.is_empty() { " in " (g.slot) }
                                }
                            }
                        }
                    }
                }
                @if !f.socket_note.is_empty() {
                    .tt-sub.unknown { (f.socket_note) }
                }
                // Where the window's Tier line disagreed with the grade in
                // the name. The site splits variants on the name, so that is
                // what it follows; this says the window said otherwise
                // rather than quietly preferring one of them.
                @if let Some(t) = f.tier_observed {
                    @if t != f.tier {
                        .tt-sub.unknown {
                            "The window's Tier line read " (t) "."
                            // All 30 notes on file open by restating the
                            // number the sentence above just gave, so
                            // printing both reads as a stutter. A note
                            // saying something else is still printed whole.
                            @if !f.tier_note.is_empty()
                                && !f.tier_note.contains("Tier line read")
                            {
                                " " (f.tier_note)
                            }
                        }
                    }
                }

                // What this item turns into, where the tooltip named one.
                //
                // "Converts to" rather than "upgrades to": both pairs on file
                // state the relation from both ends -- Amulet of Necropotence
                // names the Collar and the Collar names the Amulet -- so
                // there is no before and after to imply. Two pairs, six
                // readings, and the wording matters more than the count
                // because an "upgrades to" arrow drawn on a symmetric
                // relation is a claim the game does not make.
                @if !f.converts_to.is_empty() {
                    hr.tt-rule;
                    .tt-sub {
                        span style="color:var(--faint)" { "Converts to: " }
                        @if is_page("item", &f.converts_to) {
                            (item_link(&f.converts_to))
                        } @else {
                            (f.converts_to)
                        }
                    }
                }

                // The sentences the client writes at the bottom of its own
                // window, in the place it writes them.
                //
                // Pulled out of the reading's note by an allow-list rather
                // than rendered from it, because that field also holds the
                // transcriber's remarks about the screenshot — "Ratio 0.2 is
                // drawn in red", "the window is clipped at the right edge" —
                // and those are statements about the evidence, not about the
                // item. See `eqldb_core::items::client_notes`.
                @let said = eqldb_core::items::client_notes(&f.note);
                @if !said.is_empty() {
                    hr.tt-rule;
                    @for line in said {
                        .tt-sub style="color:var(--faint)" { (line) }
                    }
                }
            }
        }
    }
}
/// The lores on file that the shown reading does not carry.
///
/// # Why this compares folded text and not the strings
///
/// The first --- and at the time of writing only --- item in the dataset with
/// two distinct `lore` values is `The Baron's Blade`, whose two readings say:
///
/// ```text
/// The Blade of Baron Telyx V' Zher
/// The Blade of Baron Telyx V`Zher
/// ```
///
/// One item, one lore, two passes over the same glyphs. Compared as strings
/// that is a split; compared with the quotes and spacing folded away it is
/// what it actually is. A detector whose first firing is a false positive is
/// one nobody reads the second time, so the fold comes before the count.
///
/// Whitespace goes entirely rather than being collapsed, because the two
/// readings above disagree about it: one has `V' Zher` and the other
/// `V`Zher`, so dropping the quote alone leaves `V Zher` against `VZher`.
/// Two lores that differ only in spacing are one lore however the spaces
/// fell.
///
/// The fold is otherwise narrow: case, spacing, and the four characters the
/// reader confuses for an apostrophe. It does not touch letters. `Reaper of
/// fhe Dead` is the same decoder fault in a name rather than a lore, and
/// folding `f` to `t` to paper over it here would also fold two genuinely
/// different sentences.
pub(crate) fn lore_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .filter(|c| !matches!(c, '\'' | '`' | '\u{2018}' | '\u{2019}'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Draws nothing where every reading agrees, which is every item but one.
pub(super) fn other_lores(facts: &[eqldb_core::store::ItemFactsView]) -> Markup {
    let shown = facts.iter().min_by_key(|f| f.tier);
    let seen_key = shown.map(|f| lore_key(&f.lore)).unwrap_or_default();

    let mut extra: Vec<&str> = Vec::new();
    for f in facts {
        if f.lore.is_empty() {
            continue;
        }
        let k = lore_key(&f.lore);
        if k == seen_key || extra.iter().any(|e| lore_key(e) == k) {
            continue;
        }
        extra.push(&f.lore);
    }
    if extra.is_empty() {
        return html! {};
    }
    html! {
        h3 style="font-size:15px;color:var(--dim);margin:16px 0 6px" { "Another lore on file" }
        p.sub {
            "A second lore under one name is what two different items sharing
             a name looks like. Splitting them is an edit to the data, not to
             this page: the two need different names before they can have
             different pages."
        }
        @for l in &extra {
            blockquote style="margin:0 0 8px;padding:10px 14px;border-left:3px solid var(--gold);background:var(--panel-2);border-radius:0 4px 4px 0;font-style:italic;max-width:min(460px,100%)" {
                (lore_with_links(l))
            }
        }
    }
}

/// Whether the page offers the grade slider for this reading.
///
/// Only for something you wear or wield, and only from an ungraded reading:
/// projecting forward from base is applying the rule, while working
/// backwards from +10 would be guessing at one. And only in a game that
/// grades items: without that an EverQuest weapon gets a slider projecting
/// Legends' upgrade rule onto numbers the rule does not govern.
pub(super) fn projectable(f: &eqldb_core::store::ItemFactsView) -> bool {
    let wearable = !f.slot.is_empty() && (!f.stats.is_empty() || f.base_dmg.is_some());
    wearable && f.tier == 0 && eqldb_core::store::has_grades()
}

pub(super) fn item_facts_block(
    f: &eqldb_core::store::ItemFactsView,
    known: &[(String, i64, String)],
) -> Markup {
    let projectable = projectable(f);

    html! {
        @if f.tier > 0 {
            p.sub style="margin:-8px 0 10px" { "As read at " (grade(f.tier)) }
        }

        (item_tooltip(f, known))

        // The slots the tooltip actually listed, where the reading recorded
        // them. Shown above the slider rather than inside it because they are
        // an observation and the slider is a projection -- the slider's own
        // socket line is computed from the tier and cannot know about
        // Ornamentation, which 498 readings carry and 298 of those at tier 0.
        @if !f.augment_slots.is_empty() {
            p.sub style="margin:8px 0 0" {
                "Augment slots: "
                @for (i, slot) in f.augment_slots.iter().enumerate() {
                    @if i > 0 { ", " }
                    span.tag { (slot) }
                }
                // What is sitting in them is not said. An item spawns with
                // its own (Exaltation) augment and a player can socket
                // whatever they like -- 26 of 91 socketed readings hold
                // something else entirely -- so the contents belong to the
                // copy that was photographed, the way the grade does.
                @if f.tier > 0 {
                    " " span.unknown { "as read at " (grade(f.tier)) }
                }
            }
        }

        @if projectable { (grade_slider()) }

        @if !f.lore.is_empty() {
            h3 style="font-size:15px;color:var(--dim);margin:16px 0 6px" { "Lore" }
            blockquote style="margin:0;padding:10px 14px;border-left:3px solid var(--line);background:var(--panel-2);border-radius:0 4px 4px 0;font-style:italic;max-width:min(460px,100%)" {
                (lore_with_links(&f.lore))
            }
        }

        // The transcribed window text is not printed. It was the same
        // sentences the card above already lays out as fields, quoted back
        // underneath. It is still on the row: an item whose window says
        // something the fields cannot hold is the reason to bring it back,
        // and the text is there when that turns up.

        // The reading's own provenance — which screenshot, which server,
        // whether "Unmodified" was ticked, and the damage-over-delay check —
        // is on the row and is deliberately not printed. It was several
        // paragraphs under every item and buried the numbers somebody came
        // for. `item_facts` still holds all of it.
        @if f.tier > 0 {
            p.sub {
                strong { "These are the numbers at " (grade(f.tier)) ", not base numbers." }
            }
        }
    }
}
/// The grade slider: a 0–110% bonus scale with a tick at every whole tier.
///
/// To +11, Exaltation: experience 2,048 and up. Its extra bonus is the
/// client's rule, checked against one tooltip (Belt of the Four Winds +11)
/// in `tools/check-grade.js`; no screenshot above +10 is on file.
///
/// Ten notches would be the wrong instrument. The bonus tracks the experience
/// put into an item rather than its tier — the client shows a bar filling
/// toward the next one — so an item sits *between* grades far more often than
/// on one. The scale is therefore the bonus itself, 0 to 100%, with whole
/// tiers landing on each multiple of ten.
///
/// The two regimes differ, which is the point of letting the thing slide. On
/// a whole tier the guaranteed minimum of +1 per tier applies, so a small
/// stat climbs even where a percentage of it would round to nothing. Between
/// tiers that guarantee is absent and the bonus is the plain percentage, so a
/// stat can sit flat across most of a tier and then jump as the tier turns.
pub(super) fn grade_slider() -> Markup {
    html! {
        .grade {
            .grade-head {
                label for="grade" { "Item bonus" }
                span.n { "base" }
            }
            input #grade type="range" min="0" max="110" value="0" step="1" list="grade-ticks";
            // No sockets line and no explanation of the scale below. The
            // slider shows the numbers; how the bonus is derived was seven
            // paragraphs of evidence above an item nobody reads a page for in
            // order to learn the rule. `apply()` already guards on the
            // element being absent.
            datalist #grade-ticks {
                @for t in 0..=11 {
                    option value=(t * 10) label=(if t == 0 { "base".to_string() }
                                                 else { format!("+{t}") });
                }
            }
        }
        script { (maud::PreEscaped(GRADE_SCRIPT)) }
    }
}
/// What a community catalogue says about an item eqldb has met.
///
/// Shown under its own heading rather than mixed into the tooltip readings
/// above it. Those were transcribed from a screenshot by somebody here and
/// say which server they were taken on; these were collected elsewhere.
/// Both are worth having and they are not the same kind of claim.
///
/// Where the numbers come from is said on the about page rather than under
/// every item. The source, the submitter and the verification date are all
/// still on the row — see `item_catalogue` — and are simply not rendered.
pub(super) fn catalogue_block(k: &CatalogueEntry) -> Markup {
    // The order the client's own window uses, so a reader comparing the two
    // is not hunting.
    const ORDER: [(&str, &str); 20] = [
        ("ac", "AC"),
        ("hp", "HP"),
        ("mana", "Mana"),
        ("endurance", "Endurance"),
        ("str", "STR"),
        ("sta", "STA"),
        ("agi", "AGI"),
        ("dex", "DEX"),
        ("wis", "WIS"),
        ("int", "INT"),
        ("cha", "CHA"),
        ("magic", "Magic"),
        ("fire", "Fire"),
        ("cold", "Cold"),
        ("disease", "Disease"),
        ("poison", "Poison"),
        ("corruption", "Corrupt"),
        ("attack", "Attack"),
        ("hp_regen", "HP regen"),
        ("mana_regen", "Mana regen"),
    ];
    let heroic = |stat: &str| k.stats.get(&format!("heroic_{stat}")).copied();
    html! {
        h2 { "Stats" }
        .tt.tt-spell {
            .tt-title { (k.name) }
            .tt-body {
                @if !k.lore.is_empty() { .tt-desc { (k.lore) } hr.tt-rule; }
                .tt-grid {
                    @for (field, label) in ORDER {
                        @if let Some(v) = k.stats.get(field) {
                            span.l { (label) ":" }
                            span.v {
                                (fmt::count((*v).max(0) as u64))
                                @if let Some(h) = heroic(field) {
                                    " " span.heroic { "+" (h) }
                                }
                            }
                        }
                    }
                    @if k.req_level > 0 {
                        span.l { "Required level:" } span.v { (k.req_level) }
                    }
                    @if k.rec_level > 0 {
                        span.l { "Recommended:" } span.v { (k.rec_level) }
                    }
                    @if k.weight > 0 {
                        span.l { "Weight:" }
                        span.v { (format!("{:.1}", k.weight as f64 / 10.0)) }
                    }
                    @if k.stack_size > 1 {
                        span.l { "Stack size:" } span.v { (k.stack_size) }
                    }
                }

                @if !k.effects.is_empty() {
                    hr.tt-rule;
                    .tt-grid {
                        @for (kind, id, spell) in &k.effects {
                            span.l { (kind) ":" }
                            span.v {
                                @if spell.is_empty() {
                                    span.unknown { "spell " (id) }
                                } @else {
                                    (spell_link(*id as u32, spell))
                                }
                            }
                        }
                    }
                }

                hr.tt-rule;
                p.sub style="margin:0" {
                    // Both trade rules, because they are two facts. An item
                    // can be no-drop on a standard server and freely traded
                    // on Firiona Vie, which is why a screenshot only ever
                    // describes the server it was taken on.
                    @if k.no_drop {
                        span.tag { "NO DROP" }
                        @if k.no_drop_fv { " " span.tag { "NO DROP on Firiona Vie" } }
                        @else { " " span.unknown { "tradeable on Firiona Vie" } }
                    } @else {
                        span.unknown { "tradeable" }
                    }
                    @if k.no_rent { " " span.tag { "NO RENT" } }
                    @if k.magic { " " span.tag { "magic" } }
                    @if k.attunable { " " span.tag { "attunable" } }
                    @if k.prestige { " " span.tag { "prestige" } }
                    @if k.heirloom { " " span.tag { "heirloom" } }
                }
            }
        }
    }
}
/// The class pick, as a querystring, for linking between the two views.
/// What the page is called, in the tab and at the top of it.
///
/// One function so the `<title>` and the `<h1>` cannot drift: they did, and
/// the tab said "Best in slot" over a page whose heading said something else.
pub fn ranking_title(rank: eqldb_core::store::Ranking, twinked: bool) -> String {
    let head = match rank {
        eqldb_core::store::Ranking::Everything => "Best in slot",
        // Not "Max stamina". The ranking scores Stamina *and* HP, and a
        // title naming one of them would have a reader wondering why a
        // 100 HP belt beat a 20 Stamina one.
        eqldb_core::store::Ranking::Stamina => "Most stamina and HP in slot",
    };
    if twinked {
        format!("{head} (twinked)")
    } else {
        head.to_string()
    }
}

/// "Stamina and HP", out of a list of figures.
///
/// Written out rather than joined with commas because there are two of them
/// and there will not be many more: a ranking scoring six figures is the
/// whole-score page with extra steps.
pub(crate) fn join_and(figures: &[&str]) -> String {
    join_with(figures, "and")
}

/// The same list, where the sentence means *either* of them.
///
/// Two sentences on this page name the same two figures and mean opposite
/// things by it: the ranking scores Stamina **and** HP, and an item is in the
/// population if it carries Stamina **or** HP. Printing "and" in both said
/// the page had counted only items carrying both, which is 17 of the 163.
pub(crate) fn join_or(figures: &[&str]) -> String {
    join_with(figures, "or")
}

pub(crate) fn join_with(figures: &[&str], last_word: &str) -> String {
    match figures {
        [] => String::new(),
        [one] => one.to_string(),
        [head @ .., last] => format!("{} {last_word} {last}", head.join(", ")),
    }
}

/// The query string that keeps this page's own settings across a link.
///
/// The class pick, the twink rule and the ranking travel together: a reader
/// who has said they are a Warrior stacking Stamina and then follows
/// "twinked" is still that. Every cross-link on this page goes through here,
/// because the two that did it by hand each carried a different subset.
/// A weight, and what the class pick did to it.
///
/// The table is the site's stated opinion and it has to be the one the
/// arithmetic used -- so every row renders through `weight_of`, kind and
/// class pick and all, rather than printing the constant beside it.
///
/// Both directions are reported, which the first version got wrong. It tagged
/// a weight only when the pick *raised* it, because under the old prime rule
/// that was the only thing a pick could do. Profiles lower them too: a
/// Warrior's Mana falls from 1.4 to 0.1, and an unannotated `0.1×` in a table
/// whose stated base is `1.4×` reads as a typo rather than as the page
/// answering the question it was asked.
pub(crate) fn moved(base: f64, applied: f64) -> Markup {
    let same = (applied - base).abs() < 1e-9;
    html! {
        (fmt::trim_float(applied)) "×"
        @if !same {
            " "
            span.tag title=(format!("{}× for anybody in particular", fmt::trim_float(base))) {
                @if applied > base { "raised" } @else { "lowered" }
            }
        }
    }
}

pub(crate) fn carried(
    classes: &[String],
    twinked: bool,
    rank: eqldb_core::store::Ranking,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if twinked {
        parts.push("twinked=1".to_string());
    }
    if !rank.slug().is_empty() {
        parts.push(format!("rank={}", rank.slug()));
    }
    parts.extend(classes.iter().map(|c| format!("class={}", enc(c))));
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

pub(crate) fn carried_classes(classes: &[String]) -> String {
    classes
        .iter()
        .map(|c| format!("class={}", enc(c)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Three class dropdowns, which is what a character is.
///
/// Not a bank of sixteen tick boxes. A character here is up to three classes
/// and no more, so the control can say so — and it reads as "I am a Shadow
/// Knight, a Wizard and an Enchanter" rather than as sixteen independent
/// questions. On the item list this also stops a filter being set to five
/// classes, which is a question about nobody.
///
/// Repeated `class` is the same shape the tick boxes submitted, so the
/// handler reads one thing either way and an empty select contributes
/// nothing.
pub(crate) fn class_selects(picked: &[String], all: &[String]) -> Markup {
    html! {
        @if !all.is_empty() {
            @for i in 0..3 {
                select name="class" {
                    option value="" { "—" }
                    @for c in all {
                        @if c != "ALL" {
                            option value=(c)
                                   selected[picked.get(i).is_some_and(|p| p == c)] {
                                (c)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One folded bank of tick boxes.
///
/// The summary carries the picks, and that is not decoration: a folded filter
/// that is narrowing the list and does not say so makes the site look like it
/// holds less than it does.
///
/// Closed even when active, and that is why the summary has to carry the
/// picks rather than merely being marked: the panels float, so three opening
/// at once would land on top of one another — worse than the stack of blocks
/// this replaced.
///
/// Five or fewer picks are named; beyond that the names would be longer than
/// the bar they sit in, so it prints the count. The threshold is about the
/// width of a line rather than anything about the data.
pub(crate) fn pick(label: &str, field: &'static str, picked: &[String], all: &[String]) -> Markup {
    html! {
        details.pick {
            summary {
                (label)
                @if !picked.is_empty() {
                    " " span.on {
                        @if picked.len() <= 5 { (picked.join(", ")) }
                        @else { (picked.len()) " picked" }
                    }
                }
            }
            .pickbody {
                @for one in all {
                    label {
                        input type="checkbox" name=(field) value=(one)
                              checked[picked.iter().any(|p| p == one)];
                        " " (one)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "item_grade_tests.rs"]
mod grade_tests;

#[cfg(test)]
#[path = "item_lore_tests.rs"]
mod lore_tests;

/// The book pages, and the index into them.
#[cfg(test)]
mod book_tests {
    use super::*;
    use eqldb_core::store::{BookPageView, BookRow};

    fn page(n: i64, text: &str, who: &str) -> BookPageView {
        BookPageView {
            page: n,
            text: text.into(),
            contributor: who.into(),
            evidence: String::new(),
            uncertain: false,
            untranslated: false,
        }
    }

    /// A page nobody numbered is not page zero, and the page says so.
    #[test]
    fn a_book_page_with_no_number_is_labelled_rather_than_numbered() {
        let html = book_pages_block(
            &[page(1, "First.", "t"), page(0, "Unplaced.", "t")],
            None,
            None,
        )
        .into_string();
        assert!(html.contains("Page 1"));
        assert!(
            html.contains("Unnumbered page"),
            "a page was printed as page 0"
        );
        assert!(!html.contains("Page 0"));
        // The client's wrapping is kept, so the text is in a `pre`.
        assert!(
            html.contains(r#"<pre class="booktext">"#),
            "the wrapping was thrown away"
        );
    }

    /// Two readings of one page are both shown, and attributed.
    ///
    /// A page read by one person carries no name: there is nothing to tell
    /// apart, and printing the contributor on every page would turn an
    /// attribution into furniture.
    #[test]
    fn a_contested_page_names_who_read_each_version() {
        let alone = book_pages_block(&[page(1, "First page.", "t")], None, None).into_string();
        assert!(!alone.contains("as read by"));

        let html = book_pages_block(
            &[page(1, "First page.", "t"), page(1, "Flrst page.", "u")],
            None,
            None,
        )
        .into_string();
        assert!(html.contains("as read by t"));
        assert!(html.contains("as read by u"));
        assert!(html.contains("Flrst page."), "a transcription was dropped");
    }

    /// An editor gets a correction form per numbered page and one to add a
    /// page; a reader gets neither. "Put the transcription back" is offered
    /// only on a page that is already a correction.
    #[test]
    fn the_book_editor_shows_only_to_an_editor() {
        let pages = [
            page(1, "First page.", "t"),
            page(
                2,
                "Second, corrected.",
                eqldb_core::store::OVERLAY_CONTRIBUTOR,
            ),
            page(0, "Unplaced.", "t"),
        ];
        let reader = book_pages_block(&pages, None, None).into_string();
        assert!(!reader.contains("book-page"), "a reader was given the form");
        assert!(!reader.contains("<textarea"));

        let csrf = Csrf(Some("tok"));
        let html = book_pages_block(
            &pages,
            None,
            Some(&BookEdit {
                csrf: &csrf,
                item: "Mixxy's Recipes",
                recipes: &[],
            }),
        )
        .into_string();
        assert_eq!(
            html.matches("Correct this page").count(),
            2,
            "an unnumbered page was offered a form, or a numbered one was not"
        );
        assert_eq!(html.matches("Add a page").count(), 1);
        assert_eq!(
            html.matches("Put the transcription back").count(),
            1,
            "revert was offered on a page nobody corrected"
        );
        assert!(html.contains(&format!(
            r#"action="{}/book-page""#,
            item_url("Mixxy's Recipes")
        )));
        assert!(html.contains(r#"name="csrf" value="tok""#));
        assert!(html.contains(r#"id="page-2""#));
    }

    /// The pages render on a book nobody has photographed the tooltip of.
    ///
    /// They did not. The call sat inside the arm taken when `facts` is
    /// non-empty, so a book that had been transcribed and whose tooltip had
    /// not been photographed drew its title and nothing else -- and that is
    /// the ordinary case, since reading a book and photographing its tooltip
    /// are separate errands. `/books` listed it, linked to it, and the page
    /// it linked to showed none of the work.
    /// A scroll's Level Needed line reaches the tooltip, page and card alike.
    #[test]
    fn a_scrolls_level_needed_is_on_its_tooltip() {
        let f = eqldb_core::store::ItemFactsView {
            item: "Spell: Bounce".into(),
            level_needed: "ENC(43)".into(),
            ..Default::default()
        };
        let html = super::item_tooltip(&f, &[]).into_string();
        assert!(html.contains("Level Needed:"), "{html}");
        assert!(html.contains("ENC(43)"), "{html}");
    }

    /// A name held by several game ids says how many, in words that fit.
    ///
    /// Spell: Bounce has three ids, and the page read "The two game ids —
    /// 59622 and 59630 and 59646 — … are both filed here".
    #[test]
    fn a_name_with_three_ids_does_not_call_them_two() {
        let page = |ids: Vec<u32>| {
            let p = eqldb_core::store::ItemPage {
                name: "Spell: Bounce".into(),
                item_ids: ids,
                ..Default::default()
            };
            super::item(
                &p,
                None,
                None,
                &[],
                &[],
                None,
                &[],
                None,
                false,
                false,
                false,
                None,
                &[],
                &Csrf(None),
            )
            .into_string()
        };
        let three = page(vec![59622, 59630, 59646]);
        assert!(
            three.contains("The game ids 59622, 59630 and 59646 could not be told apart and are all filed here"),
            "{three}"
        );
        assert!(!three.contains("two game ids"), "{three}");
        let two = page(vec![12719, 13225]);
        assert!(
            two.contains(
                "The game ids 12719 and 13225 could not be told apart and are both filed here"
            ),
            "{two}"
        );
    }

    /// A per-class scroll links its other copies (EQLDB-74).
    #[test]
    fn a_class_copy_of_a_scroll_links_the_others() {
        let p = eqldb_core::store::ItemPage {
            name: "Spell: Bounce (WIZ)".into(),
            scroll_copies: vec!["Spell: Bounce".into(), "Spell: Bounce (ENC)".into()],
            ..Default::default()
        };
        let html = super::item(
            &p,
            None,
            None,
            &[],
            &[],
            None,
            &[],
            None,
            false,
            false,
            false,
            None,
            &[],
            &Csrf(None),
        )
        .into_string();
        assert!(
            html.contains("one class&#39;s copy") || html.contains("one class's copy"),
            "{html}"
        );
        assert!(
            html.contains(&format!("href=\"{}\"", super::item_url("Spell: Bounce"))),
            "{html}"
        );
        assert!(html.contains("Spell: Bounce (ENC)</a>"), "{html}");
    }

    /// EQLDB-251: a reward chest is drawn as one, not as a creature.
    ///
    /// It gets its own table, without kills or a rate, and the preview line
    /// does not count it among the creatures that drop the item.
    #[test]
    fn a_reward_chest_is_not_a_creature_on_the_item_page() {
        let src =
            |npc: &str, mode: &str, difficulty: u8, kills: u64| eqldb_core::store::DropSource {
                npc: npc.into(),
                zones: vec!["The Plane of Hate".into()],
                looted: 2,
                quantity: 2,
                first_seen: 1,
                last_seen: 2,
                contributors: 1,
                kills,
                tier: 0,
                places: vec![eqldb_core::store::DropPlaceView {
                    zone: "The Plane of Hate".into(),
                    mode: mode.into(),
                    difficulty,
                    looted: 2,
                    quantity: 2,
                    kills,
                }],
                unplaced: 0,
                unplaced_zones: Vec::new(),
            };
        let p = eqldb_core::store::ItemPage {
            name: "Ruby Crown".into(),
            sources: vec![
                src("a haunted chest", "open", 0, 500),
                src("Reward Chest", "instance", 4, 0),
            ],
            ..Default::default()
        };
        let html = super::item(
            &p,
            None,
            None,
            &[],
            &[],
            None,
            &[],
            None,
            false,
            false,
            false,
            None,
            &[],
            &Csrf(None),
        )
        .into_string();
        let dropped = &html[html.find("Dropped by").expect("a creature table")..];
        let chest_at = dropped.find("From a reward chest").expect("a chest table");
        let (creatures, chest) = dropped.split_at(chest_at);
        assert!(creatures.contains("haunted chest"), "{creatures}");
        assert!(
            !creatures.contains("Reward Chest"),
            "the chest is in the creature table"
        );
        assert!(chest.contains("instance T4"), "{chest}");
        assert!(
            !chest.contains("/npc/"),
            "the chest links to a creature page"
        );

        let line = super::item_preview(&p);
        assert!(line.contains("dropped by 1 creature"), "{line}");
        assert!(
            line.contains("from the reward chest in The Plane of Hate"),
            "{line}"
        );
    }

    #[test]
    fn a_transcribed_book_shows_its_pages_without_a_tooltip() {
        let p = eqldb_core::store::ItemPage {
            name: "Guide to Blacksmithing".into(),
            ..Default::default()
        };
        assert!(p.facts.is_empty(), "the fixture is the case that broke");
        let html = super::item(
            &p,
            None,
            None,
            &[],
            &[page(1, "Before you undertake your work as a smith.", "t")],
            None,
            &[],
            None,
            false,
            false,
            false,
            None,
            &[],
            &Csrf(None),
        )
        .into_string();
        assert!(
            html.contains("What it says"),
            "the book's own text is missing"
        );
        assert!(html.contains("Before you undertake"));
    }

    /// An editor can pick the icon from the item's own page.
    ///
    /// Which is the whole point of the change: `icon_picker` used to render
    /// in exactly one place, inside the review queue, and the review queue
    /// only ever holds items somebody has photographed. On 9 September 1,540
    /// of the 1,583 items with no icon had no window at all -- so for 97% of
    /// the gap there was no door to a picker anywhere on the site.
    #[test]
    fn an_editor_can_pick_an_icon_from_the_item_page() {
        let p = eqldb_core::store::ItemPage {
            name: "Met Helm".into(),
            ..Default::default()
        };
        let icons = crate::views::review::Icons {
            on_file: None,
            chosen: None,
            sheets: 3,
            suggested: None,
        };
        let html = super::item(
            &p,
            None,
            None,
            &[],
            &[],
            None,
            &[],
            None,
            false,
            false,
            false,
            Some(icons),
            &[],
            &Csrf(None),
        )
        .into_string();
        assert!(
            html.contains(r#"action="/admin/item-icon""#),
            "no picker on the item page"
        );
        assert!(
            html.contains(r#"name="item" value="Met Helm""#),
            "the picker names no item"
        );
        // Back to this page rather than to the review queue. The handler has
        // always taken any `back`; the view used to paste it into
        // `/admin/reviews/{}` and made itself unusable anywhere else.
        assert!(
            html.contains(&format!(r#"name="back" value="{}""#, item_url("Met Helm"))),
            "the pick sends the editor somewhere other than back"
        );
        // No shortlist: there is no crop on this page for the matcher to have
        // ranked, and offering an empty one would read as "nothing matched".
        assert!(
            !html.contains("What the matcher ranked"),
            "a shortlist with no window behind it"
        );
    }

    /// And a reader gets no picker at all.
    #[test]
    fn a_reader_is_not_offered_the_icon_picker() {
        let p = eqldb_core::store::ItemPage {
            name: "Met Helm".into(),
            ..Default::default()
        };
        let html = super::item(
            &p,
            None,
            None,
            &[],
            &[],
            None,
            &[],
            None,
            false,
            false,
            false,
            None,
            &[],
            &Csrf(None),
        )
        .into_string();
        assert!(
            !html.contains("/admin/item-icon"),
            "a reader is shown a write they cannot make"
        );
    }

    /// The worklist says which rows are worth a person's minute.
    #[test]
    fn the_icon_worklist_tells_a_stated_icon_from_one_nobody_can_state() {
        use eqldb_core::store::IconWantRow;
        let rows = vec![
            IconWantRow {
                item: "Met Helm".into(),
                base_key: "met helm".into(),
                looted: 12,
                item_id: Some(4201),
                photographed: false,
            },
            IconWantRow {
                item: "Abalone Gorget".into(),
                base_key: "abalone gorget".into(),
                looted: 3,
                item_id: None,
                photographed: true,
            },
        ];
        let html = super::item_icons(&Csrf(Some("t")), &rows, &Default::default()).into_string();
        assert!(
            html.contains("4201"),
            "the id a loot filter would state an icon for is not shown"
        );
        // The other row's id is a looked-up "no", not a blank cell.
        assert!(
            html.contains("none"),
            "an absent id reads as unchecked rather than absent"
        );
        assert!(
            html.contains("no window"),
            "nothing says which rows have no crop behind them"
        );
        assert!(
            html.contains(&item_url("Met Helm")),
            "the row does not reach the page that picks"
        );
    }

    /// A ranked row offers the sprite and the button; an unranked one says so.
    ///
    /// The difference the whole suggestion path exists to make. Without it
    /// every row on this list costs a trip to the item page and a hunt
    /// through 13,644 sprites, and the list is 1,476 rows long.
    #[test]
    fn a_ranked_row_offers_the_icon_and_an_unranked_one_says_why_not() {
        use eqldb_core::site::icons::Suggestion;
        use eqldb_core::store::IconWantRow;
        let rows = vec![
            IconWantRow {
                item: "Fishing Grubs".into(),
                base_key: "fishing grubs".into(),
                looted: 9,
                item_id: None,
                photographed: true,
            },
            IconWantRow {
                item: "Met Helm".into(),
                base_key: "met helm".into(),
                looted: 12,
                item_id: Some(4201),
                photographed: false,
            },
        ];
        let mut ranked = std::collections::BTreeMap::new();
        ranked.insert(
            "fishing grubs".to_string(),
            Suggestion {
                item: "Fishing Grubs".into(),
                icon: 926,
                score: 0.9207,
                gap: 0.2771,
                candidates: vec![(926, 0.9207)],
                evidence: "eql_fishing_grubs.png".into(),
            },
        );
        let html = super::item_icons(&Csrf(Some("t")), &rows, &ranked).into_string();

        assert!(
            html.contains(r#"name="icon" value="926""#),
            "the ranked row does not offer the icon it ranked"
        );
        assert!(
            html.contains(r#"action="/admin/item-icon""#),
            "the button posts nowhere"
        );
        assert!(
            html.contains(r#"value="/admin/item-icons""#),
            "taking an icon would drop somebody out of the list they were working"
        );
        // The unranked row is not silent about it, and the two reasons a row
        // can be unranked are different jobs: one wants a re-rank, the other
        // wants a photograph.
        assert!(
            html.contains("no window to rank"),
            "an unphotographed row says nothing"
        );
        assert!(
            html.contains("clear"),
            "a certain match is not marked as one"
        );

        // Both rows, not just the ranked one. The matcher has nothing to say
        // about most of this list, and a row it cannot rank still has to lead
        // somewhere --- to the picker, opened, rather than to the top of an
        // item page with a folded `<details>` somewhere below.
        assert_eq!(
            html.matches("#icon\"").count(),
            2,
            "a row the matcher cannot rank is a dead end: {html}"
        );
        assert!(
            html.matches("choose…").count() == 2,
            "not every row offers a way to choose by hand"
        );
    }

    /// The review queue carries the icon rankings: a clear one is approved in
    /// one click that records the matcher's numbers and returns to the queue,
    /// and one below the bar offers its runners-up beside it.
    #[test]
    fn the_review_queue_offers_ranked_icons_to_approve() {
        use eqldb_core::site::icons::Suggestion;
        use eqldb_core::store::IconWantRow;
        let row = |item: &str| IconWantRow {
            item: item.into(),
            base_key: item.to_lowercase(),
            looted: 4,
            item_id: None,
            photographed: true,
        };
        let icons = vec![
            (
                row("Bloodstained Key"),
                Suggestion {
                    item: "Bloodstained Key".into(),
                    icon: 1080,
                    score: 0.8042,
                    gap: 0.1694,
                    candidates: vec![(1080, 0.8042), (1077, 0.6348)],
                    evidence: "live_EQ004598_0072e893_0.png".into(),
                },
                Some("/admin/reviews/5239c893/crop".to_string()),
            ),
            (
                row("Shiny Metal Key"),
                Suggestion {
                    item: "Shiny Metal Key".into(),
                    icon: 1081,
                    score: 0.7861,
                    gap: 0.0169,
                    candidates: vec![(1081, 0.7861), (1079, 0.7684), (1078, 0.70)],
                    evidence: "live_EQ004627_da5f5e37_0.png".into(),
                },
                None,
            ),
        ];
        let html = super::super::review_queue(&[], (0, 0, 0), 0, true, &Csrf(Some("t")), &icons)
            .into_string();
        assert!(html.contains("<h2 id=\"icons\">Icons</h2>"), "{html}");
        assert!(
            html.contains(">2</div><div class=\"l\">icons to approve"),
            "{html}"
        );
        assert!(html.contains("1 of them clear of the bar"), "{html}");
        assert!(html.contains(r#"name="icon" value="1080""#), "{html}");
        assert!(
            html.contains(r#"name="score" value="0.8042""#),
            "the pick forgets its score"
        );
        assert!(
            html.contains(r#"name="evidence" value="live_EQ004598_0072e893_0.png""#),
            "{html}"
        );
        assert!(
            html.contains(r#"name="back" value="/admin/reviews#icons""#),
            "{html}"
        );
        // The window, not its file name; and said plainly where there is none.
        assert!(
            html.contains(
                r#"<a href="/admin/reviews/5239c893/crop"><img src="/admin/reviews/5239c893/crop""#
            ),
            "{html}"
        );
        assert!(html.contains("no picture on the site"), "{html}");
        assert!(
            !html.contains("<code class=\"crop\">live_EQ004598"),
            "{html}"
        );
        // The clear row offers its answer alone; the other, its runners-up.
        assert!(!html.contains(r#"name="icon" value="1077""#), "{html}");
        assert!(html.contains(r#"name="icon" value="1079""#), "{html}");
        assert!(html.contains(r#"name="icon" value="1078""#), "{html}");
        let html = super::super::review_queue(&[], (0, 0, 0), 0, true, &Csrf(Some("t")), &[])
            .into_string();
        assert!(
            !html.contains("icons to approve") && !html.contains("id=\"icons\""),
            "{html}"
        );
    }

    /// An item that is not a book draws nothing at all.
    #[test]
    fn an_item_with_no_pages_grows_no_heading() {
        let html = book_pages_block(&[], None, None).into_string();
        assert!(html.is_empty(), "an empty section was drawn: {html}");
    }

    /// The count is pages read, and the page must not imply a denominator.
    ///
    /// Nothing on file says how long a book is, so "3 pages" means three have
    /// been transcribed. A bare "Pages" header, or a bar, would be a claim
    /// about a total nobody has.
    #[test]
    fn the_book_list_counts_pages_read_and_says_so() {
        let rows = vec![BookRow {
            title: "Guide to Blacksmithing".into(),
            slug: "guide_to_blacksmithing".into(),
            pages: 3,
            contributors: 2,
            kind: String::new(),
            tradeskill: String::new(),
        }];
        let html = books(&rows).into_string();
        assert!(html.contains("Pages on file"));
        assert!(html.contains("3 pages transcribed"));
        assert!(
            html.contains("/item/guide_to_blacksmithing"),
            "the book does not link to the item its pages are on"
        );
        assert!(books(&[]).into_string().contains("Nobody has transcribed"));
    }
}

/// A granted click's spell and the rest of what the tooltip printed.
///
/// The stored line is the whole thing --- `Cure Disease (Must Equip), Cast
/// Time: Instant, ...` --- and the spell is whatever precedes the first
/// clause. Split so the name reads as a name beside the detail rather than
/// running into it. Not linked: three rows, and the spell page is a click
/// away through the item anyway.
pub(crate) fn split_granted(effect: &str) -> (&str, &str) {
    match effect.find(" (").or_else(|| effect.find(", ")) {
        Some(i) => (
            effect[..i].trim(),
            effect[i..].trim_start_matches(", ").trim(),
        ),
        None => (effect.trim(), ""),
    }
}

/// What a cell sorts by, for `data-sort`.
///
/// An empty string is the sort script's way of saying "no value here", which
/// sends the row to the bottom whichever way the column points --- the same
/// place a dash would put it, without printing one.
pub(crate) fn sort_key(v: Option<f64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// Where an item has come out of an instance's reward chest (EQLDB-251).
///
/// Its own table rather than a row under "Dropped by", because every column
/// there is about a creature: kills, and a rate over them. Nothing kills a
/// chest and completions are counted nowhere, so this says where and how
/// often and claims no chance. One row per zone, mode and difficulty --- the
/// chest belongs to finishing a zone at a difficulty, which is what the
/// place rows already record.
pub(crate) fn chest_table(chests: &[&eqldb_core::store::DropSource], graded: bool) -> Markup {
    html! {
        h2 { "From a reward chest" }
        .wrap {
            table {
                thead { tr {
                    @if graded { th { "Grade" } }
                    th { "Zone" }
                    th { "Mode" }
                    th.num { "Times looted" }
                    th.num { "Items" }
                    th { "Last seen" }
                } }
                tbody {
                    @for s in chests {
                        @if s.places.is_empty() {
                            tr {
                                @if graded { td { span.tag { (grade(s.tier)) } } }
                                td {
                                    @for (i, z) in s.zones.iter().enumerate() {
                                        @if i > 0 { ", " }
                                        (zone_link(z))
                                    }
                                    @if s.zones.is_empty() { span.unknown { "—" } }
                                }
                                td { span.unknown { "not recorded" } }
                                td.num { (fmt::count(s.looted)) }
                                td.num { (fmt::count(s.quantity)) }
                                td { (fmt::date(s.last_seen)) }
                            }
                        }
                        @for pl in &s.places {
                            tr {
                                @if graded { td { span.tag { (grade(s.tier)) } } }
                                td { (zone_link(&pl.zone)) }
                                td {
                                    span.tag {
                                        (pl.mode)
                                        @if pl.difficulty > 0 { " T" (pl.difficulty) }
                                    }
                                }
                                td.num { (fmt::count(pl.looted)) }
                                td.num { (fmt::count(pl.quantity)) }
                                td { (fmt::date(s.last_seen)) }
                            }
                        }
                        @if !s.places.is_empty() && s.unplaced > 0 {
                            tr {
                                @if graded { td { span.tag { (grade(s.tier)) } } }
                                td colspan="2" {
                                    span.unknown {
                                        (fmt::count(s.unplaced)) " looted, place not recorded"
                                    }
                                }
                                td.num { } td.num { } td { }
                            }
                        }
                    }
                }
            }
        }
    }
}
