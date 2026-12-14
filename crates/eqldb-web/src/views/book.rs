//! A book's section of its item page, the editor's forms on it, and the
//! `/books` index. Moved out of `item.rs` when the book editor (EQLDB-249)
//! grew it.

use super::*;
use eqldb_core::store::{BookPageView, BookRecipeEdit, BookTags};

/// What an editor looking at a book needs that a reader does not.
pub(crate) struct BookEdit<'a> {
    pub(crate) csrf: &'a Csrf<'a>,
    /// The item's name, which is the book's.
    pub(crate) item: &'a str,
    /// The recipes an editor has attributed to the book, each with a remove
    /// button. Not the merged list the page prints: only these can be
    /// taken back here.
    pub(crate) recipes: &'a [BookRecipeEdit],
}

/// What the book says, page by page.
///
/// # Why the client's line breaks are kept
///
/// The pages are drawn in a fixed-width panel and the client wrapped them to
/// it. Those breaks are where the breaks are; re-flowing to this page's width
/// would be guessing at a width the book does not have, and the wrapping is
/// occasionally load-bearing -- a recipe book's ingredient lines are one
/// short line each and read as a list only because they were broken that way.
/// So the text goes in a `pre`, and that block scrolls rather than the body.
///
/// # Why two transcriptions of one page are both shown
///
/// `book_pages` is contributor-keyed, so a page two people photographed is
/// two rows where they disagree and one where they do not. Both are printed,
/// attributed, because a page of prose is exactly where one wrong glyph hides
/// and folding them would be picking a winner silently. Where only one person
/// has read a page -- which is nearly always -- there is nothing to tell
/// apart, and the name is left off rather than printed as furniture.
///
/// # The editor's forms
///
/// `edit` is `Some` where an editor is looking. Each numbered page then
/// carries a form that replaces what is served for it, and one more adds a
/// page nobody photographed; the book gets a tags form and a recipe
/// attribution form. An unnumbered page has no form: it has nothing but its
/// text to be addressed by, and the text is what would change.
pub(crate) fn book_pages_block(
    pages: &[BookPageView],
    tags: Option<&BookTags>,
    edit: Option<&BookEdit>,
) -> Markup {
    if pages.is_empty() {
        return html! {};
    }
    // Two rows carrying the same number are two readings of one page, and the
    // heading names the reader only for those.
    let contested: std::collections::BTreeSet<i64> = pages
        .iter()
        .filter(|a| pages.iter().filter(|b| b.page == a.page).count() > 1)
        .map(|p| p.page)
        .collect();
    html! {
        h2 id="book" { "What it says" }
        @if let Some(t) = tags {
            @let said = tag_line(t);
            @if !said.is_empty() { p.sub.booktags { (said.join(" · ")) } }
        }
        p.sub {
            "Transcribed from a photograph of the book, wrapped the way the
             client wrapped it."
        }
        @if let Some(e) = edit {
            (book_tags_form(e, tags))
            (book_recipe_form(e))
        }
        @for pg in pages {
            .bookpage id=[(pg.page > 0).then(|| format!("page-{}", pg.page))] {
                h3 {
                    (pg.label())
                    @if contested.contains(&pg.page) && !pg.contributor.is_empty() {
                        " " span.unknown { "as read by " (pg.contributor) }
                    }
                    @if pg.uncertain {
                        " " span.unknown { "reading uncertain" }
                    }
                    @if pg.untranslated {
                        " " span.unknown { "untranslated" }
                    }
                }
                pre.booktext { (pg.text) }
                @if let (Some(e), true) = (edit, pg.page > 0) {
                    (book_page_form(e, Some(pg)))
                }
            }
        }
        @if let Some(e) = edit {
            (book_page_form(e, None))
        }
    }
}

/// The tags as words, in a fixed order, leaving out what nobody said.
fn tag_line(t: &BookTags) -> Vec<String> {
    let mut out = Vec::new();
    if !t.kind.is_empty() {
        out.push(eqldb_core::store::book_kind_label(&t.kind).to_string());
    }
    for f in [&t.tradeskill, &t.expansion] {
        if !f.is_empty() {
            out.push(f.clone());
        }
    }
    match t.obtainable.as_str() {
        "yes" => out.push("Obtainable".into()),
        "no" => out.push("Not obtainable".into()),
        _ => {}
    }
    out
}

/// One correction form: to the page given, or to a new page where `None`.
///
/// "Put the transcription back" is offered only on a page an editor already
/// corrected, which is the overlay contributor's row.
fn book_page_form(e: &BookEdit, pg: Option<&BookPageView>) -> Markup {
    let corrected = pg.is_some_and(|p| p.contributor == eqldb_core::store::OVERLAY_CONTRIBUTOR);
    html! {
        details.bookedit {
            summary { @if pg.is_some() { "Correct this page" } @else { "Add a page" } }
            form method="post" action=(format!("{}/book-page", item_url(e.item))) {
                (e.csrf.field())
                @match pg {
                    Some(p) => { input type="hidden" name="page" value=(p.page); }
                    None => {
                        label { "Page " input type="number" name="page" min="1" required; }
                    }
                }
                textarea name="text" rows="12" style="width:100%" {
                    @if let Some(p) = pg { (p.text) }
                }
                label {
                    input type="checkbox" name="uncertain" value="1"
                        checked[pg.is_some_and(|p| p.uncertain)];
                    " I could not settle this reading"
                }
                " "
                label {
                    input type="checkbox" name="untranslated" value="1"
                        checked[pg.is_some_and(|p| p.untranslated)];
                    " Untranslated: in a language the reader could not read"
                }
                " "
                button type="submit" { "Save" }
                @if corrected {
                    " "
                    button type="submit" name="revert" value="1" formnovalidate {
                        "Put the transcription back"
                    }
                }
            }
        }
    }
}

/// What kind of book this is. Saving it with every field empty takes the
/// tags down.
fn book_tags_form(e: &BookEdit, tags: Option<&BookTags>) -> Markup {
    let t = tags.cloned().unwrap_or_default();
    html! {
        details.bookedit {
            summary { "Tag this book" }
            form method="post" action=(format!("{}/book-tags", item_url(e.item))) {
                (e.csrf.field())
                label { "Kind "
                    select name="kind" {
                        option value="" selected[t.kind.is_empty()] { "—" }
                        @for (k, label) in eqldb_core::store::BOOK_KINDS {
                            option value=(k) selected[t.kind == k] { (label) }
                        }
                    }
                }
                " "
                label { "Tradeskill " input type="text" name="tradeskill" value=(t.tradeskill); }
                " "
                label { "Expansion " input type="text" name="expansion" value=(t.expansion); }
                " "
                label { "Obtainable "
                    select name="obtainable" {
                        option value="" selected[t.obtainable.is_empty()] { "not known" }
                        option value="yes" selected[t.obtainable == "yes"] { "yes" }
                        option value="no" selected[t.obtainable == "no"] { "no" }
                    }
                }
                " "
                button type="submit" { "Save" }
            }
        }
    }
}

/// Say which recipes this book teaches, and take an attribution back.
fn book_recipe_form(e: &BookEdit) -> Markup {
    let action = format!("{}/book-recipe", item_url(e.item));
    html! {
        details.bookedit {
            summary { "Recipes this book teaches" }
            @if !e.recipes.is_empty() {
                ul.plain {
                    @for r in e.recipes {
                        li {
                            form method="post" action=(action) style="display:inline" {
                                (e.csrf.field())
                                input type="hidden" name="product" value=(r.product);
                                (r.product)
                                @if r.page > 0 { span.unknown { ", page " (r.page) } }
                                " "
                                button type="submit" name="remove" value="1" { "Remove" }
                            }
                        }
                    }
                }
            }
            form method="post" action=(action) {
                (e.csrf.field())
                label { "Makes " input type="text" name="product" required; }
                " "
                label { "Skill " input type="text" name="skill"; }
                " "
                label { "Page " input type="number" name="page" min="1"; }
                " "
                button type="submit" { "Add" }
            }
        }
    }
}

/// The books that teach a recipe, for the recipe's page.
pub fn taught_by(cites: &[eqldb_core::store::BookCitation]) -> Markup {
    if cites.is_empty() {
        return html! {};
    }
    html! {
        p.sub {
            "Taught by "
            @for (i, c) in cites.iter().enumerate() {
                @if i > 0 { ", " }
                (item_link_known(&c.title))
                @if c.page > 0 { ", page " (c.page) }
            }
        }
    }
}

/// Pages whose text holds what was searched for, for the search page.
///
/// Each links to the page itself (`#page-N`) where it has a number, and to
/// the book where it does not; the words around the match are shown with
/// the match marked, because "page 4 of a cookbook" alone does not say why
/// it came up.
pub fn pages_found(pages: &[eqldb_core::store::PageHit]) -> Markup {
    if pages.is_empty() {
        return html! {};
    }
    html! {
        h2 { "In books" }
        p.sub { (pages.len()) " page" @if pages.len() != 1 { "s" } " mention it" }
        ul.pagehits {
            @for p in pages {
                @let href = if p.page > 0 {
                    format!("{}#page-{}", item_url(&p.title), p.page)
                } else {
                    format!("{}#book", item_url(&p.title))
                };
                li {
                    a href=(href) {
                        (p.title)
                        @if p.page > 0 { ", page " (p.page) }
                    }
                    br;
                    span.sub { (p.before) mark { (p.matched) } (p.after) }
                }
            }
        }
    }
}

/// Every book with a page transcribed, and how far along it is.
///
/// The interesting column is the page count and it is deliberately not
/// dressed up as progress: nothing on file says how many pages a book has, so
/// "3 pages" means three have been read and not that the book is three pages
/// long. A bar would be a claim about a denominator nobody has, which is why
/// the header says "Pages on file" rather than "Pages".
pub fn books(rows: &[eqldb_core::store::BookRow]) -> Markup {
    let tagged = rows
        .iter()
        .any(|b| !b.kind.is_empty() || !b.tradeskill.is_empty());
    html! {
        h1 { "Books" }
        p.sub {
            (fmt::count(rows.len() as u64))
            @if rows.len() == 1 { " book" } @else { " books" }
            " · "
            (fmt::count(rows.iter().map(|b| b.pages as u64).sum::<u64>()))
            " pages transcribed"
        }
        p.sub {
            "What a book says, read off a photograph of its own window. The
             pages are on the item's page, beside its tooltip — a book is an
             item, and this is the index into the ones that have been read."
        }
        @if rows.is_empty() {
            p.sub { "Nobody has transcribed a page yet." }
        } @else {
            table {
                thead { tr {
                    th { "Book" }
                    @if tagged { th { "Kind" } }
                    th.num { "Pages on file" }
                    th.num { "Read by" }
                } }
                tbody {
                    @for b in rows {
                        tr {
                            td { a href=(format!("/item/{}", b.slug)) { (b.title) } }
                            @if tagged {
                                td {
                                    (eqldb_core::store::book_kind_label(&b.kind))
                                    @if !b.kind.is_empty() && !b.tradeskill.is_empty() { " · " }
                                    (b.tradeskill)
                                }
                            }
                            td.num { (b.pages) }
                            td.num { (b.contributors) }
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

    /// A search hit links to its page, or to the book for an unnumbered
    /// one, and marks the match.
    #[test]
    fn a_page_hit_links_to_its_page_and_marks_the_match() {
        use eqldb_core::store::PageHit;
        let hit = |page| PageHit {
            title: "Mixxy's Delicacies Vol 1".into(),
            page,
            before: "a <b> ".into(),
            matched: "Wolf Steaks".into(),
            after: ", salt".into(),
        };
        let html = pages_found(&[hit(4), hit(0)]).into_string();
        assert!(html.contains("#page-4\""), "{html}");
        assert!(html.contains("#book\""), "{html}");
        assert!(html.contains(", page 4<"), "{html}");
        assert!(html.contains("<mark>Wolf Steaks</mark>"), "{html}");
        assert!(
            html.contains("a &lt;b&gt; "),
            "page text is escaped: {html}"
        );
        assert!(html.contains("2 pages mention it"), "{html}");
        assert_eq!(pages_found(&[]).into_string(), "");
    }

    fn page(n: i64, text: &str, who: &str, uncertain: bool) -> BookPageView {
        BookPageView {
            page: n,
            text: text.into(),
            contributor: who.into(),
            evidence: String::new(),
            uncertain,
            untranslated: false,
        }
    }

    fn edit<'a>(csrf: &'a Csrf<'a>, recipes: &'a [BookRecipeEdit]) -> BookEdit<'a> {
        BookEdit {
            csrf,
            item: "Mixxy's Recipes",
            recipes,
        }
    }

    /// Tags show to every reader, in words, leaving out what nobody said.
    #[test]
    fn a_books_tags_read_as_words_to_everybody() {
        let t = BookTags {
            book: "Mixxy's Recipes".into(),
            kind: "recipe".into(),
            tradeskill: "Baking".into(),
            expansion: String::new(),
            obtainable: "no".into(),
        };
        let html =
            book_pages_block(&[page(1, "Rat Ears", "t", false)], Some(&t), None).into_string();
        assert!(
            html.contains("Recipe book · Baking · Not obtainable"),
            "{html}"
        );
        assert!(!html.contains("Tag this book"), "a reader got the form");
    }

    /// A page an editor could not settle says so, to every reader, and the
    /// box is ticked when the editor opens it again.
    #[test]
    fn an_uncertain_page_says_so_and_the_form_remembers() {
        let pages = [
            page(1, "Srettib", eqldb_core::store::OVERLAY_CONTRIBUTOR, true),
            page(2, "Settled.", "t", false),
        ];
        let reader = book_pages_block(&pages, None, None).into_string();
        assert_eq!(reader.matches("reading uncertain").count(), 1);

        let csrf = Csrf(Some("tok"));
        let html = book_pages_block(&pages, None, Some(&edit(&csrf, &[]))).into_string();
        assert_eq!(
            html.matches(r#"name="uncertain" value="1" checked"#)
                .count(),
            1,
            "{html}"
        );
    }

    /// An untranslated page says so to every reader, keeps its text, and the
    /// editor's box is ticked when the form opens again (EQLDB-183).
    #[test]
    fn an_untranslated_page_says_so_and_the_form_remembers() {
        let mut odd = page(
            1,
            "Ghalr vok tessh",
            eqldb_core::store::OVERLAY_CONTRIBUTOR,
            false,
        );
        odd.untranslated = true;
        let pages = [odd, page(2, "Settled.", "t", false)];
        let reader = book_pages_block(&pages, None, None).into_string();
        assert_eq!(reader.matches(">untranslated<").count(), 1, "{reader}");
        assert!(reader.contains("Ghalr vok tessh"));
        let csrf = Csrf(Some("tok"));
        let html = book_pages_block(&pages, None, Some(&edit(&csrf, &[]))).into_string();
        assert_eq!(
            html.matches(r#"name="untranslated" value="1" checked"#)
                .count(),
            1,
            "{html}"
        );
    }

    /// An editor gets the tags and attribution forms, each attribution with
    /// its remove button, and the forms post where the routes are.
    #[test]
    fn an_editor_can_tag_a_book_and_attribute_and_remove_recipes() {
        let csrf = Csrf(Some("tok"));
        let recipes = [BookRecipeEdit {
            book: "Mixxy's Recipes".into(),
            product: "Rat Ear Pie".into(),
            skill: "Baking".into(),
            page: 3,
        }];
        let html = book_pages_block(
            &[page(1, "Rat Ears", "t", false)],
            None,
            Some(&edit(&csrf, &recipes)),
        )
        .into_string();
        let url = item_url("Mixxy's Recipes");
        assert!(html.contains(&format!(r#"action="{url}/book-tags""#)));
        assert!(html.contains(&format!(r#"action="{url}/book-recipe""#)));
        assert_eq!(html.matches(r#"name="remove""#).count(), 1);
        assert!(html.contains(r#"name="product" value="Rat Ear Pie""#));
    }

    /// A recipe page names the books that teach it, and nothing where none
    /// does.
    #[test]
    fn a_recipe_cites_the_books_that_teach_it() {
        assert!(taught_by(&[]).into_string().is_empty());
        let html = taught_by(&[eqldb_core::store::BookCitation {
            title: "Mixxy's Recipes".into(),
            page: 3,
        }])
        .into_string();
        assert!(html.contains("Taught by"));
        assert!(html.contains("href=\"/item/"), "{html}");
        assert!(html.contains(", page 3"));
    }

    /// And the recipe page actually carries the citation.
    #[test]
    fn the_recipe_page_prints_its_citation() {
        let r = eqldb_core::store::RecipeView {
            id: "r1".into(),
            product: "Rat Ear Pie".into(),
            skill: "Baking".into(),
            yields: None,
            trivial: None,
            containers: Vec::new(),
            notes: Vec::new(),
            components: Vec::new(),
            has_components: false,
            contributors: 1,
        };
        let cites = [eqldb_core::store::BookCitation {
            title: "Mixxy's Recipes".into(),
            page: 3,
        }];
        assert!(super::super::recipe(&r, &cites)
            .into_string()
            .contains("Taught by"));
    }

    /// The kind column appears once something is tagged, and not before.
    #[test]
    fn the_book_list_shows_kind_only_once_something_is_tagged() {
        let row = |kind: &str| eqldb_core::store::BookRow {
            title: "Guide to Blacksmithing".into(),
            slug: "guide_to_blacksmithing".into(),
            pages: 3,
            contributors: 1,
            kind: kind.into(),
            tradeskill: String::new(),
        };
        assert!(!books(&[row("")]).into_string().contains("<th>Kind</th>"));
        let html = books(&[row("guide")]).into_string();
        assert!(html.contains("<th>Kind</th>"));
        assert!(html.contains("Guide"));
    }
}
