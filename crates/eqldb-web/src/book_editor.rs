//! The book editor (EQLDB-249): correct a page, tag a book, and say which
//! recipes it teaches. Every form is on the book's item page, for an editor
//! only, and every save goes through `site.content` and is laid into `game`
//! as the overlay contributor's rows -- so a publish puts it back, and a
//! workstation bundle cannot undo it.

use super::*;

type Lay = fn(&Store, &serde_json::Value) -> Result<()>;

/// Write one book statement live, or take it down.
///
/// Eight arguments, each a separate thing the save needs; a struct holding
/// them would be this signature under another name.
///
/// Down in `site` first when lifting, so a failure between the two leaves
/// the statement recorded as withdrawn and the next promote agreeing.
#[allow(clippy::too_many_arguments)]
fn state_or_lift(
    app: &App,
    viewer: &Viewer,
    kind: &str,
    key: &str,
    payload: &serde_json::Value,
    lift: bool,
    promote: Lay,
    demote: Lay,
) -> Result<()> {
    if lift {
        if app.site.is_some() {
            if let Some(c) = app.site(|s| s.live(kind, key))? {
                app.site(|s| s.unpublish(&c.id, viewer.who()))?;
            }
        }
        return app.with(|s| demote(s, payload));
    }
    if app.site.is_none() {
        return app.with(|s| promote(s, payload));
    }
    let down = save_stated(app, kind, key, payload, "", viewer.who())?;
    app.with(|s| {
        for old in &down {
            demote(s, &old.payload)?;
        }
        promote(s, payload)
    })
}

/// The gate every book form passes, and the item it is about.
///
/// `Err` is the response to send: 404 to anybody but an editor, the stale
/// page for a bad token, 404 for an item that does not exist.
#[allow(clippy::result_large_err)]
fn book_item(app: &App, viewer: &Viewer, slug: String, csrf: &str) -> Result<String, Response> {
    if !viewer.editor() {
        return Err((StatusCode::NOT_FOUND, "no such path").into_response());
    }
    if !viewer.csrf_ok(Some(csrf)) {
        return Err(stale());
    }
    let name = views::from_slug("item", &slug).unwrap_or(slug);
    match app.with(|s| s.item(&name, None)) {
        Ok(Some(_)) => Ok(name),
        Ok(None) => {
            Err((StatusCode::NOT_FOUND, format!("no item called {name:?}")).into_response())
        }
        Err(e) => Err(AppError(e).into_response()),
    }
}

fn refuse(why: &'static str) -> Response {
    (StatusCode::BAD_REQUEST, why).into_response()
}

fn done(r: Result<()>, to: String) -> Response {
    match r {
        Ok(()) => Redirect::to(&to).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// A correction to one numbered page of a book, from the item page.
#[derive(Deserialize, Default)]
pub(crate) struct BookPageForm {
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) page: String,
    #[serde(default)]
    pub(crate) text: String,
    /// The "I could not settle this reading" box.
    #[serde(default)]
    pub(crate) uncertain: Option<String>,
    /// The "Untranslated" box (EQLDB-183).
    #[serde(default)]
    pub(crate) untranslated: Option<String>,
    /// Set by the "Put the transcription back" button: lift the correction
    /// rather than write one.
    #[serde(default)]
    pub(crate) revert: Option<String>,
}

/// Write, or lift, an editor's correction to one page of a book.
///
/// Laid as the overlay contributor's row for that page, which the item page
/// serves in place of every transcription of it. Lifting it brings them
/// back; nobody's reading is deleted either way.
pub(crate) async fn book_page(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    axum::extract::Form(form): axum::extract::Form<BookPageForm>,
) -> Response {
    let name = match book_item(&app, &viewer, name, &form.csrf) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let Some(page) = form.page.trim().parse::<i64>().ok().filter(|p| *p > 0) else {
        return refuse("a correction is to a numbered page; give the number the book prints");
    };
    let edit = eqldb_core::store::BookPageEdit {
        book: name.clone(),
        page,
        text: form.text.trim().to_string(),
        uncertain: form.uncertain.is_some(),
        untranslated: form.untranslated.is_some(),
    };
    let lift = form.revert.is_some();
    if !lift && edit.text.is_empty() {
        return refuse(
            "a page with no text is not a page; to put the transcription back, use that button",
        );
    }
    let payload = match serde_json::to_value(&edit) {
        Ok(v) => v,
        Err(e) => return AppError(e.into()).into_response(),
    };
    done(
        state_or_lift(
            &app,
            &viewer,
            eqldb_core::site::content::BOOK_PAGE,
            &edit.content_key(),
            &payload,
            lift,
            Store::promote_book_page,
            Store::demote_book_page,
        ),
        format!("{}#page-{page}", views::item_url(&name)),
    )
}

/// What an editor says a book is.
#[derive(Deserialize, Default)]
pub(crate) struct BookTagsForm {
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) tradeskill: String,
    #[serde(default)]
    pub(crate) expansion: String,
    #[serde(default)]
    pub(crate) obtainable: String,
}

/// The tags a form states, refused whole if any field could not be laid.
///
/// Before anything is saved (EQLDB-271): a statement saved first and refused
/// by the promote afterwards had already lifted the book's old tags.
pub(crate) fn tags_from_form(
    name: &str,
    form: &BookTagsForm,
) -> Result<eqldb_core::store::BookTags, String> {
    let tags = eqldb_core::store::BookTags {
        book: name.to_string(),
        kind: form.kind.trim().to_string(),
        tradeskill: form.tradeskill.trim().to_string(),
        expansion: form.expansion.trim().to_string(),
        obtainable: form.obtainable.trim().to_string(),
    };
    tags.validate().map_err(|e| e.to_string())?;
    Ok(tags)
}

/// Tag a book. Saving every field empty takes the tags down.
pub(crate) async fn book_tags(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    axum::extract::Form(form): axum::extract::Form<BookTagsForm>,
) -> Response {
    let name = match book_item(&app, &viewer, name, &form.csrf) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let tags = match tags_from_form(&name, &form) {
        Ok(t) => t,
        Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
    };
    let payload = match serde_json::to_value(&tags) {
        Ok(v) => v,
        Err(e) => return AppError(e.into()).into_response(),
    };
    done(
        state_or_lift(
            &app,
            &viewer,
            eqldb_core::site::content::BOOK,
            &tags.content_key(),
            &payload,
            tags.is_empty(),
            Store::promote_book_tags,
            Store::demote_book_tags,
        ),
        format!("{}#book", views::item_url(&name)),
    )
}

/// A recipe an editor says a book teaches.
#[derive(Deserialize, Default)]
pub(crate) struct BookRecipeForm {
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) product: String,
    #[serde(default)]
    pub(crate) skill: String,
    #[serde(default)]
    pub(crate) page: String,
    /// Set by the remove button beside an attribution.
    #[serde(default)]
    pub(crate) remove: Option<String>,
}

/// Attribute a recipe to a book, or take an attribution back.
pub(crate) async fn book_recipe(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    axum::extract::Form(form): axum::extract::Form<BookRecipeForm>,
) -> Response {
    let name = match book_item(&app, &viewer, name, &form.csrf) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let product = form.product.trim();
    if product.is_empty() {
        return refuse("an attribution names what the recipe makes");
    }
    let page = match form.page.trim() {
        "" => 0,
        p => match p.parse::<i64>() {
            Ok(n) if n >= 0 => n,
            _ => return refuse("a page is a number the book prints, or left blank"),
        },
    };
    let edit = eqldb_core::store::BookRecipeEdit {
        book: name.clone(),
        product: product.to_string(),
        skill: form.skill.trim().to_string(),
        page,
    };
    let payload = match serde_json::to_value(&edit) {
        Ok(v) => v,
        Err(e) => return AppError(e.into()).into_response(),
    };
    done(
        state_or_lift(
            &app,
            &viewer,
            eqldb_core::site::content::BOOK_RECIPE,
            &edit.content_key(),
            &payload,
            form.remove.is_some(),
            Store::promote_book_recipe,
            Store::demote_book_recipe,
        ),
        format!("{}#book", views::item_url(&name)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(kind: &str, obtainable: &str) -> BookTagsForm {
        BookTagsForm {
            kind: kind.into(),
            obtainable: obtainable.into(),
            ..Default::default()
        }
    }

    /// EQLDB-271: a value the promote would refuse is refused by the form,
    /// which runs before the statement is saved or the old tags lifted.
    #[test]
    fn a_tag_the_promote_would_refuse_is_refused_before_anything_is_saved() {
        for ok in ["", "yes", "no", " yes "] {
            assert!(
                tags_from_form("Probe Book", &form("lore", ok)).is_ok(),
                "{ok:?}"
            );
        }
        let why = tags_from_form("Probe Book", &form("lore", "maybe")).unwrap_err();
        assert!(why.contains("maybe"), "{why}");
        assert!(tags_from_form("Probe Book", &form("cookbook", "yes")).is_err());
        assert!(tags_from_form("", &form("lore", "yes")).is_err());
    }
}
