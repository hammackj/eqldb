//! Tradeskills: the list, a skill's recipes, and a recipe.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// One recipe, rendered as a block rather than a table row because its inputs
/// are a list and its caveats are prose.
/// One recipe from a book.
///
/// `show_skill` is false on a tradeskill's own page: a heading that says
/// Alchemy above four rows each tagged "Alchemy" is the page repeating
/// itself. It stays true on an item page, where the skill is the thing a
/// reader does not already know.
pub(crate) fn recipe_block(r: &RecipeView, show_product: bool, show_skill: bool) -> Markup {
    html! {
        .card style="min-width:100%;margin-bottom:10px" {
            div {
                @if show_product {
                    (section_wrap("items", item_url(&r.product), html! { strong { (r.product) } }))
                    " "
                }
                @if show_skill { (tradeskill_link(&r.skill)) }
                @if let Some(t) = r.trivial { span.tag { "trivial " (t) } }
                @if let Some(y) = r.yields { @if y > 1 { span.tag { "yields " (y) } } }
                @for c in &r.containers { span.tag { (c) } }
                @if r.contributors > 1 {
                    span.tag { (r.contributors) " contributors" }
                }
            }
            @if !r.has_components {
                // No note. What it used to say — that nobody has written the
                // inputs down — is what an empty component list already
                // shows, and it said it in a paragraph on every such row.
            } @else if r.components.is_empty() {
                p.unknown style="margin:8px 0 0" { "Recorded as taking no inputs." }
            } @else {
                ul style="margin:8px 0 0" {
                    @for c in &r.components {
                        li {
                            // Printed only above one, which is what the
                            // other component list on the item page has
                            // always done. "1 × Wolf Meat" says nothing that
                            // "Wolf Meat" does not, and it says it about
                            // recipes that never stated a quantity: the
                            // format defaults an absent `qty` to 1, so a
                            // stated one and an unstated one arrive
                            // identical. Four cookbook recipes are in that
                            // position today and this stops the page
                            // asserting a number the book does not give.
                            @if c.qty > 1 { (c.qty) " × " }
                            (item_link(&c.item))
                            @if c.vendor { " " span.tag { "vendor" } }
                        }
                    }
                }
            }
            @for n in &r.notes {
                p.unknown style="margin:6px 0 0" { (n) }
            }
        }
    }
}

pub fn tradeskill_list(skills: &[(String, i64)], editable: bool) -> Markup {
    html! {
        h1 { "Tradeskills" }
        // The only way into the builder, and only where there is one. A
        // reader has no use for a link to a form they will get a 404 from.
        @if editable {
            p.sub {
                a href="/admin/recipe-builder" { "Recipe builder" }
                " — state a recipe nothing on this machine can be read to
                 find out."
                " · "
                a href="/admin/recipes" { "Recipe review" }
                " — what a log has named, waiting to be released."
            }
        }
        // The page's own total, said out loud. It was the one list on the
        // site that did not state one, so the front page's card could
        // disagree with it -- and did, by twelve -- with nothing on either
        // page a reader or a check could compare.
        @let total: i64 = skills.iter().map(|(_, n)| *n).sum();
        @if !skills.is_empty() {
            p.sub {
                (fmt::count(total as u64)) " on file across "
                (fmt::count(skills.len() as u64))
                @if skills.len() == 1 { " skill" } @else { " skills" }
            }
        }
        @if skills.is_empty() {
            (empty("Nothing on file for this game yet."))
        } @else {
            .wrap {
                table {
                    // "Recipes" until 0.8, when the count stopped being one.
                    // A log states that a combine happened and never what went
                    // into it, so most of what a skill has on file is a
                    // product somebody was watched making -- 16 of Jewelry
                    // Making's 16. The column is what it counts.
                    thead { tr { th { "Skill" } th.num { "On file" } } }
                    tbody {
                        @for (name, n) in skills {
                            tr {
                                td { (tradeskill_link(name)) }
                                td.num { (fmt::count(*n as u64)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn tradeskill(
    name: &str,
    recipes: &[RecipeView],
    observed: &[eqldb_core::store::ObservedView],
    editable: bool,
) -> Markup {
    // The URL is a slug, so what arrives here is `alchemy`. The rows carry
    // the game's own spelling, which is what a heading should say. Falling
    // back to the segment rather than title-casing it: inventing a
    // capitalisation is a guess, and a page with no rows has nothing to
    // guess from.
    let title = observed
        .first()
        .map(|r| r.skill.as_str())
        .or_else(|| recipes.first().map(|r| r.skill.as_str()))
        .filter(|s| !s.is_empty())
        .unwrap_or(name);

    // One row per recipe, and the two sections do not overlap.
    //
    // A product with a *single* stated recipe is shown once, as the
    // observation, with the recipe's trivial and ingredient list folded on —
    // the store does that folding. Printing the book row as well put Banded
    // Gorget, Sheet Metal and Metal Bits on the page twice, and Kilva's Skin
    // of Flame twice with the second row reading "inputs are not recorded",
    // which is the site admitting it knows nothing directly under the row
    // where it knows.
    //
    // A product with *alternates* goes the other way. Small Brick of High
    // Quality Ore has three recipes going trivial at 29, 21 and 21, and a log
    // records that a combine happened rather than which of the three was
    // being run — so the observation cannot be labelled with any of them, and
    // the stated rows are the only place the alternates exist. There the
    // observation is the row that goes.
    let alternates = |r: &RecipeView| {
        recipes
            .iter()
            .filter(|x| {
                eqldb_core::store::base_key(&x.product) == eqldb_core::store::base_key(&r.product)
                    && x.skill == r.skill
            })
            .count()
            > 1
    };
    let stated_for = |o: &eqldb_core::store::ObservedView| {
        recipes
            .iter()
            .filter(|x| {
                eqldb_core::store::base_key(&x.product) == eqldb_core::store::base_key(&o.product)
                    && x.skill == o.skill
            })
            .count()
    };
    let book: Vec<&RecipeView> = recipes
        .iter()
        .filter(|r| {
            alternates(r)
                || !observed.iter().any(|o| {
                    eqldb_core::store::base_key(&o.product)
                        == eqldb_core::store::base_key(&r.product)
                })
        })
        .collect();
    let seen: Vec<&eqldb_core::store::ObservedView> =
        observed.iter().filter(|o| stated_for(o) <= 1).collect();
    let total = book.len() + seen.len();

    // One list, in product order, whichever side each row came from. They
    // were two headed sections — "Seen being made" and "Recipes" — and a
    // reader looking for Banded Gorget had to know which half to look in.
    // The blocks already read differently enough to tell apart, and a
    // stated recipe carries a "recipe stated" tag where it replaced an
    // observation's ingredient list.
    enum Row<'a> {
        Seen(&'a eqldb_core::store::ObservedView),
        Book(&'a RecipeView),
    }
    let mut rows: Vec<Row> = seen.iter().map(|r| Row::Seen(r)).collect();
    rows.extend(book.iter().map(|r| Row::Book(r)));
    rows.sort_by_key(|r| match r {
        Row::Seen(o) => o.product.to_lowercase(),
        Row::Book(b) => b.product.to_lowercase(),
    });

    html! {
        // Split, because they are two different claims and the page used to
        // call both of them recipes. A recipe says what to put in the
        // container. A combine says what came out and how often the attempt
        // failed -- which is the thing a person asks before spending an
        // evening on a skill, and all a log can ever establish, because the
        // client announces only that something was fashioned.
        @let watched = seen.iter().filter(|o| o.components.is_empty()).count();
        @let known = total - watched;
        h1 { (title) }
        p.sub {
            (total) " on file"
            @if known > 0 {
                " · " (known) " with a recipe"
                @if watched > 0 { "," }
            }
            @if watched > 0 {
                @if known == 0 { " ·" }
                " " (watched) " watched being made"
            }
        }
        @if watched > 0 {
            p.sub style="margin-top:-4px" {
                span.unknown {
                    "A log says a combine happened and never what went into \
                     it, so a product watched being made carries counts and \
                     no ingredients."
                }
            }
        }

        @if rows.is_empty() {
            (empty("Nothing on file for this skill yet."))
        } @else {
            @for row in &rows {
                @match row {
                    Row::Seen(r) => (observed_block(r, true, false, editable)),
                    Row::Book(r) => (recipe_block(r, true, false)),
                }
            }
        }
    }
}

pub fn recipe(r: &RecipeView, cites: &[eqldb_core::store::BookCitation]) -> Markup {
    html! {
        h1 { (r.product) }
        p.sub {  (tradeskill_link(&r.skill)) }
        (super::taught_by(cites))
        (recipe_block(r, false, true))
        p { (section_wrap("items", item_url(&r.product),
               html! { "Everything about " (r.product) " →" })) }
    }
}
