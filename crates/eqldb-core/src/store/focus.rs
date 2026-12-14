//! Focus effects as objects in their own right.
//!
//! # Why this is not the `/focus` page, and not a spell page either
//!
//! [`Store::focus_items`](super::Store::focus_items) answers "which items
//! carry a focus I can use", filtered by slot and class. It is a shopping
//! list, and it is item-shaped: one row per item, the effects folded inside
//! it. That leaves the effect itself with nowhere to live. "What does
//! Affliction Efficiency actually do, and what carries it" had no address.
//!
//! A focus effect is stored as a spell -- all 48 on file resolve to a row in
//! `spells` -- so `/spell/<id>` very nearly answers. It does not, and the gap
//! is not cosmetic. A spell page is built for something you cast, so it leads
//! with `no class can cast it`, `Mana: none` and `Cast time: --` for an
//! object that is never cast by anybody. Those lines are all true and all
//! useless, and three of them are actively misleading: the reader is being
//! told about the wrong verb.
//!
//! So the effect gets its own address and its own shape. What it modifies,
//! where it stops, which ranks exist, and what carries each -- the questions
//! somebody actually arrives with.
//!
//! # The family is the unit, the rank is the detail
//!
//! `Affliction Efficiency I` and `Affliction Efficiency II` are one decision
//! with two answers, not two unrelated effects. [`focus_family`] already
//! splits a name into its family and rank for the item finder's filter, and
//! the same split groups the catalogue here: a reader shopping for affliction
//! efficiency wants both ranks in front of them, and wants to know which one
//! is the best on file before they start hunting the item that carries it.
//!
//! An unranked effect (`Minion of Hate`, `Tashania`) is a family of one, and
//! is listed exactly the same way rather than being swept into an "other"
//! bucket. A bucket named for what it is not is a bucket nobody looks in.

use anyhow::Result;

use super::db::{self, Optional as _, Val};
use super::{Ranking, ScoredItem, Store, ANY_SLOT};
use crate::db_params as params;
use serde::Serialize;

/// One rank of a focus family.
#[derive(Debug, Clone, Serialize)]
pub struct FocusRank {
    /// The full effect name, ranks and all: `Affliction Efficiency II`.
    pub name: String,
    /// Its address. `crate::slug::slug` of the name.
    pub slug: String,
    /// 1, 2, 3... or 0 for an effect with no rank in its name.
    pub rank: u32,
    /// The spell it resolves to, where one does. `None` is carried rather
    /// than assumed away: every one on file resolves today, and a page built
    /// on that assumption would break silently the first time one did not.
    pub spell_id: Option<u32>,
    /// How many distinct items carry this exact rank.
    pub items: i64,
}

/// A focus family and every rank of it on file.
#[derive(Debug, Clone, Serialize)]
pub struct FocusFamily {
    /// `Affliction Efficiency`, with no rank on the end.
    pub family: String,
    /// Ranks ascending, so the best is last and the page can say so.
    pub ranks: Vec<FocusRank>,
    /// Distinct items carrying *any* rank. Not the sum of the ranks': one
    /// item can carry two ranks of the same family, and adding them would
    /// count it twice and overstate how much is out there.
    pub items: i64,
}

/// An item that carries a focus effect, seen from the effect's side.
#[derive(Debug, Clone, Serialize)]
pub struct FocusCarrier {
    pub item: String,
    /// Its page. Empty where the item has no base reading to link to.
    pub slug: String,
    /// The client's slot string, empty where nobody has read a base tooltip.
    pub slot: String,
    pub classes: String,
    /// Armour class, where a reading states one. `None` is "not read", which
    /// is not the same as zero -- an earring with no AC and an earring nobody
    /// has photographed are different facts.
    pub ac: Option<i64>,
    /// Whatever the tooltip printed after the effect name. Verbatim.
    pub detail: String,
    /// An `(Exaltation)` augment rather than a worn item: a focus you have
    /// only once it is socketed into something with a free slot.
    pub augment: bool,
}

/// One focus effect, everything about it.
#[derive(Debug, Clone, Serialize)]
pub struct FocusEffectPage {
    pub name: String,
    pub slug: String,
    pub family: String,
    pub rank: u32,
    pub spell_id: Option<u32>,
    /// Every rank of this family, this one included, ascending. What makes
    /// the page answer "is there a better one" without a second search.
    pub siblings: Vec<FocusRank>,
    /// What carries it, best-described first: items with a base reading
    /// ahead of items without, then by name.
    pub carriers: Vec<FocusCarrier>,
}

impl Store {
    /// Every rank on file, bucketed by family. One query.
    ///
    /// Shared by the catalogue and the effect page, which both need the whole
    /// set: the family is derived in Rust by [`focus_family`] and not stored,
    /// so "the other ranks of this family" cannot be asked of SQL directly.
    /// Reading all 48 once beats twenty grouped queries, and beats a stored
    /// family column that can disagree with the name it was derived from.
    fn focus_ranks_by_family(&self) -> Result<std::collections::BTreeMap<String, Vec<FocusRank>>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(e.spell),
                    COUNT(DISTINCT e.base_key),
                    (SELECT MIN(s.id) FROM spells s WHERE s.name_key = e.spell_key)
               FROM item_effects e
              WHERE e.kind = 'focus'
              GROUP BY e.spell_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut families: std::collections::BTreeMap<String, Vec<FocusRank>> = Default::default();
        for (name, items, spell_id) in rows {
            let (family, rank) = super::focus_family(&name);
            families.entry(family).or_default().push(FocusRank {
                slug: crate::slug::slug(&name),
                name,
                rank,
                spell_id: spell_id.map(|v| v.max(0) as u32),
                items,
            });
        }
        for ranks in families.values_mut() {
            ranks.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.name.cmp(&b.name)));
        }
        Ok(families)
    }

    /// Every focus effect on file, grouped by family.
    ///
    /// Families alphabetical; ranks ascending within each. The sort is done
    /// here rather than in the view because it is a property of the data --
    /// `II` after `I` is not what a string sort gives you, and a view that
    /// re-derived the rank in order to sort would be a second copy of
    /// [`focus_family`]'s rule.
    pub fn focus_catalog(&self) -> Result<Vec<FocusFamily>> {
        let families = self.focus_ranks_by_family()?;
        let mut out = Vec::with_capacity(families.len());
        for (family, ranks) in families {
            // Distinct items across the whole family, asked of the database
            // rather than summed from the ranks: one item carrying two ranks
            // of the same family is one item, and adding them would overstate
            // how much is out there.
            let items = self.family_item_count(&ranks)?;
            out.push(FocusFamily {
                family,
                ranks,
                items,
            });
        }
        out.sort_by(|a, b| a.family.cmp(&b.family));
        Ok(out)
    }

    /// Distinct items carrying any of these ranks.
    fn family_item_count(&self, ranks: &[FocusRank]) -> Result<i64> {
        if ranks.is_empty() {
            return Ok(0);
        }
        let names: Vec<Val> = ranks.iter().map(|r| Val::from(r.name.clone())).collect();
        let marks = (1..=names.len())
            .map(|i| format!("${i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let n = self.conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT base_key) FROM item_effects
                  WHERE kind = 'focus' AND spell IN ({marks})"
            ),
            &names,
            |r| r.get(0),
        )?;
        Ok(n)
    }

    /// One focus effect by its slug, or `None` where nothing answers to it.
    pub fn focus_effect(&self, slug: &str) -> Result<Option<FocusEffectPage>> {
        // The slug does not reverse -- see `crate::slug` -- so the name is
        // found by slugging the candidates rather than by unslugging this.
        // 48 rows, once per request, against an index: the alternative is a
        // stored slug column that can disagree with the name it came from.
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT spell FROM item_effects WHERE kind = 'focus'")?;
        let names = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        let Some(name) = names.into_iter().find(|n| crate::slug::slug(n) == slug) else {
            return Ok(None);
        };

        let (family, rank) = super::focus_family(&name);
        let siblings: Vec<FocusRank> = self
            .focus_ranks_by_family()?
            .remove(&family)
            .unwrap_or_default();
        let spell_id = siblings
            .iter()
            .find(|r| r.name == name)
            .and_then(|r| r.spell_id);

        Ok(Some(FocusEffectPage {
            slug: crate::slug::slug(&name),
            carriers: self.focus_carriers(&name)?,
            name,
            family,
            rank,
            spell_id,
            siblings,
        }))
    }

    /// What carries one exact effect.
    fn focus_carriers(&self, spell: &str) -> Result<Vec<FocusCarrier>> {
        // On grade, and why the three columns are not fetched the same way.
        //
        // A reading is of one *copy*. `Diamondine Earring +5` and the plain
        // one are the same item -- `base_key` folds them, which is why they
        // are one row here -- but they are not the same tooltip.
        //
        // Slot and classes belong to the item: a +5 earring is worn in the
        // same slot by the same classes, so any reading may state them, and
        // requiring `tier = 0` printed "not read" for an item whose slot is
        // on file. AC does *not* belong to the item -- that is most of what
        // a grade buys -- so only a base reading may state it, and an item
        // known solely at a grade shows no AC rather than a graded one
        // labelled as the item's.
        let mut stmt = self.conn.prepare(
            "SELECT e.base_key,
                    MIN(e.item),
                    MIN(e.detail),
                    COALESCE((SELECT MAX(f.slot) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0
                                 AND f.slot <> ''),
                             (SELECT MAX(f.slot) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.slot <> ''),
                             ''),
                    COALESCE((SELECT MAX(f.classes) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0
                                 AND f.classes <> ''),
                             (SELECT MAX(f.classes) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.classes <> ''),
                             ''),
                    (SELECT MAX(t.value) FROM item_facts_stats t
                      WHERE t.base_key = e.base_key AND t.tier = 0
                        AND LOWER(t.name) = 'ac')
               FROM item_effects e
              WHERE e.kind = 'focus' AND e.spell = $1
              GROUP BY e.base_key
              ORDER BY MIN(e.item), e.base_key",
        )?;
        let mut out: Vec<FocusCarrier> = stmt
            .query_map(&params![spell.to_string()], |r| {
                let item: String = r.get(1)?;
                Ok(FocusCarrier {
                    slug: crate::slug::slug(&r.get::<_, String>(0)?),
                    // Before the grade is stripped: `(Exaltation)` is a
                    // different item and not a grade of one, so it survives.
                    augment: item.ends_with("(Exaltation)"),
                    // The base name. The row is the *item*, folded across
                    // every grade of it -- printing the one grade that
                    // happens to have been photographed would say you need
                    // a +5 to get the focus, which is not what the data
                    // says and not what the game does.
                    item: super::split_variant(&item).0,
                    detail: r.get(2)?,
                    slot: r.get(3)?,
                    classes: r.get(4)?,
                    ac: r.get::<_, Option<i64>>(5)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // An item nobody has read a base tooltip for cannot say its slot or
        // its classes, and a table sorted by name alone scatters those rows
        // through the useful ones. They go last, still listed: "we know this
        // carries it and nothing else" is a fact worth printing.
        out.sort_by(|a, b| {
            let described = |c: &FocusCarrier| !c.slot.is_empty() || !c.classes.is_empty();
            described(b)
                .cmp(&described(a))
                .then_with(|| a.item.cmp(&b.item))
        });
        Ok(out)
    }
}

/// What a focus effect's SPA slots say it does, in words.
///
/// # Why this is derived and not read off the description
///
/// The description is prose written for the client's tooltip, and it is the
/// best statement of the *size* of the effect -- "by up to 23%" is in the
/// text and nowhere in the slots, where the same effect reads `base 1,
/// calc 100`. So the prose is rendered as-is and this does not try to
/// reproduce it.
///
/// What the prose states badly is the *shape*: which spells it applies to,
/// where it stops, and how short a spell can be before it is ignored. Those
/// are exact integers in the slots, and a reader comparing two ranks wants
/// them side by side rather than buried in two paragraphs.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FocusMechanics {
    /// What it modifies: `mana cost`, `damage`, `cast time`. `None` where no
    /// slot names one -- which is every focus whose modifier SPA this does
    /// not know, and the page then says nothing rather than guessing.
    pub modifies: Option<&'static str>,
    /// The highest spell level it applies to at full strength. Above it the
    /// bonus decays; the description says at what rate.
    pub level_cap: Option<i64>,
    /// `Some(true)` beneficial, `Some(false)` detrimental, `None` unstated.
    pub beneficial: Option<bool>,
    /// How long a spell must last before this applies, in seconds.
    pub min_duration_secs: Option<i64>,
}

/// The modifier slots, and the plain word for each.
///
/// Only the ones a focus effect on file actually uses. An unknown SPA is left
/// unnamed rather than printed as a number: `effect 133` in a sentence meant
/// to say what an item does for you is worse than an absent sentence.
fn modifier_word(spa: i64) -> Option<&'static str> {
    Some(match spa {
        124 => "damage",
        125 => "healing",
        126 => "resist rate",
        127 => "cast time",
        128 => "duration",
        129 => "range",
        130 => "hate generated",
        131 => "reagent use",
        132 => "mana cost",
        133 => "stun duration",
        _ => return None,
    })
}

/// Read a focus effect's shape out of its slots.
pub fn focus_mechanics(effects: &[crate::spells::Effect]) -> FocusMechanics {
    let mut m = FocusMechanics::default();
    for e in effects {
        match e.spa {
            // The modifier itself. First one wins: a focus with two would be
            // a focus that does two things, and naming only the first is
            // better than joining them into a sentence nobody checked.
            spa if m.modifies.is_none() && modifier_word(spa).is_some() => {
                m.modifies = modifier_word(spa);
            }
            134 => m.level_cap = Some(e.base),
            // 0 and 1 are the whole vocabulary here. Anything else is a slot
            // this does not understand, and silence is the honest answer.
            138 => {
                m.beneficial = match e.base {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                }
            }
            140 if e.base > 0 => {
                m.min_duration_secs = Some(e.base * crate::spells::TICK_SECONDS as i64)
            }
            _ => {}
        }
    }
    m
}

/// The augment that carries a focus, and therefore where the focus can go.
#[derive(Debug, Clone, Serialize)]
pub struct FocusAug {
    pub item: String,
    pub slug: String,
    /// The slot the augment is worn in -- which is the slot its host must be
    /// worn in. All 43 focus-carrying augments on file state one.
    pub slot: String,
    /// The classes the augment itself allows. A host the character can wear
    /// is no use if the augment refuses them.
    pub classes: String,
}

/// Where to put a focus effect: the augment, and the best hosts for it.
#[derive(Debug, Clone, Serialize)]
pub struct FocusHosts {
    pub effect: String,
    pub aug: FocusAug,
    /// Whether the classes asked about may use the augment at all. False
    /// still returns the hosts -- the reader asked a question and the honest
    /// answer names the obstacle rather than an empty list.
    pub usable: bool,
    /// Hosts, best first, already filtered to what the character can wear.
    pub hosts: Vec<ScoredItem>,
    /// How many items in that slot were ranked, which is the denominator the
    /// page prints.
    pub considered: usize,
}

impl Store {
    /// The best items to socket a focus effect into.
    ///
    /// # The question this answers
    ///
    /// "Burning Affliction III is a must-have for this build -- what is the
    /// best belt that can take it." Which is three questions the data answers
    /// separately and nothing joined up before:
    ///
    ///   1. What carries the effect? An `(Exaltation)` augment, for 34 of the
    ///      46 focus effects on file.
    ///   2. Where can that augment go? Into a host worn in the augment's own
    ///      slot -- the augment states `Waist`, so the host must be a belt --
    ///      and only for the classes the augment itself allows.
    ///   3. Which of those belts is best? The ordinary gear score, so the
    ///      answer agrees with `/best-in-slot` rather than being a second
    ///      opinion computed elsewhere.
    ///
    /// The third is why this calls [`Store::best_in_slot`] rather than
    /// ranking its own rows. One scoring rule, one set of weights, one answer.
    ///
    /// # The socket
    ///
    /// A host needs a Focus socket, which arrives at **rank 1** -- not rank 4,
    /// which is where the set completes with Proc. Every graded reading on
    /// file declares one bar a single exception. That is not a filter here,
    /// because the ranking is of *base* readings and the socket is a property
    /// of the graded copy: what the page owes the reader is the sentence "you
    /// will need it at +1 or better", not a silently shorter list.
    ///
    /// `None` where nothing carries the effect on an augment -- the twelve
    /// that are built into items and cannot be moved.
    pub fn focus_hosts(
        &self,
        spell: &str,
        classes: &[String],
        limit: usize,
    ) -> Result<Option<FocusHosts>> {
        // No aggregate here, and that is the whole point. The first version
        // selected `MIN(e.item)` and friends, which returns *one row of
        // NULLs* when nothing matches rather than no rows at all -- so
        // `.optional()` never fired and an effect no augment carries came
        // back as `column 0 is NULL` instead of `None`.
        //
        // `LIMIT 1` with an order: an effect could in principle be on two
        // augments, and the first by name is at least the same one every
        // time.
        let aug = self
            .conn
            .query_row(
                "SELECT e.item, e.base_key, f.slot, f.classes
               FROM item_effects e
               JOIN item_facts f ON f.base_key = e.base_key AND f.tier = 0
              WHERE e.kind = 'focus' AND e.spell = $1
                AND (',' || replace(f.flags, '|', ',') || ',') LIKE '%,Augmentation,%'
                AND f.slot <> ''
              ORDER BY e.item
              LIMIT 1",
                &params![spell.to_string()],
                |r| {
                    Ok(FocusAug {
                        item: r.get(0)?,
                        slug: crate::slug::slug(&r.get::<_, String>(1)?),
                        slot: r.get(2)?,
                        classes: r.get(3)?,
                    })
                },
            )
            .optional()?;
        let Some(aug) = aug else { return Ok(None) };

        // The character must satisfy the augment as well as the host. A belt
        // they can wear carrying an augment that refuses them is not an answer
        // to the question.
        let usable = super::items::wearable_by(&aug.classes, classes);

        // Ranked by the ordinary score, so this cannot disagree with
        // `/best-in-slot` about which belt is better.
        let board = self.best_in_slot(classes, usize::MAX, false, Ranking::Everything)?;
        let mut hosts = Vec::new();
        let mut considered = 0;
        for r in &board.slots {
            // `Any Slot` is a wildcard ranking holding everything wearable,
            // and `slot_holds` answers true for it by design -- so matching
            // the augment's slot against it put a helm in the list of belts.
            // The augment states a real slot; only real slots can answer.
            if r.slot == ANY_SLOT {
                continue;
            }
            if !super::items::slot_holds(&aug.slot, &r.slot) {
                continue;
            }
            considered += r.scored;
            hosts.extend(r.top.iter().cloned());
        }
        // A slot can be reached twice -- a `Primary` augment matches both the
        // one-handed and two-handed rankings -- so an item is kept once, at
        // its best showing.
        hosts.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.name.cmp(&b.name))
        });
        hosts.dedup_by(|a, b| a.name == b.name);
        hosts.truncate(limit);

        Ok(Some(FocusHosts {
            effect: spell.to_string(),
            aug,
            usable,
            hosts,
            considered,
        }))
    }
}
