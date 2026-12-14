//! Promoting stated content, marks, flags and dry ingests.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// What goes in is part of which recipe a stated recipe is.
///
/// `assets/recipes.json` holds three Blacksmithing recipes for Small Brick of
/// High Quality Ore and they do not agree about what goes in. Keyed on the
/// product and the skill, stating any of them replaced whichever of the three
/// came first in the file -- silently, and in the file the export reads. So
/// the components are part of the key, and this is the case that says so.
#[test]
fn a_second_recipe_for_one_product_does_not_replace_the_first() {
    use crate::store::{StatedComponent, StatedRecipe};

    let dir = std::env::temp_dir().join(format!(
        "eqldb-stated-recipes-{}-{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("recipes.json");
    std::fs::write(&path, r#"{"recipes":[]}"#).unwrap();

    let brick = |takes: &[&str], trivial: u32| StatedRecipe {
        product: "Small Brick of High Quality Ore".into(),
        skill: "Blacksmithing".into(),
        trivial: Some(trivial),
        components: takes
            .iter()
            .map(|i| StatedComponent {
                item: (*i).into(),
                qty: 1,
            })
            .collect(),
        ..Default::default()
    };

    let forge = brick(&["Large Brick of High Quality Ore", "Smithing Chisel"], 29);
    let sword = brick(&["Fine Steel Long Sword", "Water Flask"], 21);
    let rapier = brick(&["Fine Steel Rapier", "Water Flask"], 21);

    assert_eq!(Store::state_recipe(&path, &forge).unwrap(), 1);
    assert_eq!(
        Store::state_recipe(&path, &sword).unwrap(),
        2,
        "the sword replaced the forge"
    );
    assert_eq!(
        Store::state_recipe(&path, &rapier).unwrap(),
        3,
        "the rapier replaced one"
    );

    // And the same recipe stated twice is still one recipe -- otherwise the
    // fix above would just be a way to fill the file with duplicates.
    assert_eq!(
        Store::state_recipe(&path, &sword).unwrap(),
        3,
        "a re-state added a fourth"
    );

    // The components typed in a different order are the same recipe: the key
    // sorts them, so correcting the trivial does not make a second entry.
    let reordered = brick(&["Water Flask", "Fine Steel Long Sword"], 22);
    assert_eq!(
        Store::state_recipe(&path, &reordered).unwrap(),
        3,
        "order made a new recipe"
    );

    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let list = doc["recipes"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    // The re-state landed on the sword recipe and not on one of the others.
    let sword_entry = list
        .iter()
        .find(|e| e["components"][0]["item"] == "Water Flask")
        .expect("the sword recipe, with its components as last written");
    assert_eq!(sword_entry["trivial"], 22);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A recipe stated on the site reaches the page a reader loads.
///
/// The claim the whole overlay exists to make, asked of the reader's own
/// query with the deployed gate on. Every weaker version of this test passes
/// while the site shows nothing: the row is in `recipes`, so a `SELECT` finds
/// it; the payload parses, so a round trip succeeds; and `recipe_marks` lists
/// it because that page is not subject to the gate. `tradeskill()` with
/// `show_unpublished(false)` is the one that can fail, and it is the one a
/// reader is looking at.
///
/// It failed for a real reason before this: the gate wants both `recipe` and
/// `recipe-verified` marks, and promoting a row without setting them left a
/// recipe that was saved, copied, and invisible.
#[test]
fn a_promoted_recipe_is_visible_with_the_deployed_gate_on() {
    use crate::store::{StatedComponent, StatedRecipe};

    let mut s = Store::scratch().unwrap();
    s.show_unpublished(false);

    let tonic = StatedRecipe {
        product: "Tumpy Tonic".into(),
        skill: "Brewing".into(),
        trivial: Some(21),
        components: vec![
            StatedComponent {
                item: "Bottle".into(),
                qty: 1,
            },
            StatedComponent {
                item: "Water Flask".into(),
                qty: 2,
            },
        ],
        ..Default::default()
    };

    assert!(
        s.tradeskill("Brewing").unwrap().is_empty(),
        "the store starts empty"
    );
    let id = s.promote_recipe(&tonic.entry(), true).unwrap();

    let out = s.tradeskill("Brewing").unwrap();
    assert_eq!(
        out.len(),
        1,
        "a stated recipe is not on the page a reader loads"
    );
    assert_eq!(out[0].product, "Tumpy Tonic");
    assert_eq!(out[0].trivial, Some(21));
    // The components came with it, and in the quantity stated.
    let takes: Vec<(String, u32)> = out[0]
        .components
        .iter()
        .map(|c| (c.item.clone(), c.qty))
        .collect();
    assert!(
        takes.contains(&("Water Flask".to_string(), 2)),
        "got {takes:?}"
    );
    assert_eq!(
        s.tradeskills()
            .unwrap()
            .iter()
            .map(|(_, n)| *n)
            .sum::<i64>(),
        1
    );

    // A correction is a different id, so promoting it without taking the old
    // one down would show the mistake and the fix side by side.
    let fixed = StatedRecipe {
        components: vec![
            StatedComponent {
                item: "Bottle".into(),
                qty: 1,
            },
            StatedComponent {
                item: "Water Flask".into(),
                qty: 3,
            },
        ],
        ..tonic.clone()
    };
    let fixed_id = s.promote_recipe(&fixed.entry(), true).unwrap();
    assert_ne!(id, fixed_id, "the correction hashed to the same recipe");
    assert_eq!(
        s.tradeskill("Brewing").unwrap().len(),
        2,
        "this is the state to fix"
    );
    s.demote_recipe(&tonic.entry()).unwrap();
    let out = s.tradeskill("Brewing").unwrap();
    assert_eq!(out.len(), 1, "the version it replaced is still standing");
    assert!(out[0]
        .components
        .iter()
        .any(|c| c.item == "Water Flask" && c.qty == 3));

    // And clearing the overlay takes it all away, leaving the marks -- which
    // are an editor's decision about a product and a skill, not about a row.
    s.clear_overlay().unwrap();
    assert!(s.tradeskill("Brewing").unwrap().is_empty());
    assert!(
        s.recipe_mark("Tumpy Tonic", "Brewing")
            .unwrap()
            .is_none_or(|m| m.released()),
        "clearing the overlay silently un-released a recipe"
    );
}

/// The same for a raid, through the page a reader loads.
#[test]
fn a_promoted_raid_is_visible_with_the_deployed_gate_on() {
    use crate::store::StatedRaid;

    let mut s = Store::scratch().unwrap();
    s.show_unpublished(false);
    assert!(s.raids(&[]).unwrap().is_empty(), "the store starts empty");

    let vox = StatedRaid {
        expansion: "Classic".into(),
        order: 1,
        raid: "Lady Vox".into(),
        zone: "Permafrost Keep".into(),
        encounters: vec!["Lady Vox".into()],
    };
    s.promote_raid(&vox.entry(), true).unwrap();

    let out = s.raids(&[]).unwrap();
    assert_eq!(
        out.len(),
        1,
        "a stated raid is not on the page a reader loads"
    );
    assert_eq!(out[0].raid, "Lady Vox");
    assert_eq!(out[0].zone, "Permafrost Keep");

    s.demote_raid(&vox.entry()).unwrap();
    assert!(
        s.raids(&[]).unwrap().is_empty(),
        "the raid outlived its overlay row"
    );
}

/// A recipe stated on the site is the same recipe the bundle carries.
///
/// `recipe_id` folds product, skill, yield, trivial, **containers** and the
/// components. `StatedRecipe` models what the builder's form edits, which is
/// four of those six -- so promoting a recipe through the struct dropped its
/// container, hashed to a different id, and became a second recipe standing
/// beside the first. On the dev box 163 promoted recipes met 164 imported
/// ones and `COUNT(DISTINCT id)` went from 164 to 318: every recipe on the
/// site doubled, silently, because both halves looked right on their own.
///
/// The entry here is copied from `assets/recipes.json`, container and all.
#[test]
fn a_promoted_recipe_is_the_same_recipe_the_bundle_carries() {
    use eqlparser_core::recipe::RecipeBook;

    let entry = serde_json::json!({
        "product": "Adrenaline Tap",
        "skill": "Alchemy",
        "game": "everquest-legends",
        "trivial": 170,
        "containers": ["Medicine Bag"],
        "components": [{"item": "Comfrey"}, {"item": "Dhea"}],
        "source": "eqlwiki.com/Skill_Alchemy"
    });

    // Through the bundle, which is the path the asset takes today: the export
    // reads the file with `RecipeBook::parse` and the ingest writes the row.
    let book: RecipeBook =
        serde_json::from_value(serde_json::json!({ "recipes": [entry.clone()] })).unwrap();
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.recipes = book.recipes.clone();
    // Named, or the ingest refuses to write the table -- an export not given a
    // recipe file falls back to the other game's book, and that guard is what
    // stops it replacing the stated one. See `bundle::may_replace`.
    b.sources = Some(vec!["recipes".into()]);
    s.ingest(&b, "bundle", 1_000).unwrap();
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM recipes", &[], |r| r.get::<_, i64>(0))
            .unwrap(),
        1,
        "the bundle did not write the recipe, so this test proves nothing"
    );

    // And through the site, which is the path a stated recipe takes now.
    s.promote_recipe(&entry, false).unwrap();

    let (rows, ids) = s
        .conn
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT id) FROM recipes",
            &[],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(rows, 2, "two contributors, two rows");
    assert_eq!(
        ids, 1,
        "the same recipe by two routes hashed to two ids, so every page that \
         counts recipes counts this one twice"
    );

    // The container is what did it, so the container is what is asserted.
    let containers = s
        .conn
        .query_row(
            "SELECT containers FROM recipes WHERE contributor = 'site'",
            &[],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(containers, "Medicine Bag");
}

/// Saving a recipe keeps the fields the form has no box for.
///
/// The builder edits product, skill, trivial and the components. The entry
/// has three more fields -- `containers`, `source` and `notes` -- and
/// rebuilding the entry from the form alone deleted all three. 153 of the 163
/// recipes in the asset name a container and 157 name a source, so opening
/// any of them and pressing save quietly stripped the file the export reads.
#[test]
fn saving_a_recipe_keeps_what_the_form_cannot_see() {
    use crate::store::{StatedComponent, StatedRecipe};

    let before = serde_json::json!({
        "product": "Adrenaline Tap",
        "skill": "Alchemy",
        "game": "everquest-legends",
        "trivial": 170,
        "containers": ["Medicine Bag"],
        "components": [{"item": "Comfrey", "qty": 1}, {"item": "Dhea", "qty": 1}],
        "source": "eqlwiki.com/Skill_Alchemy",
        "notes": ["Stated by hammackj"]
    });

    // What the form sends back after somebody corrects the second component:
    // the four fields it knows, and defaults for the rest.
    let edited = StatedRecipe {
        product: "Adrenaline Tap".into(),
        skill: "Alchemy".into(),
        trivial: Some(170),
        components: vec![
            StatedComponent {
                item: "Comfrey".into(),
                qty: 1,
            },
            StatedComponent {
                item: "Dhea".into(),
                qty: 2,
            },
        ],
        ..Default::default()
    };

    let after = edited.entry_over(Some(&before));
    assert_eq!(after["containers"], serde_json::json!(["Medicine Bag"]));
    assert_eq!(after["source"], "eqlwiki.com/Skill_Alchemy");
    assert_eq!(after["notes"], serde_json::json!(["Stated by hammackj"]));
    // And the edit did land.
    assert_eq!(after["components"][1]["qty"], 2);

    // Clearing the trivial box removes it rather than leaving the old number.
    let cleared = StatedRecipe {
        trivial: None,
        ..edited
    };
    assert!(
        cleared.entry_over(Some(&before)).get("trivial").is_none(),
        "an emptied trivial box left the previous number standing"
    );

    // A fresh statement carries nothing over, because there is nothing to
    // carry: this is the case that must not invent a container.
    assert!(cleared.entry_over(None).get("containers").is_none());
}

/// The edit page has a box for every field, so an emptied box clears it --
/// and a field no form shows is still kept. EQLDB-182.
#[test]
fn an_edit_with_every_box_clears_what_was_emptied() {
    let before = serde_json::json!({
        "product": "Adrenaline Tap", "skill": "Alchemy", "game": "everquest-legends",
        "trivial": 170, "yield": 2, "containers": ["Medicine Bag"],
        "source": "eqlwiki.com/Skill_Alchemy", "notes": ["Stated by hammackj"],
        "components": [{"item": "Comfrey", "qty": 1}],
        "verified_by": "someone",
    });
    let emptied = StatedRecipe {
        product: "Adrenaline Tap".into(),
        skill: "Alchemy".into(),
        trivial: Some(170),
        components: vec![StatedComponent {
            item: "Comfrey".into(),
            qty: 1,
        }],
        // Blank boxes, as the form sends them.
        containers: vec!["  ".into()],
        notes: vec!["".into()],
        source: " ".into(),
        yields: None,
    };
    let after = emptied.entry_edited_over(Some(&before));
    for gone in ["yield", "containers", "source", "notes"] {
        assert!(
            after.get(gone).is_none(),
            "{gone} survived being emptied: {after}"
        );
    }
    assert_eq!(
        after["verified_by"], "someone",
        "a field no form shows was lost"
    );
    assert_eq!(after["trivial"], 170);

    let filled = StatedRecipe {
        containers: vec![" Mixing Bowl ".into()],
        notes: vec!["first".into(), " ".into(), "second".into()],
        source: "a book".into(),
        yields: Some(3),
        ..emptied
    };
    let after = filled.entry_edited_over(Some(&before));
    assert_eq!(after["containers"], serde_json::json!(["Mixing Bowl"]));
    assert_eq!(after["notes"], serde_json::json!(["first", "second"]));
    assert_eq!(after["source"], "a book");
    assert_eq!(after["yield"], 3);
}

/// Importing the asset does not release the recipes nobody had released.
///
/// The asset holds 163 recipes and 33 of them had been marked out. The other
/// 130 are a review backlog, one editorial decision per recipe, and copying
/// the asset into the site is not one of those decisions. The first version
/// of this treated every promoted recipe as an editor's own statement and
/// published all 163: on the dev box Alchemy went from 24 to 154 in one
/// command and nothing said a word.
///
/// So `release` is a parameter, true for a recipe typed into the builder --
/// where the person doing the typing is the person the marks were waiting for
/// -- and false for anything imported.
#[test]
fn promoting_an_import_does_not_release_it() {
    let entry = serde_json::json!({
        "product": "Adrenaline Tap",
        "skill": "Alchemy",
        "game": "everquest-legends",
        "trivial": 170,
        "containers": ["Medicine Bag"],
        "components": [{"item": "Comfrey"}, {"item": "Dhea"}],
    });

    let mut s = Store::scratch().unwrap();
    s.show_unpublished(false);

    s.promote_recipe(&entry, false).unwrap();
    assert!(
        s.tradeskill("Alchemy").unwrap().is_empty(),
        "an import published a recipe nobody had released"
    );
    // The row is there; it is the marks that are not.
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM recipes", &[], |r| r.get::<_, i64>(0))
            .unwrap(),
        1,
        "nothing was written, so the check above proves nothing"
    );
    assert!(!s
        .recipe_mark("Adrenaline Tap", "Alchemy")
        .unwrap()
        .unwrap()
        .released());

    // And an editor stating the same recipe here does release it, which is
    // the difference the parameter is for.
    s.promote_recipe(&entry, true).unwrap();
    assert_eq!(s.tradeskill("Alchemy").unwrap().len(), 1);
}

/// Taking a mark back on the site survives the publish that follows it.
///
/// This is the whole reason the marks moved. `game.published` is loaded from
/// the workstation's snapshot on every publish, so a mark **merged** in from
/// `site` would leave the snapshot's row standing beside it — and a recipe an
/// editor took down would come back at the next deploy, quietly, looking like
/// the deploy had done nothing wrong.
///
/// So the copy is a replacement, and this is the test that says so: the
/// snapshot's marks are laid down first, `site`'s are laid over them, and what
/// survives is `site`'s.
#[test]
fn an_un_mark_made_on_the_site_is_not_undone_by_the_next_publish() {
    use crate::store::RecipeMark;

    let mut s = Store::scratch().unwrap();
    s.show_unpublished(false);

    let entry = serde_json::json!({
        "product": "Tumpy Tonic", "skill": "Brewing", "game": "everquest-legends",
        "trivial": 21, "components": [{"item": "Bottle"}, {"item": "Water Flask"}],
    });
    s.promote_recipe(&entry, true).unwrap();
    assert_eq!(
        s.tradeskill("Brewing").unwrap().len(),
        1,
        "nothing to take down"
    );

    // What a publish does: the workstation's snapshot arrives with its own
    // marks, which still say this recipe is out.
    let snapshot = s.all_marks().unwrap();
    assert_eq!(snapshot.len(), 2, "the two marks a released recipe carries");

    // What the editor did on the site afterwards: took it down. `site` is
    // then a set of marks that does *not* include this one.
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Published, false)
        .unwrap();
    let from_site = s.all_marks().unwrap();
    assert_eq!(from_site.len(), 1);

    // The publish: the snapshot's marks land, then site's are laid over.
    s.replace_marks(&snapshot).unwrap();
    assert_eq!(
        s.tradeskill("Brewing").unwrap().len(),
        1,
        "the snapshot is back, as it would be"
    );
    let (removed, written) = s.replace_marks(&from_site).unwrap();
    assert_eq!((removed, written), (2, 1));

    assert!(
        s.tradeskill("Brewing").unwrap().is_empty(),
        "the recipe the editor took down came back at the next publish"
    );
}

/// A flag written on the site replaces what the snapshot carried, and an
/// empty set really does empty the table.
#[test]
fn replacing_the_flags_is_a_replacement_and_not_a_merge() {
    let mut s = Store::scratch().unwrap();
    s.flag_item("Bread", "the icon is wrong", 100).unwrap();
    s.flag_item("Cake", "no source", 101).unwrap();
    assert_eq!(s.all_flags().unwrap().len(), 2);

    let (removed, written) = s
        .replace_flags(&[("bread".into(), "the name is wrong".into(), 200)])
        .unwrap();
    assert_eq!((removed, written), (2, 1));
    let f = s.all_flags().unwrap();
    assert_eq!(f.len(), 1, "the flag the editor cleared is still there");
    assert_eq!(f[0].1, "the name is wrong");

    // And clearing everything clears everything — the case that makes this
    // dangerous, and the reason the caller checks before calling.
    assert_eq!(s.replace_flags(&[]).unwrap(), (1, 0));
    assert!(s.all_flags().unwrap().is_empty());
}

/// Two senders can hold different parts of one contributor's data without
/// either erasing the other — which is what a `scope` column was proposed for
/// on EQLDB-205.
///
/// The scenario: an OCR reader submits item tooltips and a log parser submits
/// drops and kills, both under one contributor. Before any of this existed,
/// whichever ran second emptied whatever the first had written, because the
/// delete predicate was `WHERE contributor = $1` and nothing else.
///
/// **It works for a different reason since 8 Sep 2026, and the reason is
/// worth stating because the old one is gone.** It used to hold through
/// `sources`: neither sender declared the other's tables, so `may_replace`
/// refused each of them the other's clear. It now holds two ways at once —
/// neither of these bundles is `complete`, so neither clears anything, and
/// `item_facts` is in `NEVER_CLEARED` so it survives even a complete one.
///
/// The second half is the durable one. The first is only true while the
/// senders stay modest, and the case it does **not** cover is two *log*
/// parsers on two machines under one name, each of them honestly complete
/// about its own logs and neither complete about the contributor. See
/// EQLDB-215: that is a question about what a contributor is, not one this
/// test can answer.
///
/// Asserted from the outside — two ingests, then count both tables — rather
/// than by testing a predicate. What is at stake is the property.
#[test]
fn two_senders_can_split_one_contributor_without_erasing_each_other() {
    let mut store = Store::scratch().unwrap();

    // The log parser: drops and kills, and it never looked at a tooltip.
    let mut logs = bundle_with("Rowan", 4, 40);
    logs.sources = Some(vec!["history".into(), "players".into()]);
    store.ingest(&logs, "from-the-log", 1_000).unwrap();
    assert_eq!(rows(&store, "drops"), 1);
    assert_eq!(rows(&store, "kills"), 1);

    // The OCR reader: one tooltip, under the same contributor, and it has
    // never seen a log.
    let mut ocr = Bundle::new("Rowan", 2_000);
    ocr.sources = Some(vec!["item_facts".into()]);
    ocr.item_facts = vec![crate::bundle::ItemFacts {
        item: "Rusty Dagger".into(),
        server: "freeport".into(),
        ..Default::default()
    }];
    let stats = store.ingest(&ocr, "from-the-reader", 2_000).unwrap();

    assert_eq!(rows(&store, "item_facts"), 1, "the reading landed");
    assert_eq!(
        rows(&store, "drops"),
        1,
        "the reader never read a log, so it does not get to say the drops are gone"
    );
    assert_eq!(rows(&store, "kills"), 1, "nor the kills");
    // And it is reported rather than merely true: an operator watching this
    // run is told which tables it declined to speak for.
    assert!(
        stats.kept.iter().any(|(t, n)| t == "drops" && *n == 1)
            && stats.kept.iter().any(|(t, n)| t == "kills" && *n == 1),
        "the run must name what it kept: {:?}",
        stats.kept
    );
    // And `item_facts` is not in the kept list at all, which is a different
    // statement from the two above and easy to misread as the same one. The
    // kept list is *tables this bundle could have emptied and did not*; the
    // item family could not have been emptied by anything, so it does not
    // appear. Pinned because the assertion above it would pass either way.
    assert!(
        !stats.kept.iter().any(|(t, _)| t.starts_with("item_facts")),
        "the item family is never cleared, so it is not something to have kept: {:?}",
        stats.kept
    );

    // The other direction, which is the half that would fail if only one
    // side had been wired up.
    let mut more_logs = bundle_with("Rowan", 9, 90);
    more_logs.sources = Some(vec!["history".into(), "players".into()]);
    store
        .ingest(&more_logs, "from-the-log-again", 3_000)
        .unwrap();
    assert_eq!(
        rows(&store, "item_facts"),
        1,
        "the tooltip survives a log run"
    );
    assert_eq!(rows(&store, "drops"), 1);
}

/// Why the same trick does not extend to "here is new data from zone X".
///
/// EQLDB-205 proposes a `scope` column so a bundle can be complete for one
/// zone. The two tables a drop rate is computed from cannot express it:
///
/// * `kills` is keyed `(contributor, npc_key)` and carries no zone at all. A
///   skeleton killed forty times in Befallen and ten in Guk is one row
///   holding 50.
/// * `drops.zones` is a *list* on a row keyed without a zone, so one row's
///   `looted` count already spans every zone the item was seen in.
///
/// So `DELETE ... WHERE contributor = $1 AND zone = $2` cannot be written
/// against either. Deleting a row because it mentions Befallen would take its
/// Guk counts with it, and the numerator and denominator of every rate the
/// site prints would stop describing the same set of kills.
///
/// This test pins the shape that makes that true, so that a later change
/// which makes zone-scoping look possible has to come past it. It is not
/// asserting the schema is right — it is asserting what a `scope` column
/// would have to change first.
#[test]
fn a_zone_cannot_be_carved_out_of_a_drop_rate_as_the_keys_stand() {
    let store = Store::scratch().unwrap();
    let cols = |t: &str| -> Vec<String> {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT column_name::TEXT FROM information_schema.columns
                  WHERE table_schema = current_schema() AND table_name = $1",
            )
            .unwrap();
        let mut v: Vec<String> = stmt
            .query_map(&params![t], |r| r.get(0))
            .unwrap()
            .collect::<crate::store::db::Result<Vec<String>>>()
            .unwrap();
        v.sort();
        v
    };
    assert!(
        !cols("kills").iter().any(|c| c.contains("zone")),
        "kills gained a zone column: a zone-scoped bundle may now be possible, \
         but every drop rate's denominator just changed meaning. See EQLDB-205."
    );
    // Plural, and that is the point: it is a list, not a key.
    assert!(
        cols("drops").contains(&"zones".to_string()),
        "drops.zones was renamed or split; re-read whether a drop row still \
         spans zones before believing a zone can be scoped out of it"
    );
    assert!(
        !cols("drops").iter().any(|c| c == "zone" || c == "zone_key"),
        "drops gained a singular zone: if it is now part of the key, zone \
         scoping is newly expressible here and EQLDB-205 should be revisited"
    );
}

/// A dry run reports what a real one would do, and changes nothing.
///
/// The reporting half is the point. `--dry-run` used to print
/// `dry run: nothing written` and return before opening the store, which
/// answered the easy question. The one worth asking is what an ingest would
/// *delete*, because a bundle that says it is complete and carries no rows is
/// stating there is nothing to carry — a deletion with a friendly name.
#[test]
fn a_dry_ingest_counts_what_it_would_replace_and_writes_nothing() {
    let mut s = Store::scratch().unwrap();
    let mut first = bundle_with("Rowan", 4, 40);
    first.complete = true;
    s.ingest(&first, "real", 1_000).unwrap();
    assert_eq!(rows(&s, "drops"), 1);
    assert_eq!(rows(&s, "kills"), 1);

    // The shape that cost 3,303 rows on the test box, in its current
    // vocabulary: a bundle that says it is the whole of what its contributor
    // knows, and carries nothing.
    let mut empty = Bundle::new("Rowan", 2_000);
    empty.complete = true;

    // Refused now, and the refusal is the rehearsal's answer: this removes
    // everything Rowan holds, which is more than a run may do unasked.
    let refused = s.ingest_dry(&empty, "rehearsal", 2_000).unwrap_err();
    let said = format!("{refused:#}");
    assert!(
        said.contains("--allow-shrink"),
        "the refusal must say the way past it: {said}"
    );

    let would = s
        .ingest_dry_allowing_shrink(&empty, "rehearsal", 2_000)
        .unwrap();
    assert!(
        would.replaced >= 2,
        "a dry run must say what it would delete, not just that it is dry: {:?}",
        would.replaced
    );
    assert!(
        would
            .shrank
            .iter()
            .any(|x| x.table == "drops" && x.removed == 1 && x.held == 1),
        "the rehearsal must name the table it would empty: {:?}",
        would.shrank
    );
    // And nothing happened.
    assert_eq!(rows(&s, "drops"), 1, "a dry run must not write");
    assert_eq!(rows(&s, "kills"), 1, "a dry run must not write");

    // The same bundle for real does exactly what the rehearsal said.
    let did = s.ingest_allowing_shrink(&empty, "for-real", 3_000).unwrap();
    assert_eq!(
        did.replaced, would.replaced,
        "the rehearsal and the run must agree, or the rehearsal is decoration"
    );
    assert_eq!(rows(&s, "drops"), 0);
    assert_eq!(rows(&s, "kills"), 0);
}

/// And a dry run of a partial bundle names what it would keep.
#[test]
fn a_dry_ingest_reports_the_tables_it_would_leave_alone() {
    let mut s = Store::scratch().unwrap();
    let mut first = bundle_with("Rowan", 4, 40);
    first.sources = Some(vec!["history".into()]);
    s.ingest(&first, "real", 1_000).unwrap();

    let mut ocr = Bundle::new("Rowan", 2_000);
    ocr.sources = Some(vec!["item_facts".into()]);
    let would = s.ingest_dry(&ocr, "rehearsal", 2_000).unwrap();

    assert!(
        would.kept.iter().any(|(t, n)| t == "drops" && *n == 1),
        "the rehearsal must name the drops it would leave: {:?}",
        would.kept
    );
    assert_eq!(rows(&s, "drops"), 1);
}

/// EQLDB-272: containers are alternatives on one recipe, not part of its
/// key, so a blank form stating the recipe with another container adds that
/// container rather than replacing the recipe and losing the first.
#[test]
fn a_second_container_from_a_blank_form_joins_the_first() {
    let recipe = |containers: &[&str]| StatedRecipe {
        product: "Probe Recipe".into(),
        skill: "Alchemy".into(),
        components: vec![StatedComponent {
            item: "Probe Ingredient".into(),
            qty: 1,
        }],
        containers: containers.iter().map(|c| (*c).into()).collect(),
        ..Default::default()
    };
    let a = recipe(&["Medicine Bag"]);
    let on_file = a.entry_edited_over(None);

    // Stated again from a blank form: same key, so the form's handler finds
    // A as the base, and keeps its containers.
    let mut b = recipe(&["Reinforced Medicine Bag"]);
    assert_eq!(a.key(), b.key(), "containers are not part of the key");
    b.keep_containers_of(&on_file);
    let both = b.entry_edited_over(Some(&on_file));
    assert_eq!(
        both["containers"],
        serde_json::json!(["Medicine Bag", "Reinforced Medicine Bag"])
    );

    // The same container retyped in other case, and the two in other order,
    // add nothing.
    let mut again = recipe(&["reinforced medicine bag", "MEDICINE BAG"]);
    again.keep_containers_of(&both);
    assert_eq!(
        again.entry_edited_over(Some(&both))["containers"],
        serde_json::json!(["Medicine Bag", "Reinforced Medicine Bag"])
    );

    // An editor who opened the recipe and changed its container meant it:
    // that save does not keep the old list.
    let edited = recipe(&["Reinforced Medicine Bag"]);
    assert_eq!(
        edited.entry_edited_over(Some(&both))["containers"],
        serde_json::json!(["Reinforced Medicine Bag"])
    );
}

/// The recipe catalogue costs the same number of statements whatever its
/// size (EQLDB-324). Components were read one recipe at a time, so
/// /api/recipes held a pooled connection for a round trip per recipe.
#[test]
fn the_recipe_catalogue_does_not_query_once_per_recipe() {
    use crate::store::db::TapSpy;
    use crate::store::{StatedComponent, StatedRecipe};

    let mut s = Store::scratch().unwrap();
    s.show_unpublished(false);
    let add = |s: &mut Store, n: usize| {
        let r = StatedRecipe {
            product: format!("Tonic {n}"),
            skill: "Brewing".into(),
            components: vec![
                StatedComponent {
                    item: format!("Herb {n}"),
                    qty: 2,
                },
                StatedComponent {
                    item: "Water Flask".into(),
                    qty: 1,
                },
            ],
            ..Default::default()
        };
        s.promote_recipe(&r.entry(), true).unwrap();
    };
    let count = |s: &Store| {
        let seen = TapSpy::watch(|| {
            let all = s.recipes().unwrap();
            assert!(
                all.iter().all(|r| r.components.len() == 2),
                "a recipe lost its components"
            );
            s.observed_recipes().unwrap();
        });
        (
            seen.iter()
                .filter(|q| q.contains("recipe_components") || q.contains("observed_components"))
                .count(),
            s.recipes().unwrap().len(),
        )
    };
    add(&mut s, 0);
    let (one, n1) = count(&s);
    for n in 1..6 {
        add(&mut s, n);
    }
    let (six, n6) = count(&s);
    assert_eq!((n1, n6), (1, 6));
    assert_eq!(
        one, six,
        "component statements grew with the catalogue: {one} for 1, {six} for 6"
    );

    // And each recipe kept its own components.
    let all = s.recipes().unwrap();
    let t3 = all.iter().find(|r| r.product == "Tonic 3").unwrap();
    let mut items: Vec<_> = t3
        .components
        .iter()
        .map(|c| (c.item.as_str(), c.qty))
        .collect();
    items.sort();
    assert_eq!(items, [("Herb 3", 2), ("Water Flask", 1)]);
}
