//! Ingesting a bundle: what it replaces, what it may not empty, and what it
//! refuses; abilities, grants and character snapshots.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// A skill nobody has practised still gets the client's spelling.
///
/// Three sources can name a skill and they are tried in order: a weapon's
/// tooltip, `eqstr_us.txt` via the skill-up lines, then an ability of the
/// same name. Only if none of them reached it does the hand-written
/// decoder table in `spells.rs` answer, and that table is lower-case
/// throughout -- so `/skill/Backstab` published `backstab` for want of a
/// single skill-up line in any log.
#[test]
fn a_skill_named_only_by_an_ability_is_not_published_lower_case() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.sources = Some(vec!["abilities".into()]);
    b.abilities = vec![crate::bundle::Ability {
        name: "Backstab".into(),
        description: vec!["This ability stabs your current target.".into()],
        ..Default::default()
    }];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let page = store
        .skill("Backstab", 50, &[])
        .unwrap()
        .expect("the page exists");
    assert_eq!(
        page.name, "Backstab",
        "not the decoder table's lower-case form"
    );
    assert_eq!(
        page.at_least, 0,
        "and it claims no ceiling, having seen none"
    );

    let listed = store.skills(&[]).unwrap();
    let row = listed
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case("Backstab"));
    assert_eq!(row.map(|r| r.name.as_str()), Some("Backstab"));
}

/// The recipe book survives an export that was never given one.
///
/// The case that makes this different from every other guarded table: an
/// export with no recipe file does not produce an *empty* book, it falls back
/// to the embedded EQTraders crawl, and the game filter leaves one recipe
/// standing. So the bundle arrives looking like a real, small answer rather
/// than like an absence — which is exactly how a config mistake nearly took
/// 3,848 recipes out of the database, caught only by somebody comparing two
/// bundles by hand.
///
/// It survives twice over now. The guard is still checked below, and behind
/// it the ingest no longer empties `recipes` for anyone -- so the third run,
/// which used to replace the book and does not any more, is the sentence this
/// whole refactor is about.
#[test]
fn a_bundle_that_read_no_recipe_file_does_not_empty_the_book() {
    let mut store = Store::scratch().unwrap();
    let mut full = Bundle::new("someone", 1_000);
    full.sources = Some(vec!["recipes".into()]);
    full.recipes = vec![recipe("Iron Ration"), recipe("Bandages")];
    store.ingest(&full, "bundle-1", 1_000).unwrap();
    assert_eq!(rows(&store, "recipes"), 2);

    // The next run consulted no recipe file, so its single fallback recipe is
    // not a statement about the book and must not replace it.
    let mut fallback = Bundle::new("someone", 2_000);
    fallback.sources = Some(vec!["consider".into()]);
    fallback.recipes = vec![recipe("Fishing Grubs")];
    store.ingest(&fallback, "bundle-2", 2_000).unwrap();
    assert_eq!(
        rows(&store, "recipes"),
        3,
        "the book was replaced by a fallback"
    );

    // And a run that did read one no longer replaces it either. A recipe file
    // is what this exporter could see; it was never a census of the game.
    let mut stated = Bundle::new("someone", 3_000);
    stated.sources = Some(vec!["recipes".into()]);
    stated.recipes = vec![recipe("Fishing Grubs")];
    store.ingest(&stated, "bundle-3", 3_000).unwrap();
    assert_eq!(rows(&store, "recipes"), 3, "a re-read emptied the book");
}

pub(crate) fn recipe(product: &str) -> eqlparser_core::recipe::Recipe {
    eqlparser_core::recipe::Recipe {
        product: product.to_string(),
        skill: "Baking".into(),
        game: crate::bundle::SITE_GAME,
        yields: None,
        trivial: None,
        containers: Vec::new(),
        components: None,
        notes: Vec::new(),
    }
}

/// The two repositories have to agree about which tables a complete bundle
/// empties.
///
/// One decides what the ingest *does* and the other decides what the
/// inspector *says* it will do, and a table on one list and not the other is
/// a bundle previewed as harmless that deletes, or the reverse. The preview
/// is the only thing standing between a hand-made bundle and 3,303 rows,
/// which is not a hypothetical.
///
/// Stated as a partition rather than as two lists: every table an ingest
/// knows is either cleared by a complete bundle or named in `NEVER_CLEARED`,
/// never both and never neither. That is the form that fails when a table is
/// *added* -- the failure the old per-table apparatus could not catch,
/// because its default for a table nobody had thought about was to allow the
/// clear.
#[test]
fn the_ingest_and_the_inspector_agree_about_what_a_complete_bundle_clears() {
    for t in crate::store::INGEST_CLEARS {
        assert!(
            !crate::bundle::NEVER_CLEARED.contains(t),
            "{t} is on both lists: the ingest clears it and the preview says it never is"
        );
    }
    for t in crate::bundle::NEVER_CLEARED {
        assert!(
            !crate::store::INGEST_CLEARS.contains(t),
            "{t} is never cleared and the ingest empties it anyway"
        );
    }
    // Neither list may miss a table the ingest actually knows about.
    // `TABLE_SOURCES` is documentation now, but it is still the closest thing
    // to an enumeration of what a bundle can carry, and a table absent from
    // both lists is one nobody has decided about.
    //
    // Two are exempt, and both for the same reason: they are registries about
    // the *game* rather than claims by a contributor, so their rows carry no
    // `contributor` column and a per-contributor clear is not a thing that
    // could be done to them. `zone_roster` is replaced wholesale when a
    // bundle states one; `item_ids` only ever gains rows. Named here rather
    // than skipped silently, because "this table has no contributor column"
    // is a real answer to what a complete bundle does to it and "nobody
    // decided" is not.
    for (t, _) in crate::bundle::TABLE_SOURCES {
        if matches!(*t, "zone_roster" | "item_ids") {
            continue;
        }
        assert!(
            crate::store::INGEST_CLEARS.contains(t) || crate::bundle::NEVER_CLEARED.contains(t),
            "{t} is on neither list -- a complete bundle's effect on it has not been decided"
        );
    }
}

/// Deny by default, which is what replaced the whole apparatus.
///
/// `may_replace` used to answer **true** for a table it had never heard of
/// and **true** for a bundle too old to state its sources, and both defaults
/// are behind data-loss incidents on file. There is no default to get wrong
/// now: a bundle either says it is complete or it does not, and `bool`'s
/// default is false.
///
/// Asserted through the ingest rather than through a predicate, because there
/// is no longer a predicate to ask -- which is the point.
#[test]
fn an_incomplete_bundle_cannot_empty_anything() {
    let mut store = Store::scratch().unwrap();
    let mut full = bundle_with("someone", 4, 9);
    full.complete = true;
    full.achievements = vec![crate::bundle::Achievement {
        name: "A Force of Nature".into(),
        ..Default::default()
    }];
    store.ingest(&full, "bundle-1", 1_000).unwrap();
    assert_eq!(rows(&store, "drops"), 1);
    assert_eq!(rows(&store, "achievements"), 1);

    // A bundle from before the field: `complete` deserialises to false and
    // it merges. Under the old contract this replaced everything, precisely
    // because it could not be asked what it had read.
    let old = Bundle::new("someone", 2_000);
    assert!(!old.complete, "the default must be false");
    let stats = store.ingest(&old, "bundle-2", 2_000).unwrap();

    assert_eq!(
        rows(&store, "drops"),
        1,
        "an incomplete bundle emptied drops"
    );
    assert_eq!(rows(&store, "achievements"), 1);
    assert_eq!(stats.replaced, 0, "an incomplete bundle deleted something");
    assert!(
        stats.kept.iter().any(|(t, n)| t == "drops" && *n == 1),
        "and the run must say what it kept: {:?}",
        stats.kept
    );
}

/// And a complete one does, which is what makes the test above mean
/// something.
///
/// A fixture that ingested nothing would pass `an_incomplete_bundle_cannot
/// _empty_anything` perfectly. This is the same two bundles with one bool
/// flipped.
#[test]
fn a_complete_bundle_replaces_what_its_contributor_asserted() {
    let mut store = Store::scratch().unwrap();
    let mut full = bundle_with("someone", 4, 9);
    full.complete = true;
    full.achievements = vec![crate::bundle::Achievement {
        name: "A Force of Nature".into(),
        ..Default::default()
    }];
    store.ingest(&full, "bundle-1", 1_000).unwrap();

    let mut empty = Bundle::new("someone", 2_000);
    empty.complete = true; // looked at everything; there is nothing
                           // Allowing the shrink, because emptying the table is the point here and
                           // the guard is right to want that said out loud --- see
                           // `refusing_a_bundle_that_would_shrink_a_contributor`.
    store
        .ingest_allowing_shrink(&empty, "bundle-2", 2_000)
        .unwrap();

    assert_eq!(rows(&store, "drops"), 0);
    assert_eq!(rows(&store, "achievements"), 0);
}

/// One contributor's completeness is not a claim about anybody else's.
///
/// The property that makes *one site, many exporters in the field* safe, and
/// it costs nothing to have: every one of the thirty-nine primary keys begins
/// with `contributor`, so the clear is scoped to the person who sent the
/// bundle and the merge across people happens at read time where it already
/// did.
#[test]
fn a_complete_bundle_says_nothing_about_another_contributor() {
    let mut store = Store::scratch().unwrap();
    let mut theirs = bundle_with("someone else", 7, 3);
    theirs.complete = true;
    store.ingest(&theirs, "theirs", 1_000).unwrap();

    let mut mine = Bundle::new("someone", 2_000);
    mine.complete = true;
    store.ingest(&mine, "mine", 2_000).unwrap();

    assert_eq!(
        rows(&store, "drops"),
        1,
        "one contributor's complete bundle emptied another's rows"
    );
}

pub(crate) fn rows(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), &[], |r| r.get(0))
        .unwrap()
}

/// Rank one is the one rank an observation can price exactly.
///
/// `invested` is the total the parser *saw* spent, and ranks bought before
/// the log began are missing from it — so a figure at rank 4 is a floor.
/// Rank one has nothing before it to be missing, so its figure is exact.
/// The Unbound line is priced separately, by rule.
#[test]
fn an_observation_prices_rank_one_and_nothing_else() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    let ability = |name: &str, ranks: u32, costs: Vec<Option<u32>>| crate::bundle::AaAbility {
        name: name.into(),
        category: "General".into(),
        ranks,
        costs,
        ..Default::default()
    };
    b.aa = vec![
        ability("Unknown At One", 3, vec![None, None, None]),
        ability("Known At One", 3, vec![Some(2), None, None]),
        ability("Unbound Wrath", 3, vec![Some(0), None, None]),
    ];
    b.aa_observed = vec![
        // Exact: nothing precedes rank one.
        crate::bundle::AaObserved {
            ability: "Unknown At One".into(),
            rank: 1,
            invested: 7,
            observations: 1,
        },
        // A floor at rank 3 entails nothing, so rank 3 stays unknown.
        crate::bundle::AaObserved {
            ability: "Known At One".into(),
            rank: 3,
            invested: 9,
            observations: 1,
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let costs = |name: &str| -> Vec<Option<u32>> {
        let raw: String = store
            .conn
            .query_row(
                "SELECT costs FROM aa WHERE name = $1",
                &params![name],
                |r| r.get(0),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    assert_eq!(costs("Unknown At One"), vec![Some(7), None, None]);
    // The rank-3 floor filled nothing.
    assert_eq!(costs("Known At One"), vec![Some(2), None, None]);
    // Granted abilities are free the whole way up.
    assert_eq!(costs("Unbound Wrath"), vec![Some(0), Some(0), Some(0)]);
}

/// An Unbound rank observed costing points would mean the rule is wrong,
/// so it is counted and the catalogue is left alone.
#[test]
fn a_granted_ability_seen_costing_points_is_not_overwritten() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.aa = vec![crate::bundle::AaAbility {
        name: "Unbound Wrath".into(),
        category: "Class".into(),
        ranks: 3,
        costs: vec![Some(0), None, None],
        ..Default::default()
    }];
    b.aa_observed = vec![crate::bundle::AaObserved {
        ability: "Unbound Wrath".into(),
        rank: 2,
        invested: 4,
        observations: 1,
    }];
    let stats = store.ingest(&b, "bundle-1", 1_000).unwrap();
    assert_eq!(stats.aa_filled.disagreed, 1);

    let raw: String = store
        .conn
        .query_row(
            "SELECT costs FROM aa WHERE name = 'Unbound Wrath'",
            &[],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<Option<u32>>>(&raw).unwrap(),
        vec![Some(0), None, None]
    );
}

/// The binary supplies the words; the Actions window supplies the rest.
///
/// Two sources, each holding half the answer, and the halves overlap on
/// exactly one field. This pins which way that overlap resolves, because
/// it is not self-evident and a later reader would be within their rights
/// to assume the player's capture wins everywhere.
///
/// It does not: the binary is the literal string the tooltip renders, and
/// the capture has been through a reader. The real `Cleave` differs from
/// its transcription by one word for precisely that reason. But the
/// binary carries no reuse time, no class list, no category and not even
/// the row's own name -- the client's tooltip heading and its list entry
/// are different strings -- so those come from the window and the binary
/// must not blank them.
#[test]
fn the_client_binary_wins_the_words_and_nothing_else() {
    let mut store = Store::scratch().unwrap();

    let mut window = Bundle::new("someone", 1_000);
    window.abilities = vec![crate::bundle::Ability {
        name: "Defense Stance".into(),
        tooltip_title: "Defensive Stance".into(),
        category: "Stance".into(),
        classes: vec!["WAR".into(), "PAL".into(), "SHD".into()],
        reuse_seconds: Some(6),
        reuse_text: "Reuse: 6s".into(),
        description: vec!["Reduced by fifty per cent.".into()],
        ..Default::default()
    }];
    store.ingest(&window, "bundle-1", 1_000).unwrap();

    let mut client = Bundle::new(CLIENT, 1_000);
    client.abilities = vec![crate::bundle::Ability {
        name: "Defense Stance".into(),
        tooltip_title: "Defensive Stance".into(),
        // The binary has none of these to give.
        category: String::new(),
        classes: vec![],
        reuse_seconds: None,
        description: vec!["All incoming physical damage is reduced by 50%.".into()],
        ..Default::default()
    }];
    store.ingest(&client, "bundle-2", 1_000).unwrap();

    let a = store.ability("Defense Stance").unwrap().unwrap();
    // One row, not two: the two sources describe one ability.
    assert_eq!(store.abilities().unwrap().len(), 1);
    // The words are the client's, exactly, and the page may say so.
    assert_eq!(
        a.description,
        vec!["All incoming physical damage is reduced by 50%."]
    );
    assert!(a.client_text);
    // And nothing the client lacked was blanked by its arrival.
    assert_eq!(a.name, "Defense Stance");
    assert_eq!(a.category, "Stance");
    assert_eq!(a.classes, vec!["WAR", "PAL", "SHD"]);
    assert_eq!(a.reuse_seconds, Some(6));
    assert_eq!(a.reuse_text, "Reuse: 6s");
}

/// An ability only the binary knows about still arrives.
///
/// The case that matters most in practice: thirty-eight of these belong
/// to classes nobody here has played, so there is no capture to merge
/// with and the fold has to cope with a lone client row rather than
/// treating the window as mandatory.
#[test]
fn an_ability_only_the_client_knows_still_serves() {
    let mut store = Store::scratch().unwrap();
    let mut client = Bundle::new(CLIENT, 1_000);
    client.abilities = vec![crate::bundle::Ability {
        name: "Backstab".into(),
        description: vec!["This ability stabs your current target.".into()],
        ..Default::default()
    }];
    store.ingest(&client, "bundle-1", 1_000).unwrap();

    let a = store.ability("Backstab").unwrap().unwrap();
    assert_eq!(
        a.description,
        vec!["This ability stabs your current target."]
    );
    assert!(a.client_text);
    // Honestly empty rather than guessed at. Both wait for the window.
    assert!(a.classes.is_empty());
    assert!(a.category.is_empty());
    assert_eq!(a.reuse_seconds, None);
}

/// An ability the binary does not describe does not claim that it does.
///
/// The alternate advancement abilities are the case: they sit in the same
/// Actions window and the same table, but they are a different system and
/// their text is not among the strings read out of the client. The page
/// prints where its wording came from, so a row that got its words off a
/// screenshot has to keep saying so even while its neighbours stop.
#[test]
fn an_ability_the_binary_never_described_says_where_its_words_came_from() {
    let mut store = Store::scratch().unwrap();
    let mut window = Bundle::new("someone", 1_000);
    window.abilities = vec![crate::bundle::Ability {
        name: "Origin".into(),
        category: "Alt Adv".into(),
        classes: vec!["ALL".into()],
        description: vec!["This ability transports you home.".into()],
        ..Default::default()
    }];
    store.ingest(&window, "bundle-1", 1_000).unwrap();

    // A client load lands alongside it and says nothing about this one.
    let mut client = Bundle::new(CLIENT, 1_000);
    client.abilities = vec![crate::bundle::Ability {
        name: "Backstab".into(),
        description: vec!["This ability stabs your current target.".into()],
        ..Default::default()
    }];
    store.ingest(&client, "bundle-2", 1_000).unwrap();

    let a = store.ability("Origin").unwrap().unwrap();
    assert_eq!(a.description, vec!["This ability transports you home."]);
    assert!(!a.client_text, "the binary never described Origin");
}

/// An AA with no expansion of its own belongs to the base game.
///
/// A statement about the server rather than about the ability: this one
/// runs the base game and nothing else, so a blank is an answer. The day
/// an expansion lands, the abilities that arrive with it carry their own
/// value from the AA window's Category column and this stops applying to
/// them -- which is what the second half of this checks.
#[test]
fn an_aa_with_no_expansion_belongs_to_the_base_game() {
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.aa = vec![
        crate::bundle::AaAbility {
            name: "Adamant Will".into(),
            category: "General".into(),
            ranks: 4,
            ..Default::default()
        },
        crate::bundle::AaAbility {
            name: "Something Later".into(),
            category: "General".into(),
            expansion: "The Ruins of Kunark".into(),
            ranks: 1,
            ..Default::default()
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let got = |name: &str| -> String {
        store
            .conn
            .query_row(
                "SELECT expansion FROM aa WHERE name = $1",
                &params![name],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(got("Adamant Will"), BASE_EXPANSION);
    // Stated beats defaulted.
    assert_eq!(got("Something Later"), "The Ruins of Kunark");
}

/// A corrected catalogue reaches an ability already on file.
///
/// `assets/aa.json` had Symphonic Aura at 4 ranks for days --- corrected from
/// the patched client's own `dbstr_us.txt` --- while the site kept showing
/// 10, and re-ingesting it changed nothing. The `ON CONFLICT` clause updated
/// `class` and no other column, so the first write of an ability was the only
/// one that could say anything about its shape. That was read as a problem
/// with the refresh path; it was in the SQL.
///
/// The direction matters as much as the update. Ranks and costs take what
/// arrives outright, because the catalogue is the authority on the shape of
/// an ability. Text does not: the AA window knows `rank_descriptions` and the
/// wiki does not, the wiki knows `requirements` and the window does not, and
/// a source that knows less than another must not delete the difference.
///
/// The clause was new SQL on a table PostgreSQL and SQLite spelled
/// differently, and `--aa` runs against the server.
#[test]
fn a_corrected_catalogue_reaches_an_ability_already_on_file() {
    let mut store = Store::scratch().unwrap();
    // What the wiki said, arriving in a bundle the ordinary way.
    let mut b = Bundle::new("hammackj", 1_000);
    b.aa = vec![crate::bundle::AaAbility {
        name: "Symphonic Aura".into(),
        category: "Archetype".into(),
        class: "Bard".into(),
        ranks: 4,
        costs: vec![Some(3), Some(3), Some(3), Some(3)],
        description: "Increases the radius of your songs.".into(),
        requirements: "Level 51".into(),
        ..Default::default()
    }];
    store.ingest(&b, "bundle-1", 1_000).unwrap();
    assert_eq!(store.aa("Symphonic Aura").unwrap().unwrap().ranks, 4);

    // What the client says, arriving on its own -- no bundle, no refresh.
    let n = store
        .ingest_aa(
            "hammackj",
            &[crate::bundle::AaAbility {
                name: "Symphonic Aura".into(),
                category: "Archetype".into(),
                class: "Bard".into(),
                ranks: 8,
                costs: vec![Some(3), Some(3), Some(3), Some(3), None, None, None, None],
                rank_descriptions: vec![
                    "Increases the radius of your songs by 10%.".into(),
                    "Increases the radius of your songs by 20%.".into(),
                ],
                // The client file carries no requirements text.
                ..Default::default()
            }],
        )
        .unwrap();
    assert_eq!(n, 1, "one ability, corrected rather than duplicated");

    let a = store.aa("Symphonic Aura").unwrap().unwrap();
    assert_eq!(a.ranks, 8, "the corrected rank count reaches the page");
    assert_eq!(a.rows.len(), 8, "eight rank rows, priced or not");
    assert_eq!(a.rows[3].cost, Some(3));
    assert_eq!(
        a.rows[4].cost, None,
        "the client gives no price past rank 4"
    );
    assert_eq!(a.rank_descriptions.len(), 2, "per-rank text arrives");
    // Kept, because the arriving source is silent about it rather than
    // saying it is empty.
    assert_eq!(a.requirements, "Level 51");
    assert_eq!(a.description, "Increases the radius of your songs.");
}

/// A grant names a spell; the database has to find it, and refuse when
/// it cannot say which.
///
/// The client's own file uses some names twice — `Gate`, `Camouflage` and
/// `Spirit of Wolf` each name two castable spells in it — and a grant line
/// says only the name. Guessing the lower id would attach a level to an
/// arbitrary one of them, invisibly. The row is kept unmatched instead:
/// the grant happened, and which spell it was is the part that is unknown.
#[test]
fn a_grant_matches_one_spell_or_none() {
    let mut store = Store::scratch().unwrap();
    let castable = |id: u32, name: &str| {
        let mut r = spell_named(id, name);
        r.classes = [("Druid".to_string(), 14i64)].into_iter().collect();
        r
    };
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            // The client's own file names two different spells `Gate`.
            spells: vec![
                castable(1, "Gate"),
                castable(2, "Gate"),
                castable(3, "Levitate"),
            ],
        })
        .unwrap();

    let mut b = Bundle::new("someone", 1_000);
    b.spell_grants = vec![
        crate::bundle::SpellGrant {
            spell: "Levitate".into(),
            level: 14,
            observations: 2,
        },
        crate::bundle::SpellGrant {
            spell: "Gate".into(),
            level: 4,
            observations: 1,
        },
        crate::bundle::SpellGrant {
            spell: "Nothing Here".into(),
            level: 0,
            observations: 1,
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let g = store.grant_census().unwrap();
    assert_eq!((g.spells, g.unmatched, g.rows), (1, 2, 3));

    let at = store.spell_grant(3).unwrap();
    assert_eq!(at.len(), 1);
    assert_eq!((at[0].level, at[0].observations), (14, 2));
    // The ambiguous one attached to neither.
    assert!(store.spell_grant(1).unwrap().is_empty());
    assert!(store.spell_grant(2).unwrap().is_empty());
}

/// The ceiling is a player's account of the mechanic, not a measurement,
/// so the code has to be able to catch it out.
///
/// Two ways it can be wrong, and both are counted rather than absorbed: a
/// grant recorded above the ceiling falsifies the rule outright, and a
/// grant with no level matched to a spell nobody reaches inside the
/// ceiling means either the rule is wrong or the name matched the wrong
/// spell.
#[test]
fn a_grant_that_disagrees_with_the_ceiling_is_counted() {
    let mut store = Store::scratch().unwrap();
    let at = |id: u32, name: &str, level: i64| {
        let mut r = spell_named(id, name);
        r.classes = [("Druid".to_string(), level)].into_iter().collect();
        r
    };
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            spells: vec![
                at(1, "Early Thing", 8),
                at(2, "Late Thing", GRANT_CEILING + 14),
            ],
        })
        .unwrap();

    let mut b = Bundle::new("someone", 1_000);
    b.spell_grants = vec![
        // Ordinary: inside the ceiling, with a level.
        crate::bundle::SpellGrant {
            spell: "Early Thing".into(),
            level: 8,
            observations: 1,
        },
        // Past it. One of these means the rule is wrong.
        crate::bundle::SpellGrant {
            spell: "Early Thing".into(),
            level: GRANT_CEILING as u32 + 1,
            observations: 1,
        },
        // No level, and no class reaches it inside the ceiling.
        crate::bundle::SpellGrant {
            spell: "Late Thing".into(),
            level: 0,
            observations: 1,
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let g = store.grant_census().unwrap();
    assert_eq!(g.above_ceiling, 1, "{g:?}");
    assert_eq!(g.beyond_reach, 1, "{g:?}");
    assert_eq!(g.unmatched, 0, "{g:?}");
}

/// One spell granted two ways is two statements, not an average.
///
/// Levelling gives a spell at a level; a change of invocation gives it
/// with no level at all. Merging them would turn "granted at 4" into
/// "granted at 2".
#[test]
fn a_level_and_no_level_stay_apart() {
    let mut store = Store::scratch().unwrap();
    let mut snare = spell_named(7, "Snare");
    snare.classes = [("Druid".to_string(), 8i64)].into_iter().collect();
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            spells: vec![snare],
        })
        .unwrap();

    let mut b = Bundle::new("someone", 1_000);
    b.spell_grants = vec![
        crate::bundle::SpellGrant {
            spell: "Snare".into(),
            level: 8,
            observations: 1,
        },
        crate::bundle::SpellGrant {
            spell: "Snare".into(),
            level: 0,
            observations: 4,
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let at = store.spell_grant(7).unwrap();
    assert_eq!(at.len(), 2);
    // Highest first, so the level that says something leads.
    assert_eq!((at[0].level, at[0].observations), (8, 1));
    assert_eq!((at[1].level, at[1].observations), (0, 4));

    assert!(store.granted_among(&[7]).unwrap().contains(&7));
    assert!(store.granted_among(&[8]).unwrap().is_empty());
}

/// `Chest` is the breastplate; `Chest-Slot1` is what is socketed into it.
#[test]
fn a_location_says_whether_it_is_worn_and_how_deep() {
    let chest = parse_slot("Chest");
    assert_eq!((chest.equipment, chest.aug, chest.worn), ("Chest", 0, true));

    let aug = parse_slot("Chest-Slot1");
    assert_eq!((aug.equipment, aug.aug, aug.worn), ("Chest", 1, true));

    // Same shape, and not worn: the prefix is a bag, not a slot.
    let bag = parse_slot("General1-Slot3");
    assert_eq!((bag.equipment, bag.aug, bag.worn), ("General1", 3, false));
    // `Any Slot` is worn: it is what Legends renamed the charm and power
    // source slots to, because anything you can use goes in them. Read as
    // a bag — which is what it sounds like, and what this asserted before
    // a real dump was seen — the item in it vanishes from the grid.
    assert!(parse_slot("Any Slot").worn);
    assert!(parse_slot("Any Slot-Slot7").worn);
    assert_eq!(parse_slot("Any Slot-Slot7").aug, 7);
    // A bag is still a bag.
    assert!(!parse_slot("General 1").worn);
    assert!(!parse_slot("Bank12-Slot7").worn);

    // `-Slot` with no number after it is part of the name.
    let odd = parse_slot("Ear-Slotted");
    assert_eq!((odd.equipment, odd.aug), ("Ear-Slotted", 0));
}

pub(crate) fn dump(character: &str, taken_at: i64, gear: &[(&str, &str)]) -> ProfileFile {
    ProfileFile {
        game: "everquest-legends".into(),
        character: character.into(),
        server: "freeport".into(),
        taken_at,
        build: "WAR/DRU/BRD".into(),
        build_from: "encounter".into(),
        level: 50,
        gear: gear
            .iter()
            .map(|(slot, item)| ProfileGear {
                slot: (*slot).into(),
                item: (*item).into(),
                count: 1,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// The case the whole Location column is kept for.
///
/// The site can know that Fangol drops the Fangol Exaltation. It cannot
/// know which augment a player actually socketed, and a profile that
/// resolved the worn item against the drop tables would quietly show the
/// wrong one. Both exaltations are on this character at once, in
/// different pieces, and both survive the load as written.
#[test]
fn the_augment_worn_is_the_one_in_the_dump() {
    let mut store = Store::scratch().unwrap();
    let file = dump(
        "Corwin",
        1_000,
        &[
            ("Head", "Crown of Fangol"),
            ("Head-Slot1", "Earthshaker Exaltation"),
            ("Chest", "Breastplate of the Wailing Wind"),
            ("Chest-Slot1", "Fangol Exaltation"),
            ("General1", "Backpack"),
        ],
    );
    let loaded = store.load_profile(&file).unwrap();
    assert_eq!(
        (loaded.worn, loaded.carried, loaded.replaced),
        (4, 1, false)
    );

    let snaps = store.character_snapshots("Corwin", "freeport").unwrap();
    assert_eq!(snaps.len(), 1);
    let gear = store.character_gear(snaps[0].id).unwrap();

    let socketed: Vec<(&str, &str)> = gear
        .iter()
        .filter(|g| g.aug > 0)
        .map(|g| (g.slot_key.as_str(), g.item.as_str()))
        .collect();
    assert_eq!(
        socketed,
        [
            ("head", "Earthshaker Exaltation"),
            ("chest", "Fangol Exaltation")
        ]
    );
}

/// Re-running the importer over the same dump replaces the snapshot.
/// Merging would double the gear, and doubling is invisible on a page
/// that shows one item per slot.
#[test]
fn the_same_moment_twice_is_one_snapshot() {
    let mut store = Store::scratch().unwrap();
    store
        .load_profile(&dump("Corwin", 500, &[("Chest", "Plate")]))
        .unwrap();

    // The same moment, with a piece taken off.
    let again = store
        .load_profile(&dump("Corwin", 500, &[("Chest", "Plate"), ("Feet", "Boots")]))
        .unwrap();
    assert!(again.replaced);

    let snaps = store.character_snapshots("Corwin", "freeport").unwrap();
    assert_eq!(snaps.len(), 1);
    assert_eq!(store.character_gear(snaps[0].id).unwrap().len(), 2);

    // A different moment is a second snapshot, not a correction.
    store
        .load_profile(&dump("Corwin", 900, &[("Chest", "Plate")]))
        .unwrap();
    let snaps = store.character_snapshots("Corwin", "freeport").unwrap();
    assert_eq!(snaps.len(), 2);
    // Newest first.
    assert_eq!(snaps[0].taken_at, 900);
}

/// Two servers can hold a Corwin and they are different characters.
#[test]
fn a_character_is_a_name_and_a_server() {
    let mut store = Store::scratch().unwrap();
    store
        .load_profile(&dump("Corwin", 100, &[("Chest", "Plate")]))
        .unwrap();
    let mut elsewhere = dump("Corwin", 100, &[("Chest", "Other Plate")]);
    elsewhere.server = "vaniki".into();
    store.load_profile(&elsewhere).unwrap();

    assert_eq!(store.characters().unwrap().len(), 2);
    assert_eq!(
        store.character_snapshots("Corwin", "freeport").unwrap().len(),
        1
    );
    assert_eq!(
        store.character_snapshots("Corwin", "vaniki").unwrap().len(),
        1
    );
}

/// An empty dump is a failed export, not a naked character.
#[test]
fn an_empty_dump_is_refused() {
    let mut store = Store::scratch().unwrap();
    let mut file = dump("Corwin", 100, &[]);
    file.gear.clear();
    assert!(store.load_profile(&file).is_err());
}

pub(crate) fn bundle_with(contributor: &str, looted: u64, kills: u64) -> Bundle {
    let mut b = Bundle::new(contributor, 1_000);
    b.drops.push(DropRow {
        places: Vec::new(),
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: "Rusty Dagger".into(),
        npc: "a decaying skeleton".into(),
        zones: vec!["Befallen".into()],
        looted,
        quantity: looted,
        // Ungraded, which is what a plain drop is, and it sums to
        // `looted` as every grade breakdown must.
        grades: vec![(0, looted)],
        first_seen: 1,
        last_seen: 2,
    });
    b.kills.push(KillRow {
        npc: "a decaying skeleton".into(),
        kills,
    });
    b
}

#[test]
fn reingest_replaces_rather_than_doubles() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&bundle_with("hammackj", 3, 40), "b1", 10).unwrap();
    s.ingest(&bundle_with("hammackj", 5, 60), "b2", 20).unwrap();

    let page = s.item("rusty dagger", None).unwrap().unwrap();
    assert_eq!(page.sources.len(), 1);
    // The second bundle supersedes the first; 3 + 5 would be the bug.
    assert_eq!(page.sources[0].looted, 5);
    assert_eq!(page.sources[0].kills, 60);
}

#[test]
fn separate_contributors_add_up() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&bundle_with("hammackj", 3, 40), "b1", 10).unwrap();
    s.ingest(&bundle_with("someone-else", 5, 60), "b2", 20)
        .unwrap();

    let page = s.item("Rusty Dagger", None).unwrap().unwrap();
    assert_eq!(page.sources[0].looted, 8);
    assert_eq!(page.sources[0].kills, 100);
    assert_eq!(page.sources[0].contributors, 2);
}

/// A bestiary holds creatures, whichever program built the bundle.
///
/// eqlparserd's bundles never ran `eqldb-export`'s cull, and on 23 Sep
/// production's bestiary held 230 summoned pets and both of the operator's
/// characters. Each rule and each exception is here once, and a character
/// is anybody's: the export only knew the logs in its own bundle.
#[test]
fn the_ingest_keeps_pets_and_contributors_out_of_the_bestiary() {
    use crate::LogSource;
    use eqlparser_core::bestiary::NpcProfile;
    use eqlparser_core::game::Game;

    let seen = |name: &str, kills: u64, deaths_to_it: u64| NpcProfile {
        key: creature_key(name),
        name: name.into(),
        zone: "Befallen".into(),
        mode: Default::default(),
        kind: Default::default(),
        difficulty: 0,
        game: Game::EverQuestLegends,
        kills,
        deaths_to_it,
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
    };
    let profile = |name: &str, deaths_to_it: u64| seen(name, 1, deaths_to_it);
    let log = |character: &str| LogSource {
        id: format!("eqlog_{character}_freeport"),
        character: character.into(),
        server: "freeport".into(),
        bytes: 1,
        last_seen: 2,
    };

    let mut s = Store::scratch().unwrap();
    // The other contributor, whose character dies in the first one's log.
    let mut other = Bundle::new("someone-else", 1_000);
    other.logs.push(log("Merrick"));
    s.ingest(&other, "other", 1_000).unwrap();

    let mut b = bundle_with("hammackj", 1, 1);
    b.logs.push(log("Corwin"));
    for (name, deaths) in [
        ("a fragile pet", 0),       // a pet and nothing else: goes
        ("a dracoliche pet", 2),    // killed somebody: stays
        ("a decaying skeleton", 0), // dropped the dagger: stays
        ("Corwin", 0),                // this bundle's own character
        ("Merrick", 0),          // the other contributor's
        ("a trumpet", 0),           // `pet` is not the whole last word
    ] {
        b.creatures.push(profile(name, deaths));
        b.kills.push(KillRow {
            npc: name.into(),
            kills: 1,
        });
    }
    // A pet something was looted from is a thing you can farm.
    let mut looted = b.drops[0].clone();
    looted.npc = "a skeletal pet".into();
    b.drops.push(looted);
    b.creatures.push(profile("a skeletal pet", 0));
    // A groupmate swung at, never killed and never killing: goes. A merchant
    // nobody killed is still a merchant, and one somebody's tally records
    // killing is a creature whatever its profile says.
    b.creatures.push(seen("Grevan", 0, 0));
    b.creatures.push(seen("Grum", 0, 0));
    b.vendors.push(crate::bundle::VendorRow {
        item: "Iron Ration".into(),
        merchant: "Grum".into(),
        zone: "Befallen".into(),
        unit_copper: 12,
        bought: 1,
        quoted: 1,
        last_bought: 2,
    });
    b.creatures.push(seen("a gnoll pup", 0, 0));
    b.kills.push(KillRow {
        npc: "a gnoll pup".into(),
        kills: 3,
    });

    let stats = s.ingest(&b, "hammackj", 1_000).unwrap();
    let left = |table: &str, col: &str| -> Vec<String> {
        s.conn
            .prepare(&format!(
                "SELECT {col} FROM {table} WHERE contributor = 'hammackj' ORDER BY 1"
            ))
            .unwrap()
            .query_map(&[], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<db::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(
        left("creatures", "name_key"),
        [
            "decaying skeleton",
            "dracoliche pet",
            "gnoll pup",
            "grum",
            "skeletal pet",
            "trumpet"
        ],
    );
    assert_eq!(
        left("kills", "npc_key"),
        [
            "decaying skeleton",
            "dracoliche pet",
            "gnoll pup",
            "trumpet"
        ],
    );
    // Four creatures and three kill rows: the pet, Corwin, Merrick, and
    // Grevan's profile.
    assert_eq!(stats.culled, 7);
}

/// A bundle built from the test server, or from a fixture under /tmp, is
/// refused whole, and costs the contributor nothing they already had.
#[test]
fn a_bundle_from_a_log_nobody_played_is_refused() {
    use crate::LogSource;
    let mut s = Store::scratch().unwrap();
    s.ingest(&bundle_with("hammackj", 3, 40), "b1", 10).unwrap();

    for (id, server) in [
        (
            "/games/EverQuest Legends/Logs/eqlog_Merrick_test.txt",
            "test",
        ),
        ("/tmp/scratch/eqlog_Capped_freeport.txt", "freeport"),
    ] {
        let mut b = bundle_with("hammackj", 9, 90);
        b.logs.push(LogSource {
            id: id.into(),
            character: "Merrick".into(),
            server: server.into(),
            bytes: 1,
            last_seen: 2,
        });
        let err = s.ingest(&b, "b2", 20).unwrap_err().to_string();
        assert!(err.contains(id), "{err}");
    }
    let page = s.item("rusty dagger", None).unwrap().unwrap();
    assert_eq!(page.sources[0].looted, 3, "the refused bundle was written");
}

/// The thirty-two tables a silent bundle must keep, read back through the
/// site's own accessors.
///
/// The card asked for this in these words: *each table needs its **read**
/// exercised in a PostgreSQL test, not just its write.* The reason is on
/// file twice. `rowid` passed four hundred and twenty tests here and failed
/// on eqldb-dev; `has_lore_tab = 1` did it again, because the column is
/// `BOOLEAN` on one engine and `INTEGER` on the other. Twenty-seven more
/// tables just changed their write path, and the schemas are two hand-written
/// files with no migration between them.
///
/// Counting rows would not have caught either of those -- both are
/// read-side. So this ingests the fixture, runs the site's accessors against
/// it, and requires each to reach what a page would render.
#[test]
fn a_silent_bundle_keeps_the_thirty_two_and_every_read_of_them() {
    let mut store = Store::scratch().unwrap();

    store
        .ingest(&a_bundle_of_everything::everything("someone"), "one", 1_000)
        .unwrap();
    // The bundle that used to empty the database.
    let mut silent = Bundle::new("someone", 2_000);
    silent.sources = Some(
        crate::bundle::TABLE_SOURCES
            .iter()
            .flat_map(|(_, srcs)| srcs.iter().map(|s| s.to_string()))
            .collect(),
    );
    store.ingest(&silent, "two", 2_000).unwrap();

    // Counted, which is the cheap half and still worth having: it fails
    // loudly if the silent bundle clears a table.
    for t in a_bundle_of_everything::KEPT {
        assert!(rows(&store, t) > 0, "{t}: the silent bundle emptied it");
    }

    // And the half that matters: the SQL the site actually runs. Each of
    // these reads one or more of the tables above and shapes it into what a
    // page renders, which is where a type difference shows up and a
    // `COUNT(*)` never does. Open, so the gated reads have rows to reach.
    store.show_unpublished(true);
    let reached = |what: &str, rendered: String| {
        assert!(
            !matches!(rendered.as_str(), "[]" | "None" | "Some([])"),
            "{what} reached no rows: {rendered}"
        );
    };
    assert!(!store.books().unwrap().is_empty(), "books");
    let pages = store.book_pages("On Tailoring").unwrap();
    assert_eq!(pages.len(), 1, "book_pages");
    assert_eq!(pages[0].text, "TAILORING");
    reached(
        "recipes and their components",
        format!("{:?}", store.tradeskill("Baking").unwrap()),
    );
    reached(
        "observed recipes and their components",
        format!("{:?}", store.observed_for_skill("Baking").unwrap()),
    );
    reached(
        "a quest and the items it asks for",
        format!("{:?}", store.quest("The Errand").unwrap()),
    );
    reached(
        "quest_items read from the item's side",
        format!("{:?}", store.quests_for_item("Iron Ration").unwrap()),
    );
    reached(
        "raids and their encounters",
        format!("{:?}", store.raids(&[]).unwrap()),
    );
    reached(
        "class armour sets and slots",
        format!("{:?}", store.class_armor(None).unwrap()),
    );
    reached(
        "achievements",
        format!("{:?}", store.achievements(&[]).unwrap()),
    );
    reached("abilities", format!("{:?}", store.abilities().unwrap()));
    reached("skills_seen", format!("{:?}", store.skills(&[]).unwrap()));
    reached(
        "turnins",
        format!("{:?}", store.turnins_for_npc("Grum").unwrap()),
    );
    store.spawn_rule("a decaying skeleton").unwrap();
    assert!(
        store.spawn_default_seconds().unwrap().is_some(),
        "spawn_defaults"
    );
    store
        .observed_markers("a decaying skeleton", "Befallen")
        .unwrap();
    store.placed_markers("Grum", "Befallen").unwrap();
    reached(
        "zone_shortnames",
        format!("{:?}", store.zone_shortnames().unwrap()),
    );
    reached("aa", format!("{:?}", store.aa_classes().unwrap()));
    assert!(store.logs_for("someone").unwrap() > 0, "logs");

    reached(
        "item facts, stats, augments and the icon",
        format!("{:?}", store.item_facts("Rusty Dagger").unwrap()),
    );
    reached(
        "item effects",
        format!("{:?}", store.item_spells("Rusty Dagger").unwrap()),
    );
}

/// The orphan sweep, on the engine that will run it.
///
/// `DELETE ... WHERE base_key NOT IN (SELECT ...)` over the nine-way
/// `ITEM_KEYS` union is new SQL, and new SQL on this board is SQLite-only
/// until a PostgreSQL test runs the *read*: `rowid` passed 420 tests and
/// failed on dev, and `has_lore_tab = 1` passed 585 and failed where the
/// column is `BOOLEAN`. This runs the read and the write, then re-contributes
/// and reads the stamp back.
#[test]
fn the_orphan_sweep_clears_the_stamp_and_a_recontribution_restamps() {
    let mut store = Store::scratch().unwrap();

    let mut only = a_bundle_of_everything::everything("someone");
    only.complete = true;
    store.ingest(&only, "one", 1_000).unwrap();

    let stamped: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM item_expansion", &[], |r| r.get(0))
        .unwrap();
    assert!(stamped > 0, "the fixture stamped nothing");

    let removed = store.withdraw("someone", false).unwrap();
    let swept = removed
        .iter()
        .find(|(t, _)| t == "item_expansion")
        .map(|(_, n)| *n);
    let left: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM item_expansion", &[], |r| r.get(0))
        .unwrap();

    // And the read that matters: the same items, from somebody else,
    // later. A stamp that survived would come back holding 1_000.
    let mut again = a_bundle_of_everything::everything("somebody new");
    again.complete = true;
    store.ingest(&again, "two", 2_000).unwrap();
    let oldest: i64 = store
        .conn
        .query_row("SELECT MIN(first_at) FROM item_expansion", &[], |r| {
            r.get(0)
        })
        .unwrap();

    assert_eq!(
        swept,
        Some(stamped as usize),
        "the withdrawal names every stamp it swept"
    );
    assert_eq!(left, 0, "the sweep left an orphan behind");
    assert_eq!(
        oldest, 2_000,
        "an item came back carrying the withdrawn stamp"
    );
}

/// The shrink guard, on the engine production runs.
///
/// All of it is new SQL and none of it is portable by accident: the primary
/// key comes from `pg_index` on one engine and `pragma_table_info` on the
/// other, the snapshot is `CREATE TEMP TABLE ... ON COMMIT DROP` here and a
/// plain temp table there, and the key label leans on `CAST(... AS TEXT)`.
/// `rowid` passed 420 tests and failed on dev; this was four more chances to
/// repeat that.
#[test]
fn the_shrink_guard_refuses_then_allows_then_sees_no_shrink() {
    let mut store = Store::scratch().unwrap();

    // Four drops held, then a complete bundle carrying three of them and
    // six new ones: net +5 rows, one key gone.
    let mut first = Bundle::new("hammackj", 1_000);
    for item in [
        "Rusty Dagger",
        "Cloth Shawl",
        "Rusty Spear",
        "Rusty Bastard Sword",
    ] {
        first
            .drops
            .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
                item,
            ));
    }
    store.ingest(&first, "b1", 1_000).unwrap();
    assert_eq!(rows(&store, "drops"), 4);

    let mut grown = Bundle::new("hammackj", 2_000);
    grown.complete = true;
    for item in ["Rusty Dagger", "Rusty Spear", "Rusty Bastard Sword"] {
        grown
            .drops
            .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
                item,
            ));
    }
    for n in 0..6 {
        grown
            .drops
            .push(refusing_a_bundle_that_would_shrink_a_contributor::a_drop(
                &format!("Shiny Thing {n}"),
            ));
    }

    // Refused, with the row named.
    let said = format!("{:#}", store.ingest(&grown, "b2", 2_000).unwrap_err());
    assert!(said.contains("cloth shawl"), "{said}");
    assert_eq!(
        rows(&store, "drops"),
        4,
        "a refusal has to roll the whole ingest back"
    );

    // Told to, it goes through, and the snapshot survives the commit --
    // the part `ON COMMIT DROP` decides and SQLite spells differently.
    let did = store.ingest_allowing_shrink(&grown, "b3", 3_000).unwrap();
    assert!(
        did.shrank
            .iter()
            .any(|x| x.table == "drops" && x.removed == 1 && x.held == 4),
        "{:?}",
        did.shrank
    );
    assert_eq!(rows(&store, "drops"), 9);

    // And a second run of the same bundle is not a shrink, which is the
    // property everything else rests on. It also proves the temporary
    // tables from the run above were cleaned up: a leftover would still
    // hold the old keys and report them removed.
    let again = store.ingest_allowing_shrink(&grown, "b4", 4_000).unwrap();
    assert!(again.shrank.is_empty(), "{:?}", again.shrank);
    assert_eq!(rows(&store, "drops"), 9);
}

/// The preview, on the engine production runs.
///
/// New SQL, all of it: a `COUNT(*)` per section over twenty-six tables, the
/// `ITEM_KEYS` union read whole, and a four-way union for zones. None of it is
/// portable by accident and none of it is exercised by the SQLite tests above
/// --- which is the shape `rowid` had when it passed 420 tests and failed on
/// dev.
#[test]
fn the_preview_calls_new_what_is_new_and_a_second_machine_a_clash() {
    let mut store = Store::scratch().unwrap();

    let b = a_bundle_of_everything::everything("someone");
    // Before: nothing held, and everything in it new to the site.
    let before = store.preview_bundle(&b).unwrap();
    assert_eq!(before.held(), 0, "a fresh schema holds nothing");
    assert!(before.carried() > 0, "the fixture carries nothing");
    assert!(
        !before.new_items.is_empty(),
        "nothing read as new on an empty site"
    );

    store.ingest(&b, "one", 1_000).unwrap();

    // After: the same document, now entirely known.
    let after = store.preview_bundle(&b).unwrap();
    assert!(
        after.new_items.is_empty(),
        "an item this schema just ingested is still being called new: {:?}",
        after.new_items
    );
    assert!(after.new_creatures.is_empty(), "{:?}", after.new_creatures);
    assert!(
        after.shared_logs.is_empty(),
        "a contributor re-sending their own logs was called a clash: {:?}",
        after.shared_logs
    );

    // The same document under a second name, which is what one person's
    // second machine looks like from here. The query behind it was new SQL,
    // and a `SELECT` that passed on SQLite has been wrong on PostgreSQL twice
    // on this board.
    let mut elsewhere = b.clone();
    elsewhere.contributor = "someone-laptop".into();
    let clash = store.preview_bundle(&elsewhere).unwrap();
    assert_eq!(
        clash.shared_logs.len(),
        b.logs.len(),
        "the second machine's logs were not seen as already held: {:?}",
        clash.shared_logs
    );
    assert_eq!(clash.shared_logs[0].held_by, vec!["someone".to_string()]);

    assert!(after.held() > 0, "the ingested document is held");
}

/// EQLDB-274: a complete bundle older than one already in cannot roll the
/// newer facts back -- the keys are the same and only the count goes down,
/// so the shrink guard alone never saw it.
fn complete_at(looted: u64, generated_at: i64) -> Bundle {
    let mut b = bundle_with("hammackj", looted, 1);
    b.complete = true;
    b.generated_at = generated_at;
    b
}

fn looted(s: &Store) -> u64 {
    s.item("Rusty Dagger", None).unwrap().unwrap().sources[0].looted
}

#[test]
fn an_older_complete_bundle_cannot_roll_back_a_newer_one() {
    // Newer first, then the older one retried: the order the queue produced.
    let mut s = Store::scratch().unwrap();
    s.ingest(&complete_at(10, 200), "new", 300).unwrap();
    let refused = s.ingest(&complete_at(5, 100), "old", 400).unwrap_err();
    assert!(
        format!("{refused:#}").contains("--allow-rollback"),
        "{refused:#}"
    );
    assert_eq!(looted(&s), 10, "the stale bundle wrote");

    // Older first, then newer: the newer one wins, as it always did.
    let mut s = Store::scratch().unwrap();
    s.ingest(&complete_at(5, 100), "old", 300).unwrap();
    s.ingest(&complete_at(10, 200), "new", 400).unwrap();
    assert_eq!(looted(&s), 10);

    // The same bundle again is not older than itself.
    s.ingest(&complete_at(10, 200), "new", 500).unwrap();
    assert_eq!(looted(&s), 10);
}

#[test]
fn a_rollback_happens_only_when_the_operator_asks_and_says_so() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&complete_at(10, 200), "new", 300).unwrap();
    let stats = s
        .ingest_allowing_rollback(&complete_at(5, 100), "old", 400, false, false)
        .unwrap();
    assert_eq!(stats.rolled_back_from.as_deref(), Some("new"));
    assert_eq!(looted(&s), 5);
    // An ordinary ingest says it rolled nothing back.
    let stats = s.ingest(&complete_at(7, 500), "newest", 600).unwrap();
    assert_eq!(stats.rolled_back_from, None);
}

#[test]
fn an_older_incomplete_bundle_still_merges() {
    let mut s = Store::scratch().unwrap();
    s.ingest(&complete_at(10, 200), "new", 300).unwrap();
    let mut late = bundle_with("hammackj", 5, 1);
    late.generated_at = 100; // older, and not complete: a merge, as before
    s.ingest(&late, "late", 400).unwrap();
    assert_eq!(looted(&s), 5);
}

/// A bundle carrying a short zone roster cannot shrink the site's.
///
/// The roster is one list for the whole site, and the ingest replaces it
/// wholesale, so a contributor's three-zone roster left production knowing
/// three zones (EQLDB-292). Dropping any zone now takes the operator's
/// --allow-shrink, and the inspector names what would go.
#[test]
fn a_partial_roster_cannot_empty_the_site_s_zones() {
    let zone = |name: &str| crate::bundle::RosterZone {
        zone: name.into(),
        bestiary: false,
        continent: "Antonica".into(),
        from_achievement: true,
    };
    let mut store = Store::scratch().unwrap();
    let mut full = Bundle::new("hammackj", 1_000);
    full.zone_roster = vec![
        zone("Qeynos Hills"),
        zone("Blackburrow"),
        zone("Highpass Hold"),
    ];
    store.ingest(&full, "roster-1", 1_000).unwrap();
    assert_eq!(rows(&store, "zone_roster"), 3);

    let mut partial = Bundle::new("somebody", 2_000);
    partial.zone_roster = vec![zone("Blackburrow"), zone("Kithicor Forest")];

    let preview = store.preview_bundle(&partial).unwrap();
    let r = preview
        .roster
        .expect("a bundle carrying a roster previews one");
    assert_eq!(r.added, ["Kithicor Forest"]);
    assert_eq!(r.removed, ["Highpass Hold", "Qeynos Hills"]);

    let err = store.ingest(&partial, "roster-2", 2_000).unwrap_err();
    assert!(
        format!("{err:#}").contains("zone roster would remove 2"),
        "{err:#}"
    );
    assert_eq!(rows(&store, "zone_roster"), 3, "a refusal changes nothing");

    // The same roster plus a new zone only adds, and goes through.
    let mut grown = Bundle::new("somebody", 3_000);
    grown.zone_roster = full.zone_roster.clone();
    grown.zone_roster.push(zone("Kithicor Forest"));
    store.ingest(&grown, "roster-3", 3_000).unwrap();
    assert_eq!(rows(&store, "zone_roster"), 4);

    // And the operator can still mean it.
    store
        .ingest_allowing_shrink(&partial, "roster-2", 4_000)
        .unwrap();
    assert_eq!(rows(&store, "zone_roster"), 2);
    assert!(store
        .preview_bundle(&Bundle::new("x", 1))
        .unwrap()
        .roster
        .is_none());
}
