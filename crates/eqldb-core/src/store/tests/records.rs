//! Flags, the item-id record, recipes and raids held back, class armour,
//! patches and tooltip fields.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// An item can be flagged as wrong, and the flag survives a re-ingest.
///
/// That is the whole reason it lives beside `published` rather than in a
/// table a bundle owns: every one of those is emptied per contributor on
/// ingest, so a flag raised on Tuesday would be gone on Wednesday without a
/// word.
#[test]
fn a_flagged_item_keeps_its_flag_through_an_ingest() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Runed Bolster Belt".into(),
        slot: "Waist".into(),
        stats: vec![ItemStat {
            name: "Haste".into(),
            value: 41,
            heroic: None,
        }],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    s.flag_item(
        "Runed Bolster Belt",
        "haste reads 41, the window says 31",
        2_000,
    )
    .unwrap();
    let f = s.item_flag("Runed Bolster Belt").unwrap().expect("flagged");
    assert_eq!(f.note, "haste reads 41, the window says 31");

    // The same contributor sends the same facts again.
    s.ingest(&b, "bundle-2", 3_000).unwrap();
    assert!(
        s.item_flag("Runed Bolster Belt").unwrap().is_some(),
        "the flag survived"
    );

    // The worklist names the item rather than its key.
    let all = s.flagged_items().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].item, "Runed Bolster Belt");

    // A grade is not a different item: flagging `+4` flags the item.
    s.flag_item("Runed Bolster Belt +4", "same item", 4_000)
        .unwrap();
    assert_eq!(s.flagged_items().unwrap().len(), 1, "one item, not two");

    s.unflag_item("Runed Bolster Belt").unwrap();
    assert!(s.item_flag("Runed Bolster Belt").unwrap().is_none());
    assert!(s.flagged_items().unwrap().is_empty());
}

/// A contributor who says nothing about a field does not erase it.
///
/// The merge across contributors was `MIN(giver)`, and in SQLite the empty
/// string sorts below every other, so a silent row won every field it was
/// silent about. Five of the six `Potential of the Void` weeklies showed no
/// giver, no zone and no reward on that account: each had a hand-written row
/// naming all three and two or three parsed task rows that could not know
/// any of them. The sixth looked right only because nobody else had logged
/// it — which is the shape of this bug, invisible until a second contributor
/// arrives.
///
/// The JSON list columns were right by luck: their empty is `[]`, whose
/// second byte is `]`, and every filled list's is `"`, which sorts below. So
/// they are asserted here too — a rule that happens to hold is one nothing
/// stops from being changed.
#[test]
fn a_shorter_item_id_record_does_not_delete_what_it_no_longer_names() {
    use crate::bundle::ItemId;
    let id = |n: &str, i: u32| ItemId {
        item: n.into(),
        item_id: i,
        grades_held: vec![0],
    };

    let mut s = Store::scratch().unwrap();
    // A full record, and then the same machine after its registry came back
    // short -- reinstalled, or restored from the `.before-update` copy. It
    // still declares `inventory`, because it did read one: the bundle is not
    // malformed and nothing about it says anything is missing.
    let mut full = Bundle::new("hammackj", 1_000);
    full.sources = Some(vec!["inventory".into()]);
    full.item_ids = vec![id("Backpack*", 32601), id("A Worn Candle", 9979)];
    s.ingest(&full, "bundle", 1_000).unwrap();

    let mut short = Bundle::new("hammackj", 2_000);
    short.sources = Some(vec!["inventory".into()]);
    short.item_ids = vec![id("A Worn Candle", 9979)];
    s.ingest(&short, "bundle", 2_000).unwrap();

    assert_eq!(
        rows(&s, "item_ids"),
        2,
        "the id the second record could not see was deleted; an item id is a \
         fact about the game and the registry is folded from every dump a \
         machine ever read, so a short one is amnesia and not a retraction"
    );

    // And the trailing asterisk survives the round trip: it is what marks a
    // newbie item, and 32601 is a Backpack* rather than an artifact.
    let name: String = s
        .conn
        .query_row(
            "SELECT item FROM item_ids WHERE item_id = $1",
            &crate::store::params![32601],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Backpack*");
}

#[test]
fn silence_from_one_contributor_does_not_erase_another_s_answer() {
    use crate::bundle::Quest;
    let stated = Quest {
        name: "Potential of the Void - Lady Vox - Weekly".into(),
        giver: "Voidling".into(),
        zone: "Permafrost Keep".into(),
        reward: "Void-Touched Potential".into(),
        start: "Zone into Permafrost Keep.".into(),
        steps: vec!["Kill Lady Vox.".into()],
        items: vec!["Void Shard".into()],
        ..Default::default()
    };
    // What a parsed log knows: that the task exists, and nothing else. Not
    // an empty quest — a quest seen from somewhere that cannot see those
    // fields.
    let parsed = Quest {
        name: stated.name.clone(),
        ..Default::default()
    };

    // Both orders, because the whole failure was an ordering accident: the
    // silent row won by sorting first, so a fix that only works when the
    // stated row happens to come first is not a fix.
    for (first, second) in [(&stated, &parsed), (&parsed, &stated)] {
        let mut s = Store::scratch().unwrap();
        for (who, q) in [("hammackj", first), ("Aldren", second)] {
            let mut b = Bundle::new(who, 1_000);
            b.quests.push((*q).clone());
            s.ingest(&b, "bundle", 1_000).unwrap();
        }
        s.publish_quest(&stated.name, true).unwrap();
        s.verify_quest(&stated.name, true).unwrap();

        let q = s
            .quest(&stated.name)
            .unwrap()
            .expect("the quest has a page");
        assert_eq!(q.giver, "Voidling");
        assert_eq!(q.zone, "Permafrost Keep");
        assert_eq!(q.reward, "Void-Touched Potential");
        assert_eq!(q.start, "Zone into Permafrost Keep.");
        assert_eq!(q.steps, ["Kill Lady Vox."]);
        assert_eq!(q.items, ["Void Shard"]);
        assert_eq!(q.contributors, 2, "both are still counted");
    }
}

/// A recipe a log named is collected and held back until somebody releases it.
///
/// The whole point of the gate: a combine announces what it drew from a
/// depot, which is not what the recipe takes. Collecting that is worth doing
/// and publishing it unreviewed is the site asserting a recipe nobody has
/// established.
///
/// Both marks are asserted separately, because one of them alone is the
/// failure this is shaped to prevent — 58 of the 60 quests that were once
/// published turned out to be imports nobody had checked, and a single mark
/// cannot tell those apart from the rest.
/// A recipe whose inputs nobody recorded is not a second recipe.
///
/// `/tradeskill/alchemy` on production listed **Kilva's Skin of Flame**
/// twice: once with trivial 136, a Medicine Bag and its three components, and
/// once as a card carrying a name and nothing else.
///
/// Both are real rows and the second is not a mistake. `recipe_id` hashes
/// `components: None` apart from `Some(vec![])` on purpose --- "the inputs
/// were never recorded" must not merge with "this takes nothing" --- so a
/// recipe stated without its components gets an id of its own, and
/// `GROUP BY r.id` correctly makes two cards out of them.
///
/// It is worth keeping, and worth showing where it is all there is: it puts a
/// product on the tradeskill list before anybody has written down how it is
/// made. Beside a recipe that names the inputs it is not shorter information,
/// it is the *absence* of that information, drawn as a card.
///
/// Both directions, because suppressing too much is the worse failure: the
/// bare row for a product nobody has photographed still has to appear.
#[test]
fn a_recipe_with_no_inputs_gives_way_to_one_that_has_them() {
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);

    let alchemy = |product: &str| {
        let mut r = recipe(product);
        r.skill = "Alchemy".into();
        r
    };

    // The photographed recipe, and the same product stated with its inputs
    // unrecorded -- which is the pair that drew two cards.
    let mut full = alchemy("Kilva's Skin of Flame");
    full.trivial = Some(136);
    full.containers = vec!["Medicine Bag".into()];
    full.components = Some(vec![
        eqlparser_core::recipe::Component {
            item: "Clover".into(),
            qty: 1,
            vendor: false,
        },
        eqlparser_core::recipe::Component {
            item: "Clubmoss".into(),
            qty: 1,
            vendor: false,
        },
    ]);
    b.recipes.push(full);
    b.recipes.push(alchemy("Kilva's Skin of Flame"));
    // And a product nobody has written the recipe for at all.
    b.recipes.push(alchemy("Tumpy Tonic"));
    s.ingest(&b, "bundle", 1_000).unwrap();
    // The release gate is a separate question, asked of every row here alike
    // -- see `a_recipe_is_held_back_until_both_marks_are_on`.
    s.show_unpublished(true);

    let shown = s.tradeskill("Alchemy").unwrap();
    let seen = || {
        shown
            .iter()
            .map(|r| (r.product.clone(), r.has_components))
            .collect::<Vec<_>>()
    };
    let named = |p: &str| shown.iter().filter(|r| r.product == p).count();

    assert_eq!(
        named("Kilva's Skin of Flame"),
        1,
        "the inputs-unknown row is drawn beside the recipe it is the absence of: {:?}",
        seen()
    );
    assert!(
        shown
            .iter()
            .any(|r| r.product == "Kilva's Skin of Flame" && r.has_components),
        "the one that survived is the empty one: {:?}",
        seen()
    );
    assert_eq!(
        named("Tumpy Tonic"),
        1,
        "a product nobody has photographed is all there is, and it went missing: {:?}",
        seen()
    );
    // And the tile over it counts the cards, not the ids. It counted the
    // bare one too, and Alchemy read 25 over a page of 24 on production.
    let tile = s.tradeskills().unwrap();
    assert_eq!(tile, vec![("Alchemy".to_string(), shown.len() as i64)]);
    // And the skill page, one click away, which kept a copy of the tile's
    // statement and said 25 after the tile was fixed.
    let skill = s.skill("Alchemy", 0, &[]).unwrap().expect("a skill page");
    assert_eq!(skill.made, shown.len() as i64);
    // And the item list's recipe column, which said 2 for Kilva's.
    let list = s.items("", "", 100, 0).unwrap();
    let kilva = list
        .rows
        .iter()
        .find(|r| r.name == "Kilva's Skin of Flame")
        .expect("listed");
    assert_eq!(kilva.recipes, 1);
}

/// `/api/recipes` answers with what the site would show, and no more.
///
/// The parser fetches this instead of shipping a book, so a held-back recipe
/// reaching it would be the release gate leaking through a side door.
#[test]
fn every_recipe_is_listed_behind_the_same_gate() {
    use crate::store::RecipeMark;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let mut steaks = recipe("Wolf Steaks");
    steaks.skill = "Baking".into();
    steaks.trivial = Some(31);
    steaks.components = Some(vec![eqlparser_core::recipe::Component {
        item: "Wolf Meat".into(),
        qty: 1,
        vendor: false,
    }]);
    let mut tonic = recipe("Tumpy Tonic");
    tonic.skill = "Brewing".into();
    b.recipes.push(steaks);
    b.recipes.push(tonic);
    // Seen made, never written down: the other half of the answer.
    b.observed_recipes.push(crate::bundle::ObservedRecipe {
        product: "Fishbone Earring".into(),
        skill: "Jewelry Making".into(),
        combines: 12,
        successes: 10,
        failures: 2,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();
    let observed = |s: &Store| {
        s.observed_recipes()
            .unwrap()
            .into_iter()
            .map(|o| (o.skill, o.product))
            .collect::<Vec<_>>()
    };

    let products = |s: &Store| {
        s.recipes()
            .unwrap()
            .into_iter()
            .map(|r| (r.skill, r.product, r.components.len()))
            .collect::<Vec<_>>()
    };

    s.show_unpublished(true);
    assert_eq!(
        products(&s),
        vec![
            ("Baking".to_string(), "Wolf Steaks".to_string(), 1),
            ("Brewing".to_string(), "Tumpy Tonic".to_string(), 0),
        ],
        "every skill, not one"
    );
    let earring = vec![("Jewelry Making".to_string(), "Fishbone Earring".to_string())];
    assert_eq!(observed(&s), earring);

    s.show_unpublished(false);
    assert_eq!(products(&s), vec![], "nothing is released yet");
    assert_eq!(observed(&s), vec![], "nor anything seen made");

    for m in [RecipeMark::Published, RecipeMark::Verified] {
        s.mark_recipe("Wolf Steaks", "Baking", m, true).unwrap();
        s.mark_recipe("Fishbone Earring", "Jewelry Making", m, true)
            .unwrap();
    }
    assert_eq!(observed(&s), earring);
    assert_eq!(
        products(&s),
        vec![("Baking".to_string(), "Wolf Steaks".to_string(), 1)],
        "the released one, with its component"
    );
}

#[test]
fn a_recipe_is_held_back_until_both_marks_are_on() {
    use crate::bundle::ObservedRecipe;
    use crate::store::RecipeMark;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.observed_recipes.push(ObservedRecipe {
        product: "Tumpy Tonic".into(),
        skill: "Brewing".into(),
        combines: 820,
        successes: 800,
        failures: 20,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    // The worklist sees it whatever the gate says -- it is the page whose job
    // is releasing things, so it cannot be subject to the release condition.
    let waiting = s.recipe_marks().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].product, "Tumpy Tonic");
    assert_eq!(waiting[0].combines, 820);
    assert!(!waiting[0].stated, "a log named it; nobody stated it");
    assert!(!waiting[0].released());

    let shown = |s: &Store| s.observed_for_skill("Brewing").unwrap().len();
    let counted = |s: &Store| {
        s.tradeskills()
            .unwrap()
            .iter()
            .map(|(_, n)| *n)
            .sum::<i64>()
    };

    // Locally everything shows, which is what makes the review page usable.
    s.show_unpublished(true);
    assert_eq!(shown(&s), 1);
    assert_eq!(counted(&s), 1);

    // As deployed, nothing does.
    s.show_unpublished(false);
    assert_eq!(
        shown(&s),
        0,
        "a log-found recipe is not published by being found"
    );
    assert_eq!(
        counted(&s),
        0,
        "and the count must not advertise what the page holds back"
    );

    // One mark is not enough, in either order.
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Published, true)
        .unwrap();
    assert_eq!(
        shown(&s),
        0,
        "published but unchecked is exactly what this prevents"
    );
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Published, false)
        .unwrap();
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Verified, true)
        .unwrap();
    assert_eq!(shown(&s), 0, "checked but not released stays in");

    // Both, and it is out -- and the count moves with the page rather than
    // after it.
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Published, true)
        .unwrap();
    assert_eq!(shown(&s), 1);
    assert_eq!(counted(&s), 1);
    assert!(s
        .recipe_mark("Tumpy Tonic", "Brewing")
        .unwrap()
        .unwrap()
        .released());

    // And taking either back puts it away again.
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Verified, false)
        .unwrap();
    assert_eq!(shown(&s), 0);
    assert_eq!(counted(&s), 0);
}

/// A mark survives the re-ingest that replaces the recipe it is about.
///
/// The reason marks live in `published` and not on the row: a bundle is
/// replaced wholesale every time a contributor exports, so a mark kept beside
/// the recipe would be erased by the next refresh and the site would quietly
/// un-publish everything somebody had reviewed.
#[test]
fn a_released_recipe_stays_released_through_an_ingest() {
    use crate::bundle::ObservedRecipe;
    use crate::store::RecipeMark;

    let mut s = Store::scratch().unwrap();
    let bundle = |combines: u64| {
        let mut b = Bundle::new("hammackj", 1_000);
        b.observed_recipes.push(ObservedRecipe {
            product: "Tumpy Tonic".into(),
            skill: "Brewing".into(),
            combines,
            successes: combines,
            ..Default::default()
        });
        b
    };
    s.ingest(&bundle(820), "bundle", 1_000).unwrap();
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Published, true)
        .unwrap();
    s.mark_recipe("Tumpy Tonic", "Brewing", RecipeMark::Verified, true)
        .unwrap();
    assert_eq!(s.observed_for_skill("Brewing").unwrap().len(), 1);

    // The next refresh: same recipe, more combines behind it.
    s.ingest(&bundle(900), "bundle", 2_000).unwrap();
    assert_eq!(
        s.observed_for_skill("Brewing").unwrap().len(),
        1,
        "a refresh must not un-review what somebody reviewed"
    );
    assert_eq!(s.recipe_marks().unwrap()[0].combines, 900);
}

/// A focus effect's rank is read off its name, in both the client's spellings.
///
/// The client writes ranks two ways and neither is negotiable: roman for most
/// classes — `Improved Damage III` — and arabic for the bard lines,
/// `Wind Resonance 14`. A page that grouped on the whole name would list
/// three ranks of one effect as three unrelated foci.
///
/// The third case is the one worth pinning: a name with no trailing rank is a
/// whole effect at rank 0, not the first rung of a ladder. `Minion of Hate`
/// and the three `Servant of` foci are the entire effect, and reading `Hate`
/// or `Air` as a family would file each of them under a word from the middle
/// of its own name.
#[test]
fn a_focus_rank_is_read_off_the_name_in_either_spelling() {
    use crate::store::focus_family;

    // Roman, which is most of them.
    assert_eq!(
        focus_family("Improved Damage III"),
        ("Improved Damage".into(), 3)
    );
    assert_eq!(
        focus_family("Burning Affliction I"),
        ("Burning Affliction".into(), 1)
    );
    assert_eq!(focus_family("Spell Haste II"), ("Spell Haste".into(), 2));

    // Arabic, which is the bard resonances.
    assert_eq!(
        focus_family("Wind Resonance 14"),
        ("Wind Resonance".into(), 14)
    );
    assert_eq!(
        focus_family("Brass Resonance 8"),
        ("Brass Resonance".into(), 8)
    );

    // No rank at all: the whole name is the family.
    assert_eq!(focus_family("Minion of Hate"), ("Minion of Hate".into(), 0));
    assert_eq!(
        focus_family("Servant of Fire"),
        ("Servant of Fire".into(), 0)
    );

    // A trailing word that is neither a numeral nor a roman rank stays part
    // of the name. `Air` is not rank 0 of `Servant of`.
    assert_eq!(focus_family("Servant of Air"), ("Servant of Air".into(), 0));
    // And a single word cannot be split at all.
    assert_eq!(focus_family("Tashania"), ("Tashania".into(), 0));

    // Ranks order within a family, which is what the page sorts on.
    let (fam, a) = focus_family("Improved Damage I");
    let (_, b) = focus_family("Improved Damage III");
    assert_eq!(fam, "Improved Damage");
    assert!(b > a, "III outranks I");
}

/// A raid is held back until both marks are on, and its encounters join.
///
/// The gate is the conjunction quests and recipes use, and for the same
/// reason: stating a raid and publishing one are different acts. The six on
/// file were written in a sitting and none has been read back against the
/// game.
///
/// The second half is the failure worth pinning. An encounter names a
/// creature by the bestiary's own spelling, and a near miss — `Innoruuk`
/// where the client says `Innoruuk, the Prince of Hate` — joins to nothing
/// and draws an empty row rather than an error.
#[test]
fn a_raid_is_held_back_and_its_encounters_must_join() {
    use crate::bundle::{ItemFacts, RaidRow};
    use crate::store::RaidMark;
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.creatures.push(NpcProfile {
        key: "Lady Vox".into(),
        name: "Lady Vox".into(),
        zone: "Permafrost Keep".into(),
        mode: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills: 12,
        deaths_to_it: 0,
        health_samples: 0,
        health_min: 0,
        health_median: 0,
        health_max: 0,
        max_hit: 0,
        melee: Vec::new(),
        casts: Vec::new(),
        considered: Vec::new(),
        rare: false,
        first_seen: 1,
        last_seen: 2,
        kind: None,
    });
    b.item_facts.push(ItemFacts {
        item: "Frost Giant Cloak".into(),
        slot: "Back".into(),
        classes: vec!["WAR".into()],
        ..Default::default()
    });
    b.raids.push(RaidRow {
        expansion: "Classic".into(),
        order: 1,
        raid: "Lady Vox".into(),
        zone: "Permafrost Keep".into(),
        // The second one is the near miss.
        encounters: vec!["Lady Vox".into(), "Vox".into()],
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    // The worklist sees everything, because it is the page that releases.
    let marks = s.raid_marks().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].encounters, 2);
    assert_eq!(
        marks[0].missing,
        ["Vox"],
        "the near miss is named, not ignored"
    );
    assert!(!marks[0].released());

    s.show_unpublished(true);
    assert_eq!(s.raids(&[]).unwrap().len(), 1, "locally everything shows");

    s.show_unpublished(false);
    assert!(s.raids(&[]).unwrap().is_empty(), "stated is not published");

    s.mark_raid("Lady Vox", RaidMark::Published, true).unwrap();
    assert!(
        s.raids(&[]).unwrap().is_empty(),
        "published but unverified stays in"
    );
    s.mark_raid("Lady Vox", RaidMark::Verified, true).unwrap();

    let out = s.raids(&[]).unwrap();
    assert_eq!(out.len(), 1);
    // Only the encounter that joins is drawn. `Vox` matches no creature, so
    // it contributes no row rather than an empty one.
    assert_eq!(out[0].encounters.len(), 1);
    assert_eq!(out[0].encounters[0].name, "Lady Vox");
    // The health is per mode rather than one maximum over all of them: a
    // creature's health scales with the tier, and the old single figure was
    // whichever fight had been hardest.
    assert!(
        out[0].encounters[0]
            .health
            .iter()
            .all(|h| !h.mode.is_empty()),
        "every health figure says which mode it is for"
    );

    // Taking either mark back puts it away again.
    s.mark_raid("Lady Vox", RaidMark::Verified, false).unwrap();
    assert!(s.raids(&[]).unwrap().is_empty());
}

/// The denominator is stated, and a missing piece is a gap rather than a
/// shorter set.
///
/// This is the whole reason `class_armor_slots` exists. Counting the slots
/// from the pieces on file would make every set complete by construction --
/// "3 of 3" for a set whose other four pieces nobody has photographed -- and
/// the number a reader came for is exactly the one that would be wrong.
#[test]
fn an_unphotographed_piece_is_a_gap_not_a_smaller_set() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO class_armor_slots (contributor, slot, seq) VALUES
                ('t','Head',0),('t','Chest',1),('t','Feet',2);
             INSERT INTO class_armor
                (contributor, class, set_name, set_key, expansion, sort_order)
                VALUES ('t','MNK','Testweave','testweave','Classic',1);
             INSERT INTO item_facts (contributor, item, base_key, slot, tier, source, evidence, flags, classes, races, size, skill, effects, note, lore, server, ruleset, level_needed, description, augment_slots, converts_to)
                VALUES ('t','Testweave Cap','testweave cap','Head',0,'screenshot','','','','','','','','','','','legends',0,'','','');",
        )
        .unwrap();

    let sets = store.class_armor(None).unwrap();
    assert_eq!(sets.len(), 1);
    let s = &sets[0];
    assert_eq!(s.pieces.len(), 3, "every stated slot draws a row");
    assert_eq!(s.held, 1, "one piece is on file");
    assert_eq!(s.pieces[0].item, "Testweave Cap");
    assert!(s.pieces[1].item.is_empty(), "Chest is a gap, not absent");
    assert!(s.pieces[2].item.is_empty(), "Feet is a gap, not absent");
}

/// A piece known only from an upgraded copy has been photographed.
///
/// Excluding graded readings made the page claim "nobody has photographed
/// this slot" about seven slots somebody had photographed -- the Druid set
/// has `Vermiculated Armplates +1` and no plain copy. The slot is known and
/// the piece is real; what is missing is a reading of the plain one, which
/// the page says rather than hides.
#[test]
fn a_graded_copy_still_counts_as_read() {
    let store = Store::scratch().unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO class_armor_slots (contributor, slot, seq)
                VALUES ('t','Arms',0);
             INSERT INTO class_armor
                (contributor, class, set_name, set_key, expansion, sort_order)
                VALUES ('t','DRU','Testweave','testweave','Classic',1);
             INSERT INTO item_facts (contributor, item, base_key, slot, tier, source, evidence, flags, classes, races, size, skill, effects, note, lore, server, ruleset, level_needed, description, augment_slots, converts_to)
                VALUES ('t','Testweave Armplates +1','testweave armplates','Arms',1,'screenshot','','','','','','','','','','','legends',0,'','','');",
        )
        .unwrap();

    let sets = store.class_armor(None).unwrap();
    let p = &sets[0].pieces[0];
    assert_eq!(sets[0].held, 1, "a +1 copy is a photograph of the piece");
    assert_eq!(p.item, "Testweave Armplates", "shown under its plain name");
    assert!(
        p.graded_only,
        "and marked as read only from an upgraded copy"
    );
}

/// A patch names the files that moved, or admits that nobody wrote them down.
///
/// The count and the names are stored side by side rather than the count
/// being derived, because a row imported before the names were kept has a
/// count and an empty list. The page says "recorded before the names were
/// kept" for that row and "no file moved" for a genuinely empty one, and
/// deriving the count would make those two indistinguishable.
///
/// Local files are counted and listed apart throughout: the client's own
/// logs and settings move in the game directory without the patch moving
/// them, and folding them in is what made 18 Aug read as twenty-two files
/// when ten shipped.
#[test]
fn a_patch_names_its_files_or_admits_it_cannot() {
    let mut store = Store::scratch().unwrap();
    let named = PatchRow {
        label: "named".into(),
        date: "2026-08-25".into(),
        files_changed: 2,
        files_removed: 1,
        files_local: 1,
        files: PatchFiles {
            changed: vec!["eqgame.exe".into(), "eqstr_us.txt".into()],
            removed: vec!["tss_manual.pdf".into()],
            local: vec!["debug.log".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    let counted = PatchRow {
        label: "counted".into(),
        date: "2026-08-18".into(),
        files_changed: 10,
        ..Default::default()
    };
    let file = PatchFile {
        note: String::new(),
        patches: vec![named.clone(), counted],
    };
    store.ingest_patches(&file).unwrap();

    let p = store.patch("named").unwrap().unwrap();
    assert_eq!(p.files.changed, ["eqgame.exe", "eqstr_us.txt"]);
    assert_eq!(p.files.removed, ["tss_manual.pdf"]);
    assert_eq!(p.files.local, ["debug.log"]);
    assert_eq!((p.files_changed, p.files_removed, p.files_local), (2, 1, 1));

    // A count with no names is not the same as nothing having moved, and the
    // page has to be able to tell them apart.
    let p = store.patch("counted").unwrap().unwrap();
    assert_eq!(p.files_changed, 10);
    assert!(p.files.changed.is_empty());

    // Re-reading the asset replaces a patch's files rather than adding to
    // them. `patch_files` is keyed on (label, path, kind), so a row dropped
    // from a corrected diff would otherwise survive every later import.
    let mut fewer = named;
    fewer.files.changed = vec!["eqgame.exe".into()];
    fewer.files_changed = 1;
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![fewer],
        })
        .unwrap();
    let p = store.patch("named").unwrap().unwrap();
    assert_eq!(p.files.changed, ["eqgame.exe"]);
}

/// An announcement and its diff are one patch, and only one row.
///
/// The announcement is published on patch day and lands under a label that is
/// the bare date, because `tools/import-patch-notes.py` places notes by date
/// and no snapshot exists yet --- the patch has not been applied. The diff
/// arrives afterwards under the snapshot's label. This ingest is additive by
/// label, so before this both rows survived and `/patches` listed 9 September
/// twice: one with the announcement and an empty diff, one with 34 changed
/// files and no name.
///
/// The `previous = ''` guard is the whole safety of it. 25 August had two real
/// patches, and neither may clear the other.
///
/// The delete was new SQL and the guard is a comparison against the empty
/// string on a column PostgreSQL may hold as NULL, which is the shape that
/// passed on SQLite and did nothing on the server.
#[test]
fn a_diff_clears_the_announcement_only_row_for_its_date() {
    let mut store = Store::scratch().unwrap();
    let announced = PatchRow {
        label: "2026-09-09".into(),
        date: "2026-09-09".into(),
        name: "EverQuest Legends Update - 09/09/2026".into(),
        notes: "Servers will come down on Wednesday.".into(),
        ..Default::default()
    };
    // Two real patches on one day, to prove they survive each other.
    let morning = PatchRow {
        label: "2026-08-25-post-patch".into(),
        date: "2026-08-25".into(),
        previous: "2026-08-25-pre-patch".into(),
        files_changed: 10,
        ..Default::default()
    };
    let evening = PatchRow {
        label: "2026-08-25-post-patch-2".into(),
        date: "2026-08-25".into(),
        previous: "2026-08-25-pre-patch-2".into(),
        files_changed: 5,
        ..Default::default()
    };
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![announced, morning, evening],
        })
        .unwrap();
    assert!(
        store.patch("2026-09-09").unwrap().is_some(),
        "the announcement is on file"
    );

    let diffed = PatchRow {
        label: "2026-09-09-post-patch".into(),
        date: "2026-09-09".into(),
        previous: "2026-09-09-pre-patch".into(),
        files_changed: 34,
        files: PatchFiles {
            changed: vec!["dbstr_us.txt".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![diffed],
        })
        .unwrap();

    // Read back through the list, because a delete that only the writer can
    // see is not a fix --- and not through `patch()`, which resolves a bare
    // date onto the day's row and so answers even when the row is gone.
    let rows = store.patch_summaries().unwrap();
    let on_the_day: Vec<_> = rows.iter().filter(|r| r.date == "2026-09-09").collect();
    assert_eq!(on_the_day.len(), 1, "9 September is listed once");
    assert_eq!(on_the_day[0].label, "2026-09-09-post-patch");

    let p = store.patch("2026-09-09-post-patch").unwrap().unwrap();
    assert_eq!(p.files_changed, 34);
    assert_eq!(p.files.changed, ["dbstr_us.txt"]);
    // And the day with two real patches still has two.
    assert!(store.patch("2026-08-25-post-patch").unwrap().is_some());
    assert!(store.patch("2026-08-25-post-patch-2").unwrap().is_some());
}

/// A date stopped being an address the day two patches shared one.
///
/// 25 Aug 2026 had a morning patch and an evening one. `patch()` is reached
/// from links that are now written with the label, but older links -- and
/// anything a reader typed -- still carry a date, so both have to resolve and
/// the label has to win. The `LIMIT 1` was there before either mattered, and
/// with two rows on a date it answered with whichever the planner reached
/// first, which is not a thing to leave in a URL.
#[test]
fn a_label_beats_a_date_that_two_patches_share() {
    let mut store = Store::scratch().unwrap();
    let day = |label: &str, files: u32| PatchRow {
        label: label.into(),
        date: "2026-08-25".into(),
        files_changed: files,
        ..Default::default()
    };
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![
                day("2026-08-25-post-patch", 10),
                day("2026-08-25-post-patch-2", 5),
                PatchRow {
                    label: "2026-08-18-post-patch".into(),
                    date: "2026-08-18".into(),
                    files_changed: 10,
                    ..Default::default()
                },
            ],
        })
        .unwrap();

    // Each label reaches its own patch, which is the whole point.
    let evening = store.patch("2026-08-25-post-patch-2").unwrap().unwrap();
    assert_eq!(evening.files_changed, 5);
    let morning = store.patch("2026-08-25-post-patch").unwrap().unwrap();
    assert_eq!(morning.label, "2026-08-25-post-patch");

    // A bare date still answers, the same one every time.
    let by_date = store.patch("2026-08-25").unwrap().unwrap();
    assert_eq!(by_date.label, "2026-08-25-post-patch");
    assert_eq!(
        store.patch("2026-08-25").unwrap().unwrap().label,
        by_date.label
    );

    // A date nobody patched on is still a miss rather than the nearest row.
    assert!(store.patch("2026-08-20").unwrap().is_none());
}

/// What the client calls things, when the two snapshots both kept the table.
///
/// `eqstr_us.txt` holds every string the game prints, the name of every skill
/// among them, so a rename there is a rename on this site. It was
/// fingerprinted and not kept until 25 Aug 2026, which is why a patch can
/// carry no strings at all and why that is a distinct state from a patch
/// where nothing was renamed -- the page says so rather than showing an
/// absence.
#[test]
fn a_patch_records_what_the_client_renamed() {
    let mut store = Store::scratch().unwrap();
    let row = PatchRow {
        label: "spoke".into(),
        date: "2026-08-26".into(),
        strings_added: vec![PatchString {
            id: 99001,
            text: "Murderbee".into(),
        }],
        strings_removed: vec![PatchString {
            id: 6032,
            text: "Save Changes".into(),
        }],
        strings_changed: vec![PatchStringChange {
            id: 6031,
            was: "Modify Benefits".into(),
            now: "Modify Guild Benefits".into(),
        }],
        ..Default::default()
    };
    let silent = PatchRow {
        label: "silent".into(),
        date: "2026-08-18".into(),
        files_changed: 1,
        files: PatchFiles {
            changed: vec!["eqstr_us.txt".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![row, silent],
        })
        .unwrap();

    let p = store.patch("spoke").unwrap().unwrap();
    assert_eq!(p.strings_added, [(99001, "Murderbee".to_string())]);
    assert_eq!(p.strings_removed, [(6032, "Save Changes".to_string())]);
    assert_eq!(
        p.strings_changed,
        [(
            6031,
            "Modify Benefits".to_string(),
            "Modify Guild Benefits".to_string()
        )]
    );

    // The file moved and nothing here can say what in it did. That is the
    // state the page has a sentence for, and it is not the same as a patch
    // that renamed nothing.
    let p = store.patch("silent").unwrap().unwrap();
    assert!(p.strings_changed.is_empty());
    assert_eq!(p.files.changed, ["eqstr_us.txt"]);
}

/// The seventeen fields a tooltip states that had nowhere to land.
///
/// The export named them every run — "no home in ItemFacts and were not
/// carried" — so a bag's capacity, a bow's range and the deity a paladin item
/// is restricted to were transcribed by hand off a screenshot and then
/// dropped on the way in. This asserts the whole round trip, because the
/// failure mode is silent at every hop: a missing column, an unwritten
/// param, or an unread one all look like an item that simply has no capacity.
///
/// `container` is deliberately not among them. 11 readings state "CLOSED"
/// and one states `true`, so it is either the container's state or whether
/// the item is one, and adding a field before that is settled is how the
/// `extra` map's whole warning gets ignored.
#[test]
fn a_tooltip_keeps_the_seventeen_fields_it_used_to_drop() {
    use crate::bundle::{GrantedEffect, ItemFacts};
    let mut store = Store::scratch().unwrap();
    let mut bundle = Bundle::new("hammackj", 1_000);
    bundle.item_facts.push(ItemFacts {
        item: "Huge Bag of Holding".into(),
        container: "CLOSED".into(),
        value_text: "3 platinum 4 gold 2 silver 9 copper".into(),
        type_line: "Shield".into(),
        upgradeable: Some(true),
        tier_progress: "10 / 10".into(),
        tier_observed: Some(3),
        tier_note: "the window's Tier line read 3".into(),
        capacity: Some(10),
        size_capacity: "LARGE".into(),
        weight_reduction: Some(100),
        backstab_dmg: Some(5),
        fire_dmg: Some(4),
        cold_dmg: Some(1),
        range: Some(125),
        deities: vec!["Tunare".into(), "Karana".into()],
        socket_note: "only Focus and Worn sockets at +3".into(),
        granted_effects: vec![GrantedEffect {
            effect: "Focus Effect: Spell Haste I".into(),
            by: "Gilded Cloth".into(),
            slot: "Focus".into(),
        }],
        ..Default::default()
    });
    store.ingest(&bundle, "b1", 1_000).unwrap();

    let f = &store.item_facts("Huge Bag of Holding").unwrap()[0];
    assert_eq!(f.value_text, "3 platinum 4 gold 2 silver 9 copper");
    assert_eq!(f.type_line, "Shield");
    assert_eq!(f.upgradeable, Some(true));
    assert_eq!(f.tier_progress, "10 / 10");
    assert_eq!(f.tier_observed, Some(3));
    assert!(f.tier_note.starts_with("the window's Tier line"));
    assert_eq!((f.capacity, f.weight_reduction), (Some(10), Some(100)));
    assert_eq!(f.container, "CLOSED");
    assert_eq!(f.size_capacity, "LARGE");
    assert_eq!(
        (f.backstab_dmg, f.fire_dmg, f.cold_dmg),
        (Some(5), Some(4), Some(1))
    );
    assert_eq!(f.range, Some(125));
    // Joined and split like `classes` and `races`, so a second deity is not
    // silently the tail of the first. Sorted on the way back out, as those
    // two are — the reader's order, not the window's.
    assert_eq!(f.deities, ["Karana", "Tunare"]);
    assert_eq!(f.socket_note, "only Focus and Worn sockets at +3");
    assert_eq!(f.granted_effects.len(), 1);
    assert_eq!(f.granted_effects[0].by, "Gilded Cloth");

    // A reading stating none of them keeps saying none: absent has to stay
    // distinguishable from zero, which is the whole discipline here.
    let mut plain = Bundle::new("hammackj", 1_000);
    plain.item_facts.push(ItemFacts {
        item: "Rusty Dagger".into(),
        ..Default::default()
    });
    store.ingest(&plain, "b2", 1_001).unwrap();
    let f = &store.item_facts("Rusty Dagger").unwrap()[0];
    assert_eq!((f.capacity, f.range, f.backstab_dmg), (None, None, None));
    assert!(f.container.is_empty());
    assert!(f.deities.is_empty() && f.granted_effects.is_empty());
}
