//! Raid kills and the leaderboard, focus effects, and reward chests.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// Build a kill, so a test can say only what it is about.
pub(crate) fn a_kill(at: i64, boss: &str, difficulty: i64, build: &str, zone: &str) -> RaidKillDoc {
    RaidKillDoc {
        character: "Voxl".into(),
        server: "freeport".into(),
        at,
        boss: boss.into(),
        difficulty,
        solo: true,
        zone: zone.into(),
        build: build.into(),
        // A fight that began 100 seconds before the boss died, unless a test
        // overrides it. The figures the ranking reads are `at` and `enc_start`,
        // never `duration`, so the two are deliberately set apart here: a test
        // whose fixture agreed with both could not tell which one was read.
        duration: 999,
        parser_seconds: 7,
        enc_start: at - 100,
        enc_end: at,
        your_damage: 50_000,
        your_dps: 500.0,
        total_damage: 60_000,
        ..Default::default()
    }
}

/// Focus effects, catalogued as objects rather than as a filter on items.
///
/// Every query here was new SQL and the catalogue is read on the server: a
/// `COUNT(DISTINCT ...)` with a correlated subquery and an `IN` list built at
/// run time are exactly the shapes that passed on SQLite and failed on
/// PostgreSQL before.
///
/// The fixture is built to falsify the three claims the pages make that a
/// naive implementation gets wrong:
///
/// - ranks sort `I, II, III` and not `I, III, II`, which is what a string
///   sort gives you;
/// - an item carrying two ranks of one family counts **once** in the family
///   total and once in each rank it actually carries;
/// - an item nobody has read a base tooltip for is still listed, and listed
///   last, because "carries it, nothing else known" is a fact and not a gap.
#[test]
fn a_focus_effect_is_an_object_with_ranks_and_carriers() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.sources = Some(vec!["item_facts".into()]);
    b.item_facts = vec![
        // Two ranks of one family on a single item. The family must count
        // this once; each rank must count it.
        ItemFacts {
            item: "Diamondine Earring".into(),
            source: "screenshot".into(),
            slot: "Ear".into(),
            classes: vec!["Warrior".into()],
            stats: vec![ItemStat {
                name: "AC".into(),
                value: 7,
                heroic: None,
            }],
            effects: vec![
                "Focus Effect: Affliction Efficiency I".into(),
                "Focus Effect: Affliction Efficiency III".into(),
            ],
            ..Default::default()
        },
        ItemFacts {
            item: "Polished Bone Bracelet".into(),
            source: "screenshot".into(),
            slot: "Wrist".into(),
            classes: vec!["Shaman".into()],
            stats: vec![ItemStat {
                name: "AC".into(),
                value: 5,
                heroic: None,
            }],
            effects: vec!["Focus Effect: Affliction Efficiency II".into()],
            ..Default::default()
        },
        // An item nobody has photographed ungraded. Its slot and its
        // classes are on file at +5 and are true of the item; its AC is
        // on file at +5 and is *not*. This is the shape the first
        // version got wrong: it required `tier = 0` for all three and
        // printed "not read" for an item whose slot it was holding.
        ItemFacts {
            item: "Squallsurge Shawl +5".into(),
            tier: 5,
            source: "screenshot".into(),
            slot: "Shoulders".into(),
            classes: vec!["Shaman".into()],
            stats: vec![ItemStat {
                name: "AC".into(),
                value: 40,
                heroic: None,
            }],
            effects: vec!["Focus Effect: Affliction Efficiency I".into()],
            ..Default::default()
        },
        // A different family, and an unranked one, so the grouping has
        // something to separate and the rank-0 case is exercised.
        ItemFacts {
            item: "Green Silken Drape".into(),
            source: "screenshot".into(),
            slot: "Back".into(),
            classes: vec!["Necromancer".into()],
            effects: vec!["Focus Effect: Minion of Hate".into()],
            ..Default::default()
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    // An item with a focus and no base reading at all. Written straight,
    // because a bundle that states no slot still produces a `tier = 0`
    // row -- and the case worth testing is the one with no row.
    store
        .conn
        .execute(
            "INSERT INTO item_effects
             (contributor, item, base_key, tier, kind, spell, spell_key, detail)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
            &params![
                "someone",
                "Unread Trinket",
                "unread_trinket",
                0i64,
                "focus",
                "Affliction Efficiency I",
                "affliction efficiency i",
                ""
            ],
        )
        .unwrap();

    let cat = store.focus_catalog().unwrap();
    let names: Vec<&str> = cat.iter().map(|f| f.family.as_str()).collect();
    assert_eq!(
        names,
        vec!["Affliction Efficiency", "Minion of Hate"],
        "families alphabetical, and an unranked effect is a family of one"
    );

    let eff = &cat[0];
    assert_eq!(
        eff.ranks.iter().map(|r| r.rank).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "ranks ascend by number, which a sort on the name would not give"
    );
    assert_eq!(
        eff.items, 4,
        "four distinct items carry the family -- the earring carries two \
         ranks of it and is still one item"
    );
    assert_eq!(
        eff.ranks[0].items, 3,
        "rank I: the earring, the shawl and the unread one"
    );
    assert_eq!(eff.ranks[1].items, 1);
    assert_eq!(eff.ranks[2].items, 1);
    assert_eq!(cat[1].ranks[0].rank, 0, "no rank in the name is rank 0");

    // The page, by slug.
    assert!(
        store.focus_effect("no_such_focus").unwrap().is_none(),
        "a slug nothing answers to is None, not an empty page"
    );
    let p = store
        .focus_effect("affliction_efficiency_i")
        .unwrap()
        .expect("the effect");
    assert_eq!(p.name, "Affliction Efficiency I");
    assert_eq!(p.family, "Affliction Efficiency");
    assert_eq!(p.rank, 1);
    assert_eq!(
        p.siblings
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Affliction Efficiency I",
            "Affliction Efficiency II",
            "Affliction Efficiency III"
        ],
        "the page carries the whole family, so 'is there a better one' \
         needs no second search"
    );

    let who: Vec<&str> = p.carriers.iter().map(|c| c.item.as_str()).collect();
    assert_eq!(
        who,
        vec!["Diamondine Earring", "Squallsurge Shawl", "Unread Trinket"],
        "described items first, unread ones last -- still listed. The \
         shawl is named without its grade: the row is the item, folded \
         across every grade of it, and printing `+5` would say you need \
         a +5 to get the focus"
    );

    // The graded-only reading, which is three separate judgements.
    let shawl = &p.carriers[1];
    assert_eq!(
        shawl.slot, "Shoulders",
        "slot does not vary with grade, so a +5 reading states it"
    );
    assert_eq!(shawl.classes, "Shaman", "nor do classes");
    assert_eq!(
        shawl.ac, None,
        "AC *does* vary with grade -- most of what a grade buys -- so an \
         item known only at +5 shows no AC rather than a graded one \
         dressed as the item's"
    );
    let earring = &p.carriers[0];
    assert_eq!(earring.slot, "Ear");
    assert_eq!(earring.ac, Some(7), "AC comes off the stats table");
    assert_eq!(earring.slug, "diamondine_earring");
    assert!(!earring.augment);
    assert_eq!(
        p.carriers[2].ac, None,
        "not read is not zero: an item nobody has photographed has no AC, \
         which is a different fact from an item with none"
    );
    assert!(
        p.carriers[2].slot.is_empty(),
        "and no reading at any grade means no slot either"
    );

    // The other rank is its own page, and does not borrow this one's
    // carriers.
    let two = store
        .focus_effect("affliction_efficiency_ii")
        .unwrap()
        .expect("rank II");
    assert_eq!(
        two.carriers
            .iter()
            .map(|c| c.item.as_str())
            .collect::<Vec<_>>(),
        vec!["Polished Bone Bracelet"]
    );
}

/// The four facts a focus effect's slots state exactly.
///
/// Built from the real slots of `Affliction Efficiency I` (spell 2363), which
/// the site already renders as six numbered rows nobody can read:
///
/// ```text
/// 1  focus manacost modifier   1   —   100
/// 2  focus level maximum      20   —   100
/// 3  focus beneficial          0   —   100
/// 4  focus duration minimum    5   —   100
/// ```
///
/// Note what is *not* asserted: the 23%. That figure is in the description
/// prose and nowhere in the slots -- the modifier slot reads `base 1` -- so
/// the page renders the prose for the size and these for the shape. A version
/// of this that tried to compute the percentage would have invented it.
#[test]
fn a_focus_effects_shape_is_read_from_its_slots() {
    use crate::spells::Effect;
    let slots = |v: Vec<(i64, i64)>| -> Vec<Effect> {
        v.into_iter()
            .enumerate()
            .map(|(i, (spa, base))| Effect {
                slot: i as i64 + 1,
                spa,
                base,
                ..Default::default()
            })
            .collect()
    };

    let m = crate::store::focus_mechanics(&slots(vec![(132, 1), (134, 20), (138, 0), (140, 5)]));
    assert_eq!(m.modifies, Some("mana cost"));
    assert_eq!(m.level_cap, Some(20));
    assert_eq!(m.beneficial, Some(false), "0 is detrimental");
    assert_eq!(
        m.min_duration_secs,
        Some(30),
        "5 ticks is 30 seconds -- printed in the unit a reader thinks in"
    );

    // A healing focus, beneficial, with no duration floor.
    let m = crate::store::focus_mechanics(&slots(vec![(125, 10), (134, 50), (138, 1)]));
    assert_eq!(m.modifies, Some("healing"));
    assert_eq!(m.beneficial, Some(true));
    assert_eq!(
        m.min_duration_secs, None,
        "no slot 140 is not a floor of zero"
    );

    // A slot family this does not know stays unnamed rather than becoming
    // "effect 219" in a sentence about what an item does for you.
    let m = crate::store::focus_mechanics(&slots(vec![(219, 4)]));
    assert_eq!(m.modifies, None);
    assert_eq!(m.level_cap, None);

    // An unexpected value in the beneficial slot is silence, not a guess.
    let m = crate::store::focus_mechanics(&slots(vec![(138, 7)]));
    assert_eq!(m.beneficial, None);

    // Nothing at all.
    let m = crate::store::focus_mechanics(&[]);
    assert!(m.modifies.is_none() && m.level_cap.is_none());
}

/// Where a focus effect can actually go, and what the best host for it is.
///
/// The question the page has to answer: "Burning Affliction III is a must-have
/// for this build -- what is the best belt that can take it." Three facts join
/// up to answer it, and each is asserted on its own here:
///
///   1. the effect is carried by an `(Exaltation)` augment;
///   2. the augment states its own slot and its own classes, and the host must
///      match the first while the character must satisfy the second;
///   3. the hosts are ranked by the ordinary gear score, so this page and
///      `/best-in-slot` cannot disagree about which belt is better.
///
/// A correlated join, a bracketed flag match and a `LIKE` over a built string
/// are exactly the shapes that passed on SQLite and failed on PostgreSQL in
/// this file before.
#[test]
fn a_focus_effect_knows_which_items_can_carry_it() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut store = Store::scratch().unwrap();
    let mut b = Bundle::new("someone", 1_000);
    b.sources = Some(vec!["item_facts".into()]);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    b.item_facts = vec![
        // The augment. It is worn in Waist, which is what says its host
        // must be a belt, and it refuses everybody but these three.
        ItemFacts {
            item: "Bone-Clasped Girdle (Exaltation)".into(),
            source: "screenshot".into(),
            slot: "Waist".into(),
            classes: vec!["SHM".into(), "NEC".into(), "DRU".into()],
            flags: vec!["Augmentation".into()],
            // Deliberately carries a figure. Nothing on file does today,
            // which is the only reason augments never surfaced in a
            // ranking -- luck, not a rule.
            stats: vec![stat("AC", 40)],
            effects: vec!["Focus Effect: Burning Affliction III".into()],
            ..Default::default()
        },
        ItemFacts {
            item: "Skinner's Belt".into(),
            source: "screenshot".into(),
            slot: "Waist".into(),
            classes: vec!["SHM".into()],
            stats: vec![stat("Wisdom", 15), stat("Stamina", 15)],
            ..Default::default()
        },
        ItemFacts {
            item: "Plain Cord".into(),
            source: "screenshot".into(),
            slot: "Waist".into(),
            classes: vec!["SHM".into()],
            stats: vec![stat("AC", 2)],
            ..Default::default()
        },
        // Right classes, wrong slot: the augment is a belt augment.
        ItemFacts {
            item: "Fine Helm".into(),
            source: "screenshot".into(),
            slot: "Head".into(),
            classes: vec!["SHM".into()],
            stats: vec![stat("AC", 30)],
            ..Default::default()
        },
        // A belt the Shaman cannot wear.
        ItemFacts {
            item: "Warrior's Cinch".into(),
            source: "screenshot".into(),
            slot: "Waist".into(),
            classes: vec!["WAR".into()],
            stats: vec![stat("AC", 30)],
            ..Default::default()
        },
    ];
    store.ingest(&b, "bundle-1", 1_000).unwrap();

    let shm = vec!["SHM".to_string()];
    let got = store
        .focus_hosts("Burning Affliction III", &shm, 10)
        .unwrap()
        .expect("the effect is on an augment");

    assert_eq!(got.aug.item, "Bone-Clasped Girdle (Exaltation)");
    assert_eq!(
        got.aug.slot, "Waist",
        "the augment's slot is the host's slot"
    );
    assert!(got.usable, "the augment allows a Shaman");

    let names: Vec<&str> = got.hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Skinner's Belt", "Plain Cord"],
        "belts the character can wear, best first -- no helm, no \
         Warrior-only belt"
    );
    assert!(
        !names.contains(&"Bone-Clasped Girdle (Exaltation)"),
        "the augment is not a host for itself: an augment is a thing that \
         goes *in* an item, and it carries AC 40 here precisely so that a \
         ranking which could not tell the difference would put it first"
    );
    assert_eq!(got.considered, 2, "two belts were ranked");

    // The augment's own class list is a second gate, and failing it is
    // not the same as there being no belts.
    let war = vec!["WAR".to_string()];
    let got = store
        .focus_hosts("Burning Affliction III", &war, 10)
        .unwrap()
        .unwrap();
    assert!(!got.usable, "the augment refuses a Warrior");
    assert!(
        !got.hosts.is_empty(),
        "and the honest answer still names the belts, with the obstacle \
         stated, rather than an empty list that looks like no data"
    );

    // An effect carried only by items, never by an augment, cannot be
    // moved anywhere and says so.
    assert!(store
        .focus_hosts("No Such Focus", &shm, 10)
        .unwrap()
        .is_none());
}

/// The whole point of the table, and the thing it must never get wrong.
///
/// A time is the span from the fight starting to the boss dying. The parser's
/// own figure is often a snapshot taken mid-fight -- 23 of 152 kills on file,
/// and the shortest figure for every boss was one of them -- so the fixture
/// here states a `parser_seconds` of 7 against a real 100 and the test asserts
/// the ranking never reaches for it.
///
/// This was new SQL, and `raid_kills` is read on the server.
#[test]
fn a_time_is_measured_to_the_kill_and_not_taken_from_the_parser() {
    let mut store = Store::scratch().unwrap();
    let file = RaidKillFile {
        covers: vec![RaidKillScope {
            character: "Voxl".into(),
            server: "freeport".into(),
        }],
        kills: vec![a_kill(
            2_000,
            "Lady Vox",
            0,
            "WAR/BRD/SHM",
            "Permafrost Keep - Solo",
        )],
    };
    store.put_raid_kills(&file).unwrap();

    let got = store.raid_kills(&[]).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0].seconds(),
        100,
        "the time is `at - enc_start`, not the parser's 7 and not the 999 \
         in `duration`"
    );
    assert!(
        got[0].parser_disagrees(),
        "a 7-second claim about a 100-second fight is a disagreement worth \
         showing"
    );
}

/// A kill nothing can time does not become the record.
///
/// The row this is about is real: a Cazic-Thule kill on 22 August matched a
/// placeholder encounter titled `Unknown encounter`, one second long, with no
/// damage on either side. Both `duration` and `parser_seconds` read 1, and a
/// one-second Cazic-Thule went to the top of its tier.
#[test]
fn an_untimed_kill_is_unranked_rather_than_instant() {
    let mut store = Store::scratch().unwrap();
    let mut broken = a_kill(
        5_000,
        "Cazic-Thule",
        1,
        "WAR/BRD/SHM",
        "The Plane of Fear - Solo",
    );
    // What the placeholder looked like: the encounter starts at the kill,
    // so there is no span at all.
    broken.enc_start = 5_000;
    broken.enc_end = 5_001;
    broken.duration = 1;
    broken.parser_seconds = 1;
    let real = a_kill(
        6_000,
        "Cazic-Thule",
        1,
        "WAR/BRD/SHM",
        "The Plane of Fear - Solo",
    );

    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![broken, real],
        })
        .unwrap();

    let board = store.leaderboard(&[]).unwrap();
    let cell = board
        .records
        .iter()
        .find(|r| r.difficulty == 1)
        .expect("a cell for tier 1");
    assert_eq!(cell.kills, 2, "both kills are counted");
    assert_eq!(cell.unranked, 1, "one of them cannot be timed");
    assert_eq!(
        cell.best_seconds, 100,
        "the record is the fight that can be measured, not the 1-second \
         placeholder"
    );
}

/// An unstated mode may not take a record from a kill that stated one.
///
/// `The Plane of Hate 4 (Refined)` names a tier and no mode, and which it was
/// is not recoverable. Reading that as solo would invent the fact that makes
/// the comparison legal -- the same mistake `Mode::Instance` exists to record,
/// which once mislabelled 31,179 kills.
#[test]
fn a_kill_whose_mode_was_never_written_down_sets_no_record() {
    let mut store = Store::scratch().unwrap();
    // The faster of the two, and the one whose mode nobody wrote down.
    let mut unstated = a_kill(
        7_000,
        "Innoruuk, the Prince of Hate",
        4,
        "WAR/BRD/SHM",
        "The Plane of Hate 4 (Refined)",
    );
    unstated.enc_start = 7_000 - 30;
    let stated = a_kill(
        8_000,
        "Innoruuk, the Prince of Hate",
        4,
        "WAR/BRD/SHM",
        "The Plane of Hate - Solo 4 (Refined)",
    );

    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![unstated, stated],
        })
        .unwrap();

    let got = store.raid_kills(&[]).unwrap();
    let odd = got.iter().find(|k| k.at == 7_000).unwrap();
    assert_eq!(
        odd.mode, "instance",
        "a tier with no mode marker is not solo"
    );
    assert!(!odd.ranks(), "and it is not eligible to set a record");
    assert_eq!(odd.seconds(), 30, "which is not the same as being untimed");

    let board = store.leaderboard(&[]).unwrap();
    let cell = board.records.iter().find(|r| r.difficulty == 4).unwrap();
    assert_eq!(
        cell.best_seconds, 100,
        "the slower solo kill holds the record, because it is the only one \
         that can be compared with anything"
    );
}

/// An empty zone is not the open world.
///
/// `Zone::parse("")` is `Mode::Open`, which is right for an unmarked zone
/// *name* and wrong for an absent zone *line*. Two kills on file have no zone
/// at all.
#[test]
fn an_absent_zone_line_leaves_the_mode_unstated() {
    let mut store = Store::scratch().unwrap();
    let mut nowhere = a_kill(9_000, "Master Yael", 0, "WAR/CLR/BRD", "");
    nowhere.zone = String::new();
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![nowhere],
        })
        .unwrap();
    let got = store.raid_kills(&[]).unwrap();
    assert_eq!(got[0].mode, "", "not `open` -- nothing said so");
    assert!(!got[0].ranks());
}

/// Ranking never crosses a tier.
///
/// The instance tier changes the fight and not the reward, so a tier 0 kill
/// ranked against a tier 4 one would make the easy version the record holder
/// permanently. The fixture makes the tier 4 kill the *slower* one, so a test
/// that passed by accident would have to rank them together and still get this
/// right.
#[test]
fn a_tier_is_ranked_only_against_itself() {
    let mut store = Store::scratch().unwrap();
    let mut slow = a_kill(
        11_000,
        "Lord Nagafen",
        4,
        "WAR/BRD/SHM",
        "Nagafen's Lair - Solo 4",
    );
    slow.enc_start = 11_000 - 400;
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![
                a_kill(
                    10_000,
                    "Lord Nagafen",
                    0,
                    "WAR/BRD/SHM",
                    "Nagafen's Lair - Solo",
                ),
                slow,
            ],
        })
        .unwrap();

    let got = store.raid_kills(&[]).unwrap();
    for k in &got {
        assert_eq!(k.rank, 1, "each is the only kill at its own tier");
        assert_eq!(k.of, 1, "and is ranked against nothing else");
    }
}

/// A raid-kill file from the test server is refused whole.
///
/// eqlparserd's history holds 46 test-server kills of Nomeregard's. The export
/// leaves them out now, and this is the ingest's half of the same rule, for an
/// export made by a daemon that predates it.
#[test]
fn a_raid_kill_file_naming_the_test_server_is_refused() {
    let mut store = Store::scratch().unwrap();
    let mut tested = a_kill(
        13_000,
        "Lady Vox",
        0,
        "WAR/BRD/SHM",
        "Permafrost Keep - Solo",
    );
    tested.server = "Test".into();
    let played = a_kill(
        13_500,
        "Lady Vox",
        0,
        "WAR/BRD/SHM",
        "Permafrost Keep - Solo",
    );
    let err = store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![played.clone(), tested],
        })
        .unwrap_err();
    assert!(err.to_string().contains("Test server"), "{err}");

    let covered = RaidKillFile {
        covers: vec![RaidKillScope {
            character: "Nomeregard".into(),
            server: "test".into(),
        }],
        kills: vec![played],
    };
    assert!(
        store.put_raid_kills(&covered).is_err(),
        "a scope names a server too"
    );
    assert!(
        store.raid_kills(&[]).unwrap().is_empty(),
        "and the played kill was not kept either"
    );
}

/// An export that declares no scope deletes nothing.
///
/// An empty declared source is a delete, and this project has been bitten by
/// that: a hand-made bundle with a plausible source list and no rows cleared
/// 3,303 rows. A raid-kill file states what it covers, and a file that states
/// nothing adds rather than replaces.
#[test]
fn an_export_that_declares_no_scope_replaces_nothing() {
    let mut store = Store::scratch().unwrap();
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![a_kill(
                12_000,
                "Lady Vox",
                0,
                "WAR/BRD/SHM",
                "Permafrost Keep - Solo",
            )],
        })
        .unwrap();

    // A second file, covering nothing and carrying nothing. The dangerous
    // shape: it looks exactly like a full export that found no kills.
    let saved = store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![],
        })
        .unwrap();
    assert_eq!(saved.replaced, 0);
    assert_eq!(
        store.raid_kills(&[]).unwrap().len(),
        1,
        "the kill that was already there survived a file that claimed nothing"
    );

    // And now one that *does* declare the scope, with no rows in it. That is a
    // deletion, and it is meant to be.
    let saved = store
        .put_raid_kills(&RaidKillFile {
            covers: vec![RaidKillScope {
                character: "Voxl".into(),
                server: "freeport".into(),
            }],
            kills: vec![],
        })
        .unwrap();
    assert_eq!(saved.replaced, 1);
    assert!(store.raid_kills(&[]).unwrap().is_empty());
}

/// A scoped export leaves another character alone.
#[test]
fn replacing_one_character_does_not_touch_another() {
    let mut store = Store::scratch().unwrap();
    let mut theirs = a_kill(
        13_000,
        "Lady Vox",
        0,
        "WAR/BRD/SHM",
        "Permafrost Keep - Solo",
    );
    theirs.character = "Nomeregard".into();
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![
                a_kill(
                    13_500,
                    "Lady Vox",
                    0,
                    "WAR/BRD/SHM",
                    "Permafrost Keep - Solo",
                ),
                theirs,
            ],
        })
        .unwrap();

    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![RaidKillScope {
                character: "Voxl".into(),
                server: "freeport".into(),
            }],
            kills: vec![],
        })
        .unwrap();

    let left = store.raid_kills(&[]).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].character, "Nomeregard");
}

/// The boss reaches the database under the name the bestiary files it under.
///
/// `Innoruuk` and `Innoruuk, the Prince of Hate` are the same creature and only
/// one of them joins to `raid_encounters`. Getting this wrong shows an empty
/// raid rather than an error.
#[test]
fn a_boss_is_stored_under_the_bestiary_spelling() {
    let mut store = Store::scratch().unwrap();
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![a_kill(
                14_000,
                "Innoruuk",
                0,
                "WAR/BRD/SHM",
                "The Plane of Hate - Solo",
            )],
        })
        .unwrap();
    let got = store.raid_kills(&[]).unwrap();
    assert_eq!(got[0].boss, "Innoruuk, the Prince of Hate");
    assert_eq!(
        got[0].boss_key,
        crate::store::key("Innoruuk, the Prince of Hate")
    );

    // And every name the map knows round-trips, so a boss added to one side
    // and not the other is caught here rather than on a page.
    for (parser, bestiary) in crate::store::BOSS_NAMES {
        assert_eq!(crate::store::bestiary_name(parser), *bestiary);
    }
}

/// The server filter narrows, and an empty list is not an empty result.
///
/// `WHERE server IN ()` is a syntax error in one dialect and always-false in
/// the other, so "no filter" has to be spelled as no clause at all.
#[test]
fn an_empty_server_list_is_no_filter_rather_than_no_rows() {
    let mut store = Store::scratch().unwrap();
    let mut elsewhere = a_kill(
        15_000,
        "Lady Vox",
        0,
        "CLR/SHD/BRD",
        "Permafrost Keep - Solo",
    );
    elsewhere.server = "halas".into();
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![],
            kills: vec![
                a_kill(
                    15_500,
                    "Lady Vox",
                    0,
                    "WAR/BRD/SHM",
                    "Permafrost Keep - Solo",
                ),
                elsewhere,
            ],
        })
        .unwrap();

    assert_eq!(
        store.raid_kills(&[]).unwrap().len(),
        2,
        "no list is no filter"
    );
    assert_eq!(
        store.raid_kills(&["freeport".to_string()]).unwrap().len(),
        1,
        "a list narrows"
    );

    // And the board says what it is holding back, rather than presenting the
    // remainder as the whole record.
    let board = store.leaderboard(&["freeport".to_string()]).unwrap();
    assert_eq!(board.total, 1);
    assert_eq!(board.excluded_kills, 1);
    assert_eq!(board.excluded_builds, vec!["CLR/SHD/BRD".to_string()]);
}

/// A kill that may not set a record still knows how long it took.
///
/// The case is real and it is the one a reader notices first: the fastest T4
/// Innoruuk kill on file — 2m 17s, quicker than all six ranked ones — came
/// from a log whose zone line read `The Plane of Hate 4 (Refined)`, with no
/// party word. The client writes it that way for that tier; `Zone::parse`
/// cannot tell solo from group, so the kill sets no record, which is right.
///
/// What was wrong was the cell printing `—` for it. A dash means "nothing can
/// say how long", and this row can say exactly how long — so `best_seconds`
/// (the ranking) and `best_measured` (the clock) are kept apart, and the page
/// shows the second struck through rather than the first as an absence.
#[test]
fn a_kill_that_sets_no_record_still_reports_its_time() {
    let mut store = Store::scratch().unwrap();
    let mut fast = a_kill(
        9_000,
        "Innoruuk",
        4,
        "SHD/MNK/SHM",
        "The Plane of Hate 4 (Refined)",
    );
    fast.enc_start = 9_000 - 137;
    let mut slow = a_kill(
        8_000,
        "Innoruuk",
        4,
        "WAR/BRD/SHM",
        "The Plane of Hate - Solo 4 (Refined)",
    );
    slow.enc_start = 8_000 - 180;
    store
        .put_raid_kills(&RaidKillFile {
            covers: vec![RaidKillScope {
                character: "Voxl".into(),
                server: "freeport".into(),
            }],
            kills: vec![fast, slow],
        })
        .unwrap();

    let board = store.leaderboard(&[]).unwrap();
    let of = |build: &str| {
        board
            .records
            .iter()
            .find(|r| r.build == build && r.difficulty == 4)
            .unwrap_or_else(|| panic!("no record for {build}"))
    };

    let unrankable = of("SHD/MNK/SHM");
    assert_eq!(unrankable.best_seconds, 0, "it sets no record");
    assert_eq!(
        unrankable.best_measured, 137,
        "and the clock still read 137 seconds, which the cell must be able to print"
    );
    assert_eq!(unrankable.unranked, 1);

    // The solo one is unaffected, and the two do not rank against each other.
    let ranked = of("WAR/BRD/SHM");
    assert_eq!(ranked.best_seconds, 180);
    assert_eq!(
        ranked.best_measured, 180,
        "the two agree wherever a record stands"
    );
    assert_eq!(ranked.unranked, 0);

    // And the faster, unrankable kill did not take the ranked one's place.
    let kills = store.raid_kills(&[]).unwrap();
    let fastest = kills.iter().find(|k| k.build == "SHD/MNK/SHM").unwrap();
    assert_eq!(
        fastest.seconds(),
        137,
        "the kill page shows the measured time"
    );
    assert!(!fastest.ranks(), "and the leaderboard will not rank it");
    assert_eq!(fastest.rank, 0, "so it is not 1st of anything");
}

/// A spell page fetches the spells its effect slots trigger, so the table
/// can name them.
///
/// The 10 Nov 2026 patch gave Denon's Desperate Dirge a second slot:
/// "trigger spell", base 100 (the chance), base2 74148 (Denon's Desperate
/// Echo). The page printed "trigger spell 100" and no spell. A proc keeps
/// its id in base instead, so one of each is checked, and the chance must
/// not be mistaken for spell 100.
#[test]
fn a_spell_page_fetches_the_spells_its_slots_trigger() {
    use crate::spells::Effect;
    let mut s = Store::scratch().unwrap();
    let with = |id: u32, name: &str, effects: Vec<Effect>| {
        let mut r = spell_named(id, name);
        r.effects = effects;
        r
    };
    let slot = |slot, spa, base, base2| Effect {
        slot,
        spa,
        base,
        base2,
        ..Default::default()
    };
    s.load_spells(&SpellFile {
        game: "everquest-legends".into(),
        note: String::new(),
        spells: vec![
            with(
                742,
                "Denon's Desperate Dirge",
                vec![
                    slot(1, 0, -315, 0),
                    slot(2, 374, 100, 74148),
                    slot(3, 85, 9001, 50),
                ],
            ),
            with(74148, "Denon's Desperate Echo", vec![slot(1, 139, 742, 0)]),
            spell_named(9001, "Some Proc"),
            spell_named(100, "Not The Chance"),
            spell_named(50, "Not The Rate"),
        ],
    })
    .unwrap();

    let page = s.spell(742).unwrap().unwrap();
    let mut got: Vec<_> = page.refs.iter().map(|r| (r.id, r.name.as_str())).collect();
    got.sort();
    assert_eq!(
        got,
        [(9001, "Some Proc"), (74148, "Denon's Desperate Echo")]
    );

    let echo = s.spell(74148).unwrap().unwrap();
    assert_eq!(
        echo.refs.iter().map(|r| r.id).collect::<Vec<_>>(),
        [742],
        "and back"
    );
}

/// EQLDB-251: a reward chest is a zone's, by difficulty, and not a creature.
///
/// Three things at once, because each is a way of getting it wrong that the
/// others would not catch: the chest leaves the creature loot list, it lands
/// in the chest list under its mode and difficulty, and `a haunted chest` --
/// a real creature in the same zone -- is untouched by either.
#[test]
fn a_reward_chest_is_listed_by_difficulty_and_not_as_a_creature() {
    use crate::bundle::{DropPlaceRow, DropRow};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let drop = |item: &str, npc: &str, mode: &str, difficulty: u8, looted: u64, tier: u8| DropRow {
        places: vec![DropPlaceRow {
            zone: "The Plane of Hate".into(),
            mode: mode.into(),
            difficulty,
            looted,
            quantity: looted,
        }],
        server: "freeport".into(),
        ruleset: "legends".into(),
        item: item.into(),
        npc: npc.into(),
        zones: vec!["The Plane of Hate".into()],
        looted,
        quantity: looted,
        grades: vec![(tier.into(), looted)],
        first_seen: 1,
        last_seen: 2,
    };
    b.drops
        .push(drop("Ruby Crown", "Reward Chest", "instance", 4, 2, 4));
    b.drops.push(drop(
        "Star Ruby Earring",
        "Reward Chest",
        "instance",
        4,
        1,
        4,
    ));
    b.drops.push(drop(
        "Mote of Major Potential",
        "Reward Chest",
        "instance",
        1,
        3,
        0,
    ));
    b.drops
        .push(drop("Ruby Crown", "a haunted chest", "open", 0, 5, 0));
    s.ingest(&b, "bundle", 1_000).unwrap();

    let z = s.zone("The Plane of Hate").unwrap().expect("a zone page");
    let from: Vec<(String, Vec<String>)> = z
        .drops
        .iter()
        .map(|d| {
            (
                d.item.clone(),
                d.sources.iter().map(|x| x.npc.clone()).collect(),
            )
        })
        .collect();
    assert_eq!(
        from,
        vec![(
            "Ruby Crown".to_string(),
            vec!["a haunted chest".to_string()]
        )],
        "the creature loot list holds the haunted chest and nothing of the reward chest"
    );
    let chest: Vec<(String, i64, String, u64)> = z
        .chest
        .iter()
        .map(|c| (c.mode.clone(), c.difficulty, c.item.clone(), c.looted))
        .collect();
    assert_eq!(
        chest,
        vec![
            ("instance".to_string(), 4, "Ruby Crown".to_string(), 2),
            (
                "instance".to_string(),
                4,
                "Star Ruby Earring".to_string(),
                1
            ),
            (
                "instance".to_string(),
                1,
                "Mote of Major Potential".to_string(),
                3
            ),
        ],
        "hardest first, and the grade folded into the item"
    );

    // Its page is a 404, so the creature list must not link to it -- the
    // link checker found `/npc/reward_chest` on /npcs on 13 Nov.
    let list = s.creature_list("", "", &[], 50, 0).unwrap();
    let names: Vec<&str> = list.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["a haunted chest"], "{names:?}");
    assert_eq!(list.total, 1);

    assert!(crate::store::is_reward_chest("Reward Chest"));
    assert!(crate::store::is_reward_chest("reward chest"));
    assert!(!crate::store::is_reward_chest("a haunted chest"));
    assert!(!crate::store::is_reward_chest("Chest"));
}
