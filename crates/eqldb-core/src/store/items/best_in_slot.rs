//! Best in slot: slots, stat weights, class profiles, and the ranking.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// The wearable slots, split out of the compound strings a tooltip writes.
///
/// The client says "Primary Secondary" for a one-hander, meaning either hand,
/// so a ranking has to offer both and let that item stand in each. The order
/// here is head to foot and then held, which is how a character sheet reads
/// and how somebody scanning for their next upgrade expects to find one — not
/// alphabetical, which would open on Ammo.
///
/// The two hand slots are shown as four, because the client's two are four
/// different questions. `Primary` holds a two-hander or a one-hander and the
/// choice between them is the choice of whether there is an off-hand at all;
/// `Secondary` holds a shield or a second blade and only some classes may
/// hold the second. Ranked as two slots, the answers ran together: the top
/// five primaries came back all two-handed and the best one-hander was
/// nowhere, which is not "there is none" but "the fifth-best weapon hid it".
pub const SLOTS: &[&str] = &[
    "Head",
    "Face",
    "Ear",
    "Neck",
    "Shoulders",
    "Arms",
    "Back",
    "Wrist",
    "Hands",
    "Fingers",
    "Chest",
    "Legs",
    "Feet",
    "Waist",
    PRIMARY_2H,
    PRIMARY_1H,
    SECONDARY_WEAPON,
    SECONDARY_SHIELD,
    "Range",
    "Ammo",
    // Last, because it is the wildcard. The client's own Location name, from
    // the inventory dumps: a character has two `Any Slot` entries and they
    // hold whatever you like -- the freeport dump has a shield in one and a
    // second shield in the other, and the halas dump has boots.
    //
    // No tooltip ever prints it, so no item's `slot` field says "Any Slot".
    // It is a property of the character sheet rather than of the item, which
    // is why it is matched specially in `slot_holds` rather than found in the
    // data like every other slot here.
    ANY_SLOT,
];

/// The wildcard equipment slot, by the client's own name for it.
pub const ANY_SLOT: &str = "Any Slot";

/// The client's `Primary`, split by how many hands the weapon takes.
///
/// Both read the same slot off the item — nothing in the data says "Primary
/// Two Hand" — and are told apart by the item's own skill, which is the only
/// place the client says how many hands a thing needs.
pub const PRIMARY_2H: &str = "Primary Two Hand";
/// The other half of `Primary`. Also where a held item that is not a weapon
/// lands — an instrument, a lantern — because those take one hand too.
pub const PRIMARY_1H: &str = "Primary One Hand";
/// The client's `Secondary`, holding a weapon. Only exists for a class that
/// can dual wield: for everyone else a second blade is not a worse option
/// there, it is not an option.
pub const SECONDARY_WEAPON: &str = "Secondary Weapon";
/// The client's `Secondary`, holding anything that is not a weapon — a shield,
/// nearly always, which is why it is named for one.
pub const SECONDARY_SHIELD: &str = "Secondary Shield";

/// The slot the client actually stamps on an item, for one of ours.
///
/// The four hand slots are the site's names, not the game's, so a slot string
/// is matched against what the client would have written.
pub(crate) fn base_slot(want: &str) -> &str {
    match want {
        PRIMARY_2H | PRIMARY_1H => "Primary",
        SECONDARY_WEAPON | SECONDARY_SHIELD => "Secondary",
        other => other,
    }
}

/// Whether one of the four hand slots takes this particular item.
///
/// The slot string cannot answer this — every one-hander and every shield
/// says the same `Primary Secondary` — so it is decided by the two facts the
/// tooltip does give: whether the item has a ratio, and whether its skill
/// says two hands.
///
/// Any slot that is not one of the four takes anything the slot string
/// matched, which is how every other slot has always worked.
pub(crate) fn hand_admits(want: &str, two_handed: bool, is_weapon: bool) -> bool {
    match want {
        PRIMARY_2H => two_handed,
        PRIMARY_1H => !two_handed,
        SECONDARY_WEAPON => is_weapon && !two_handed,
        SECONDARY_SHIELD => !is_weapon,
        _ => true,
    }
}

/// How much a figure counts, relative to the others, once it has been scaled.
///
/// This is the part of the score that *is* an opinion, and it is kept in one
/// visible table rather than spread through the arithmetic — so that the page
/// can print the whole thing, and an argument about the ranking is an argument
/// about four numbers.
///
/// Scaling alone — every figure against the best on file for it — ranked the
/// wrong things, and in a way that is obvious once seen. The highest Charisma
/// on any item is 21, so a Charisma 20 hat scored a full 0.95 for it while
/// AC 13 scored 0.37 against a ceiling of 55. A minor stat near its ceiling
/// beat real armour. The weights below are the correction.
///
/// Two of them depend on what kind of thing the item is, and two do not:
///
///   * **AC counts double, on armour.** It is the figure armour exists for and
///     the one scaling flattens hardest, since its ceiling is five times any
///     attribute's. Not applied to weapons, or a weapon would collect two
///     weights at once.
///   * **Ratio counts triple, on weapons.** Damage over delay is most of what
///     makes one weapon better than another, and it is the only weapon figure
///     with no observer in it — see the damage-bonus work.
///   * **Charisma counts a tenth.** It buys a better price from a merchant
///     and it helps a charm hold, and neither is why anybody picks a piece
///     of gear. It stays on the list rather than being dropped to zero:
///     between two items alike in everything else, the one with Charisma on
///     it is still the better item, and a weight of zero would call them
///     equal. Everything else on this list is wanted by everyone all of the
///     time.
///   * **Stamina counts half again.** It feeds hit points and endurance, so it
///     is worth something to every class in every fight, which is not true of
///     any other attribute.
///   * **The resists count a tenth more, and magic a fifth.** A save is worth
///     more than the attribute point it scales against, and magic is the one
///     that comes up in every fight.
///   * **HP counts 1.6, Mana and Endurance 1.4.** These are the pools a fight
///     is actually fought out of, and scaling alone undersells them: the best
///     HP on file is 140 against a best Strength of 25, so a point of each was
///     worth the same share of its own maximum and a 40 HP cloak scored like a
///     7 Strength one. The *regen* stats are left at one — one item carries
///     each and there is nothing to calibrate against.
///
/// **SV Void is not among them**, and it is the only resist left at one. It is
/// not really a resist: measured across the readings it tracks the item's
/// *grade* — believed exceptionless at 142 of 142 and found to hold 78% of the
/// time — so weighting it up would weight every well-upgraded item up, which
/// is a different claim from "this item resists things". 128 items carry one,
/// more than any other save, so getting that wrong would be loud.
///
/// Everything not named here counts one, and every figure still adds, so an
/// item with six modest stats can out-score one with a single large stat.
///
/// A weapon is an item with a ratio; everything else in a slot is armour. A
/// shield has AC and no ratio and is armour, which is right — deciding it by
/// slot would call every Secondary a weapon.
pub const AC_WEIGHT_ON_ARMOUR: f64 = 2.0;
pub const RATIO_WEIGHT_ON_WEAPONS: f64 = 3.0;
/// AC on a shield counts more than AC on a body slot.
///
/// hammackj, 26 Aug 2026: there is no cap on shield AC the way there is on
/// armour AC, so a high figure keeps being worth having in the Secondary
/// slot long after a body piece has stopped gaining from it.
///
/// The readings agree about the shape of it. Across every non-weapon with an
/// AC reading:
///
/// ```text
/// Secondary            35 readings   AC 4-44   mean 19.3
/// other armour slots  524 readings   AC 1-55   mean  8.6
/// ```
///
/// A shield carries 2.2 times the AC a body slot does on average, so AC is
/// most of what a shield is for in a way it is not for a bracer.
///
/// What this changes is the balance *within* a shield rather than between
/// shields: every Secondary item is scaled the same way, so raising the
/// weight cannot reorder them against each other. It decides how far a large
/// AC goes against the stats sitting beside it on the same shield — which is
/// exactly the claim being made.
pub const AC_WEIGHT_ON_SHIELD: f64 = 3.0;

/// Per-figure weights that do not depend on the kind of item. Anything absent
/// counts one.
pub const STAT_WEIGHTS: &[(&str, f64, &str)] = &[
    (
        "HP",
        1.6,
        "The pool everything else is spent protecting. Nothing else on an item \
         is worth having on a corpse.",
    ),
    (
        "Mana",
        1.4,
        "What a casting class actually does with its turn.",
    ),
    ("End", 1.4, "The melee half of the same thing."),
    (
        "Stamina",
        1.5,
        "Feeds hit points and endurance, so it is worth something to every \
         class in every fight. No other attribute is.",
    ),
    (
        "SV Magic",
        1.2,
        "A save is worth more than the attribute point it scales against, and \
         magic is the one that comes up in every fight.",
    ),
    (
        "SV Cold",
        1.1,
        "A save is worth more than the attribute point it scales against.",
    ),
    (
        "SV Disease",
        1.1,
        "A save is worth more than the attribute point it scales against.",
    ),
    (
        "SV Fire",
        1.1,
        "A save is worth more than the attribute point it scales against.",
    ),
    (
        "SV Poison",
        1.1,
        "A save is worth more than the attribute point it scales against.",
    ),
    // The plain attributes. Above the 1.0 an unlisted figure gets, because an
    // attribute is a thing every class uses for something, and below the
    // pools and the saves.
    (
        "Strength",
        1.2,
        "An attribute, and prime for anyone who swings a weapon.",
    ),
    (
        "Dexterity",
        1.2,
        "An attribute, and prime for anyone who swings a weapon.",
    ),
    (
        "Agility",
        1.2,
        "An attribute, and prime for anyone who swings a weapon.",
    ),
    (
        "Intelligence",
        1.2,
        "An attribute, and prime for a caster and a Shadow Knight.",
    ),
    (
        "Wisdom",
        1.2,
        "An attribute, and prime for a priest, Paladin, Ranger or Beastlord.",
    ),
    (
        "Charisma",
        0.1,
        "Buys a better price from a merchant and helps a charm hold, and \
         neither is why anybody picks a piece of gear. Everything else here \
         is wanted by everyone all of the time.",
    ),
    // SV Void deliberately absent -- see above. It reads as a resist and
    // measures as a grade.
];

/// Superseded by [`CLASS_PROFILES`].
///
/// This used to be three lists -- melee, intelligence, wisdom -- and a single
/// `PRIME_ATTRIBUTE` bump of 1.3 against a plain attribute's 1.2. It said an
/// attribute is not worth the same to everybody, which is right, and then said
/// it in the only two values it had. A Wizard's Strength and a Cleric's
/// Strength were both 1.2; a Necromancer wanted Mana exactly as much as a
/// Warrior did.
///
/// The profiles say the same thing with enough resolution to be useful. The
/// membership of those three lists survives inside them: every class with
/// `melee` above zero was in the melee list, and `casting_stat` is what the
/// other two encoded.
///
/// What a prime attribute is worth, against the 1.2 an attribute gets anyway.
pub const PRIME_ATTRIBUTE: f64 = 1.3;

/// What each class is *for*, on three axes and a casting attribute.
///
/// # Why axes rather than a table of every figure against every class
///
/// The honest version of "weight things per class" is sixteen classes against
/// twenty figures: three hundred and twenty numbers, each one an opinion, and
/// the page would present all of them as fact. Nobody can review that, which
/// means nobody would -- and a number nobody checked is worse here than a
/// coarse one somebody did, because the ranking is the whole product.
///
/// So each class states four things instead, and every figure is derived from
/// them. Sixty-four numbers, each answering a question with an obvious right
/// answer ("does a Wizard swing a weapon"), and the derivation is one place to
/// argue with rather than three hundred.
///
///   * `caster` -- how much of the job is spells. Drives Mana and the casting
///     attribute.
///   * `melee` -- how much of it is swinging. Drives Strength, Dexterity,
///     Agility, Endurance and Ratio.
///   * `tank` -- how much punishment the class is built to take. Drives AC and
///     hit points.
///   * `casting_stat` -- the attribute its spells actually scale off, which is
///     not the same question as `caster`: a Bard is half a caster and scales
///     off Charisma, the figure every other class on the list wants least.
///
/// Nothing derived from these is ever zero. A floor applies throughout, for
/// the reason Charisma kept its place on the weights list: between two items
/// alike in everything else, the one with the extra figure is still the better
/// item, and zero would call them equal.
#[derive(Debug, Clone, Copy)]
pub struct ClassProfile {
    pub class: &'static str,
    pub caster: f64,
    pub melee: f64,
    pub tank: f64,
    pub casting_stat: Option<&'static str>,
}

/// The sixteen, and what each is for.
///
/// A hybrid is deliberately high on two axes rather than halved on both: a
/// Paladin really does want plate AC *and* Wisdom, and averaging them to the
/// middle would describe a class that does not exist.
pub const CLASS_PROFILES: &[ClassProfile] = &[
    // Pure melee. No spells at all, so `casting_stat` is None and the caster
    // axis is what puts a floor under Mana rather than a real want.
    ClassProfile {
        class: "WAR",
        caster: 0.0,
        melee: 1.0,
        tank: 1.0,
        casting_stat: None,
    },
    ClassProfile {
        class: "BER",
        caster: 0.0,
        melee: 1.0,
        tank: 0.5,
        casting_stat: None,
    },
    ClassProfile {
        class: "MNK",
        caster: 0.0,
        melee: 1.0,
        tank: 0.5,
        casting_stat: None,
    },
    ClassProfile {
        class: "ROG",
        caster: 0.0,
        melee: 1.0,
        tank: 0.3,
        casting_stat: None,
    },
    // Hybrids: both halves, neither halved.
    ClassProfile {
        class: "PAL",
        caster: 0.4,
        melee: 0.8,
        tank: 1.0,
        casting_stat: Some("Wisdom"),
    },
    ClassProfile {
        class: "SHD",
        caster: 0.4,
        melee: 0.8,
        tank: 0.9,
        casting_stat: Some("Intelligence"),
    },
    ClassProfile {
        class: "RNG",
        caster: 0.4,
        melee: 0.8,
        tank: 0.5,
        casting_stat: Some("Wisdom"),
    },
    ClassProfile {
        class: "BST",
        caster: 0.4,
        melee: 0.7,
        tank: 0.4,
        casting_stat: Some("Wisdom"),
    },
    // The Bard is why `casting_stat` is a field and not a lookup on `caster`.
    ClassProfile {
        class: "BRD",
        caster: 0.5,
        melee: 0.7,
        tank: 0.5,
        casting_stat: Some("Charisma"),
    },
    // Priests.
    ClassProfile {
        class: "CLR",
        caster: 0.9,
        melee: 0.2,
        tank: 0.6,
        casting_stat: Some("Wisdom"),
    },
    ClassProfile {
        class: "SHM",
        caster: 0.9,
        melee: 0.3,
        tank: 0.4,
        casting_stat: Some("Wisdom"),
    },
    ClassProfile {
        class: "DRU",
        caster: 0.9,
        melee: 0.2,
        tank: 0.3,
        casting_stat: Some("Wisdom"),
    },
    // Pure casters.
    ClassProfile {
        class: "NEC",
        caster: 1.0,
        melee: 0.1,
        tank: 0.2,
        casting_stat: Some("Intelligence"),
    },
    ClassProfile {
        class: "WIZ",
        caster: 1.0,
        melee: 0.1,
        tank: 0.2,
        casting_stat: Some("Intelligence"),
    },
    ClassProfile {
        class: "MAG",
        caster: 1.0,
        melee: 0.1,
        tank: 0.2,
        casting_stat: Some("Intelligence"),
    },
    ClassProfile {
        class: "ENC",
        caster: 1.0,
        melee: 0.1,
        tank: 0.2,
        casting_stat: Some("Intelligence"),
    },
];

/// The floor under every derived weight.
///
/// Nothing a class wants is worth *nothing*: a Wizard with two identical robes
/// and one point of Strength between them should still prefer the one with the
/// Strength. See the same argument under Charisma in [`STAT_WEIGHTS`].
pub const WEIGHT_FLOOR: f64 = 0.1;

/// The profiles for the classes picked, or every profile when none is.
pub(crate) fn profiles_for(classes: &[String]) -> Vec<&'static ClassProfile> {
    if classes.is_empty() {
        return Vec::new();
    }
    CLASS_PROFILES
        .iter()
        .filter(|p| classes.iter().any(|c| c.eq_ignore_ascii_case(p.class)))
        .collect()
}

/// What one figure is worth to one class, as an outright weight.
///
/// Not a multiplier on the flat weight, which was the first shape and was
/// wrong in a way worth recording: Charisma's flat weight is 0.1, so a
/// multiplier could only ever scale it *down* -- and the Bard, the one class
/// whose spells scale off Charisma, is exactly the case the whole feature
/// exists to get right. A multiplier cannot raise a figure its base has
/// already written off.
///
/// `None` means the class has no opinion and the flat weight stands: the
/// resists and Stamina, which everybody wants for the same reasons the flat
/// table already gives, and which no profile should be allowed to move.
pub(crate) fn class_weight(name: &str, p: &ClassProfile) -> Option<f64> {
    let casts_off = p.casting_stat == Some(name);
    let w = match name {
        "Mana" => 1.4 * p.caster,
        "End" => 1.4 * p.melee,
        // 1.3 rather than 1.2 at full melee, so a Warrior's Strength lands
        // exactly where `PRIME_ATTRIBUTE` used to put it and this is a
        // refinement of that rule rather than a replacement for it.
        "Strength" | "Dexterity" | "Agility" => PRIME_ATTRIBUTE * p.melee,
        "Intelligence" | "Wisdom" => {
            if casts_off {
                // `max(0.5)`: a Paladin casts off Wisdom and is only 0.4 of a
                // caster, but the attribute their spells scale off is never a
                // minor figure to them.
                PRIME_ATTRIBUTE * p.caster.max(0.5)
            } else {
                // An attribute the class does not cast off is worth what any
                // stray attribute is worth, which is very little.
                0.2
            }
        }
        "Charisma" => {
            if casts_off {
                PRIME_ATTRIBUTE * p.caster.max(0.5)
            } else {
                return None;
            }
        }
        "Ratio" => RATIO_WEIGHT_ON_WEAPONS * p.melee,
        "HP" => 1.6 * (0.8 + 0.4 * p.tank),
        _ => return None,
    };
    Some(w.max(WEIGHT_FLOOR))
}

/// What one figure is worth, to the classes asked about, on this kind of item.
///
/// One function so the page and the score cannot disagree about a weight —
/// printing a table the arithmetic does not actually use would be worse than
/// printing nothing. The page renders its table through this, class pick and
/// all, so what a reader is shown is what was applied to their ranking.
///
/// **Any-of on the classes**, like every other class question here. A
/// WAR/CLR/ROG is a Warrior, so Strength is prime for them; they are also a
/// Cleric, so Wisdom is too. A character who is three classes gets what all
/// three are good at, because they *are* all three.
///
/// With no class named nothing is prime. The ranking is then about the items
/// rather than about anybody, and raising an attribute would be picking a
/// character for the reader.
pub fn weight_of(name: &str, is_weapon: bool, is_shield: bool, classes: &[String]) -> f64 {
    let profiles = profiles_for(classes);
    // **Max across the classes picked**, which is the any-of rule every other
    // class question here uses. A WAR/CLR/NEC is a Warrior, so Strength is
    // worth what a Warrior thinks; they are also a Necromancer, so Mana is
    // worth what a Necromancer thinks. Averaging would describe a character
    // who is three-thirds of nobody, and the game does not build one.
    let best = |f: &dyn Fn(&ClassProfile) -> Option<f64>| -> Option<f64> {
        profiles
            .iter()
            .filter_map(|p| f(p))
            .fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a: f64| a.max(v)))
            })
    };

    if name == "Ratio" {
        return best(&|p| class_weight("Ratio", p)).unwrap_or(RATIO_WEIGHT_ON_WEAPONS);
    }
    // Before the armour rule, and only for a non-weapon: a Secondary holding
    // something with a ratio is somebody dual-wielding, not carrying a shield.
    if name == "AC" && is_shield && !is_weapon {
        return scaled_ac(AC_WEIGHT_ON_SHIELD, &profiles);
    }
    if name == "AC" && !is_weapon {
        return scaled_ac(AC_WEIGHT_ON_ARMOUR, &profiles);
    }
    if let Some(w) = best(&|p| class_weight(name, p)) {
        return w;
    }
    STAT_WEIGHTS
        .iter()
        .find(|(n, ..)| n.eq_ignore_ascii_case(name))
        .map(|(_, w, _)| *w)
        .unwrap_or(1.0)
}

/// Armour class, tilted by how much punishment the class expects to take.
///
/// The base is what AC is worth to nobody in particular, and `tank` moves it
/// either side: a Warrior wants the breastplate more than a Wizard does, and
/// both want it more than they want most things. With no class picked the
/// base stands unchanged -- the ranking is then about the items rather than
/// about anybody.
pub(crate) fn scaled_ac(base: f64, profiles: &[&'static ClassProfile]) -> f64 {
    let tank = profiles
        .iter()
        .map(|p| p.tank)
        .fold(None, |acc: Option<f64>, v| {
            Some(acc.map_or(v, |a: f64| a.max(v)))
        });
    match tank {
        Some(t) => (base * (0.75 + 0.5 * t)).max(WEIGHT_FLOOR),
        None => base,
    }
}

/// What kind of thing an item is, derived rather than stored.
///
/// The client's tooltip never says "this is armour" — it says a slot, a
/// skill, a ratio and a set of flags, and the kind falls out of those. Four
/// buckets, each a question a reader actually asks:
///
///   * **Weapon** — has a ratio. That is what a ratio means.
///   * **Augmentation** — carries the client's own Augmentation flag. Checked
///     before armour, because an augment has a slot too and would otherwise
///     be filed as the thing it fits into.
///   * **Armour** — worn somewhere and not a weapon. A shield lands here,
///     which is right.
///   * **Other** — everything else: bags, food, quest pieces, the things with
///     no slot at all.
///
/// The order matters and is the whole of the logic, so it lives in one
/// function rather than in a `WHERE` clause per caller.
pub const ITEM_KINDS: &[&str] = &[
    "Armour",
    "Weapon",
    "Weapon One Hand",
    "Weapon Two Hand",
    "1H Blunt",
    "1H Piercing",
    "1H Slashing",
    "2H Blunt",
    "2H Slashing",
    "Hand to Hand",
    "Archery",
    "Throwing",
    "Augmentation",
    "Other",
];

/// The SQL that recognises one kind, or `None` for a name nothing offers.
///
/// Returned as a literal. Nothing a caller typed reaches the query — the name
/// is matched against [`ITEM_KINDS`] and one of these fragments is chosen,
/// never built from the input.
///
/// `flags` is a `|`-joined string, so it is bracketed with separators before
/// matching: a bare `LIKE '%Augmentation%'` would be right today and wrong the
/// day something is flagged `AugmentationSlot`.
pub(crate) fn kind_predicate(kind: &str) -> Option<&'static str> {
    const AUG: &str = "(',' || replace(f.flags, '|', ',') || ',') LIKE '%,Augmentation,%'";
    if kind.eq_ignore_ascii_case("weapon") {
        Some("f.ratio IS NOT NULL")
    } else if kind.eq_ignore_ascii_case("weapon one hand") {
        Some("f.ratio IS NOT NULL AND f.skill NOT LIKE '2H%'")
    } else if kind.eq_ignore_ascii_case("weapon two hand") {
        Some("f.skill LIKE '2H%'")
    } else if kind.eq_ignore_ascii_case("augmentation") {
        Some(AUG)
    } else if kind.eq_ignore_ascii_case("armour") {
        Some(concat!(
            "f.ratio IS NULL AND f.slot <> '' AND NOT (",
            "(',' || replace(f.flags, '|', ',') || ',') LIKE '%,Augmentation,%')"
        ))
    } else if kind.eq_ignore_ascii_case("other") {
        Some(concat!(
            "f.ratio IS NULL AND f.slot = '' AND NOT (",
            "(',' || replace(f.flags, '|', ',') || ',') LIKE '%,Augmentation,%')"
        ))
    } else {
        // A weapon skill, which is the same question one step finer. The
        // separate Weapon picker is gone: "1H Slashing" and "Weapon One Hand"
        // are both answers to "what kind of thing is this", and asking them
        // in two controls made the reader combine two any-of filters to say
        // one thing.
        //
        // Matched against the vocabulary rather than spliced, like every
        // other filter here.
        WEAPON_SKILLS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(kind))
            .map(|(_, sql)| *sql)
    }
}

/// The client's own weapon skills, and the predicate for each.
///
/// Both halves literals: a caller's word is matched against the name and the
/// SQL is chosen, never built.
pub(crate) const WEAPON_SKILLS: &[(&str, &str)] = &[
    ("1H Blunt", "f.skill = '1H Blunt'"),
    ("1H Piercing", "f.skill = '1H Piercing'"),
    ("1H Slashing", "f.skill = '1H Slashing'"),
    ("2H Blunt", "f.skill = '2H Blunt'"),
    ("2H Slashing", "f.skill = '2H Slashing'"),
    ("Hand to Hand", "f.skill = 'Hand to Hand'"),
    ("Archery", "f.skill = 'Archery'"),
    ("Throwing", "f.skill = 'Throwing'"),
];

/// The classes that can hold a weapon in the off-hand.
///
/// Everyone else puts a shield there, or something that is not a weapon at
/// all, or nothing. Without this the ranking offered `Orb of Tishan` as an
/// off-hand to every caster on the site and `Djinni War Blade` to a
/// Berserker — a second weapon those classes cannot swing.
///
/// Stated by hammackj for EverQuest Legends rather than carried over from
/// classic EverQuest. Nothing in the client files on this machine states the
/// capability, so there is no reading to check it against — if this list is
/// wrong it is wrong here and nowhere else.
///
/// **Berserkers are deliberately absent**, and that is the one place this
/// diverges from classic EverQuest, which grants them dual wield. The list
/// was given as Warrior, Bard, Rogue and Ranger, then corrected to add Monk
/// and Beastlord; a Berserker was in scope of that correction and did not
/// come back with them. So this is an answered question rather than an
/// unasked one, which is worth the sentence — the next person to read it
/// against an EverQuest wiki will think it is a mistake.
pub const DUAL_WIELD: &[&str] = &["WAR", "BRD", "ROG", "RNG", "MNK", "BST"];

/// Whether an off-hand weapon is an option for the classes asked about.
///
/// Any-of, like every other class question here: a character who is three
/// classes and one of them is a Rogue can dual wield.
///
/// No class named means no filter, and the ranking then shows what exists
/// rather than what a particular character could hold — the same way it does
/// not hide an item the client marks for nobody.
pub fn can_dual_wield(picked: &[String]) -> bool {
    picked.is_empty()
        || picked
            .iter()
            .any(|c| DUAL_WIELD.iter().any(|d| d.eq_ignore_ascii_case(c)))
}

/// The classes whose only weapons take both hands.
///
/// A Berserker swings a two-hander or nothing, which has two consequences the
/// ranking has to draw: no one-handed weapon in the primary hand, and **no
/// off-hand at all**, because a weapon that needs both hands leaves none.
/// Without this a Berserker was offered `Djinni War Blade` and a shield.
///
/// Stated by hammackj for EverQuest Legends, and it is why Berserkers are
/// missing from [`DUAL_WIELD`] — there is nothing to dual wield with.
pub const TWO_HANDED_ONLY: &[&str] = &["BER"];

/// Whether every class asked about is held to two-handed weapons.
///
/// **All-of**, and the difference from [`can_dual_wield`] is the whole point.
/// A capability is any-of: one class granting it is enough, because the
/// character *is* that class. A restriction is the mirror — one class not
/// having it lifts it, for the same reason. A BER/WAR swings what a Warrior
/// swings, so the restriction is a Berserker's only while they are only a
/// Berserker.
///
/// Getting this backwards would be quiet: it would hide half the weapons on
/// the site from a multi-class character and look like thin data.
pub fn two_handed_only(picked: &[String]) -> bool {
    !picked.is_empty()
        && picked
            .iter()
            .all(|c| TWO_HANDED_ONLY.iter().any(|d| d.eq_ignore_ascii_case(c)))
}

/// Which figures a ranking scores, and what decides the order.
///
/// # Why a second ranking rather than a stat filter
///
/// "Best in slot" answers "what is the best thing here", which needs every
/// figure on the tooltip and the weights that say how they trade off. It is
/// the wrong tool for "I am stacking one figure": a breastplate with the most
/// Stamina on file sits ninth in Chest because eight other items carry more
/// of everything else, and no amount of sorting the whole-score list brings
/// it up.
///
/// So the narrow rankings score *only* their own figures. An item with none
/// of them is not a low-scoring item here, it is not in the ranking at all,
/// and the denominator each slot prints says how many were.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ranking {
    /// Every figure on the tooltip, weapons ordered by ratio first.
    #[default]
    Everything,
    /// Stamina and hit points, which in this game are one thing twice:
    /// Stamina feeds the pool that HP *is*. Somebody asking for either is
    /// asking to survive a hit, so ranking them apart would be two pages
    /// answering one question.
    Stamina,
}

impl Ranking {
    /// The figures scored, or `None` for all of them.
    ///
    /// `None` rather than a list of everything, because "everything" is
    /// whatever the readings hold and a list would go stale the first time
    /// the client printed a figure nobody had seen.
    pub fn figures(self) -> Option<&'static [&'static str]> {
        match self {
            Ranking::Everything => None,
            // The names the client prints, which are the names in
            // `item_facts_stats`. `End` is deliberately not here: endurance
            // is the melee resource pool, not part of what keeps you alive,
            // and folding it in would rank a Warrior's stamina gear by a
            // third figure they did not ask about.
            Ranking::Stamina => Some(&["Stamina", "HP"]),
        }
    }

    /// Whether a weapon's ratio counts, and orders a slot ahead of armour.
    ///
    /// Only for the whole-score ranking. Ratio is not Stamina, and a slot
    /// ranked on Stamina that put every weapon above every breastplate would
    /// be sorting by a figure it is not measuring.
    pub fn weighs_ratio(self) -> bool {
        matches!(self, Ranking::Everything)
    }

    /// What a URL calls it. `Everything` has none: it is the bare page.
    pub fn slug(self) -> &'static str {
        match self {
            Ranking::Everything => "",
            Ranking::Stamina => "stamina",
        }
    }

    /// A slug back to a ranking. Anything unrecognised is the ordinary one,
    /// so a mistyped URL is a page rather than a 404.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "stamina" | "sta" | "hp" => Ranking::Stamina,
            _ => Ranking::Everything,
        }
    }
}

/// One item's score, with the arithmetic that produced it.
#[derive(Debug, Clone, Serialize)]
pub struct ScoredItem {
    pub name: String,
    pub score: f64,
    /// Whether it takes both hands. A two-hander in the primary slot leaves
    /// no off-hand, so the two rankings cannot both be read as picks.
    pub two_handed: bool,
    /// Whether it is a weapon at all — it has a ratio. What separates an
    /// off-hand blade from an off-hand shield.
    pub weapon: bool,
    /// Damage over delay, where the item has one. What a weapon is ranked by.
    pub ratio: f64,
    /// Every stat that contributed, best first: the label, the figure the
    /// tooltip gave, and what it added to the score. Carried so the page can
    /// show its working — a ranking nobody can audit is a ranking nobody
    /// should believe.
    pub parts: Vec<(String, f64, f64)>,
    pub classes: String,
}

/// Every slot's ranking, and how much of the whole wardrobe it could see.
///
/// The totals are counts of *distinct items*, which the per-slot numbers
/// deliberately are not: a one-hander is stored as "Primary Secondary" and is
/// genuinely a candidate in both slots, so it is counted in both. Adding the
/// slot figures up to make a total would count it twice and overstate the
/// coverage — 493 against a true 499 on the first run of this page, wrong in
/// both directions at once and by a small enough margin to look right.
#[derive(Debug, Clone, Serialize)]
pub struct BestInSlot {
    pub slots: Vec<SlotRanking>,
    /// Distinct items with a base reading and a slot, before the class
    /// filter — what the ranking could see at all.
    pub scored: usize,
    /// Distinct items in a slot known only at a grade, and so left out.
    pub graded_only: usize,
}

/// Whether one of ours is the client's `Secondary`.
///
/// Both halves of it, so a rule about the off-hand catches the shield and the
/// second blade alike -- which is what a class held to two-handers needs, its
/// off-hand being full either way.
pub(crate) fn secondary(slot: &str) -> bool {
    slot == SECONDARY_WEAPON || slot == SECONDARY_SHIELD
}

/// One slot's ranking, and how much of the slot it could see.
#[derive(Debug, Clone, Serialize)]
pub struct SlotRanking {
    pub slot: String,
    pub top: Vec<ScoredItem>,
    /// Items in this slot with a base reading — the population actually
    /// ranked, and the denominator the page prints.
    pub scored: usize,
    /// Items in this slot known *only* at a grade, and so left out. A `+4`
    /// reading beside a base one ranks the photograph rather than the item.
    pub graded_only: usize,
}

impl Store {
    /// Best in slot: every wearable slot, with its highest-scoring items.
    ///
    /// # What the score is, and what it is not
    ///
    /// Each figure on the tooltip is divided by the **best value on file for
    /// that figure**, and the results are added up. So an item with the
    /// highest AC anywhere scores 1.00 for its AC, and one with half that
    /// scores 0.50.
    ///
    /// The point of scaling that way is that the site invents no weights. A
    /// hand-written table saying AC is worth twice Strength would be an
    /// opinion with a number on it and nothing behind the number; the scale
    /// here is a measurement of what the game actually puts on items. The
    /// game publishes no formula, and this is not a reconstruction of one —
    /// see the damage-bonus work for what happens when EverQuest's rules are
    /// assumed to transfer.
    ///
    /// It still carries one large opinion, and the page says so: **every
    /// figure is treated as equally valuable**. A point of AC and a point of
    /// Mana are worth the same fraction of their own maximum, which is right
    /// for nobody in particular. A caster ranking a breastplate by its AC is
    /// the obvious way this misleads.
    ///
    /// Ratio is scored alongside the stats, because on a weapon it is most of
    /// what matters and a stats-only score would rank a dagger by its
    /// Strength. Damage and Delay are deliberately *not* scored on top of it:
    /// ratio is those two divided, and adding all three counts the same fact
    /// three times. Weight is left out — it is a cost rather than a virtue,
    /// and weighing it against a benefit needs exactly the invented number
    /// this avoids.
    ///
    /// # Only base readings
    ///
    /// Scored from the `tier = 0` reading alone. 1,088 of the 1,189
    /// photographed items have one; the other 101 are known only at a grade,
    /// and a `+4` tooltip beside a base tooltip ranks how far somebody had
    /// upgraded theirs rather than which item is better. They are counted and
    /// reported rather than silently dropped.
    ///
    /// # Classes
    ///
    /// Any-of, and `ALL` matches every pick: a character who is three classes
    /// can wear what any one of them can wear. `None` — the client saying no
    /// class may use it — is excluded as soon as a class is named, since
    /// nobody asking "what can my Warrior wear" wants it.
    /// `twinked` drops everything the client marks No Trade.
    ///
    /// A twink is geared by another character handing things over, so a No
    /// Trade item cannot reach them however good it is -- it has to be earned
    /// by the character wearing it. That is a different question from "what
    /// is best", and it has a very different answer: 308 of the 528 wearable
    /// items on file are No Trade, and most of what tops the ordinary
    /// ranking goes with them.
    pub fn best_in_slot(
        &self,
        classes: &[String],
        per_slot: usize,
        twinked: bool,
        rank: Ranking,
    ) -> Result<BestInSlot> {
        // The figures this ranking scores. Held as a slice of names rather
        // than asked of `rank` at each of the four places it is needed, so
        // the three loops below cannot disagree about what is being ranked.
        let figures = rank.figures();
        let scores = |name: &str| figures.is_none_or(|f| f.contains(&name));
        // The scale, measured over every base reading rather than over the
        // filtered set. A score has to mean the same thing whoever is
        // looking: if the divisor moved with the class filter, the same item
        // would score differently on two pages and neither number would be
        // about the item.
        let mut scale: std::collections::HashMap<String, f64> = Default::default();
        let mut stmt = self.conn.prepare(
            "SELECT name, MAX(value) FROM item_facts_stats
              WHERE tier = 0 GROUP BY name",
        )?;
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, max) = row?;
            if !scores(&name) {
                continue;
            }
            // A stat whose best value on file is zero or negative has no
            // scale to speak of and is skipped rather than dividing by it.
            if max > 0 {
                scale.insert(name, max as f64);
            }
        }
        let ratio_scale: Option<f64> = self
            .conn
            .query_row(
                "SELECT MAX(ratio) FROM item_facts WHERE tier = 0 AND ratio IS NOT NULL",
                &[],
                |r| r.get::<_, Option<f64>>(0),
            )?
            .filter(|m| *m > 0.0);

        // The items themselves. A few hundred rows, so the slot fan-out and
        // the sort happen here rather than in SQL: one item belongs to
        // several slots and expressing that as a join over a split string is
        // harder to read than a loop.
        let picked: Vec<String> = {
            let (known, ..) = self.item_filter_vocabulary()?;
            classes
                .iter()
                .filter_map(|c| known.iter().find(|k| k.eq_ignore_ascii_case(c)).cloned())
                .collect()
        };
        let dual_wield = can_dual_wield(&picked);
        let two_handed_only = two_handed_only(&picked);
        let mut stmt = self.conn.prepare(
            "SELECT base_key, MIN(item), MAX(slot), MAX(classes), MAX(ratio), MAX(skill),
                    MAX(flags)
               FROM item_facts
              WHERE tier = 0 AND slot <> ''
              GROUP BY base_key",
        )?;
        struct Row {
            key: String,
            name: String,
            slot: String,
            classes: String,
            ratio: Option<f64>,
            skill: String,
            flags: String,
        }
        let rows: Vec<Row> = stmt
            .query_map(&[], |r| {
                Ok(Row {
                    key: r.get(0)?,
                    name: r.get(1)?,
                    slot: r.get(2)?,
                    classes: r.get(3)?,
                    ratio: r.get(4)?,
                    skill: r.get(5)?,
                    flags: r.get(6)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut stats = self.conn.prepare(
            "SELECT base_key, name, MAX(value) FROM item_facts_stats
                       WHERE tier = 0 GROUP BY base_key, name",
        )?;
        let mut by_item: std::collections::HashMap<String, Vec<(String, f64)>> = Default::default();
        for row in stats.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })? {
            let (key, name, value) = row?;
            by_item.entry(key).or_default().push((name, value as f64));
        }

        // Every figure an item carries at any grade, for the count below.
        // Read once rather than per row: a narrow ranking has to know whether
        // an item it never saw would have been in it at all.
        let mut any_tier: std::collections::HashMap<String, Vec<String>> = Default::default();
        if figures.is_some() {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT base_key, name FROM item_facts_stats")?;
            for row in stmt.query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (key, name) = row?;
                if scores(&name) {
                    any_tier.entry(key).or_default().push(name);
                }
            }
        }

        // Which slots each item is scored under, and which items were left
        // out for having no base reading. Counted per slot rather than once,
        // because a reader lands on one slot and needs that slot's number.
        let mut graded: std::collections::HashMap<&str, usize> = Default::default();
        let mut stmt = self.conn.prepare(
            "SELECT MAX(slot), MAX(classes), MAX(ratio), MAX(skill), MAX(flags), base_key
               FROM item_facts
              GROUP BY base_key HAVING MIN(tier) > 0",
        )?;
        for row in stmt.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<f64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })? {
            let (slot, cls, ratio, skill, flags, key) = row?;
            let two_h = skill.starts_with("2H");
            // "Left out" has to mean left out of *this* ranking. A gauntlet
            // known only at +4 and carrying no Stamina was never a candidate
            // for the Stamina list, and counting it as held back would put a
            // number under every slot that overstates what is missing --
            // which is the shape of mistake this file's own denominators
            // have made before.
            if figures.is_some() && !any_tier.contains_key(&key) {
                continue;
            }
            // An augment is not a thing you wear, so it is neither ranked
            // nor counted as something the ranking had to leave out.
            if is_augment(&flags) {
                continue;
            }
            if twinked && no_trade(&flags) {
                continue;
            }
            if !wearable_by(&cls, &picked) {
                continue;
            }
            for s in SLOTS.iter().filter(|s| slot_holds(&slot, s)) {
                // Counted on the same terms the ranking is: a slot must not
                // report holding back options it would never have offered.
                if !hand_admits(s, two_h, ratio.is_some()) {
                    continue;
                }
                if *s == SECONDARY_WEAPON && !dual_wield {
                    continue;
                }
                if two_handed_only && (secondary(s) || ratio.is_some() && !two_h) {
                    continue;
                }
                *graded.entry(s).or_default() += 1;
            }
        }

        let mut out = Vec::new();
        for slot in SLOTS {
            let mut scored: Vec<ScoredItem> = Vec::new();
            for r in &rows {
                if !slot_holds(&r.slot, slot) || !wearable_by(&r.classes, &picked) {
                    continue;
                }
                // Which of the four hands this is, decided by the item and
                // not by its slot string — every one-hander and every shield
                // says the same `Primary Secondary`.
                if !hand_admits(slot, r.skill.starts_with("2H"), r.ratio.is_some()) {
                    continue;
                }
                // A weapon in the off-hand is a thing only some classes can
                // do. For everyone else it is not a worse option than a
                // shield, it is not an option, so the whole slot is absent
                // rather than ranked and ignored.
                if *slot == SECONDARY_WEAPON && !dual_wield {
                    continue;
                }
                if is_augment(&r.flags) {
                    continue;
                }
                if twinked && no_trade(&r.flags) {
                    continue;
                }
                if two_handed_only {
                    // No off-hand exists when the weapon needs both hands,
                    // and no one-handed weapon is swingable. A Primary item
                    // that is not a weapon at all — an instrument, a light —
                    // is left alone: this rule is about weapons.
                    if secondary(slot) {
                        continue;
                    }
                    if r.ratio.is_some() && !r.skill.starts_with("2H") {
                        continue;
                    }
                }
                // A weapon is an item with a ratio. Everything else worn in
                // a slot is armour, which puts a shield on the armour side
                // where it belongs.
                let is_weapon = r.ratio.is_some();
                // A shield is the non-weapon half of a Secondary. Asked of
                // the slot being ranked rather than of the item, because
                // `Secondary Shield` is the ranking's own name for exactly
                // this and a bare `Secondary` covers both halves.
                let is_shield = !is_weapon && secondary(slot);
                let mut parts: Vec<(String, f64, f64)> = Vec::new();
                let mut total = 0.0;
                for (name, value) in by_item.get(&r.key).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let Some(max) = scale.get(name) else { continue };
                    let share = value / max * weight_of(name, is_weapon, is_shield, &picked);
                    total += share;
                    parts.push((name.clone(), *value, share));
                }
                if let (Some(ratio), Some(max)) =
                    (r.ratio, ratio_scale.filter(|_| rank.weighs_ratio()))
                {
                    let share = ratio / max * weight_of("Ratio", true, false, &picked);
                    total += share;
                    parts.push(("Ratio".to_string(), ratio, share));
                }
                // An item with a reading that carries no scoreable figure is
                // not a zero-scoring item, it is an unrankable one: a bag has
                // a tooltip and nothing on it to compare. Leaving them out
                // keeps the denominator honest about what was ranked.
                if parts.is_empty() {
                    continue;
                }
                parts.sort_by(|a, b| b.2.total_cmp(&a.2));
                scored.push(ScoredItem {
                    name: r.name.clone(),
                    score: total,
                    // The client's own word for it. Nothing else on the
                    // tooltip says how many hands an item takes.
                    two_handed: r.skill.starts_with("2H"),
                    weapon: r.ratio.is_some(),
                    ratio: r.ratio.unwrap_or(0.0),
                    parts,
                    classes: r.classes.clone(),
                });
            }
            if scored.is_empty() && graded.get(slot).copied().unwrap_or(0) == 0 {
                continue;
            }
            let count = scored.len();
            // A weapon is ranked by its ratio, and everything else by score.
            //
            // Scoring a weapon the way armour is scored ranked the wrong
            // things and obviously so: `Nargon's Staff` at ratio 0.33 beat
            // `Khyldorn the Blood Drinker` at 0.84 -- the best ratio on file
            // -- because the staff stacks Mana 75 and Intelligence 15, and
            // four weighted stats outrun one figure weighted three times.
            // `Orb of Tishan` at ratio 0.28 came fourth and was then picked
            // as the best one-hander. A caster's stat-stick is not a better
            // weapon than a sword; it is a different thing being measured.
            //
            // hammackj: "the higher the ratio the better 0 -> 1+".
            //
            // Damage over delay is the whole of it, and the one weapon figure
            // with no observer in it. Stats still count and still show, but
            // they break ties rather than decide the order.
            //
            // Weapons come first in a slot holding both, because a slot that
            // takes a weapon is a weapon slot -- and there is no honest way
            // to order a ratio against a lantern's AC.
            //
            // Not in the wildcard, though. `Any Slot` is not a weapon slot --
            // it is every slot at once -- so a weapon has no claim to the top
            // of it and the ordering is by score, like a slot full of armour.
            // And not in a narrow ranking either, for the same reason the
            // ratio is not scored in one: a slot ranked on Stamina that put
            // every weapon above every breastplate would be ordering by the
            // figure it is not measuring.
            let weapon_slot = *slot != ANY_SLOT && rank.weighs_ratio();
            scored.sort_by(|a, b| {
                (weapon_slot && b.weapon)
                    .cmp(&(weapon_slot && a.weapon))
                    .then_with(|| {
                        if weapon_slot {
                            b.ratio.total_cmp(&a.ratio)
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| b.score.total_cmp(&a.score))
                    .then_with(|| a.name.cmp(&b.name))
            });
            scored.truncate(per_slot);
            out.push(SlotRanking {
                slot: (*slot).to_string(),
                top: scored,
                scored: count,
                graded_only: graded.get(slot).copied().unwrap_or(0),
            });
        }
        // Counted here, over distinct items, rather than by adding up the
        // slot figures above. See [`BestInSlot`].
        let tradeable_only = if twinked {
            " AND NOT ((',' || replace(flags, '|', ',') || ',') LIKE '%,No Trade,%')"
        } else {
            ""
        };
        // A narrow ranking counts only what it could have ranked. The
        // whole-score page says "out of the 528 with a base tooltip", which
        // is the population it really looked at; saying that on a Stamina
        // page, where 90 of them carry Stamina or HP, would put a number on
        // the page that no slot below adds up to.
        let carries = match figures {
            None => String::new(),
            Some(f) => format!(
                " AND EXISTS (SELECT 1 FROM item_facts_stats st
                               WHERE st.base_key = item_facts.base_key
                                 AND st.name IN ({}))",
                f.iter()
                    .map(|n| format!("'{}'", n.replace('\'', "''")))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        };
        let scored = self.conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT base_key) FROM item_facts
                  WHERE tier = 0 AND slot <> ''{tradeable_only}{carries}"
            ),
            &[],
            |r| r.get::<_, i64>(0),
        )? as usize;
        let graded_only = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM (SELECT base_key FROM item_facts
                  WHERE slot <> ''{carries} GROUP BY base_key HAVING MIN(tier) > 0)"
            ),
            &[],
            |r| r.get::<_, i64>(0),
        )? as usize;
        Ok(BestInSlot {
            slots: out,
            scored,
            graded_only,
        })
    }
}
