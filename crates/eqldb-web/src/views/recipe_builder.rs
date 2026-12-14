//! The recipe review list and the recipe edit page.
//! Moved out of views/item.rs by EQLDB-204; split into a list and an edit
//! page by EQLDB-182, because one page drawing a full form on every row was
//! 0.84 MB and every save threw you back to its top.

use super::*;

/// How many component rows the builder offers.
///
/// The longest recipe in the asset takes four, so eight is room to grow with
/// no way to run out mid-recipe -- and a blank row costs a line of HTML.
pub const RECIPE_ROWS: usize = 8;

/// Where the builder puts what it is given, said on the page.
///
/// Because the two answers differ in a way the person filling the form cares
/// about: on the site a save is live the moment it lands, and on the
/// workstation it is a file that reaches the site through the next refresh.
/// A builder that did not say which one it was doing would leave somebody
/// waiting for a page that was already up, or expecting one that was not.
pub(super) fn stated_note(store: &Stated, what: &str) -> Markup {
    html! {
        p.sub {
            @match store {
                Stated::Database => {
                    "This writes the site's own database, and a " (what) " you
                     state is live on this page the moment you save it —
                     there is nobody left to wait for, because you are the
                     person who decides. The previous version is kept; it is
                     stood down, not thrown away."
                }
                Stated::Asset(path) => {
                    "This server has no accounts, so this writes "
                    code { (path) } " — the stated file. It reaches a site the
                     way everything else does: " code { "tools/refresh.sh" }
                    ", export, ingest."
                }
            }
        }
    }
}

/// What the list and the edit page filter on, carried in the list's URL so
/// a save or a mark can return to exactly the view it was made from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecipeFilter {
    /// One tradeskill, or `""` for all.
    pub skill: String,
    /// `waiting`, `released`, `draft`, or `""` for all.
    pub state: String,
    /// Words the product must contain, ignoring case.
    pub q: String,
}

impl RecipeFilter {
    /// The states the filter offers, as `(value, label)`.
    pub const STATES: [(&'static str, &'static str); 4] = [
        ("", "Any state"),
        ("waiting", "Held back"),
        ("released", "On the site"),
        ("draft", "Draft"),
    ];

    pub fn keeps(&self, m: &eqldb_core::store::RecipeMarks) -> bool {
        let skill = self.skill.is_empty() || m.skill.eq_ignore_ascii_case(&self.skill);
        let state = match self.state.as_str() {
            "waiting" => !m.released(),
            "released" => m.released(),
            "draft" => m.draft,
            _ => true,
        };
        let q = self.q.trim().to_lowercase();
        skill && state && (q.is_empty() || m.product.to_lowercase().contains(&q))
    }

    /// The list's own URL with these filters, which is where every form on
    /// it returns to.
    pub fn url(&self) -> String {
        let mut parts = Vec::new();
        for (k, v) in [
            ("skill", &self.skill),
            ("state", &self.state),
            ("q", &self.q),
        ] {
            if !v.trim().is_empty() {
                parts.push(format!("{k}={}", enc(v.trim())));
            }
        }
        if parts.is_empty() {
            "/admin/recipes".to_string()
        } else {
            format!("/admin/recipes?{}", parts.join("&"))
        }
    }
}

/// A row's anchor on the list, so returning to it lands on the row.
pub fn recipe_anchor(product: &str, skill: &str) -> String {
    format!(
        "r-{}-{}",
        eqldb_core::slug::slug(product),
        eqldb_core::slug::slug(skill)
    )
}

/// The recipe form, on the edit page: one per recipe, plus a blank one.
///
/// Every field the entry has gets a box -- product, skill, trivial, yield,
/// containers, the citation, notes and the components -- so what the page
/// shows is the whole recipe and a save writes all of it. The form sends
/// `full`, which tells the save an emptied box means cleared; see
/// `StatedRecipe::entry_edited_over`.
pub fn recipe_form(
    csrf: &Csrf,
    was: Option<&eqldb_core::store::StatedRecipe>,
    // The identity of the entry this form opened on, where it opened on one.
    // Carried through the round trip because a recipe's identity includes
    // its components -- correcting one changes the key, and without the old
    // key travelling with the correction the save would add a second recipe
    // rather than replace the first. See `StatedRecipe::key`.
    was_key: &str,
    skills: &[&str],
    unmatched: &[String],
    back: &str,
) -> Markup {
    let comp = |n: usize| was.and_then(|r| r.components.get(n));
    html! {
        form.recipeform method="post" action="/admin/recipe-builder" {
            (csrf.field())
            input type="hidden" name="back" value=(back);
            input type="hidden" name="was" value=(was_key);
            input type="hidden" name="full" value="1";
            .fields {
                label.wide {
                    "Product"
                    input type="text" name="product" required list="item-names"
                          value=(was.map(|r| r.product.as_str()).unwrap_or(""))
                          placeholder="what the combine makes";
                }
                label {
                    "Skill"
                    select name="skill" required {
                        option value="" { "—" }
                        @for skill in skills {
                            option value=(skill)
                                   selected[was.is_some_and(|r| r.skill == *skill)] {
                                (skill)
                            }
                        }
                    }
                }
                label {
                    "Trivial"
                    input type="number" name="trivial" min="1" max="300"
                          value=(was.and_then(|r| r.trivial).map(|t| t.to_string())
                                    .unwrap_or_default());
                }
                label {
                    "Yield"
                    input type="number" name="yields" min="1" max="99" placeholder="1"
                          value=(was.and_then(|r| r.yields).map(|t| t.to_string())
                                    .unwrap_or_default());
                }
                label.wide {
                    "Containers"
                    input type="text" name="containers" list="container-names"
                          placeholder="Medicine Bag, Mixing Bowl"
                          value=(was.map(|r| r.containers.join(", ")).unwrap_or_default());
                }
            }
            table.components {
                thead { tr { th.num { "Qty" } th { "Component" } } }
                tbody {
                    @for n in 0..RECIPE_ROWS {
                        tr {
                            td.num {
                                input type="number" name=(format!("qty{}", n + 1))
                                      min="1" max="99" placeholder="1"
                                      value=(comp(n).map(|c| c.qty.to_string())
                                                    .unwrap_or_default());
                            }
                            td {
                                input type="text" list="item-names"
                                      name=(format!("item{}", n + 1))
                                      value=(comp(n).map(|c| c.item.as_str()).unwrap_or(""));
                            }
                        }
                    }
                }
            }
            .fields {
                label.wide {
                    "Source"
                    input type="text" name="source"
                          placeholder="where this was read: a wiki page, a book, your own combine"
                          value=(was.map(|r| r.source.as_str()).unwrap_or(""));
                }
                label.wide {
                    "Notes, one per line"
                    textarea name="notes" rows="2" {
                        (was.map(|r| r.notes.join("\n")).unwrap_or_default())
                    }
                }
            }
            .actions {
                @if unmatched.is_empty() {
                    button type="submit" { @if was_key.is_empty() { "Add recipe" } @else { "Save" } }
                } @else {
                    button type="submit" name="anyway" value="1" { "Save anyway" }
                }
                " "
                a href=(back) { "Cancel" }
            }
        }
    }
}

/// The edit page: every stated recipe for one product and skill, each its
/// own form, and a blank one to add another.
///
/// One product and skill rather than one recipe, because they come in sets:
/// `Small Brick of High Quality Ore` has three Blacksmithing recipes, and
/// correcting one is easier with the other two in view.
pub struct RecipeEdit<'a> {
    pub csrf: &'a Csrf<'a>,
    pub store: &'a Stated<'a>,
    pub skills: &'a [&'a str],
    /// Every item name with a page, for the datalist.
    pub item_names: &'a [String],
    /// Every container any recipe names, for the containers box.
    pub containers: &'a [String],
    /// What the page is about, where it is about one product.
    pub product: &'a str,
    pub skill: &'a str,
    /// The recipes already stated for it, with their keys.
    pub stated: &'a [eqldb_core::store::StatedRecipe],
    /// What the blank form opens on: a refused save coming back, or the
    /// combines a log saw, or nothing.
    pub fresh: Option<&'a eqldb_core::store::StatedRecipe>,
    /// The key the refused save had opened on, so it still replaces.
    pub fresh_key: &'a str,
    pub refused: &'a str,
    pub unmatched: &'a [String],
    /// The list URL to return to, filters and all.
    pub back: &'a str,
}

pub fn recipe_edit(e: &RecipeEdit) -> Markup {
    let title = if e.product.is_empty() {
        "Add a recipe".to_string()
    } else if e.skill.is_empty() {
        e.product.to_string()
    } else {
        format!("{} ({})", e.product, e.skill)
    };
    html! {
        h1 { (title) }
        p.sub { a href=(e.back) { "← Back to the list" } }
        (stated_note(e.store, "recipe"))
        datalist #item-names { @for n in e.item_names { option value=(n); } }
        datalist #container-names { @for n in e.containers { option value=(n); } }
        @if !e.refused.is_empty() {
            p.sub style="color:var(--gold)" { (e.refused) }
        }
        @if !e.unmatched.is_empty() {
            p.sub style="color:var(--gold)" {
                @if e.unmatched.len() == 1 { "No item on file is called " }
                @else { "No item on file is called any of these: " }
                @for (i, n) in e.unmatched.iter().enumerate() {
                    @if i > 0 { ", " }
                    strong { (n) }
                }
                ". Either the spelling is off, or it is something nobody has met
                 yet. Nothing has been written; press "
                strong { "Save anyway" } " to file it as typed."
            }
        }
        // A refused save comes back first, filled in, where it was typed.
        @if let Some(r) = e.fresh.filter(|_| !e.refused.is_empty() || !e.unmatched.is_empty()) {
            (recipe_form(e.csrf, Some(r), e.fresh_key, e.skills, e.unmatched, e.back))
        } @else {
            @for (n, r) in e.stated.iter().enumerate() {
                @if e.stated.len() > 1 { h2 { "Recipe " (n + 1) " of " (e.stated.len()) } }
                (recipe_form(e.csrf, Some(r), &r.key(), e.skills, &[], e.back))
            }
            @if !e.stated.is_empty() {
                h2 { "Add another recipe for this product" }
                p.sub {
                    span.unknown {
                        "What goes in is part of which recipe this is, so a
                         different ingredient list is a second recipe, not a
                         correction to the first."
                    }
                }
            } @else if e.fresh.is_some() {
                p.sub {
                    span.unknown {
                        "Nothing is stated for this one yet. The components
                         below are what the combines showed: a floor, not the
                         recipe, because a log sees what came out of a depot."
                    }
                }
            }
            @let blank = eqldb_core::store::StatedRecipe {
                product: e.product.to_string(),
                skill: e.skill.to_string(),
                ..Default::default()
            };
            (recipe_form(e.csrf, Some(e.fresh.unwrap_or(&blank)), "", e.skills, &[], e.back))
        }
    }
}

/// The recipe review worklist: one light row per recipe, filterable.
///
/// Held back first, because the page's job is the queue rather than the
/// archive. No forms but the marks: editing opens its own page, which is
/// what took this page from 0.84 MB to a list (EQLDB-182).
pub fn recipe_review(
    csrf: &Csrf,
    rows: &[eqldb_core::store::RecipeMarks],
    skills: &[&str],
    filter: &RecipeFilter,
) -> Markup {
    let waiting = rows.iter().filter(|m| !m.released()).count();
    let shown: Vec<_> = rows
        .iter()
        .filter(|m| !m.released())
        .chain(rows.iter().filter(|m| m.released()))
        .filter(|m| filter.keeps(m))
        .collect();
    let back = filter.url();
    html! {
        h1 { "Recipe review" }
        p.sub {
            (fmt::count(waiting as u64)) " of " (fmt::count(rows.len() as u64))
            " held back. A recipe reaches the site when both marks are on: "
            strong { "Publish" } " says it is worth showing, "
            strong { "Verify" } " says its ingredient list is the recipe. A
             combine in a log is enough to collect a recipe and not to publish
             one: the log saw what came out of a depot, not what the recipe takes."
        }
        form.filters method="get" action="/admin/recipes" {
            label {
                "Skill "
                select name="skill" {
                    option value="" { "Any skill" }
                    @for s in skills {
                        option value=(s) selected[filter.skill.eq_ignore_ascii_case(s)] { (s) }
                    }
                }
            }
            label {
                "State "
                select name="state" {
                    @for (v, l) in RecipeFilter::STATES {
                        option value=(v) selected[filter.state == v] { (l) }
                    }
                }
            }
            label {
                "Product "
                input type="search" name="q" value=(filter.q) placeholder="name contains";
            }
            button type="submit" { "Filter" }
            " "
            a.tag href=(format!("/admin/recipe-builder?back={}", enc(&back))) { "Add a recipe" }
        }
        p.sub { (fmt::count(shown.len() as u64)) " shown" }

        @if shown.is_empty() {
            (empty(if rows.is_empty() { "No recipes on file." }
                   else { "No recipe matches those filters." }))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Product" } th { "Skill" } th { "Known from" }
                        th { "State" } th { "Marks" } th { "" }
                    } }
                    tbody {
                        @for m in &shown {
                            tr id=(recipe_anchor(&m.product, &m.skill)) {
                                td { (item_link(&m.product)) }
                                td { (m.skill) }
                                td {
                                    @if m.stated { span.tag { "stated" } }
                                    @if m.stated && m.combines > 0 { " " }
                                    @if m.combines > 0 {
                                        span.unknown {
                                            (fmt::count(m.combines)) " combine"
                                            @if m.combines != 1 { "s" }
                                        }
                                    }
                                    @if !m.stated && m.combines == 0 {
                                        span.unknown { "—" }
                                    }
                                }
                                td {
                                    @if m.released() {
                                        span.tag style="border-color:var(--gold);color:var(--gold)" {
                                            "on the site"
                                        }
                                    } @else {
                                        span.unknown { "held back" }
                                    }
                                    @if m.draft { " " span.tag { "draft" } }
                                }
                                td {
                                    .rows {
                                        (recipe_mark_button(csrf, m, &back, "publish", "unpublish",
                                                            m.published, "Publish", "Hold back"))
                                        (recipe_mark_button(csrf, m, &back, "verify", "unverify",
                                                            m.verified, "Verify", "Un-verify"))
                                        (recipe_mark_button(csrf, m, &back, "draft", "undraft",
                                                            m.draft, "Mark draft", "Not a draft"))
                                    }
                                }
                                td {
                                    a.tag href=(format!(
                                        "/admin/recipe-builder?product={}&skill={}&back={}",
                                        enc(&m.product), enc(&m.skill), enc(&back))) {
                                        @if m.stated { "Edit" } @else { "State it" }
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

/// One mark's button, which is a whole form: a POST, so a reload cannot
/// repeat the write and a crawler cannot set marks by following links.
// One button's worth of a form; a struct would only rename the arguments.
#[allow(clippy::too_many_arguments)]
pub(crate) fn recipe_mark_button(
    csrf: &Csrf,
    m: &eqldb_core::store::RecipeMarks,
    // The list URL, filters and all, to come back to.
    back: &str,
    on: &str,
    off: &str,
    is_on: bool,
    label_on: &str,
    label_off: &str,
) -> Markup {
    html! {
        form method="post" action="/admin/recipes" style="display:inline" {
            (csrf.field())
            input type="hidden" name="product" value=(m.product);
            input type="hidden" name="skill" value=(m.skill);
            input type="hidden" name="back" value=(back);
            input type="hidden" name="action" value=(if is_on { off } else { on });
            button { @if is_on { (label_off) } @else { (label_on) } }
        }
    }
}
