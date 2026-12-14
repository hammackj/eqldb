//! Item tags an editor marks.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// The tags a person can put on an item.
///
/// EverQuest Live prints these and Legends prints none of them. Tradeskill
/// is still in the item's data (see [`server_flag`]); the rest are
/// judgements somebody makes rather than facts anything can be read to find. They are independent: `Bone Chips` are cash loot *and* a tradeskill
/// component, and plenty of things are one without the other.
pub const ITEM_TAGS: &[(&str, &str)] = &[
    ("cash-loot", "Cash loot"),
    ("tradeskill", "Tradeskill"),
    ("faction", "Faction"),
];

/// The item flag that answers a tag without anybody marking it.
///
/// Legends prints no Tradeskill line, but its server sends the byte live
/// EverQuest prints as one, and the capture importer files it as a
/// `Tradeskill` flag. That is the server's own word, so it tags the item; an
/// editor's mark still adds to it.
fn server_flag(kind: &str) -> Option<&'static str> {
    match kind {
        "tradeskill" => Some("Tradeskill"),
        _ => None,
    }
}

/// An item and what has been said, or might be said, about it.
#[derive(Debug, Clone, Serialize)]
pub struct ItemTagRow {
    pub item: String,
    pub base_key: String,
    pub cash_loot: bool,
    pub tradeskill: bool,
    pub faction: bool,
    /// Read, and what was read has no slot and no effect. A suggestion that
    /// it is cash loot — not a verdict.
    pub looks_like_cash: bool,
    /// It has been seen going into a combine, or a stated recipe names it.
    /// Evidence rather than a guess, which is why it is worth showing apart.
    pub used_in_a_combine: bool,
    /// Somebody has handed it to an NPC and their faction moved.
    ///
    /// The strongest of the three suggestions: not a guess about what an
    /// item looks like, nor a recipe somebody wrote down, but a hand-in that
    /// was watched happening and the standing that changed because of it.
    pub handed_in_for_faction: bool,
    /// Nothing has been read off it at all, so the cash-loot guess cannot be
    /// made. Kept apart on purpose.
    pub unread: bool,
    /// How many times it has been looted, over everything.
    pub looted: u64,
}

impl Store {
    /// Every item carrying one of the tags, by base key.
    ///
    /// Stated the way a raid or a recipe is: somebody decides, and the
    /// decision lives in `published` where a refresh cannot erase it.
    pub fn item_tag_keys(&self, kind: &str) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM published WHERE kind = $1")?;
        let mut v = stmt
            .query_map(&params![kind], |r| r.get::<_, String>(0))?
            .collect::<db::Result<std::collections::HashSet<_>>>()?;
        if let Some(flag) = server_flag(kind) {
            let mut stmt = self.conn.prepare(
                "SELECT DISTINCT base_key FROM item_facts
                  WHERE ('|' || flags || '|') LIKE $1",
            )?;
            for k in stmt.query_map(&params![format!("%|{flag}|%")], |r| r.get::<_, String>(0))? {
                v.insert(k?);
            }
        }
        Ok(v)
    }

    pub fn cash_loot_keys(&self) -> Result<std::collections::HashSet<String>> {
        self.item_tag_keys("cash-loot")
    }

    pub fn has_item_tag(&self, item: &str, kind: &str) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM published WHERE kind = $1 AND key = $2",
            &params![kind, base_key(item)],
            |r| r.get(0),
        )?;
        if n > 0 {
            return Ok(true);
        }
        let Some(flag) = server_flag(kind) else {
            return Ok(false);
        };
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM item_facts
              WHERE base_key = $1 AND ('|' || flags || '|') LIKE $2",
            &params![base_key(item), format!("%|{flag}|%")],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Put a tag on an item, or take it off.
    ///
    /// `kind` comes from [`ITEM_TAGS`] and is refused otherwise, so a typo
    /// cannot write a mark nothing ever reads.
    pub fn mark_item_tag(&self, item: &str, kind: &str, yes: bool) -> Result<bool> {
        if !ITEM_TAGS.iter().any(|(k, _)| *k == kind) {
            anyhow::bail!("{kind:?} is not an item tag");
        }
        let k = base_key(item);
        let n = if yes {
            self.conn.execute(
                "INSERT INTO published (kind, key, marked) VALUES ($1, $2, $3)
                 ON CONFLICT (kind, key) DO NOTHING",
                &params![
                    kind,
                    k,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                ],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM published WHERE kind = $1 AND key = $2",
                &params![kind, k],
            )?
        };
        Ok(n > 0)
    }

    /// What is tagged, and what the evidence suggests might be.
    ///
    /// Two suggestions of different strength, kept apart because they are:
    ///
    ///   * **cash loot** is a guess — somebody has read it and what they read
    ///     has no slot and no effect. A gem could carry an effect, and plenty
    ///     of slotless things are not cash loot.
    ///   * **tradeskill** is evidence — a stated recipe names it, or it has
    ///     been watched going into a combine. 23 items, which is thin, and
    ///     thin evidence is still not a guess.
    ///   * **faction** is the strongest: 60 items have been handed to an NPC
    ///     and moved a standing, which was watched rather than inferred.
    ///
    /// Items nobody has read at all are left out of the cash-loot guess
    /// entirely. "No slot" from an unread item means nobody has looked, and
    /// treating that as evidence is how gear ends up hidden.
    pub fn item_tag_candidates(&self) -> Result<Vec<ItemTagRow>> {
        let cash = self.item_tag_keys("cash-loot")?;
        let trade = self.item_tag_keys("tradeskill")?;
        let faction = self.item_tag_keys("faction")?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {name} AS item, k, MAX(looted),
                    EXISTS (SELECT 1 FROM item_facts f
                             WHERE f.base_key = k AND f.tier = 0),
                    EXISTS (SELECT 1 FROM item_facts f
                             WHERE f.base_key = k AND f.tier = 0 AND f.slot <> ''),
                    EXISTS (SELECT 1 FROM item_effects e WHERE e.base_key = k),
                    EXISTS (SELECT 1 FROM recipe_components c WHERE c.item_key = k)
                 OR EXISTS (SELECT 1 FROM observed_components o WHERE o.base_key = k),
                    EXISTS (SELECT 1 FROM turnins t
                             WHERE t.base_key = k AND t.faction <> '')
               FROM (SELECT base_key AS k, CAST(SUM(looted) AS BIGINT) AS looted FROM drops
                      GROUP BY base_key
                     UNION
                     -- Not only what drops. An item handed in for faction may
                     -- be bought, given by a quest, or made -- 60 items have
                     -- been handed in and 31 of them drop, so starting from
                     -- `drops` alone hid half of the firmest evidence there
                     -- is. Same for a component nobody loots.
                     SELECT base_key, 0 FROM turnins WHERE faction <> ''
                     UNION SELECT base_key, 0 FROM observed_components
                     UNION SELECT item_key, 0 FROM recipe_components)
              GROUP BY k ORDER BY MAX(looted) DESC, k",
            name = crate::store::keys::ITEM_NAME,
        ))?;
        let rows = stmt
            .query_map(&[], |r| {
                let key: String = r.get(1)?;
                let read = r.get::<_, i64>(3)? != 0;
                let has_slot = r.get::<_, i64>(4)? != 0;
                let has_effect = r.get::<_, i64>(5)? != 0;
                Ok(ItemTagRow {
                    item: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    cash_loot: cash.contains(&key),
                    tradeskill: trade.contains(&key),
                    faction: faction.contains(&key),
                    looks_like_cash: read && !has_slot && !has_effect,
                    used_in_a_combine: r.get::<_, i64>(6)? != 0,
                    handed_in_for_faction: r.get::<_, i64>(7)? != 0,
                    unread: !read,
                    looted: r.get::<_, i64>(2)?.max(0) as u64,
                    base_key: key,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // Anything already tagged, and anything the evidence points at.
        // Everything else would be the whole item table with two buttons.
        let mut rows: Vec<ItemTagRow> = rows
            .into_iter()
            .filter(|r| {
                !r.item.is_empty()
                    && (r.cash_loot
                        || r.tradeskill
                        || r.faction
                        || r.looks_like_cash
                        || r.used_in_a_combine
                        || r.handed_in_for_faction)
            })
            .collect();
        rows.sort_by(|a, b| {
            let tagged = |r: &ItemTagRow| r.cash_loot || r.tradeskill || r.faction;
            tagged(b).cmp(&tagged(a)).then(b.looted.cmp(&a.looted))
        });
        Ok(rows)
    }
}

impl Store {
    /// Every tagged item, as base key to the labels on it.
    ///
    /// One query per tag rather than one per item: a list page draws fifty
    /// rows and asking three times each is a hundred and fifty round trips
    /// to answer a question three statements settle.
    pub fn item_tag_map(&self) -> Result<std::collections::HashMap<String, Vec<&'static str>>> {
        let mut out: std::collections::HashMap<String, Vec<&'static str>> = Default::default();
        for (kind, label) in ITEM_TAGS {
            for k in self.item_tag_keys(kind)? {
                out.entry(k).or_default().push(label);
            }
        }
        // In the order `ITEM_TAGS` states them, so two items carrying the
        // same pair of tags print them the same way round.
        for v in out.values_mut() {
            v.sort_by_key(|l| {
                ITEM_TAGS
                    .iter()
                    .position(|(_, x)| x == l)
                    .unwrap_or(usize::MAX)
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "../tests/item_tags.rs"]
mod tests;
