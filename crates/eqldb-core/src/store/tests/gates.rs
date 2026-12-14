//! Every read reaches rows behind the gate and in front of it.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// One fixture, and every read the site makes asked of it.
///
/// This began as the port's parity test: the same bundles ingested into
/// SQLite and PostgreSQL and every reading compared as the view struct the
/// site renders. SQLite is gone, so what is left is the half that was never
/// about the comparison --- each read has to run on PostgreSQL and reach a
/// row, or say below that it is not meant to.
#[test]
fn every_read_reaches_rows_behind_the_gate_and_in_front_of_it() {
    let mut store = Store::scratch().unwrap();

    // Enough of a bundle to reach the parts of the store the port changed
    // most: a consider, whose levels are unpacked into `consider_levels`; a
    // `Hunter of` achievement, whose requirements are unpacked into
    // `achievement_requirements` and read back by the hunters CTE; and a
    // vendor, so an item page has a price as well as a drop.
    let rich = |who: &str, looted: u64, kills: u64| {
        let mut b = bundle_with(who, looted, kills);
        b.considers.push(crate::bundle::Consider {
            creature: "a decaying skeleton".into(),
            levels: vec![
                crate::bundle::ConsiderLevel { level: 8, times: 3 },
                crate::bundle::ConsiderLevel {
                    level: 11,
                    times: 1,
                },
            ],
            rare: false,
            ..Default::default()
        });
        b.achievements.push(crate::bundle::Achievement {
            name: "Hunter of Befallen".into(),
            category: "Exploration".into(),
            requirements: vec![
                "a decaying skeleton".into(),
                "(Optional) Lord Nagafen".into(),
            ],
            ..Default::default()
        });
        b.vendors.push(crate::bundle::VendorRow {
            item: "Rusty Dagger".into(),
            merchant: "Merchant Vola".into(),
            zone: "Befallen".into(),
            unit_copper: 12,
            bought: 2,
            quoted: 2,
            last_bought: 2,
        });
        b
    };

    store.ingest(&rich("hammackj", 3, 40), "b1", 10).unwrap();
    store
        .ingest(&rich("someone-else", 5, 60), "b2", 20)
        .unwrap();
    // A patch, because a bundle does not carry one and without this the
    // `patches` and `patch_summaries` comparisons below were `[]` against
    // `[]` -- green, and evidence of nothing. Two spells changed, one of
    // them in two fields, so the grouped counts have something to disagree
    // about.
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![PatchRow {
                label: "parity".into(),
                date: "2026-08-25".into(),
                files_changed: 2,
                // Filled, so the `patches`, `patch` and `patch_summaries`
                // comparisons below actually carry the column across both
                // engines. An empty string reads the same on either and would
                // prove nothing -- which is the exact shape this whole fixture
                // exists to stop, and a column added to `schema.pg.sql` and
                // not to `migrate.rs` would sail past an empty one.
                notes: "Servers are up.\n\n- Fixed a crash in the bazaar".into(),
                spells_added: vec![PatchSpell {
                    id: 1,
                    name: "Alpha".into(),
                }],
                spells_changed: vec![
                    PatchSpellChange {
                        id: 2,
                        name: "Beta".into(),
                        changes: vec![
                            PatchChange {
                                field: "mana".into(),
                                said: "1 -> 2".into(),
                            },
                            PatchChange {
                                field: "range".into(),
                                said: "3 -> 4".into(),
                            },
                        ],
                    },
                    PatchSpellChange {
                        id: 3,
                        name: "Gamma".into(),
                        changes: vec![PatchChange {
                            field: "mana".into(),
                            said: "5 -> 6".into(),
                        }],
                    },
                ],
                strings_changed: vec![PatchStringChange {
                    id: 9,
                    was: "a".into(),
                    now: "b".into(),
                }],
                achievements_added: vec![PatchAchievement {
                    id: 8,
                    name: "Ach".into(),
                    points: 5,
                }],
                ..Default::default()
            }],
        })
        .unwrap();

    // Everything a bundle can carry, as a third contributor. Without it
    // eighteen of the twenty-six `runs!` comparisons below were `[]` against
    // `[]` --- abilities, class armour, factions, quests, raids, servers,
    // skills and the tradeskills among them --- all green, none of them
    // having read a row on either engine. The fixture above was built to
    // reach the parts the port changed most, which it does; it was never a
    // statement about what the *rest* of the store had been asked.
    store
        .ingest(&a_bundle_of_everything::everything("everything"), "b3", 30)
        .unwrap();
    // `characters` reads `character_snapshots`, and a bundle never carries
    // one -- so it was `[]` against `[]`, and the GROUP BY that once turned two characters into one had never run on
    // PostgreSQL. Two snapshots of two characters, so the grouping has
    // something to get wrong.
    store
        .load_profile(&dump("Corwin", 100, &[("Primary", "Rusty Dagger")]))
        .unwrap();
    store
        .load_profile(&dump("Soandso", 200, &[("Head", "Rusty Dagger")]))
        .unwrap();
    // The client's spell file. No bundle carries one --- it ships with
    // the game and `worker.sh --client` loads it --- so `spells` was `[]`
    // against `[]`, and the search, the class filter and the level sort
    // had never been compared across the engines at all.
    //
    // Two classes on one spell and one on the other, so `class_count`,
    // the `spell_classes` join and the min-level the loader derives each
    // have something to differ over.
    let mut a = spell_named(1, "Burst of Flame");
    a.classes = [("Magician".to_string(), 4i64), ("Wizard".to_string(), 8i64)]
        .into_iter()
        .collect();
    a.expansion = "Original".into();
    let mut b = spell_named(2, "Gate");
    b.classes = [("Druid".to_string(), 20i64)].into_iter().collect();
    b.expansion = "Ruins of Kunark".into();
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            spells: vec![a, b],
        })
        .unwrap();

    // Release what the fixture contributed. Without this the gate is
    // closed over everything and `quests`, `raids`, `tradeskills`,
    // `tradeskill` and `recipe` all answered `[]` on both engines --- the
    // public branch of the gate, which is the one production runs, had
    // never been compared with a row behind it.
    //
    // Not everything: `The Longer Errand` stays unreleased, so the two
    // passes below have something to differ about and the gate is shown
    // to be doing its job rather than merely being present.
    store.publish_quest("The Errand", true).unwrap();
    store.verify_quest("The Errand", true).unwrap();
    store
        .mark_raid("Plane of Sky", RaidMark::Published, true)
        .unwrap();
    store
        .mark_raid("Plane of Sky", RaidMark::Verified, true)
        .unwrap();
    store
        .mark_recipe("Iron Ration", "Baking", RecipeMark::Published, true)
        .unwrap();
    store
        .mark_recipe("Iron Ration", "Baking", RecipeMark::Verified, true)
        .unwrap();

    /// Every read below, asked of the store and required to reach a row.
    ///
    /// A function rather than a straight line of assertions because it is run
    /// twice: once with the publication gate closed, which is what the public
    /// site serves, and once open, which is what an editor sees. Those are not
    /// one query with two answers --- `published_only`, `raid_gate` and
    /// `RecipeGate::on` each return either a predicate or an empty string, so
    /// the gate builds two different statements and only the closed one was
    /// ever read here.
    ///
    /// That is the shape `/recipe-builder` failed in: the gate that kept a
    /// page from production kept it out of every check as well, and the SQL
    /// behind it first ran on PostgreSQL in front of a person.
    ///
    /// `when` names the pass, so a failure says which of the two statements
    /// came back empty rather than leaving it to be worked out.
    fn compare(store: &Store, when: &str) {
        /// Whether a `Debug` rendering is of something rather than of nothing.
        ///
        /// `reaches!` used to assert `!a.is_empty()` on this string, which is always
        /// true: a `Vec` renders as `[]`, which is two characters. Six reads were
        /// passing that guard over no rows at all --- `zones`, `characters`,
        /// `zone_levels`, `recently_filled`, `spells` and `items_where: by id`
        /// --- which is the very defect `reaches!` was written to prevent, sitting
        /// inside the macro meant to prevent it.
        ///
        /// A list of renderings rather than a trait bound, because the calls
        /// return two dozen unrelated types and the question being asked is about
        /// the answer, not the type. Anything not named here is taken as data,
        /// which is the direction to fail in: a false pass here costs a test that
        /// proves less than it says, and a false failure costs a fixture row.
        fn reached_data(rendered: &str) -> bool {
            !matches!(rendered.trim(), "[]" | "{}" | "None" | "0" | "Some([])" | "([], 0)")
                // The two that render a wrapper around nothing. Named in full so
                // that a struct gaining a field stops matching and the read is
                // looked at again rather than quietly re-admitted.
                && rendered != "ItemList { rows: [], total: 0 }"
                && rendered != "BestInSlot { slots: [], scored: 0, graded_only: 0 }"
        }

        macro_rules! reaches {
            ($what:literal, |$s:ident| $call:expr) => {{
                let a = {
                    let $s = store;
                    format!("{:?}", $call)
                };
                assert!(reached_data(&a), "{} reached no rows {when}: {a}", $what);
            }};
        }

        reaches!("item", |s| s.item("Rusty Dagger", None).unwrap());
        reaches!("zone", |s| s.zone("Befallen").unwrap());
        reaches!("search", |s| s.search("dagger", 50, &[], 20).unwrap());
        reaches!("search: a creature", |s| s
            .search("skeleton", 50, &[], 20)
            .unwrap());
        reaches!("items_wanted", |s| s.items_wanted().unwrap());
        reaches!("zone_levels", |s| s.zone_levels().unwrap());
        reaches!("characters", |s| s.characters().unwrap());
        // The credit on /about. Its statement was rewritten to group the
        // bundles before asking the fourteen-table question rather than
        // after, and the ordering is `MAX(ingested_at) DESC` over a CTE --
        // an aggregate moved out of the ORDER BY, which is exactly the sort
        // of rewrite SQLite and PostgreSQL disagreed about.
        reaches!("contributors", |s| s.contributors().unwrap());
        reaches!("sections", |s| s.sections(50, &[]).unwrap());
        // The nav's cheap half. `present` is a different set of SQL from
        // `sections` -- UNION ALL under EXISTS rather than COUNT over UNION --
        // so it is read in its own right, and then held against the counts
        // it is supposed to agree with. A rewrite that
        // stops at the first row can only be trusted while it finds the same
        // rows the count does.
        reaches!("present", |s| s.present(50, &[]).unwrap());
        assert_eq!(
            store.present(50, &[]).unwrap(),
            store.sections(50, &[]).unwrap().present(),
            "the nav's EXISTS rewrite disagrees with the counts, {when}"
        );
        reaches!("items_where", |s| s
            .items_where("", "", &[], &[], &[], &[], &[], &[], "name", false, 50, 0)
            .unwrap());
        // The alphabet, which orders by `k` rather than by the name it shows.
        // This is the sort that changed when the key took over from the
        // name.
        reaches!("items_where: by name descending", |s| s
            .items_where("", "", &[], &[], &[], &[], &[], &[], "name", true, 50, 0)
            .unwrap());
        reaches!("items_where: by id", |s| s
            .items_where("1", "", &[], &[], &[], &[], &[], &[], "name", false, 50, 0)
            .unwrap());
        // Both halves of the front page's "what is new here". `recently_filled`
        // is new SQL, and new SQL is SQLite-only until a PostgreSQL test *reads*
        // it -- writing it here and reading it only in the suite above is how
        // `rowid` passed 420 tests and failed on the first real box.
        reaches!("recent_items", |s| s.recent_items(10).unwrap());
        reaches!("recently_filled", |s| s.recently_filled(10).unwrap());
        reaches!("quests_without_steps", |s| s
            .quests_without_steps()
            .unwrap());
        reaches!("npc_page_keys", |s| s.npc_page_keys().unwrap());
        // And the narrowed forms, which are new SQL: a filter written outside
        // the union for PostgreSQL to push into the arms. The thing to hold is
        // that it answers what the whole set would have, cut to what was
        // asked.
        reaches!("item_pages_among", |s| {
            let want = s
                .item_page_keys()
                .unwrap()
                .into_iter()
                .take(20)
                .chain(["nothing on file".to_string()])
                .collect();
            s.item_pages_among(&want).unwrap()
        });
        reaches!("npc_pages_among", |s| {
            let want = s
                .npc_page_keys()
                .unwrap()
                .into_iter()
                .take(20)
                .chain(["nothing on file".to_string()])
                .collect();
            s.npc_pages_among(&want).unwrap()
        });
        reaches!("zone_pages_among", |s| {
            let want = s
                .zone_page_keys()
                .unwrap()
                .into_iter()
                .take(20)
                .chain(["nothing on file".to_string()])
                .collect();
            s.zone_pages_among(&want).unwrap()
        });
        reaches!("creature", |s| s
            .creature("a decaying skeleton", None, None, None)
            .unwrap());
        reaches!("zones", |s| s.zones().unwrap());
        // And the names alone, which `/achievements` reads to link the zone
        // an achievement's prose names. It drops the fourth arm of the union
        // above on the argument that the arm can add no group and win no
        // `MIN(zone)` -- so the thing to hold is that the two sets are the
        // same, and not only that this one answers.
        // The clickies page. New SQL, so it is read here rather than trusted
        // because the SQLite tests pass -- and it reads `item_effects`,
        // `item_facts.granted_effects` and the spell join in one call.
        reaches!("click_items", |s| s
            .click_items("", "", &[])
            .unwrap()
            .into_iter()
            .map(|c| (
                c.item,
                c.slot,
                c.classes,
                c.augment,
                c.base_reading,
                c.effects
                    .iter()
                    .map(|e| (e.spell_id, e.spell.clone(), e.read.clone()))
                    .collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>());
        reaches!("click_effects", |s| s.click_effects().unwrap());
        // Filtered, which is a different statement's worth of Rust and the
        // half a reader actually uses.
        reaches!("click_items: must equip", |s| s
            .click_items("Gate", "must", &["Warrior".to_string()])
            .unwrap()
            .into_iter()
            .map(|c| c.item)
            .collect::<Vec<_>>());
        reaches!("granted_clicks", |s| s
            .granted_clicks()
            .unwrap()
            .into_iter()
            .map(|g| (g.item, g.by, g.effect))
            .collect::<Vec<_>>());
        reaches!("zone_names", |s| {
            let names = s.zone_names().unwrap();
            let mut from_rollup: Vec<String> =
                s.zones().unwrap().into_iter().map(|z| z.name).collect();
            from_rollup.sort();
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(
                sorted, from_rollup,
                "the names alone are the names the rollup gives"
            );
            names
        });
        // The link dictionary /achievements is built from. It has a
        // materialised CTE and two partial indexes under it, and both are
        // engine-visible: PostgreSQL's fence behaves differently from
        // SQLite's, and a partial index whose predicate does not match the
        // filter is silently not used. Nothing here would fail on that --
        // it would just be slow -- but a fence that changed the *rows* is
        // exactly what this catches.
        reaches!("creature_names", |s| s.creature_names().unwrap());
        reaches!("creature_list", |s| s
            .creature_list("", "", &[], 200, 0)
            .unwrap());
        reaches!("achievements", |s| s.achievements(&[]).unwrap());
        reaches!("spells", |s| s
            .spells(
                "",
                &[],
                true,
                false,
                SpellSort::Level,
                &[],
                None,
                Some(50),
                50,
                0
            )
            .unwrap());

        // A lookup for something this fixture does not have, which `reaches!`
        // would reject for reaching no rows.
        //
        // The same read, and the opposite assertion: the answer must be
        // empty. Two things come out of saying it that way
        // rather than leaving the read among the others.
        //
        // The first is that the emptiness becomes a claim somebody made. When
        // an empty answer was merely tolerated, eighteen reads here were
        // comparing `[]` against `[]` --- factions, quests, raids, servers,
        // skills, the tradeskills, the expansion page --- every one of them
        // green, none of them having touched a row on either engine. There is
        // now nowhere for a read to sit and prove nothing: it either reaches
        // data or it says here that it is not meant to.
        //
        // The second is that the miss is worth testing in its own right. The
        // failure this test exists to catch is not a difference in rows; it is
        // SQL that SQLite accepts and PostgreSQL refuses, and that arrives as
        // an error from the call however few rows come back.
        // `/expansion/everquest` returned 500 in production for exactly that
        // --- `subquery uses ungrouped column "r.zone_key" from outer query`,
        // a bare EXISTS in a grouped select list --- and the read was not one
        // this test made at all.
        macro_rules! misses {
            ($what:literal, |$s:ident| $call:expr) => {{
                let a = {
                    let $s = store;
                    format!("{:?}", $call)
                };
                assert!(
                    !reached_data(&a),
                    "{} was asked for something the fixture does not have and \
                     found {a} {when}. Either the fixture gained it, in which \
                     case this belongs with the reads above, or the lookup is \
                     matching more than it should.",
                    $what
                );
            }};
        }

        reaches!("expansions", |s| s.expansions("2026-11-12").unwrap());
        reaches!("expansion", |s| s
            .expansion("EverQuest", "2026-11-12")
            .unwrap());
        misses!("expansion: unknown", |s| s
            .expansion("no such expansion", "2026-11-12")
            .unwrap());
        // The clickies filter, asked for an effect nothing carries. Up with
        // the reads it belongs to would be before `misses!` is declared ---
        // `macro_rules!` is textually scoped --- so it sits here.
        misses!("click_items: an effect nothing carries", |s| s
            .click_items("Nothing At All", "", &[])
            .unwrap()
            .into_iter()
            .map(|c| c.item)
            .collect::<Vec<_>>());
        reaches!("factions", |s| s.factions().unwrap());
        // A faction the fixture actually moves, and then one it does not.
        // This asked only for "Befallen" --- a zone, not a faction --- so it
        // had never read a `faction_hits` row on either engine.
        reaches!("faction", |s| s.faction("Knights of Truth").unwrap());
        misses!("faction: unknown", |s| s.faction("Befallen").unwrap());
        reaches!("quests", |s| s.quests().unwrap());
        reaches!("quest", |s| s.quest("The Errand").unwrap());
        misses!("quest: unknown", |s| s.quest("nonesuch").unwrap());
        reaches!("achievement", |s| s
            .achievement("Hunter of Befallen", &[])
            .unwrap());
        reaches!("aa", |s| s.aa("Innate Strength").unwrap());
        misses!("aa: unknown", |s| s.aa("nonesuch").unwrap());
        reaches!("abilities", |s| s.abilities().unwrap());
        reaches!("ability", |s| s.ability("Taunt").unwrap());
        misses!("ability: unknown", |s| s.ability("nonesuch").unwrap());
        reaches!("skills", |s| s.skills(&[]).unwrap());
        reaches!("skill", |s| s.skill("Baking", 50, &[]).unwrap());
        misses!("skill: unknown", |s| s.skill("nonesuch", 50, &[]).unwrap());
        reaches!("tradeskills", |s| s.tradeskills().unwrap());
        reaches!("tradeskill", |s| s.tradeskill("Baking").unwrap());
        // By the id the store gave it, read back from the list rather than
        // written down here: the id is derived, and a literal in the test
        // would be a second implementation of how it is derived.
        reaches!("recipe", |s| {
            let id = s
                .tradeskill("Baking")
                .unwrap()
                .first()
                .map(|r| r.id.clone());
            id.map(|id| s.recipe(&id).unwrap())
        });
        misses!("recipe: unknown", |s| s.recipe("1").unwrap());
        reaches!("patches", |s| s.patches().unwrap());
        // The grouped counts behind both list pages. `SUM(CASE ...)` returns a
        // different type on the two engines if it is written carelessly, and
        // `COUNT(DISTINCT CASE ... END)` is the kind of expression that is easy to
        // get agreeing on paper and not in practice.
        reaches!("patch_summaries", |s| s.patch_summaries().unwrap());
        reaches!("patch", |s| s.patch("2026-08-25").unwrap());
        misses!("patch: unknown", |s| s.patch("2026-01-01").unwrap());
        reaches!("servers", |s| s.servers().unwrap());
        reaches!("census", |s| s.census().unwrap());
        // And the census taken beside a `Sections`, which is what every page
        // that draws a nav uses. It reads four of its figures out of the
        // `Sections` instead of re-deriving them, so the thing to prove is
        // that it lands on the same numbers as the query it replaced.
        reaches!("census_beside", |s| {
            let sec = s.sections(50, &[]).unwrap();
            let beside = s.census_beside(&sec).unwrap();
            assert_eq!(
                beside,
                s.census().unwrap(),
                "the census beside a Sections is the census"
            );
            beside
        });
        reaches!("raids", |s| s.raids(&[]).unwrap());
        reaches!("class_armor", |s| s.class_armor(None).unwrap());
        reaches!("best_in_slot", |s| s
            .best_in_slot(&[], 3, false, Ranking::Everything)
            .unwrap());
        // And the narrow ranking, which is not the same SQL: it carries a
        // correlated `EXISTS ... IN (…)` into both denominators. Reading it here
        // rather than trusting it because the write passed — a `rowid` once
        // cleared 420 tests on SQLite and failed on the first PostgreSQL page.
        reaches!("best_in_slot: stamina", |s| s
            .best_in_slot(&[], 3, false, Ranking::Stamina)
            .unwrap());
        reaches!("page_keys", |s| {
            let mut k = s.page_keys(&[]).unwrap();
            k.sort();
            k
        });
    }

    compare(&store, "with the gate closed");
    store.show_unpublished(true);
    compare(&store, "with the gate open");
}
