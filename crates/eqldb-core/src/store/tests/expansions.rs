//! Expansions, eras, achievements and patch summaries.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// The expansion page, when the client names expansions.
///
/// `expansion()` is two functions sharing a name. `one_expansion()` asks
/// whether the `expansions` table is *empty*, and Legends is that case, so
/// production takes the first branch always: a single page for Classic,
/// built from `zone_roster` with a grouped `EXISTS` --- the statement that
/// once answered 500 here, and whose comment is the longest in `zones.rs`.
///
/// The other branch reads `expansions` and `expansion_zones`, and nothing had
/// ever run it against PostgreSQL. It could not be reached from the fixture
/// the everything test uses without moving *every* read in that test onto a
/// branch production does not take, which would be trading one blind spot for
/// a larger one. So it is reached from here instead, where the whole store is
/// arranged for it.
///
/// It carries the same `EXISTS (SELECT 1 FROM creatures ...)` against a
/// folded zone key, which is the expression PostgreSQL refused in the other
/// branch. Written once as `zone_fold`, refused once, so the second use is
/// worth a test rather than a reading of the first.
#[test]
fn the_expansion_page_reads_the_table_when_the_client_names_expansions() {
    let mut store = Store::scratch().unwrap();

    let mut b = a_bundle_of_everything::everything("someone");
    b.expansions = vec![
        crate::bundle::Expansion {
            name: "EverQuest".into(),
            sort_order: 1,
        },
        crate::bundle::Expansion {
            name: "Ruins of Kunark".into(),
            sort_order: 2,
        },
    ];
    b.expansion_zones = vec![
        // A zone somebody has killed something in, and one nobody has
        // been to, so the `known` column has both answers to give and the
        // EXISTS is not a constant.
        crate::bundle::ExpansionZone {
            zone: "Befallen".into(),
            expansion: "EverQuest".into(),
        },
        crate::bundle::ExpansionZone {
            zone: "Kithicor Forest".into(),
            expansion: "EverQuest".into(),
        },
        crate::bundle::ExpansionZone {
            zone: "Sebilis".into(),
            expansion: "Ruins of Kunark".into(),
        },
    ];
    store.ingest(&b, "b1", 10).unwrap();

    assert!(
        !store.one_expansion().unwrap(),
        "the fixture names expansions"
    );

    let reached = |what: &str, a: String| {
        assert!(a != "None" && a != "[]", "{what} reached no rows");
    };
    reached(
        "the expansion list",
        format!("{:?}", store.expansions("2026-11-12").unwrap()),
    );
    reached(
        "an expansion page",
        format!("{:?}", store.expansion("EverQuest", "2026-11-12").unwrap()),
    );
    let kunark = format!(
        "{:?}",
        store.expansion("Ruins of Kunark", "2026-11-12").unwrap()
    );
    reached(
        "an expansion page, by a name only the table has",
        kunark.clone(),
    );
    // Case, because the lookup lowercases both sides and a link can carry
    // either. Not a miss: it has to find the same page.
    assert_eq!(
        format!(
            "{:?}",
            store.expansion("ruins of kunark", "2026-11-12").unwrap()
        ),
        kunark,
        "an expansion page, asked for in lowercase"
    );
    assert!(store
        .expansion("no such expansion", "2026-11-12")
        .unwrap()
        .is_none());
}

/// Legends' own expansions: Classic, and Rulers of Kunark from its day.
///
/// The announced expansion is an editor's before 8 Dec 2026 and everybody's
/// on it, with no deploy between. Its zones are the six the announcement
/// names plus whatever the roster files under Kunark, and none of those are
/// Classic's.
#[test]
fn rulers_of_kunark_appears_on_its_day_with_its_own_zones() {
    let mut store = Store::scratch().unwrap();
    let mut b = a_bundle_of_everything::everything("someone");
    b.zone_roster.push(crate::bundle::RosterZone {
        zone: "Lake of Ill Omen".into(),
        bestiary: false,
        continent: "Kunark".into(),
        from_achievement: true,
    });
    store.ingest(&b, "b1", 10).unwrap();
    // The client's table, which carries Kunark's Travelers before the
    // window does. One the announcement also names, spelled with its
    // article, and one it does not.
    store
        .conn
        .execute_batch(
            r#"INSERT INTO achievement_catalogue
                   (id, name, name_key, description, points, category, path, root)
               VALUES
                   (1,'The Field of Bone Traveler','the field of bone traveler','',0,'c',
                    '["Ruins of Kunark","Exploration"]','Ruins of Kunark'),
                   (2,'Veksar Traveler','veksar traveler','',0,'c',
                    '["Ruins of Kunark","Exploration"]','Ruins of Kunark'),
                   (3,'Hunter of Veksar','hunter of veksar','',0,'c',
                    '["Ruins of Kunark","Hunter"]','Ruins of Kunark')"#,
        )
        .unwrap();
    assert!(store.one_expansion().unwrap());
    let names = |s: &Store, today: &str| -> Vec<String> {
        s.expansions(today)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect()
    };

    // The public, before the day: Classic alone, and no page to guess at.
    store.show_unpublished(false);
    assert_eq!(names(&store, "2026-12-07"), ["EverQuest"]);
    assert!(store
        .expansion("Rulers of Kunark", "2026-12-07")
        .unwrap()
        .is_none());

    // An editor, before the day: both, Kunark not yet out.
    store.show_unpublished(true);
    assert_eq!(
        names(&store, "2026-12-07"),
        ["EverQuest", "Rulers of Kunark"]
    );
    let k = store
        .expansion("rulers of kunark", "2026-12-07")
        .unwrap()
        .unwrap();
    assert!(!k.out);
    let zones: Vec<&str> = k.zones.iter().map(|z| z.zone.as_str()).collect();
    // The Field of Bone once, as the achievement spells it; Veksar from the
    // achievements alone; the Hunter is not a zone.
    assert_eq!(
        zones,
        [
            "Chardok",
            "The Field of Bone",
            "Karnor's Castle",
            "Lake of Ill Omen",
            "The Overthere",
            "Tomar's Terrorfields",
            "Veksar",
        ]
    );
    let classic = store.expansion("Classic", "2026-12-07").unwrap().unwrap();
    assert!(
        !classic.later_out,
        "Classic is still everything before the day"
    );
    assert!(
        classic.zones.iter().all(|z| z.zone != "Lake of Ill Omen"),
        "a Kunark zone was counted as Classic: {:?}",
        classic.zones
    );
    assert!(classic.zones.iter().any(|z| z.zone == "Befallen"));

    // The public, on the day.
    store.show_unpublished(false);
    let list = store.expansions("2026-12-08").unwrap();
    assert_eq!(
        list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["EverQuest", "Rulers of Kunark"]
    );
    assert!(list[1].out);
    assert_eq!(list[1].zones, 7);
    assert!(store
        .expansion("Classic", "2026-12-08")
        .unwrap()
        .unwrap()
        .zones
        .iter()
        .all(|z| z.zone != "Veksar"));
    assert!(
        store
            .expansion("Classic", "2026-12-08")
            .unwrap()
            .unwrap()
            .later_out
    );
}

/// The out-of-era filter asks the spell table which achievement roots name an
/// expansion, and it asks with an `IN` list built from the roots in hand.
///
/// # Why this is a test of its own rather than another `reaches!` line
///
/// `every_read_reaches_rows_behind_the_gate_and_in_front_of_it` builds its
/// fixture from bundles, and `achievement_catalogue` is not something a bundle
/// carries -- it comes from the client's resource files. So that table is
/// empty there, `named` comes back empty, and `out_of_era_roots` returns
/// before it ever reaches the spell query. Every parity assertion in that test
/// passed while the statement this one is about had never run on PostgreSQL
/// at all.
///
/// That is the exact shape the `rowid` defect had: green on SQLite, green in
/// the count of PostgreSQL tests, and wrong on the box. A read has to be
/// *reached* to have been tested.
#[test]
fn the_out_of_era_roots_are_the_expansions_this_server_does_not_run() {
    let mut store = Store::scratch().unwrap();

    // The client's own spell file is what decides whether a root names an
    // expansion or a standing category: a root it uses against a spell is
    // an expansion by the client's account, and one it never uses is not.
    let mut everquest = spell_named(1, "Alpha");
    everquest.expansion = "EverQuest".into();
    let mut kunark = spell_named(2, "Beta");
    kunark.expansion = "Ruins of Kunark".into();
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            spells: vec![everquest, kunark],
        })
        .unwrap();

    // Three roots: a live expansion, an expansion this server does not
    // run, and a category no spell is filed under. Only the middle one is
    // out of era, and the third is the one a careless filter would shut.
    store
        .conn
        .execute_batch(
            r#"INSERT INTO achievement_catalogue
                   (id, name, name_key, description, points, category, path, root)
               VALUES
                   (1,'A','a','',0,'c','["EverQuest"]','EverQuest'),
                   (2,'B','b','',0,'c','["Ruins of Kunark"]','Ruins of Kunark'),
                   (3,'C','c','',0,'c','["Tradeskill"]','Tradeskill')"#,
        )
        .unwrap();

    let live: &[&str] = &["EverQuest"];
    let sorted = |s: &Store| {
        let mut v: Vec<String> = s.out_of_era_roots(live).unwrap().into_iter().collect();
        v.sort();
        v
    };
    assert_eq!(
        sorted(&store),
        vec!["Ruins of Kunark".to_string()],
        "the expansion this server does not run is shut; the live one and the \
         category the spell file never names are not"
    );

    // And the empty-catalogue case the narrowing short-circuits, which is the
    // state the everything test is in — no rows.
    let bare = Store::scratch().unwrap();
    assert!(bare.out_of_era_roots(live).unwrap().is_empty());
}

/// An achievement has a page only where the list would show it.
///
/// The slug index read the window's table whole, and the page reads the list,
/// which hides two kinds: an achievement rooted in an expansion this server
/// does not run, and the Explorer or Traveler of a zone group the zone list
/// hides. `is_page` said yes to both, so `/patch/2026-09-15` linked the four
/// Explorers that patch withdrew, and every one answered 404 on production.
#[test]
fn an_achievement_the_list_hides_has_no_page_key() {
    let mut store = Store::scratch().unwrap();
    let mut kunark = spell_named(2, "Beta");
    kunark.expansion = "Ruins of Kunark".into();
    store
        .load_spells(&SpellFile {
            game: "everquest-legends".into(),
            note: String::new(),
            spells: vec![spell_named(1, "Alpha"), kunark],
        })
        .unwrap();
    store
        .conn
        .execute_batch(
            r#"INSERT INTO achievements (contributor, name, name_key, category, requirements)
                   VALUES ('someone', 'Norrathian Explorer', 'norrathian explorer', 'c', '[]'),
                          ('someone', 'Housing Explorer', 'housing explorer', 'c', '[]'),
                          ('someone', 'Kunark Explorer', 'kunark explorer', 'c', '[]');
               INSERT INTO achievement_catalogue
                   (id, name, name_key, description, points, category, path, root)
               VALUES (1, 'Kunark Explorer', 'kunark explorer', '', 0, 'c',
                       '["Ruins of Kunark"]', 'Ruins of Kunark')"#,
        )
        .unwrap();

    let live: &[&str] = &["EverQuest"];
    let keys: Vec<String> = store
        .page_keys(live)
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "achievement")
        .map(|(_, k)| k)
        .collect();
    assert_eq!(
        keys,
        vec!["norrathian explorer".to_string()],
        "a hidden group's Explorer and an out-of-era achievement have no page, \
         so nothing may link to one"
    );
    // And the page agrees, which is the whole point of reading one list.
    assert!(store
        .achievement("Housing Explorer", live)
        .unwrap()
        .is_empty());
    assert!(store
        .achievement("Kunark Explorer", live)
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .achievement("Norrathian Explorer", live)
            .unwrap()
            .len(),
        1
    );
    // And the front page's count is the list's length.
    assert_eq!(store.achievement_census(live).unwrap(), 1);
}

/// An achievement pairs with the faction its sentence names.
///
/// # Why this is its own test
///
/// The pairing is read out of the sentence the game writes --- `description =
/// <prefix> || f.name || '.'` --- and nothing in the fixtures carried that
/// sentence, so `AchievementView::faction` was empty in every test on the
/// board and the column may as well not have been selected. That mattered the
/// day the subquery was wrapped in a `CASE WHEN description LIKE <prefix>%`
/// to stop it scanning the faction list once per catalogue row: the whole
/// suite passed and proved nothing about the change.
///
/// The guard is a `LIKE`, and it may only narrow what reaches the subquery,
/// never change the answer --- which is asserted here rather than reasoned
/// about.
#[test]
fn an_achievement_names_the_faction_its_sentence_names() {
    let store = Store::scratch().unwrap();

    store.conn
        .execute_batch(
            r#"INSERT INTO factions (id, name, name_key, floor, ceiling, category)
                   VALUES (1, 'Clan Crushbone', 'clan_crushbone', -2000, 2000, 'c');
               INSERT INTO achievements (contributor, name, name_key, category, requirements)
                   -- `name_key` is `key(name)`, which is the trimmed
                   -- lowercase name: the catalogue and the window are
                   -- folded together on it, and an underscored key here
                   -- would list each achievement twice.
                   VALUES ('someone', 'Ally of the Clan', 'ally of the clan', 'c', '[]'),
                          ('someone', 'Something Else',   'something else',   'c', '[]');
               INSERT INTO achievement_catalogue
                   (id, name, name_key, description, points, category, path, root)
               VALUES
                   (1,'Ally of the Clan','ally of the clan',
                    'This achievement is completed by reaching maximum faction standing with Clan Crushbone.',
                    10,'c','[]',''),
                   -- The row the guard must let past unpaired: it says
                   -- nothing about a faction, and a `LIKE` that matched
                   -- it would be a wrong answer rather than a slow one.
                   (2,'Something Else','something else','Kill a thing.',5,'c','[]','')"#,
        )
        .unwrap();

    let read = |s: &Store| {
        let mut v: Vec<(String, String)> = s
            .achievements(&[])
            .unwrap()
            .into_iter()
            .map(|a| (a.name, a.faction))
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        read(&store),
        vec![
            ("Ally of the Clan".to_string(), "Clan Crushbone".to_string()),
            ("Something Else".to_string(), String::new()),
        ],
        "the sentence names the faction; the other achievement names none"
    );
}

/// The counts a list shows are the ones the full read would have produced.
///
/// # Why this is asserted rather than reasoned about
///
/// `patch_summaries` exists so the two list pages stop reading five tables per
/// patch to print eight numbers. That makes it a second way of arriving at a
/// number the site already had a way of arriving at, which is the shape this
/// codebase has been bitten by four times — the item, creature, tradeskill and
/// achievement counts each said something the page behind them contradicted.
///
/// So the summary is not checked against hand-written expectations. It is
/// checked against `patches()`, the full read it replaces, field by field. If
/// the two ever disagree this fails, whichever of them is wrong.
///
/// The fixture is built to hit the three places a naive `COUNT(*)` would be
/// wrong:
///
/// * one spell changed in **two** fields — the full read groups those into one
///   entry, so the count is of spells and not of rows;
/// * an achievement row with a `kind` the full read drops on the floor;
/// * a patch with nothing in any of the three tables, which must come back as
///   zeroes and not be missing from the list.
#[test]
fn a_patch_summary_counts_what_the_full_read_would_have() {
    let mut store = Store::scratch().unwrap();

    let busy = PatchRow {
        label: "busy".into(),
        date: "2026-08-25".into(),
        name: "Hotfix".into(),
        files_changed: 4,
        files_added: 2,
        files_removed: 1,
        files_local: 9, // counted apart, and must not reach `files()`
        spells_added: vec![
            PatchSpell {
                id: 1,
                name: "Alpha".into(),
            },
            PatchSpell {
                id: 2,
                name: "Beta".into(),
            },
        ],
        spells_removed: vec![PatchSpell {
            id: 3,
            name: "Gamma".into(),
        }],
        spells_changed: vec![
            // Two fields on one spell. A row count would say 2 here; the full
            // read groups by id and says 1.
            PatchSpellChange {
                id: 4,
                name: "Delta".into(),
                changes: vec![
                    PatchChange {
                        field: "mana".into(),
                        said: "10 -> 12".into(),
                    },
                    PatchChange {
                        field: "range".into(),
                        said: "100 -> 120".into(),
                    },
                ],
            },
            PatchSpellChange {
                id: 5,
                name: "Epsilon".into(),
                changes: vec![PatchChange {
                    field: "mana".into(),
                    said: "1 -> 2".into(),
                }],
            },
        ],
        strings_added: vec![PatchString {
            id: 10,
            text: "one".into(),
        }],
        strings_removed: vec![PatchString {
            id: 11,
            text: "two".into(),
        }],
        strings_changed: vec![PatchStringChange {
            id: 12,
            was: "a".into(),
            now: "b".into(),
        }],
        achievements_added: vec![PatchAchievement {
            id: 20,
            name: "Ach".into(),
            points: 5,
        }],
        achievements_removed: vec![PatchAchievement {
            id: 21,
            name: "Gone".into(),
            points: 5,
        }],
        achievements_changed: vec![PatchAchievementChange {
            id: 22,
            name: "Moved".into(),
            fields: vec![
                PatchField {
                    field: "points".into(),
                    was: "5".into(),
                    now: "10".into(),
                },
                PatchField {
                    field: "name".into(),
                    was: "x".into(),
                    now: "y".into(),
                },
            ],
        }],
        ..Default::default()
    };
    // A patch that changed nothing this page counts. It still has to appear.
    let quiet = PatchRow {
        label: "quiet".into(),
        date: "2026-08-18".into(),
        files_changed: 1,
        ..Default::default()
    };
    store
        .ingest_patches(&PatchFile {
            note: String::new(),
            patches: vec![busy, quiet],
        })
        .unwrap();

    // A row whose `kind` is none of the three the reader knows. `fill_patch`
    // drops it on the floor, so the count must drop it too -- and nothing
    // reachable through `ingest_patches` can produce one, which is why it is
    // written straight in. Without this the `kind IN (...)` filter in
    // `patch_summaries` is untested and a plain `COUNT(*)` passes.
    store
        .conn
        .execute_batch(
            "INSERT INTO patch_achievements
                 (label, achievement_id, name, kind, seq, field, was, now)
             VALUES ('busy', 23, 'Odd', 'note', 0, '', '', '')",
        )
        .unwrap();

    let full = store.patches().unwrap();
    let brief = store.patch_summaries().unwrap();
    assert_eq!(full.len(), 2, "both patches are listed");
    assert_eq!(
        brief.len(),
        full.len(),
        "the summary lists the same patches"
    );

    for (f, b) in full.iter().zip(brief.iter()) {
        assert_eq!(f.label, b.label, "and in the same order");
        assert_eq!(b.date, f.date);
        assert_eq!(b.name, f.name);
        assert_eq!(b.spells_added, f.added.len(), "{}: spells added", f.label);
        assert_eq!(
            b.spells_removed,
            f.removed.len(),
            "{}: spells removed",
            f.label
        );
        assert_eq!(
            b.spells_changed,
            f.changed.len(),
            "{}: spells changed",
            f.label
        );
        assert_eq!(
            b.strings,
            f.strings_added.len() + f.strings_removed.len() + f.strings_changed.len(),
            "{}: strings",
            f.label
        );
        assert_eq!(
            b.achievements,
            f.achievements_added.len()
                + f.achievements_removed.len()
                + f.achievements_changed.len(),
            "{}: achievements",
            f.label
        );
        assert_eq!(
            b.files(),
            (f.files_changed + f.files_added + f.files_removed) as usize,
            "{}: files",
            f.label
        );
    }

    // The numbers themselves, so a change that broke *both* paths together
    // still fails: the comparison above would pass on two matching wrongs.
    let busy = brief.iter().find(|p| p.label == "busy").unwrap();
    assert_eq!((busy.spells_added, busy.spells_removed), (2, 1));
    // Three rows in `patch_spells` with a changed kind -- two for Delta, one
    // for Epsilon -- and two spells changed. A `COUNT(*)` would say 3 here,
    // which is the reason for the `COUNT(DISTINCT spell_id)`.
    assert_eq!(
        busy.spells_changed, 2,
        "two spells changed, not three field rows"
    );
    assert_eq!(busy.spells(), 5);
    assert_eq!(busy.strings, 3);
    assert_eq!(
        busy.achievements, 4,
        "one added, one removed, two fields changed"
    );
    assert_eq!(
        busy.files(),
        7,
        "the 9 local files are counted apart and stay out"
    );

    let quiet = brief.iter().find(|p| p.label == "quiet").unwrap();
    assert_eq!(
        (quiet.spells(), quiet.strings, quiet.achievements),
        (0, 0, 0)
    );
    assert_eq!(
        quiet.files(),
        1,
        "a patch with no rows still reports its files"
    );
}
