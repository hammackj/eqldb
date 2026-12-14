//! Searching by a weapon's numbers, gear scores, and best in slot.
//! Moved out of store/tests.rs by EQLDB-204.

use super::*;

/// A weapon search asks about damage, delay and ratio, and none of the three
/// was reachable.
///
/// They are columns on `item_facts` where every other filterable number is a
/// row in `item_facts_stats`, and the filter only knew how to look in the
/// second table. So the item list could narrow by Strength but not by the
/// figures that decide which weapon is better — 148 items carry a damage and
/// 145 a ratio.
#[test]
fn a_weapon_can_be_searched_by_its_own_numbers() {
    use crate::bundle::ItemFacts;
    use crate::store::StatFilter;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for (item, skill, dmg, delay, ratio) in [
        ("Slow Maul", "2H Blunt", 30, 60, 0.50),
        ("Quick Dagger", "1H Piercing", 8, 20, 0.40),
        ("Fine Rapier", "1H Piercing", 12, 25, 0.48),
    ] {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            skill: skill.into(),
            base_dmg: Some(dmg),
            delay: Some(delay),
            ratio: Some(ratio),
            ..Default::default()
        });
    }
    s.ingest(&b, "bundle", 1_000).unwrap();

    let found = |stats: Vec<StatFilter>, skills: Vec<String>| -> Vec<String> {
        s.items_where(
            "",
            "",
            &[],
            &[],
            &skills,
            &[],
            &stats,
            &[],
            "name",
            false,
            50,
            0,
        )
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect()
    };
    let at_least = |n: &str, v: f64| StatFilter {
        name: n.into(),
        at_most: false,
        value: v,
    };
    let at_most = |n: &str, v: f64| StatFilter {
        name: n.into(),
        at_most: true,
        value: v,
    };

    assert_eq!(found(vec![at_least("Damage", 20.0)], vec![]), ["Slow Maul"]);

    // The direction that the old min-only filter could not express, and the
    // one a person actually wants: a fast weapon is a low delay.
    assert_eq!(
        found(vec![at_most("Delay", 25.0)], vec![]),
        ["Fine Rapier", "Quick Dagger"],
    );

    // Ratio is fractional. Parsed as an integer, 0.45 would have become 0 and
    // matched everything.
    assert_eq!(
        found(vec![at_least("Ratio", 0.45)], vec![]),
        ["Fine Rapier", "Slow Maul"]
    );

    // All-of across rows, as the stat filter has always been.
    assert_eq!(
        found(
            vec![at_least("Damage", 10.0), at_most("Delay", 30.0)],
            vec![]
        ),
        ["Fine Rapier"],
    );

    // And the weapon skill, an any-of.
    assert_eq!(
        found(vec![], vec!["1H Piercing".into()]),
        ["Fine Rapier", "Quick Dagger"],
    );

    // An unknown field name is dropped rather than narrowing anything, the
    // same as an unknown class.
    assert_eq!(found(vec![at_least("Sharpness", 1.0)], vec![]).len(), 3);
}

/// An item with no reading for a number does not answer a question about it.
///
/// The direction that matters: "delay at most 40" must not sweep in every
/// item that has no delay at all. A comparison against NULL is false in
/// SQLite, so this holds by construction — and it is worth a test, because
/// the alternative reading of "at most" is one a person might reasonably
/// have coded.
#[test]
fn a_number_nobody_recorded_is_not_a_low_one() {
    use crate::bundle::ItemFacts;
    use crate::store::StatFilter;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Quick Dagger".into(),
        base_dmg: Some(8),
        delay: Some(20),
        ..Default::default()
    });
    // A robe. No damage, no delay, and not a fast weapon.
    b.item_facts.push(ItemFacts {
        item: "Plain Robe".into(),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let rows = s
        .items_where(
            "",
            "",
            &[],
            &[],
            &[],
            &[],
            &[StatFilter {
                name: "Delay".into(),
                at_most: true,
                value: 40.0,
            }],
            &[],
            "name",
            false,
            50,
            0,
        )
        .unwrap();
    assert_eq!(
        rows.rows.into_iter().map(|r| r.name).collect::<Vec<_>>(),
        ["Quick Dagger"],
    );
}

/// The gear score scales each figure against the best on file, then weights
/// AC on armour and ratio on weapons.
///
/// The scaling is a measurement — the divisor is what the game actually puts
/// on items. The two weights on top of it are an opinion, and the reason they
/// exist is that scaling alone ranked the wrong things: the best Charisma on
/// any item is 20, so a Charisma 20 hat scored a full 1.00 while AC 13 scored
/// 0.37 against a ceiling of 55, and a minor stat at its maximum beat real
/// armour. This pins both halves.
#[test]
fn a_gear_score_is_measured_against_the_best_on_file() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let mut add = |item: &str, slot: &str, classes: &str, stats: &[(&str, i64)]| {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            slot: slot.into(),
            classes: classes
                .split('|')
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect(),
            stats: stats
                .iter()
                .map(|(n, v)| ItemStat {
                    name: (*n).into(),
                    value: *v,
                    heroic: None,
                })
                .collect(),
            ..Default::default()
        });
    };
    // Best AC on file 50, best Strength 10.
    add(
        "Plate Chest",
        "Chest",
        "WAR",
        &[("AC", 50), ("Strength", 5)],
    );
    add(
        "Cloth Robe",
        "Chest",
        "WIZ",
        &[("AC", 10), ("Strength", 10)],
    );
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let chest = best.slots.iter().find(|r| r.slot == "Chest").unwrap();
    let by = |n: &str| chest.top.iter().find(|i| i.name == n).unwrap().score;

    // AC doubled on armour and an attribute worth 1.2:
    //   (50/50)*2 + (5/10)*1.2  = 2.60
    //   (10/50)*2 + (10/10)*1.2 = 1.60
    assert!(
        (by("Plate Chest") - 2.60).abs() < 1e-9,
        "{}",
        by("Plate Chest")
    );
    assert!(
        (by("Cloth Robe") - 1.60).abs() < 1e-9,
        "{}",
        by("Cloth Robe")
    );
    assert_eq!(
        chest.top[0].name, "Plate Chest",
        "ranked by score, best first"
    );

    // Without the weight these would be 1.50 and 1.20 and the order would
    // hold anyway — so the case that actually needs pinning is the one that
    // *changes* order. A robe whose Strength is maxed out beats plate on the
    // unweighted score and must not.
    let mut s2 = Store::scratch().unwrap();
    let mut b2 = Bundle::new("hammackj", 1_000);
    for (item, stats) in [
        ("Heavy Plate", vec![("AC", 40), ("Strength", 1)]),
        ("Lucky Robe", vec![("AC", 5), ("Strength", 10)]),
    ] {
        b2.item_facts.push(ItemFacts {
            item: item.into(),
            slot: "Chest".into(),
            stats: stats
                .iter()
                .map(|(n, v)| ItemStat {
                    name: (*n).into(),
                    value: *v,
                    heroic: None,
                })
                .collect(),
            ..Default::default()
        });
    }
    s2.ingest(&b2, "bundle", 1_000).unwrap();
    let chest2 = s2.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let chest2 = chest2.slots.iter().find(|r| r.slot == "Chest").unwrap();
    // Unweighted: robe 0.125 + 1.00 = 1.125 against plate 1.00 + 0.10 = 1.10.
    // Weighted:   plate 2.00 + 0.12 = 2.12 against robe 0.25 + 1.20 = 1.45.
    assert_eq!(chest2.top[0].name, "Heavy Plate", "AC has to carry armour");

    // The working is carried so the page can show it, biggest share first.
    assert_eq!(chest.top[0].parts[0].0, "AC");

    // Any-of on classes, and a character who is three classes can wear what
    // any one of them can.
    let war = s
        .best_in_slot(&["WAR".to_string()], 5, false, Ranking::Everything)
        .unwrap();
    let names: Vec<_> = war
        .slots
        .iter()
        .find(|r| r.slot == "Chest")
        .unwrap()
        .top
        .iter()
        .map(|i| i.name.clone())
        .collect();
    assert_eq!(names, ["Plate Chest"]);
    let both = s
        .best_in_slot(&["WAR".into(), "WIZ".into()], 5, false, Ranking::Everything)
        .unwrap();
    assert_eq!(
        both.slots
            .iter()
            .find(|r| r.slot == "Chest")
            .unwrap()
            .top
            .len(),
        2
    );
}

/// Ratio carries a weapon, and a shield is armour rather than a weapon.
///
/// The complaint the weight answers: `Baton of the Sky` took the top of
/// Primary on Mana 75 and Wisdom 15, which ranks a caster's stick rather than
/// a weapon. Ratio is most of what makes one weapon better than another and
/// it is the only weapon figure with no observer in it.
///
/// The second half matters as much. "Weapon" here means "has a ratio", so a
/// shield — AC and no ratio — falls on the armour side and gets the AC weight
/// instead. Deciding it by slot would have called every Secondary a weapon.
#[test]
fn ratio_carries_a_weapon_and_a_shield_is_not_one() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    // A plain good weapon against a stat-stacked poor one.
    b.item_facts.push(ItemFacts {
        item: "Keen Blade".into(),
        slot: "Primary".into(),
        ratio: Some(1.0),
        stats: vec![stat("Strength", 1)],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Dull Wand".into(),
        slot: "Primary".into(),
        ratio: Some(0.2),
        stats: vec![stat("Strength", 10), stat("AC", 10)],
        ..Default::default()
    });
    // A shield: AC, no ratio.
    b.item_facts.push(ItemFacts {
        item: "Tower Shield".into(),
        slot: "Secondary".into(),
        stats: vec![stat("AC", 10)],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let primary = best
        .slots
        .iter()
        .find(|r| r.slot == crate::store::PRIMARY_1H)
        .unwrap();
    // Keen Blade: (1.0/1.0)*3 + (1/10)*1.2 = 3.12.
    // Dull Wand:  (0.2/1.0)*3 + (10/10)*1.2 + 10/10 = 2.80 — AC is *not*
    // doubled, because a thing with a ratio is a weapon.
    assert_eq!(primary.top[0].name, "Keen Blade");
    let wand = primary.top.iter().find(|i| i.name == "Dull Wand").unwrap();
    assert!((wand.score - 2.80).abs() < 1e-9, "{}", wand.score);

    // The shield gets the shield treatment: (10/10)*3 = 3.00, not the 2.00
    // a bracer with the same AC would score. Shield AC is uncapped where
    // armour AC is not, and the readings bear the shape of it out — a
    // Secondary averages 19.3 AC against a body slot's 8.6.
    let shield = best
        .slots
        .iter()
        .find(|r| r.slot == crate::store::SECONDARY_SHIELD)
        .unwrap()
        .top
        .iter()
        .find(|i| i.name == "Tower Shield")
        .unwrap();
    assert!((shield.score - 3.00).abs() < 1e-9, "{}", shield.score);
    // And the weight is the shield's, not the slot's: the same AC on a body
    // piece stays at the armour weight.
    assert_eq!(crate::store::weight_of("AC", false, true, &[]), 3.0);
    assert_eq!(crate::store::weight_of("AC", false, false, &[]), 2.0);
    // A Secondary holding something with a ratio is dual-wielding, not
    // carrying a shield, and AC on a weapon has never been weighted.
    assert_eq!(crate::store::weight_of("AC", true, true, &[]), 1.0);
}

/// What a figure is worth depends on who is asking.
///
/// Two rules live here and they pull in different directions.
///
/// Some figures are worth the same to everybody and must not move: Stamina
/// feeds hit points and endurance, so every class wants it in every fight,
/// and the resists are wanted for the same reason. A class profile is not
/// allowed to touch those.
///
/// The rest are worth what the character makes of them, and the old model
/// could not say so. It had one bump -- prime or not, 1.3 against 1.2 -- so a
/// Wizard's Strength and a Warrior's Strength differed by eight percent, and
/// Mana was worth 1.4 to a Warrior who has no mana bar worth filling. The
/// profiles in `CLASS_PROFILES` replace that, and this pins both halves.
///
/// With nobody picked nothing moves at all. That is deliberate: the ranking
/// is then about the items rather than about a character the page invented
/// for the reader.
#[test]
fn what_a_figure_is_worth_depends_on_who_is_asking() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    // Same figure, same ceiling, three different attributes.
    for (item, name) in [
        ("Charming Hat", "Charisma"),
        ("Sturdy Hat", "Stamina"),
        ("Plain Hat", "Strength"),
    ] {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            slot: "Head".into(),
            stats: vec![stat(name, 10)],
            ..Default::default()
        });
    }
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let head = best.slots.iter().find(|r| r.slot == "Head").unwrap();
    let by = |n: &str| head.top.iter().find(|i| i.name == n).unwrap().score;

    // Each is the best on file for its own attribute, so all three scale to
    // 1.00 and only the weights separate them.
    // Strength is a plain attribute at 1.2 with no class named — nothing is
    // prime until somebody says who they are.
    assert!((by("Plain Hat") - 1.2).abs() < 1e-9, "{}", by("Plain Hat"));
    assert!(
        (by("Sturdy Hat") - 1.5).abs() < 1e-9,
        "{}",
        by("Sturdy Hat")
    );
    assert!(
        (by("Charming Hat") - 0.1).abs() < 1e-9,
        "{}",
        by("Charming Hat")
    );
    assert_eq!(
        head.top.iter().map(|i| i.name.clone()).collect::<Vec<_>>(),
        ["Sturdy Hat", "Plain Hat", "Charming Hat"],
    );

    // And they do not depend on the kind of item, which is what separates
    // them from the AC and Ratio weights.
    assert_eq!(
        crate::store::weight_of("Stamina", true, false, &[]),
        crate::store::weight_of("Stamina", false, false, &[]),
    );
    assert_eq!(
        crate::store::weight_of("AC", true, false, &[]),
        1.0,
        "no AC weight on a weapon"
    );
    // Wisdom is a listed attribute now. Something genuinely unlisted still
    // counts one, which is the rule this was pinning.
    assert_eq!(crate::store::weight_of("Wisdom", false, false, &[]), 1.2);
    assert_eq!(
        crate::store::weight_of("Sharpness", false, false, &[]),
        1.0,
        "unlisted counts one"
    );

    // ...and what a figure is worth now comes from the class profile rather
    // than from a single prime/not-prime bump. The old rule had two values,
    // 1.3 and 1.2, so a Wizard's Strength and a Cleric's Strength were the
    // same number and a Necromancer wanted Mana exactly as much as a Warrior.
    let war = vec!["WAR".to_string()];
    let wiz = vec!["WIZ".to_string()];
    let clr = vec!["CLR".to_string()];
    let nec = vec!["NEC".to_string()];

    // Strength lands where the old prime rule put it for a full melee class,
    // so this is a refinement of that rule and not a replacement for it.
    assert_eq!(crate::store::weight_of("Strength", false, false, &war), 1.3);
    // And is nearly worthless to somebody who never swings. This is the
    // number the old model could not say.
    let wiz_str = crate::store::weight_of("Strength", false, false, &wiz);
    assert!(
        wiz_str < 0.2,
        "a Wizard's Strength is decoration: {wiz_str}"
    );

    assert_eq!(
        crate::store::weight_of("Intelligence", false, false, &wiz),
        1.3
    );
    assert_eq!(
        crate::store::weight_of("Intelligence", false, false, &war),
        0.2,
        "an attribute a class does not cast off is worth what any stray \
         attribute is worth"
    );

    // Mana and Endurance are the pair the old model was silent on.
    assert!(crate::store::weight_of("Mana", false, false, &nec) > 1.3);
    assert!(
        crate::store::weight_of("Mana", false, false, &war) < 0.2,
        "a Warrior has no mana bar worth filling"
    );
    assert!(crate::store::weight_of("End", false, false, &war) > 1.3);
    assert!(crate::store::weight_of("End", false, false, &nec) < 0.2);

    // Ratio is weighted by whether the class swings at all, so a caster's
    // ranking stops being a list of weapons.
    assert_eq!(crate::store::weight_of("Ratio", true, false, &war), 3.0);
    assert!(crate::store::weight_of("Ratio", true, false, &nec) < 0.4);

    // AC tilts with how much punishment the class expects.
    let war_ac = crate::store::weight_of("AC", false, false, &war);
    let nec_ac = crate::store::weight_of("AC", false, false, &nec);
    assert!(war_ac > nec_ac, "{war_ac} should beat {nec_ac}");
    assert!(nec_ac > 1.0, "a robe's AC is still AC: {nec_ac}");

    // The Bard is the whole reason `casting_stat` is a field. Charisma is the
    // figure every other class wants least and the one their spells scale
    // off, and a *multiplier* on the 0.1 flat weight could never have raised
    // it -- which is why `class_weight` returns an outright weight.
    let brd = vec!["BRD".to_string()];
    let brd_cha = crate::store::weight_of("Charisma", false, false, &brd);
    assert!(brd_cha > 0.5, "a Bard casts off Charisma: {brd_cha}");
    assert_eq!(
        crate::store::weight_of("Charisma", false, false, &war),
        0.1,
        "and nobody else does"
    );

    // A priest wants the attribute it casts off, in proportion to how much of
    // the job is casting.
    let clr_wis = crate::store::weight_of("Wisdom", false, false, &clr);
    assert!(clr_wis > 1.0, "{clr_wis}");
    // A Shadow Knight casts off Intelligence *and* swings, so gets both --
    // neither halved, because a hybrid really does want both halves.
    let shd = vec!["SHD".to_string()];
    assert!(crate::store::weight_of("Intelligence", false, false, &shd) > 0.5);
    assert!(crate::store::weight_of("Dexterity", false, false, &shd) > 1.0);

    // Any-of, and by the maximum: three classes get what all three are good
    // at, because the character *is* all three. Averaging would describe
    // somebody who is three-thirds of nobody.
    let trio = vec!["WAR".into(), "CLR".into(), "NEC".into()];
    assert_eq!(
        crate::store::weight_of("Agility", false, false, &trio),
        crate::store::weight_of("Agility", false, false, &war),
        "the Warrior in them sets Agility"
    );
    assert_eq!(
        crate::store::weight_of("Mana", false, false, &trio),
        crate::store::weight_of("Mana", false, false, &nec),
        "and the Necromancer sets Mana"
    );

    // Nothing is prime until somebody says who they are.
    assert_eq!(crate::store::weight_of("Strength", false, false, &[]), 1.2);
    // The pools a fight is fought out of, and the saves.
    assert_eq!(crate::store::weight_of("HP", false, false, &[]), 1.6);
    assert_eq!(crate::store::weight_of("Mana", false, false, &[]), 1.4);
    assert_eq!(crate::store::weight_of("End", false, false, &[]), 1.4);
    assert_eq!(crate::store::weight_of("SV Magic", false, false, &[]), 1.2);
    assert_eq!(crate::store::weight_of("SV Fire", false, false, &[]), 1.1);
    // Reads as a resist, measures as the grade. Left at one deliberately.
    assert_eq!(crate::store::weight_of("SV Void", false, false, &[]), 1.0);
    // Raw pools only; the regens have one item each and nothing to calibrate.
    assert_eq!(crate::store::weight_of("HP Regen", false, false, &[]), 1.0);
}

/// A two-hander is not a pick you can add an off-hand to.
///
/// The client's `Primary` and `Secondary` read as two picks — and three of
/// the top five primaries for a WAR/BRD/CLR were two-handed, so the loadout
/// the page implied could not be worn. This used to be answered by a separate
/// "Both hands" comparison above the slots, which re-ranked every weapon and
/// so listed each one twice. The four slots answer it by construction: a
/// two-hander is in a list of its own, and taking from it is visibly not
/// taking from the other three.
#[test]
fn a_two_hander_leaves_no_off_hand() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    let mut add = |item: &str, slot: &str, skill: &str, ratio: Option<f64>, ac: i64| {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            slot: slot.into(),
            skill: skill.into(),
            ratio,
            stats: vec![stat("AC", ac)],
            ..Default::default()
        });
    };
    add("Great Axe", "Primary", "2H Slashing", Some(1.0), 0);
    add("Hand Axe", "Primary Secondary", "1H Slashing", Some(0.5), 0);
    add("Tower Shield", "Secondary", "", None, 10);
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let of = |slot: &str| -> Vec<String> {
        best.slots
            .iter()
            .find(|r| r.slot == slot)
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };
    use crate::store::{PRIMARY_1H, PRIMARY_2H, SECONDARY_SHIELD, SECONDARY_WEAPON};

    // Each weapon in exactly one primary list, decided by its skill and not
    // by its slot string — both say "Primary".
    assert_eq!(of(PRIMARY_2H), ["Great Axe"]);
    assert_eq!(of(PRIMARY_1H), ["Hand Axe"]);
    // The Hand Axe is "Primary Secondary" and is genuinely a candidate in
    // both hands, so it appears in both — one item, two places it could go,
    // which is what the slot string says. What it must not do is turn up
    // beside a shield as though you could hold all three.
    assert_eq!(of(SECONDARY_WEAPON), ["Hand Axe"]);
    assert_eq!(of(SECONDARY_SHIELD), ["Tower Shield"]);

    // Great Axe: (1.0/1.0)*3 = 3.00.
    let axe = &best
        .slots
        .iter()
        .find(|r| r.slot == PRIMARY_2H)
        .unwrap()
        .top[0];
    assert!((axe.score - 3.0).abs() < 1e-9);
    // And every row still says which hand it wants, for the tag on the page.
    assert!(axe.two_handed);
    assert!(
        !best
            .slots
            .iter()
            .find(|r| r.slot == PRIMARY_1H)
            .unwrap()
            .top[0]
            .two_handed
    );
}

/// The best one-hander is found even when six better weapons take both hands.
///
/// Ranked as one `Primary` slot it was not: five greatswords filled the top
/// five and the only weapon leaving a hand free was invisible. That is not
/// "there is none", it is "the fifth-best weapon hid it" — and it is the
/// reason the slot is shown as two.
#[test]
fn a_one_hander_below_the_top_five_is_still_found() {
    use crate::bundle::ItemFacts;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for (n, ratio) in [(1, 1.0), (2, 0.9), (3, 0.8), (4, 0.7), (5, 0.6), (6, 0.5)] {
        b.item_facts.push(ItemFacts {
            item: format!("Greatsword {n}"),
            slot: "Primary".into(),
            skill: "2H Slashing".into(),
            ratio: Some(ratio),
            ..Default::default()
        });
    }
    // Seventh best, and the only thing that leaves a hand free.
    b.item_facts.push(ItemFacts {
        item: "Little Knife".into(),
        slot: "Primary".into(),
        skill: "1H Piercing".into(),
        ratio: Some(0.1),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let of = |slot: &str| best.slots.iter().find(|r| r.slot == slot).unwrap();
    let two = of(crate::store::PRIMARY_2H);
    assert!(
        two.top.iter().all(|i| i.two_handed),
        "the visible five are all 2H"
    );
    assert_eq!(two.top.len(), 5, "and there are six of them");
    // Seventh best of the seven, and first of the list that matters.
    assert_eq!(of(crate::store::PRIMARY_1H).top[0].name, "Little Knife");
}

/// Only a class that can dual wield is offered a weapon in the off-hand.
///
/// The ranking used to offer one to anybody with a free hand: `Orb of Tishan`
/// came up as an off-hand for every caster on the site, and `Djinni War
/// Blade` for a Berserker. For those classes a second weapon is not a worse
/// option than a shield — it is not an option, so it does not belong in the
/// ranking at all.
#[test]
fn only_a_dual_wielder_is_offered_an_off_hand_weapon() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    // A very good off-hand weapon, usable by both a Rogue and a Wizard.
    b.item_facts.push(ItemFacts {
        item: "Quick Dagger".into(),
        slot: "Primary Secondary".into(),
        skill: "1H Piercing".into(),
        ratio: Some(1.0),
        classes: vec!["ROG".into(), "WIZ".into()],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Plain Shield".into(),
        slot: "Secondary".into(),
        classes: vec!["ROG".into(), "WIZ".into()],
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 10,
            heroic: None,
        }],
        ..Default::default()
    });
    // A second blade, because the best one is already in the main hand. One
    // weapon cannot be held twice, and the first version of this test asked
    // for exactly that and failed — which is the exclusion working.
    b.item_facts.push(ItemFacts {
        item: "Spare Dagger".into(),
        slot: "Primary Secondary".into(),
        skill: "1H Piercing".into(),
        ratio: Some(0.5),
        classes: vec!["ROG".into(), "WIZ".into()],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    use crate::store::{PRIMARY_1H, SECONDARY_SHIELD, SECONDARY_WEAPON};
    let names = |who: &[&str], slot: &str| -> Vec<String> {
        let picked: Vec<String> = who.iter().map(|c| c.to_string()).collect();
        s.best_in_slot(&picked, 5, false, Ranking::Everything)
            .unwrap()
            .slots
            .iter()
            .find(|r| r.slot == slot)
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };

    // A Rogue has a second-weapon list; a Wizard has no such slot at all.
    // Not "the weapons rank below the shield" — the slot is absent, which is
    // the difference between a worse option and no option.
    //
    // Both are offered the shield, and it is a list of its own now: a shield
    // carries AC and AC counts double on armour, so when the two competed for
    // one Secondary ranking the shield won essentially always and dual wield
    // was supported without ever once surfacing as an answer.
    assert_eq!(
        names(&["ROG"], SECONDARY_WEAPON),
        ["Quick Dagger", "Spare Dagger"]
    );
    assert!(
        names(&["WIZ"], SECONDARY_WEAPON).is_empty(),
        "no second blade, no list"
    );
    assert_eq!(names(&["ROG"], SECONDARY_SHIELD), ["Plain Shield"]);
    assert_eq!(names(&["WIZ"], SECONDARY_SHIELD), ["Plain Shield"]);
    // Any-of: three classes, one of them a Rogue.
    assert_eq!(
        names(&["WIZ", "CLR", "ROG"], SECONDARY_WEAPON)
            .first()
            .unwrap(),
        "Quick Dagger"
    );
    // Ordered by ratio, which is what makes a weapon good — 1.0 then 0.5.
    // Both hands offer the same two, because "Primary Secondary" means both
    // and one weapon cannot be told from the other by its slot.
    assert_eq!(
        names(&["ROG"], PRIMARY_1H),
        ["Quick Dagger", "Spare Dagger"]
    );

    assert!(
        crate::store::can_dual_wield(&[]),
        "no class named is not a filter"
    );
    assert!(!crate::store::can_dual_wield(&["CLR".to_string()]));
}

/// A Berserker swings a two-hander or nothing, and that is a restriction
/// rather than a capability.
///
/// Two consequences the ranking has to draw and neither is optional: no
/// one-handed weapon in the primary hand, and no off-hand at all — a weapon
/// needing both hands leaves none.
///
/// The half most worth pinning is the direction. Dual wield is **any-of**:
/// one class granting it is enough, because the character is that class.
/// This is the mirror and so **all-of**: a BER/WAR swings what a Warrior
/// swings. Getting it backwards would hide half the weapons on the site from
/// a multi-class character and look like thin data rather than a bug.
#[test]
fn a_two_handed_only_class_has_no_off_hand_and_no_one_hander() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let all = || vec!["BER".to_string(), "WAR".to_string()];
    b.item_facts.push(ItemFacts {
        item: "Great Axe".into(),
        slot: "Primary".into(),
        skill: "2H Slashing".into(),
        ratio: Some(0.9),
        classes: all(),
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Short Sword".into(),
        slot: "Primary Secondary".into(),
        skill: "1H Slashing".into(),
        ratio: Some(1.0),
        classes: all(),
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Plain Shield".into(),
        slot: "Secondary".into(),
        classes: all(),
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 10,
            heroic: None,
        }],
        ..Default::default()
    });
    // Not a weapon, and a Berserker may still hold one. The rule is about
    // weapons, so this must survive it.
    b.item_facts.push(ItemFacts {
        item: "Bright Lantern".into(),
        slot: "Primary".into(),
        classes: all(),
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 1,
            heroic: None,
        }],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let of = |who: &[&str], slot: &str| -> Vec<String> {
        let picked: Vec<String> = who.iter().map(|c| c.to_string()).collect();
        s.best_in_slot(&picked, 5, false, Ranking::Everything)
            .unwrap()
            .slots
            .iter()
            .find(|r| r.slot == slot)
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };

    use crate::store::{PRIMARY_1H, PRIMARY_2H, SECONDARY_SHIELD, SECONDARY_WEAPON};
    // A Berserker: the two-hander, and the lantern in the hand it leaves.
    assert_eq!(of(&["BER"], PRIMARY_2H), ["Great Axe"]);
    // Not "no one-handed weapon on file" — the lantern is on file, is held in
    // one hand, and is not a weapon. The rule is about weapons.
    assert_eq!(
        of(&["BER"], PRIMARY_1H),
        ["Bright Lantern"],
        "a lantern is not a weapon"
    );
    assert!(
        of(&["BER"], SECONDARY_WEAPON).is_empty(),
        "both hands are always full"
    );
    assert!(
        of(&["BER"], SECONDARY_SHIELD).is_empty(),
        "and no shield either"
    );

    // All-of: adding a Warrior lifts it, because the character is a Warrior.
    assert!(of(&["BER", "WAR"], PRIMARY_1H).contains(&"Short Sword".to_string()));
    assert!(!of(&["BER", "WAR"], SECONDARY_SHIELD).is_empty());
    assert!(
        !of(&["BER", "WAR"], SECONDARY_WEAPON).is_empty(),
        "a Warrior dual wields"
    );
    assert!(crate::store::two_handed_only(&["BER".to_string()]));
    assert!(!crate::store::two_handed_only(&[
        "BER".into(),
        "WAR".into()
    ]));
    assert!(
        !crate::store::two_handed_only(&[]),
        "no class named is not a filter"
    );

    // The two rules are opposites and must not be written the same way.
    assert!(
        crate::store::can_dual_wield(&["WIZ".into(), "ROG".into()]),
        "any-of"
    );
    assert!(
        !crate::store::two_handed_only(&["WIZ".into(), "BER".into()]),
        "all-of"
    );
}

/// The item list can be ordered by one of the item's own numbers, and an
/// item with no reading for it sorts last in both directions.
///
/// That last part is the one worth pinning. Ascending by AC means "the lowest
/// AC on file", not "the 1,600 items nobody has photographed, then the
/// answer" — a missing reading is not a zero, and sorting it as one buries
/// the result under the absence of data.
#[test]
fn a_list_can_be_ordered_by_a_figure_and_a_gap_sorts_last() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for (item, ac) in [("Heavy Plate", Some(30)), ("Light Vest", Some(5))] {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            slot: "Chest".into(),
            stats: ac
                .map(|v| {
                    vec![ItemStat {
                        name: "AC".into(),
                        value: v,
                        heroic: None,
                    }]
                })
                .unwrap_or_default(),
            ..Default::default()
        });
    }
    // Photographed, but nobody recorded an AC for it.
    b.item_facts.push(ItemFacts {
        item: "Unknown Shirt".into(),
        slot: "Chest".into(),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let order = |dir_desc: bool| -> Vec<(String, Option<f64>)> {
        s.items_where("", "", &[], &[], &[], &[], &[], &[], "AC", dir_desc, 20, 0)
            .unwrap()
            .rows
            .into_iter()
            .map(|r| (r.name, r.figure))
            .collect()
    };
    assert_eq!(
        order(true)
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        ["Heavy Plate", "Light Vest", "Unknown Shirt"],
    );
    assert_eq!(
        order(false)
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        ["Light Vest", "Heavy Plate", "Unknown Shirt"],
        "the gap stays last going up, it does not become the smallest",
    );
    // The figure travels with the row so the page can show what it sorted on.
    assert_eq!(order(true)[0].1, Some(30.0));
    assert_eq!(order(true)[2].1, None);

    // A sort name the data does not contain falls back rather than ordering
    // by a column that is NULL on every row.
    let bogus = s
        .items_where(
            "",
            "",
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            "Sharpness",
            true,
            20,
            0,
        )
        .unwrap();
    assert_eq!(bogus.rows.len(), 3);
    assert!(bogus.rows.iter().all(|r| r.figure.is_none()));
}

/// The credit on `/about`: one row a person, and only for what survives.
///
/// Untested until now, which is how the statement behind it came to be the
/// most expensive thing on the site without anyone noticing --- and why the
/// rewrite that groups before asking needed this written first.
///
/// Three cases, because three things can go wrong and only one of them shows
/// up in a row count. Somebody whose data is here is credited; somebody whose
/// bundle has been superseded holds nothing and must not be, though their
/// receipt is still in `bundles`; and the order is most-recent-first, which
/// is the one the page prints without sorting again.
#[test]
fn the_credit_names_who_still_holds_something_most_recent_first() {
    use crate::bundle::ItemFacts;
    let mut s = Store::scratch().unwrap();

    // Two bundles from one person, so the count is bundles and not rows.
    for (n, at) in [("first", 1_000), ("second", 2_000)] {
        let mut b = Bundle::new("someone", at);
        b.item_facts.push(ItemFacts {
            item: "Rusty Dagger".into(),
            ..Default::default()
        });
        s.ingest(&b, n, at).unwrap();
    }
    // Later, and so first in the list.
    let mut later = Bundle::new("somebody else", 3_000);
    later.item_facts.push(ItemFacts {
        item: "Bronze Sword".into(),
        ..Default::default()
    });
    s.ingest(&later, "later", 3_000).unwrap();

    // And a contributor with a receipt and nothing behind it, which is what
    // a superseded bundle leaves: the row in `bundles` outlives every fact
    // it asserted, because a later bundle from the same person replaced
    // them. Written as a bundle that carries nothing rather than as two that
    // replace each other, because an empty *complete* bundle is refused --
    // `a_bundle_cannot_authorise_its_own_shrink` -- and the state this asks
    // about is the one after the replacement, not the replacement itself.
    s.ingest(&Bundle::new("superseded", 4_000), "nothing", 4_000)
        .unwrap();

    let credit = s.contributors().unwrap();
    let names: Vec<&str> = credit.iter().map(|c| c.contributor.as_str()).collect();
    assert_eq!(
        names,
        ["somebody else", "someone"],
        "the credit is most-recent-first, and names only who still holds something"
    );
    assert_eq!(
        credit[1].bundles, 2,
        "two bundles from one person is one row saying two"
    );
    assert_eq!((credit[1].first_at, credit[1].last_at), (1_000, 2_000));
    assert!(
        s.bundles()
            .unwrap()
            .iter()
            .any(|b| b.contributor == "superseded"),
        "the receipt stays in `bundles`; it is the credit that drops the name"
    );
}

/// `?sort=name` still gives an alphabet, though it sorts on the key.
///
/// The list orders by `k` --- see `item_order` --- because `name` is nine
/// correlated subqueries and the key is already in hand. The reader sees the
/// name, so what has to hold is that the column they are looking at comes
/// out sorted. `base_key` is what `k` is, so this asks exactly that.
///
/// The fixture is chosen for the pair that used to sort wrong. `name` is
/// mixed case under a byte-ordering collation, so `Belt Pattern` came before
/// `Belt of the Four Winds` --- `P` is 0x50 and `o` is 0x6F. Lower-cased, the
/// alphabet puts `of` first, which is where somebody reading a list looks
/// for it.
#[test]
fn sorting_by_name_gives_an_alphabet_a_reader_recognises() {
    use crate::bundle::ItemFacts;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    for item in [
        "Belt Pattern",
        "Belt of the Four Winds",
        "Belt Pouch",
        "belt of woe",
    ] {
        b.item_facts.push(ItemFacts {
            item: item.into(),
            ..Default::default()
        });
    }
    s.ingest(&b, "bundle", 1_000).unwrap();

    let names: Vec<String> = s
        .items_where("", "", &[], &[], &[], &[], &[], &[], "name", false, 20, 0)
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(
        names,
        [
            "Belt of the Four Winds",
            "belt of woe",
            "Belt Pattern",
            "Belt Pouch"
        ],
        "the list is not in alphabetical order as a reader reads one"
    );

    // And the same thing said as the invariant rather than as a fixture, so
    // that a change to the key's own folding is caught here too.
    let keys: Vec<String> = names
        .iter()
        .map(|n| crate::store::keys::base_key(n))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "the visible order is not the order `k` is in");

    // Descending is the same list backwards, not a different tiebreak.
    let down: Vec<String> = s
        .items_where("", "", &[], &[], &[], &[], &[], &[], "name", true, 20, 0)
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(down, names.iter().rev().cloned().collect::<Vec<_>>());
}

/// Kind, flags, and searching by the game's own item id.
#[test]
fn an_item_can_be_found_by_kind_by_flag_and_by_id() {
    use crate::bundle::{ItemFacts, ItemId, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Keen Blade".into(),
        slot: "Primary".into(),
        skill: "1H Slashing".into(),
        ratio: Some(1.0),
        flags: vec!["No Trade".into()],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Plate Chest".into(),
        slot: "Chest".into(),
        flags: vec!["No Trade".into(), "Quest".into()],
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 20,
            heroic: None,
        }],
        ..Default::default()
    });
    // An augment has a slot too, so it must be recognised before armour or it
    // files as the thing it fits into.
    b.item_facts.push(ItemFacts {
        item: "Keen Blade (Exaltation)".into(),
        slot: "Primary".into(),
        flags: vec!["Augmentation".into()],
        ..Default::default()
    });
    // No slot at all.
    b.item_facts.push(ItemFacts {
        item: "Chunk of Meat".into(),
        ..Default::default()
    });
    b.item_ids.push(ItemId {
        item: "Plate Chest".into(),
        item_id: 32601,
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let found = |q: &str, kinds: Vec<String>, flags: Vec<String>| -> Vec<String> {
        s.items_where(
            q,
            "",
            &[],
            &[],
            &kinds,
            &flags,
            &[],
            &[],
            "name",
            false,
            20,
            0,
        )
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect()
    };
    let k = |n: &str| vec![n.to_string()];

    assert_eq!(found("", k("Weapon"), vec![]), ["Keen Blade"]);
    assert_eq!(found("", k("Armour"), vec![]), ["Plate Chest"]);
    assert_eq!(
        found("", k("Augmentation"), vec![]),
        ["Keen Blade (Exaltation)"]
    );
    assert_eq!(found("", k("Other"), vec![]), ["Chunk of Meat"]);
    // Any-of across kinds.
    assert_eq!(
        found("", vec!["Weapon".into(), "Other".into()], vec![]).len(),
        2
    );

    // Flags are all-of: each tick is a thing the item must be.
    assert_eq!(found("", vec![], k("Quest")), ["Plate Chest"]);
    assert_eq!(found("", vec![], vec!["No Trade".into()]).len(), 2);
    assert_eq!(
        found("", vec![], vec!["No Trade".into(), "Quest".into()]),
        ["Plate Chest"]
    );

    // Name or id, and both: a digit string is tried as an id *and* as a name.
    assert_eq!(found("32601", vec![], vec![]), ["Plate Chest"]);
    assert_eq!(
        found("keen", vec![], vec![]).len(),
        2,
        "matches the blade and its augment"
    );
}

/// A graded reading is left out rather than ranked beside an ungraded one.
///
/// The failure this prevents is the project's oldest: measuring the
/// photograph instead of the thing. A `+4` tooltip has four grades of growth
/// baked into its numbers, so ranking it against a base tooltip ranks how far
/// somebody had upgraded theirs. The item is counted and reported instead.
#[test]
fn an_item_known_only_at_a_grade_sits_out_and_is_counted() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Honest Helm".into(),
        slot: "Head".into(),
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 10,
            heroic: None,
        }],
        ..Default::default()
    });
    // Only ever photographed at +4, and its numbers are bigger for that
    // reason rather than because it is the better helm.
    b.item_facts.push(ItemFacts {
        item: "Upgraded Helm +4".into(),
        tier: 4,
        slot: "Head".into(),
        stats: vec![ItemStat {
            name: "AC".into(),
            value: 40,
            heroic: None,
        }],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    let head = best.slots.iter().find(|r| r.slot == "Head").unwrap();
    assert_eq!(
        head.top.iter().map(|i| i.name.clone()).collect::<Vec<_>>(),
        ["Honest Helm"],
    );
    assert_eq!(
        (head.scored, head.graded_only),
        (1, 1),
        "the excluded one is counted"
    );
    assert_eq!((best.scored, best.graded_only), (1, 1));
}

/// A one-hander is a candidate in both hands, and the totals do not
/// double-count it.
///
/// "Primary Secondary" means either hand, so the item belongs in both
/// rankings — but adding the per-slot figures up to get a total would count
/// it twice. The totals are their own count of distinct items for that
/// reason.
#[test]
fn a_one_hander_ranks_in_both_hands_and_is_one_item() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Short Sword".into(),
        slot: "Primary Secondary".into(),
        // A ratio, because it is the ratio that makes it a weapon and so a
        // candidate in the weapon half of each hand.
        ratio: Some(0.5),
        skill: "1H Slashing".into(),
        stats: vec![ItemStat {
            name: "Strength".into(),
            value: 5,
            heroic: None,
        }],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let best = s.best_in_slot(&[], 5, false, Ranking::Everything).unwrap();
    for slot in [crate::store::PRIMARY_1H, crate::store::SECONDARY_WEAPON] {
        let r = best
            .slots
            .iter()
            .find(|r| r.slot == slot)
            .unwrap_or_else(|| panic!("no ranking for {slot}"));
        assert_eq!(r.top.len(), 1, "{slot}");
    }
    // Two slot rows of one each, and one item.
    assert_eq!(best.scored, 1);
}

/// A reading can say which of two same-named items it is.
///
/// The client prints one name for `Bixie Stinger` ids 14029 and 20994, so the
/// tooltip cannot tell them apart and a reading filed on the name alone lands
/// on whichever page that name resolves to. `split_as` is the transcriber
/// saying where they looted it — a fact they have and the screenshot does not.
#[test]
fn a_reading_can_say_which_half_of_a_split_name_it_is() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |v: i64| {
        vec![ItemStat {
            name: "AC".into(),
            value: v,
            heroic: None,
        }]
    };
    // Photographed off Bazzt Zzzt. The client still calls it Bixie Stinger.
    b.item_facts.push(ItemFacts {
        item: "Bixie Stinger".into(),
        split_as: "Bixie Stinger (Sky)".into(),
        stats: stat(9),
        ..Default::default()
    });
    // And one nobody could place.
    b.item_facts.push(ItemFacts {
        item: "Bixie Stinger".into(),
        stats: stat(3),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    fn ac(s: &Store, key: &str) -> Option<i64> {
        s.conn
            .query_row(
                "SELECT value FROM item_facts_stats WHERE base_key = $1 AND name = 'AC'",
                &params![key],
                |r| r.get(0),
            )
            .ok()
    }
    assert_eq!(
        ac(&s, "bixie stinger (sky)"),
        Some(9),
        "the placed reading moved"
    );
    assert_eq!(ac(&s, "bixie stinger"), Some(3), "the unplaced one stayed");

    // The client's own spelling is untouched — only the filing moved.
    let name: String = s
        .conn
        .query_row(
            "SELECT item FROM item_facts WHERE base_key = 'bixie stinger (sky)'",
            &[],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Bixie Stinger");

    // A disambiguator naming no known split is ignored rather than creating a
    // page nothing else can reach.
    let mut b2 = Bundle::new("someone", 2_000);
    b2.item_facts.push(ItemFacts {
        item: "Bixie Stinger".into(),
        split_as: "Bixie Stinger (Moon)".into(),
        stats: stat(5),
        ..Default::default()
    });
    s.ingest(&b2, "bundle-2", 2_000).unwrap();
    assert_eq!(ac(&s, "bixie stinger (moon)"), None);
}

/// The twinked ranking drops what nobody can hand you.
///
/// A twink is geared by another character passing things over, so a No Trade
/// item cannot reach them however good it is — it has to be earned by whoever
/// wears it. That is a different question from "what is best", and on this
/// data it is a very different answer: 308 of the 528 wearable items are No
/// Trade, and most of what tops the ordinary ranking goes with them.
#[test]
fn the_twinked_ranking_leaves_out_what_cannot_be_given() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let ac = |v: i64| {
        vec![ItemStat {
            name: "AC".into(),
            value: v,
            heroic: None,
        }]
    };
    b.item_facts.push(ItemFacts {
        item: "Earned Breastplate".into(),
        slot: "Chest".into(),
        flags: vec!["No Trade".into()],
        stats: ac(40),
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Bought Breastplate".into(),
        slot: "Chest".into(),
        stats: ac(20),
        ..Default::default()
    });
    // A flag that merely contains the words must not be mistaken for it.
    b.item_facts.push(ItemFacts {
        item: "Oddly Flagged Robe".into(),
        slot: "Chest".into(),
        flags: vec!["No Traded Away".into()],
        stats: ac(10),
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let chest = |twinked: bool| -> Vec<String> {
        s.best_in_slot(&[], 5, twinked, Ranking::Everything)
            .unwrap()
            .slots
            .iter()
            .find(|r| r.slot == "Chest")
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(
        chest(false),
        [
            "Earned Breastplate",
            "Bought Breastplate",
            "Oddly Flagged Robe"
        ],
    );
    assert_eq!(
        chest(true),
        ["Bought Breastplate", "Oddly Flagged Robe"],
        "only the No Trade one goes, and a flag that merely looks like it stays",
    );

    // The denominator follows the same rule, or the page would report holding
    // back items it never had.
    assert_eq!(
        s.best_in_slot(&[], 5, false, Ranking::Everything)
            .unwrap()
            .scored,
        3
    );
    assert_eq!(
        s.best_in_slot(&[], 5, true, Ranking::Everything)
            .unwrap()
            .scored,
        2
    );
}

/// The stamina ranking scores its two figures and nothing else.
///
/// The whole point of a narrow ranking is that the whole-score list cannot be
/// sorted into it: the item with the most Stamina in a slot can sit below
/// items carrying more of everything else, and here it is `Sturdy Vest` —
/// last on the ordinary ranking, first on this one.
#[test]
fn the_stamina_ranking_puts_the_stamina_item_first() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    b.item_facts.push(ItemFacts {
        item: "Gleaming Breastplate".into(),
        slot: "Chest".into(),
        stats: vec![stat("AC", 40), stat("Strength", 20), stat("Mana", 60)],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Sturdy Vest".into(),
        slot: "Chest".into(),
        stats: vec![stat("AC", 2), stat("Stamina", 20), stat("HP", 20)],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Padded Shirt".into(),
        slot: "Chest".into(),
        stats: vec![stat("AC", 5), stat("HP", 20)],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let chest = |rank: Ranking| -> Vec<String> {
        s.best_in_slot(&[], 5, false, rank)
            .unwrap()
            .slots
            .iter()
            .find(|r| r.slot == "Chest")
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(
        chest(Ranking::Everything),
        ["Gleaming Breastplate", "Sturdy Vest", "Padded Shirt"],
        "the ordinary ranking changed",
    );
    assert_eq!(
        chest(Ranking::Stamina),
        ["Sturdy Vest", "Padded Shirt"],
        "the breastplate that tops the ordinary list carries neither figure, \
         so it is not in this ranking at all",
    );

    // And the arithmetic is only the ranked figures. `Sturdy Vest` has the
    // best Stamina and the best HP on file, so each scores a full 1.00
    // before its weight and its AC — which the ordinary ranking weighs at
    // 2.0 — contributes nothing.
    let narrow = s.best_in_slot(&[], 5, false, Ranking::Stamina).unwrap();
    let top = &narrow.slots.iter().find(|r| r.slot == "Chest").unwrap().top[0];
    assert_eq!(
        top.parts
            .iter()
            .map(|(n, ..)| n.as_str())
            .collect::<Vec<_>>(),
        ["HP", "Stamina"],
        "a figure this ranking does not score still counted",
    );
    let want = crate::store::weight_of("Stamina", false, false, &[])
        + crate::store::weight_of("HP", false, false, &[]);
    assert!(
        (top.score - want).abs() < 1e-9,
        "{} against {want}",
        top.score
    );

    // The denominator is the population that could have been ranked. Saying
    // "3 with a base tooltip" on a page that ranked two of them is the shape
    // of overclaim this file has made before.
    assert_eq!(
        narrow.scored, 2,
        "the total counted items with neither figure"
    );
    assert_eq!(
        s.best_in_slot(&[], 5, false, Ranking::Everything)
            .unwrap()
            .scored,
        3
    );
}

/// A slot ranked on stamina is not ordered by ratio.
///
/// Weapons come first in a weapon slot on the ordinary ranking, because a
/// slot that takes a weapon is a weapon slot. That rule is about ratio, and
/// ratio is not one of the figures here — leaving it on would have put every
/// weapon above every shield in a list measuring neither.
#[test]
fn a_narrow_ranking_does_not_put_weapons_first() {
    use crate::bundle::{ItemFacts, ItemStat};
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    let stat = |n: &str, v: i64| ItemStat {
        name: n.into(),
        value: v,
        heroic: None,
    };
    b.item_facts.push(ItemFacts {
        item: "Quick Dagger".into(),
        slot: "Primary Secondary".into(),
        skill: "1H Piercing".into(),
        ratio: Some(0.5),
        stats: vec![stat("Stamina", 2)],
        ..Default::default()
    });
    b.item_facts.push(ItemFacts {
        item: "Heavy Buckler".into(),
        slot: "Primary Secondary".into(),
        stats: vec![stat("AC", 10), stat("Stamina", 20)],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let top = |rank: Ranking, slot: &str| -> Vec<String> {
        s.best_in_slot(&["WAR".to_string()], 5, false, rank)
            .unwrap()
            .slots
            .iter()
            .find(|r| r.slot == slot)
            .map(|r| r.top.iter().map(|i| i.name.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(
        top(Ranking::Everything, crate::store::SECONDARY_SHIELD),
        ["Heavy Buckler"],
        "the ordinary ranking changed",
    );
    assert_eq!(
        top(Ranking::Stamina, crate::store::SECONDARY_SHIELD),
        ["Heavy Buckler"],
    );
    // The one-handed primary holds both. On stamina the shield wins it.
    assert_eq!(
        top(Ranking::Stamina, crate::store::PRIMARY_1H),
        ["Heavy Buckler", "Quick Dagger"],
        "a weapon was ranked ahead on a figure the ranking does not score",
    );
}

/// A mistyped ranking is the ordinary page, not a 404.
#[test]
fn an_unrecognised_ranking_is_the_ordinary_one() {
    assert_eq!(Ranking::parse("stamina"), Ranking::Stamina);
    assert_eq!(Ranking::parse("  STA "), Ranking::Stamina);
    assert_eq!(Ranking::parse("hp"), Ranking::Stamina);
    assert_eq!(Ranking::parse(""), Ranking::Everything);
    assert_eq!(Ranking::parse("nonsense"), Ranking::Everything);
    // The slug round-trips, which is what keeps the form's hidden field and
    // the links between the views naming the same page.
    for r in [Ranking::Everything, Ranking::Stamina] {
        assert_eq!(Ranking::parse(r.slug()), r);
    }
}

/// A threshold is a bound value, not part of the statement's text.
///
/// Spliced in as `{v:.4}`, every distinct number a reader typed was a new
/// statement, and the connection kept each one prepared for its lifetime
/// (EQLDB-298). Fifty searches over two filters must be two statements each:
/// the count and the rows. A named stat goes through `item_facts_stats`, the
/// other branch, and must still match on its bound name.
#[test]
fn a_stat_threshold_does_not_change_the_statement() {
    use crate::bundle::{ItemFacts, ItemStat};
    use crate::store::db::TapSpy;
    use crate::store::StatFilter;
    let mut s = Store::scratch().unwrap();
    let mut b = Bundle::new("hammackj", 1_000);
    b.item_facts.push(ItemFacts {
        item: "Quick Dagger".into(),
        delay: Some(20),
        stats: vec![ItemStat {
            name: "Strength".into(),
            value: 5,
            ..Default::default()
        }],
        ..Default::default()
    });
    s.ingest(&b, "bundle", 1_000).unwrap();

    let search = |v: f64| {
        s.items_where(
            "",
            "",
            &[],
            &[],
            &[],
            &[],
            &[
                StatFilter {
                    name: "Delay".into(),
                    at_most: true,
                    value: 20.0 + v,
                },
                StatFilter {
                    name: "Strength".into(),
                    at_most: false,
                    value: 5.0 - v / 100.0,
                },
            ],
            &[],
            "name",
            false,
            50,
            0,
        )
        .unwrap()
        .rows
        .len()
    };
    let mut found = Vec::new();
    let seen = TapSpy::watch(|| {
        for i in 0..50 {
            found.push(search(i as f64));
        }
    });
    assert!(found.iter().all(|n| *n == 1), "{found:?}");
    let mut texts: Vec<&String> = seen.iter().filter(|q| q.contains("WITH keys")).collect();
    texts.sort();
    texts.dedup();
    assert_eq!(
        texts.len(),
        2,
        "one count and one row statement, not one per value"
    );

    // And the bound name is compared, not ignored: Strength 6 finds nothing.
    let none = s
        .items_where(
            "",
            "",
            &[],
            &[],
            &[],
            &[],
            &[StatFilter {
                name: "Strength".into(),
                at_most: false,
                value: 6.0,
            }],
            &[],
            "name",
            false,
            50,
            0,
        )
        .unwrap();
    assert!(none.rows.is_empty());
}
