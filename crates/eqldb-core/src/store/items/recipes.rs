//! Recipes stated by an editor, and the recipes a book teaches.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// A recipe somebody is stating, on its way into `assets/recipes.json`.
///
/// The builder writes the **asset**, not the database. `recipes` is a table a
/// bundle owns and is emptied per contributor on every ingest, so a recipe
/// typed into the database would survive until the next refresh and no
/// longer. The asset is where a stated recipe actually lives -- the export
/// reads it through `--game-recipes` -- and it is the file whose own note
/// says these are "stated by hammackj from playing".
///
/// So the round trip is: state it here, it lands in the asset, and the next
/// export carries it in. The row is written to the database too, but only so
/// the page shows it immediately; the next ingest rewrites that row from the
/// asset and they agree because they came from the same submission.
///
/// Every field defaults, because the asset is hand-written and four of its
/// 163 recipes carry no `trivial` and one carries no `components` at all.
/// Without the defaults those parse as errors and the reader that drops
/// errors drops the recipes -- which is how a list can be short by four and
/// say nothing about it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatedRecipe {
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub skill: String,
    #[serde(default)]
    pub trivial: Option<u32>,
    #[serde(default)]
    pub components: Vec<StatedComponent>,

    // Everything below is carried, not edited. The form has no field for any
    // of it, and until these existed the builder threw all four away: it
    // rebuilds the entry from this struct, so opening a recipe and pressing
    // save stripped its container, its citation and its notes out of the
    // file the export reads. 153 of the 163 recipes in the asset name a
    // container and 157 name a source.
    //
    // `containers` is the one that also changes identity. `recipe_id` hashes
    // it, so a recipe that lost its Medicine Bag hashed to a different id
    // from the one the bundle carried and became a second recipe rather than
    // the same one -- which is how 163 promoted recipes met 164 imported
    // ones and the site counted 318.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub containers: Vec<String>,
    #[serde(rename = "yield", default, skip_serializing_if = "Option::is_none")]
    pub yields: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatedComponent {
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub qty: u32,
}

impl StatedRecipe {
    /// What makes this recipe *this* recipe.
    ///
    /// Product and skill are not enough, and the asset proves it: three
    /// entries agree on `Small Brick of High Quality Ore` / `Blacksmithing`
    /// and differ only in what goes in -- one forges a large brick down, two
    /// salvage a sword. Keyed on the pair, stating any of them would replace
    /// the first of the three, and an import keyed on the pair would carry
    /// one of them and skip two while reporting a success.
    ///
    /// So the components are part of the identity. Sorted, because the same
    /// recipe typed with the water flask first is the same recipe, and a key
    /// that disagreed there would make a correction into a second recipe.
    pub fn key(&self) -> String {
        let mut parts = self
            .components
            .iter()
            .filter(|c| !c.item.trim().is_empty())
            .map(|c| format!("{} x{}", c.item.trim().to_lowercase(), c.qty.max(1)))
            .collect::<Vec<_>>();
        parts.sort();
        format!(
            "{} | {} | {}",
            self.product.trim(),
            self.skill.trim(),
            parts.join(", ")
        )
    }

    /// Keep the containers a live statement of this recipe already names
    /// (EQLDB-272).
    ///
    /// Containers are not part of [`Self::key`], deliberately: they are the
    /// places a combine works, alternatives on one recipe, and the asset holds
    /// them as one list. So a blank form stating the same product, skill and
    /// components with another container is stating the same recipe -- and
    /// it used to replace it, taking the first container away. It now adds
    /// to the list. Compared without case, and the list on file keeps its
    /// order, so retyping a container in other case or order adds nothing.
    ///
    /// Only for a statement with no `was`. An editor who opened the recipe
    /// and changed its containers meant to change them.
    pub fn keep_containers_of(&mut self, base: &serde_json::Value) {
        let mut all: Vec<String> = base
            .get("containers")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str())
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        for c in &self.containers {
            let c = c.trim();
            if !c.is_empty() && !all.iter().any(|a| a.eq_ignore_ascii_case(c)) {
                all.push(c.to_string());
            }
        }
        self.containers = all;
    }

    /// The same entry, written over the one it replaces.
    ///
    /// What a *save* produces, as against what a fresh statement produces.
    /// The form knows six things about a recipe -- product, skill, trivial,
    /// yield and the components -- and the entry has more than six fields.
    /// Rebuilding from the form alone therefore deletes whatever the form
    /// cannot see, which is how pressing save on any of the 153 recipes that
    /// name a container removed the container, the citation and the notes.
    ///
    /// So the previous entry is the base and the form is written over it: a
    /// field the form edits takes the form's value, and a field it does not
    /// know about is left exactly as it was. `trivial` is the one that can
    /// also be *cleared*, so an empty box removes it rather than leaving the
    /// old number standing.
    pub fn entry_over(&self, base: Option<&serde_json::Value>) -> serde_json::Value {
        let mut m = match base.and_then(|b| b.as_object()) {
            Some(o) => o.clone(),
            None => serde_json::Map::new(),
        };
        let mine = self.entry();
        for (k, v) in mine.as_object().into_iter().flatten() {
            m.insert(k.clone(), v.clone());
        }
        if self.trivial.is_none() {
            m.remove("trivial");
        }
        serde_json::Value::Object(m)
    }

    /// The same entry, written over the one it replaces, by a form that has
    /// a box for every field.
    ///
    /// [`Self::entry_over`] keeps whatever the form could not see, which was
    /// right while the form had no box for yield, containers, the citation or
    /// the notes. The edit page has all four now (EQLDB-182), and for a field
    /// the form *does* show, an empty box is somebody clearing it: keeping
    /// the old value would make a container impossible to remove. Fields no
    /// form has ever shown -- anything else in the base -- are still kept.
    pub fn entry_edited_over(&self, base: Option<&serde_json::Value>) -> serde_json::Value {
        let mut v = self.entry_over(base);
        if let Some(m) = v.as_object_mut() {
            let mut put = |k: &str, val: Option<serde_json::Value>| match val {
                Some(x) => {
                    m.insert(k.into(), x);
                }
                None => {
                    m.remove(k);
                }
            };
            put("yield", self.yields.map(Into::into));
            let containers: Vec<String> = self
                .containers
                .iter()
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            put(
                "containers",
                (!containers.is_empty()).then(|| containers.into()),
            );
            let source = self.source.trim();
            put("source", (!source.is_empty()).then(|| source.into()));
            let notes: Vec<String> = self
                .notes
                .iter()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            put("notes", (!notes.is_empty()).then(|| notes.into()));
        }
        v
    }

    /// The recipe as the asset writes it, which is also the payload the site
    /// stores. One shape, so a recipe read back out of the database parses
    /// with the same `serde_json::from_value` the asset reader uses.
    pub fn entry(&self) -> serde_json::Value {
        let mut entry = serde_json::Map::new();
        entry.insert("product".into(), self.product.trim().into());
        entry.insert("skill".into(), self.skill.trim().into());
        // Every recipe in this file carries the game, and the export filters
        // on it -- one that did not would be dropped as another game's.
        entry.insert("game".into(), crate::bundle::SITE_GAME.slug().into());
        if let Some(t) = self.trivial {
            entry.insert("trivial".into(), t.into());
        }
        if let Some(y) = self.yields {
            entry.insert("yield".into(), y.into());
        }
        // In the asset's own order, so a hand-edit and a form save produce
        // the same shape and the diff is the change rather than a reshuffle.
        if !self.containers.is_empty() {
            entry.insert("containers".into(), self.containers.clone().into());
        }
        entry.insert(
            "components".into(),
            self.components
                .iter()
                .filter(|c| !c.item.trim().is_empty())
                .map(|c| {
                    let mut m = serde_json::Map::new();
                    m.insert("item".into(), c.item.trim().into());
                    m.insert("qty".into(), c.qty.max(1).into());
                    serde_json::Value::Object(m)
                })
                .collect::<Vec<_>>()
                .into(),
        );
        if !self.source.trim().is_empty() {
            entry.insert("source".into(), self.source.trim().into());
        }
        if !self.notes.is_empty() {
            entry.insert("notes".into(), self.notes.clone().into());
        }
        serde_json::Value::Object(entry)
    }
}

/// A recipe a book states, for the book's own page.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BookRecipe {
    pub product: String,
    pub skill: String,
    /// Which page of the book said so, where the citation gives one.
    pub page: String,
}

impl super::Store {
    /// The recipes an item states, where that item is a book.
    ///
    /// Matched on the recipe's note rather than a field, because the recipe
    /// format has no way to say *which item* stated a recipe. It carries a
    /// `source` -- 153 crawled entries cite `eqlwiki.com` in it -- and that
    /// field is not on `eqlparser_core::recipe::Recipe` at all, so it is
    /// dropped at parse and has never reached this database. `notes` is the
    /// one free-text field that survives the trip.
    ///
    /// So the citation is written in a fixed shape, `Stated by NAME, page N`,
    /// and read back the same way. That is a convention rather than a
    /// relation, and it holds only for citations this project writes. A
    /// proper `stated_by` on the recipe would be better and lives in the
    /// other repository.
    pub fn recipes_stated_by(&self, item: &str) -> Result<Vec<BookRecipe>> {
        let like = format!("%Stated by {item},%");
        // Gated like every other recipe query, and the first version of this
        // was not — which put four links on the live site to pages that
        // answered 404. The recipes a book states are drafts until somebody
        // has made one, a released server hides a draft, and a list that
        // does not ask leads a reader somewhere the server will refuse to
        // go. Listing the products is not a lesser claim than serving them.
        let gate = crate::store::keys::RecipeGate::new(self.show_unpublished);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT product, skill, notes FROM recipes
              WHERE notes LIKE $1{} ORDER BY product",
            gate.on("recipes")
        ))?;
        let rows = stmt
            .query_map(&params![like], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        let mut out: Vec<BookRecipe> = rows
            .into_iter()
            .map(|(product, skill, notes)| {
                // "Stated by Binelen's Succulence, page 3" -> "3". Absent
                // rather than guessed if the note is not in that shape.
                let page = notes
                    .split('\n')
                    .find_map(|l| l.split(", page ").nth(1))
                    .map(|p| p.trim().to_string())
                    .unwrap_or_default();
                BookRecipe {
                    product,
                    skill,
                    page,
                }
            })
            .collect();
        // And what an editor attributed to the book (EQLDB-249), which is the
        // relation the note convention above stands in for. Where both name a
        // product the editor's page and skill win: the note was written by a
        // pass that slipped by one recipe from the second onward.
        for e in self.book_recipes(item)? {
            let page = if e.page > 0 {
                e.page.to_string()
            } else {
                String::new()
            };
            let pk = crate::store::base_key(&e.product);
            match out
                .iter_mut()
                .find(|r| crate::store::base_key(&r.product) == pk)
            {
                Some(r) => {
                    r.page = page;
                    if !e.skill.is_empty() {
                        r.skill = e.skill;
                    }
                }
                None => out.push(BookRecipe {
                    product: e.product,
                    skill: e.skill,
                    page,
                }),
            }
        }
        out.sort_by(|a, b| a.product.cmp(&b.product));
        Ok(out)
    }
}
