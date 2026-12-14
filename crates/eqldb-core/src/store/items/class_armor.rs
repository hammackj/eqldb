//! Class armour sets.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// One piece of a class's armour set, or the absence of one.
///
/// `item` is empty when nobody has photographed that slot. That is the point
/// of the type: the page draws the slot either way, so a gap is visible as a
/// gap rather than as a set that happens to be shorter.
#[derive(Debug, Clone, Default)]
pub struct ClassArmorPiece {
    pub slot: String,
    pub item: String,
    pub item_key: String,
    /// Where it drops, so the page answers "and where do I get it".
    pub places: Vec<String>,
    /// True when every reading on file is of an upgraded copy. The piece is
    /// real and its slot is known; what nobody has is a reading of the plain
    /// one, whose numbers are not a `+3`'s.
    pub graded_only: bool,
    /// The numbers, as read. Named by the tooltip's own spelling: `Strength`,
    /// `SV Fire`, `AC`.
    ///
    /// Taken at the lowest tier on file, which is the tier `item` names. A
    /// piece known only from a `+3` carries the `+3`'s numbers, and the page
    /// says so rather than presenting them as the plain item's.
    pub stats: Vec<(String, i64)>,
}

/// A class's armour set, and how much of it is known.
#[derive(Debug, Clone, Default)]
pub struct ClassArmorSet {
    /// Every class that wears this set, in the stated order.
    ///
    /// A list rather than a string because a set can be shared: Midnight Clad
    /// is worn by eight classes and Lustrous Russet by nine, and they are one
    /// set each. Sixteen of the eighteen hold exactly one.
    pub classes: Vec<String>,
    pub set: String,
    pub expansion: String,
    /// One entry per stated slot, in the stated order, gaps included.
    pub pieces: Vec<ClassArmorPiece>,
    /// How many slots have an item. The numerator.
    pub held: usize,
}

impl super::Store {
    /// The armour sets, one per class, with a piece or a gap in every slot.
    ///
    /// The set-to-class mapping and the slot list are stated; the pieces are
    /// found from the tooltip readings, which name the slot the item goes in.
    /// So the page is as complete as the photography, and says which parts it
    /// is missing rather than quietly listing fewer slots.
    ///
    /// Grades are folded. `Ethereal Mist Bracers +2` is the same piece as
    /// `Ethereal Mist Bracers`, and `base_key` already folds them, so the
    /// lowest name in a base group is the one shown.
    pub fn class_armor(&self, only: Option<&str>) -> anyhow::Result<Vec<ClassArmorSet>> {
        let slots: Vec<String> = self
            .conn
            .prepare("SELECT slot FROM class_armor_slots GROUP BY slot ORDER BY MIN(seq), slot")?
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        if slots.is_empty() {
            return Ok(Vec::new());
        }

        // Grouped on the set rather than the class, which is what makes a
        // shared set one section instead of nine. For the sixteen sets one
        // class wears it is the same grouping it always was.
        //
        // One row per class, gathered into sets here.
        //
        // It was `group_concat(class)` over a sorted subquery, which is
        // SQLite's spelling and also a fragile way to hold an order: the
        // grouping was relied on to preserve the inner ORDER BY, which no
        // database promises. Reading the rows in order and gathering them
        // keeps the order because the loop does, and drops the split on the
        // far side. 33 rows.
        let mut heads = self.conn.prepare(
            "SELECT set_name, expansion, class FROM class_armor
              ORDER BY sort_order, class",
        )?;
        let rows = heads
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        let mut order: Vec<String> = Vec::new();
        let mut gathered: std::collections::HashMap<String, (String, Vec<String>)> =
            Default::default();
        for (set, expansion, class) in rows {
            let e = gathered.entry(set.clone()).or_insert_with(|| {
                order.push(set.clone());
                (expansion.clone(), Vec::new())
            });
            // MIN(expansion), as it was.
            if expansion < e.0 {
                e.0 = expansion;
            }
            if !class.is_empty() {
                e.1.push(class);
            }
        }
        let sets: Vec<(String, String, Vec<String>)> = order
            .into_iter()
            .map(|s| {
                let (e, c) = gathered.remove(&s).unwrap();
                (s, e, c)
            })
            .collect();

        let mut out = Vec::new();
        for (set, expansion, classes) in sets {
            // A shared set is offered to every class that wears it, so a
            // Rogue asking for their armour gets both of theirs.
            if let Some(want) = only {
                if !classes.iter().any(|c| c.eq_ignore_ascii_case(want)) {
                    continue;
                }
            }
            let mut pieces = Vec::new();
            let mut held = 0usize;
            for slot in &slots {
                // The set's name is the prefix its pieces share, so the
                // trailing space matters: `Blighted ` must not also match a
                // hypothetical `Blightedge`.
                let like = format!("{set} %");
                // Graded copies are NOT excluded here, and that is the
                // correction rather than an oversight.
                //
                // Filtering them out made the page say "nobody has
                // photographed this slot" about slots somebody had
                // photographed: the Druid set has `Vermiculated Armplates +1`
                // and `Vermiculated Boots +3` on file and no plain copy of
                // either, so two of its seven slots read as gaps. Claiming an
                // absence on the strength of a filter is the failure this
                // page exists to avoid.
                //
                // `base_key` already folds the grade, so grouping by it puts
                // every copy of a piece together, and MIN picks the plain
                // spelling where there is one -- `Ethereal Mist Bracers`
                // sorts before both `+1` and `(Exaltation)`.
                let mut q = self.conn.prepare(
                    "SELECT MIN(item), MIN(base_key) FROM item_facts
                      WHERE slot = $1 AND item LIKE $2
                      GROUP BY base_key ORDER BY MIN(item), base_key LIMIT 1",
                )?;
                let found: Option<(String, String)> = q
                    .query_map(&params![slot, like], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .next()
                    .transpose()?;
                let (mut item, item_key) = found.unwrap_or_default();
                if !item.is_empty() {
                    held += 1;
                }
                // Known only from an upgraded copy. The piece is real and its
                // slot is read; what is missing is a reading of the plain
                // one, and the numbers on a +3 are not the item's own.
                let graded_only = item
                    .rsplit_once(" +")
                    .map(|(_, n)| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty())
                    .unwrap_or(false);
                if graded_only {
                    if let Some((base, _)) = item.rsplit_once(" +") {
                        item = base.to_string();
                    }
                }
                let places = if item_key.is_empty() {
                    Vec::new()
                } else {
                    self.conn
                        .prepare(
                            "SELECT MIN(zone) FROM drop_places WHERE base_key = $1
                              GROUP BY zone_key
                              ORDER BY SUM(quantity) DESC, MIN(zone) ASC, zone_key LIMIT 3",
                        )?
                        .query_map(&params![item_key], |r| r.get::<_, String>(0))?
                        .collect::<db::Result<Vec<_>>>()?
                };
                // The numbers belong to a tier, and the tier shown has to be
                // the tier read. Taking MIN(tier) rather than tier 0 keeps a
                // graded-only piece's stats attached to the copy its name
                // came from, instead of silently returning nothing.
                let stats = if item_key.is_empty() {
                    Vec::new()
                } else {
                    self.conn
                        .prepare(
                            "SELECT name, value FROM item_facts_stats
                              WHERE base_key = $1
                                AND tier = (SELECT MIN(tier) FROM item_facts_stats
                                             WHERE base_key = $1)
                              ORDER BY name",
                        )?
                        .query_map(&params![item_key], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                        })?
                        .collect::<db::Result<Vec<_>>>()?
                };
                pieces.push(ClassArmorPiece {
                    slot: slot.clone(),
                    item,
                    item_key,
                    places,
                    graded_only,
                    stats,
                });
            }
            out.push(ClassArmorSet {
                classes,
                set,
                expansion,
                pieces,
                held,
            });
        }
        Ok(out)
    }
}
