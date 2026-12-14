//! Items that carry a focus effect, grouped by family.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// One item that carries a focus effect.
#[derive(Debug, Clone, Serialize)]
pub struct FocusItem {
    pub item: String,
    /// The client's slot string, or empty where no base reading exists.
    pub slot: String,
    pub classes: String,
    /// Every focus on it: the spell's id where it has a page, its name, and
    /// whatever the tooltip printed after the name. An item can carry more
    /// than one. The id is `None` for a focus no spell on file answers to --
    /// all 42 currently resolve, and a page that assumed that would break
    /// silently the first time one did not.
    pub effects: Vec<(Option<u32>, String, String)>,
    /// Whether this is an exaltation augment rather than a worn item.
    ///
    /// A focus on an augment is not a focus you have — it is one you have if
    /// you socket it, into a host with a free exaltation slot.
    ///
    /// By the name, which is the rule the item page already uses. Not from
    /// `item_augments`: that table is keyed on the item with the *socket* and
    /// its `item` column names the source an exaltation is made from, so
    /// reading it as a list of augments marks every host and no augment —
    /// which is what the first attempt at this did.
    pub augment: bool,
    /// Whether a base reading exists at all. False means the item is known
    /// only from a graded copy, so its slot and classes are unread — which is
    /// not the same as the item having no slot, and the page must not print
    /// it as though it were.
    pub base_reading: bool,
}

/// The family a focus effect belongs to, and its rank within it.
///
/// `Improved Damage III` is the third rank of `Improved Damage`, and
/// `Wind Resonance 14` the fourteenth of `Wind Resonance`. Both forms are the
/// client's; bards get arabic numerals and everyone else roman ones, and
/// nothing here is going to talk it out of that.
///
/// A name with no trailing rank is its own family at rank 0 — `Minion of
/// Hate` and the three `Servant of` foci are whole effects, not the first
/// rung of anything.
pub fn focus_family(spell: &str) -> (String, u32) {
    let (head, tail) = match spell.rsplit_once(' ') {
        Some(p) => p,
        None => return (spell.to_string(), 0),
    };
    if let Ok(n) = tail.parse::<u32>() {
        return (head.to_string(), n);
    }
    let roman = match tail {
        "I" => 1,
        "II" => 2,
        "III" => 3,
        "IV" => 4,
        "V" => 5,
        "VI" => 6,
        "VII" => 7,
        "VIII" => 8,
        "IX" => 9,
        "X" => 10,
        _ => return (spell.to_string(), 0),
    };
    (head.to_string(), roman)
}

impl Store {
    /// Every item carrying a focus effect, narrowed by slot and class.
    ///
    /// Folded to the base item rather than to each reading. `Bloodmoon +3`
    /// and `Bloodmoon (Exaltation)` are one item photographed twice, and a
    /// list that showed both would say the site holds two focus items where
    /// it holds one — and the graded row would carry no slot, because a
    /// grade reading does not restate one.
    ///
    /// An empty `slot` or `classes` is no filter. `ANY_SLOT` means any item
    /// with a slot at all, the same rule best-in-slot uses.
    pub fn focus_items(
        &self,
        slot: &str,
        classes: &[String],
        family: &str,
    ) -> Result<Vec<FocusItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.base_key,
                    MIN(e.item),
                    COALESCE((SELECT MAX(f.slot) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0), ''),
                    COALESCE((SELECT MAX(f.classes) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0), ''),
                    EXISTS (SELECT 1 FROM item_facts f
                             WHERE f.base_key = e.base_key AND f.tier = 0)
               FROM item_effects e
              WHERE e.kind = 'focus'
              GROUP BY e.base_key
              ORDER BY MIN(e.item), e.base_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut out = Vec::new();
        for (base, item, slot_str, class_str, base_reading) in rows {
            // The slot filter cannot speak for an item whose slot nobody has
            // read. Asking for Wrist and being handed an item that might be a
            // Wrist item is worse than not being handed it, so an unread slot
            // is excluded whenever a slot is named -- and the page says how
            // many that was.
            if !slot.is_empty() && !slot_holds(&slot_str, slot) {
                continue;
            }
            if !wearable_by(&class_str, classes) {
                continue;
            }
            let mut effects: Vec<(Option<u32>, String, String)> = self
                .conn
                .prepare(
                    "SELECT (SELECT MIN(s.id) FROM spells s
                              WHERE s.name_key = e.spell_key),
                            MIN(e.spell), MIN(e.detail)
                       FROM item_effects e
                      WHERE e.base_key = $1 AND e.kind = 'focus'
                      GROUP BY e.spell_key",
                )?
                .query_map(&params![base], |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?.map(|v| v.max(0) as u32),
                        r.get(1)?,
                        r.get(2)?,
                    ))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            if !family.is_empty() {
                effects.retain(|(_, s, _)| focus_family(s).0.eq_ignore_ascii_case(family));
                if effects.is_empty() {
                    continue;
                }
            }
            // Best rank first, so an item carrying two ranks of the same
            // family leads with the one worth having.
            effects.sort_by(|a, b| {
                let (fa, ra) = focus_family(&a.1);
                let (fb, rb) = focus_family(&b.1);
                fa.cmp(&fb).then(rb.cmp(&ra))
            });
            out.push(FocusItem {
                augment: item.ends_with("(Exaltation)"),
                item,
                slot: slot_str,
                classes: class_str,
                effects,
                base_reading,
            });
        }
        Ok(out)
    }

    /// Every focus family on file, for the filter. Sorted, deduplicated.
    pub fn focus_families(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT spell FROM item_effects WHERE kind = 'focus'")?;
        let mut v: Vec<String> = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?
            .iter()
            .map(|s| focus_family(s).0)
            .collect();
        v.sort();
        v.dedup();
        Ok(v)
    }
}
