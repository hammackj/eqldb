//! Factions, and the names every faction answers to.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Factions the game names two ways, stated rather than guessed at.
    ///
    /// The same rule `SKILL_ALSO_CALLED` follows, one level up: both spellings
    /// are the game's own words, so neither is a mistake to be corrected and the
    /// pairing has to be asserted by somebody who knows.
    ///
    /// The achievement `New Sebilis Expedition` asks for standing with a faction
    /// of that name; the client's faction table calls it `New Sebilisian
    /// Expedition`. One achievement of the 83 standing ones, and the only one
    /// that failed to cross-link — `faction_link` found no page under the
    /// achievement's spelling and printed plain text.
    ///
    /// Similarity is deliberately not used. `Sebilis` and `Sebilisian` share a
    /// prefix and would fold, but so would plenty of factions that are genuinely
    /// different, and a fold that is right once is not a rule.
    const FACTION_ALSO_CALLED: &[(&str, &str)] =
        &[("new sebilis expedition", "New Sebilisian Expedition")];

    /// The faction page a name should reach, where it is not its own.
    ///
    /// Keyed on the same `key` the rest of the site files names under, so
    /// capitalisation and punctuation do not have to match.
    pub fn faction_also_called(name: &str) -> Option<&'static str> {
        let k = key(name);
        Self::FACTION_ALSO_CALLED
            .iter()
            .find(|(alias, _)| *alias == k)
            .map(|(_, real)| *real)
    }
}

impl Store {
    /// Every faction anybody has been seen to move, and by how much.
    pub fn factions(&self) -> Result<Vec<FactionSummary>> {
        // Both halves, unioned. A faction nobody has killed for is still a
        // faction: New Sebilisian Expedition moves entirely on hand-ins, and
        // listing only what dies for it would leave it off the page whose
        // whole job is to enumerate them.
        let mut stmt = self.conn.prepare(
            "SELECT MIN(faction), faction_key,
                    COUNT(DISTINCT creature_key || '/' || zone_key), CAST(SUM(kills) AS BIGINT), 0
             FROM faction_hits GROUP BY faction_key
             UNION ALL
             SELECT MIN(faction), faction_key, 0, 0, COUNT(DISTINCT base_key)
             FROM turnins GROUP BY faction_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?.max(0) as u64,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut by_key: BTreeMap<String, FactionSummary> = BTreeMap::new();
        for (name, k, creatures, kills, items) in rows {
            let e = by_key.entry(k).or_insert_with(|| FactionSummary {
                name,
                id: 0,
                category: String::new(),
                floor: 0,
                ceiling: 0,
                starts: 0,
                in_catalogue: false,
                creatures: 0,
                kills: 0,
                items: 0,
                raises: 0,
                lowers: 0,
            });
            e.creatures += creatures;
            e.kills += kills;
            e.items += items;
        }
        // Now the client's own table, which is the list of what exists
        // rather than of what anybody has angered. Observations are folded
        // onto it where the names meet, and a faction nobody has touched
        // still appears — that is the point of having the catalogue.
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.name, f.name_key, f.floor, f.ceiling, f.category,
                    (SELECT COUNT(*) FROM faction_base b
                      WHERE b.faction = f.id)
             FROM factions f",
        )?;
        let catalogue = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // Onto the observations by name where one matches, and as its own
        // row where none does. Keyed on the client's id and not on the name:
        // Citizens of Takish-Hiz and Deklean Korgad are each two factions
        // with one name between them, and keying on the name lost one of
        // each without saying so.
        let mut out: Vec<FactionSummary> = Vec::new();
        for (id, name, k, floor, ceiling, category, starts) in catalogue {
            let mut e = by_key.remove(&k).unwrap_or_else(|| FactionSummary {
                name: name.clone(),
                id: 0,
                category: String::new(),
                floor: 0,
                ceiling: 0,
                starts: 0,
                in_catalogue: false,
                creatures: 0,
                kills: 0,
                items: 0,
                raises: 0,
                lowers: 0,
            });
            e.name = name;
            e.id = id;
            e.floor = floor;
            e.ceiling = ceiling;
            e.category = category;
            e.starts = starts;
            e.in_catalogue = true;
            out.push(e);
        }
        // Whatever the catalogue did not claim: seen in a log, not listed.
        out.extend(by_key.into_values());

        // Whether something raises or lowers is a property of the amounts,
        // which are JSON, so it is counted here rather than in SQL.
        //
        // Once over each table rather than twice per faction. This used to
        // ask `faction()` and `turnins_for_faction()` inside the loop below,
        // which is 2N queries -- and N is the whole catalogue, so the page
        // got slower every time somebody uploaded a log. It was the page's
        // whole cost: 340 ms of a 353 ms render with four contributors' logs
        // in, against 2.6 ms for both of the queries above. The rows it reads
        // are the same rows; there are 3,763 of them and one pass is enough.
        //
        // Grouped exactly as `faction_where` and `turnins_where` group, which
        // is the whole correctness of it: `faction_hits` is keyed on the
        // contributor as well, so four people who killed the same creature in
        // the same zone are four rows and one fact. Counting the raw rows
        // gave Agents of Mistmoore 163 lowers against 74 creatures. The row
        // readers take `MIN(adjustments)` across the group and so does this.
        let mut moves: std::collections::HashMap<String, (i64, i64)> = Default::default();
        for group in [
            "faction_key, MIN(adjustments) FROM faction_hits
              GROUP BY creature_key, zone_key, faction_key",
            "faction_key, MIN(adjustments) FROM turnins
              GROUP BY npc_key, base_key, faction_key",
        ] {
            let sql = format!("SELECT {group}");
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt
                .query_map(&[], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            for (k, json) in rows {
                // An unparseable row moves nothing, which is what the row
                // reader did with it too.
                let adjustments: Vec<crate::bundle::FactionAmount> =
                    serde_json::from_str(&json).unwrap_or_default();
                let e = moves.entry(k).or_default();
                if adjustments.iter().any(|a| a.amount > 0) {
                    e.0 += 1;
                }
                if adjustments.iter().any(|a| a.amount < 0) {
                    e.1 += 1;
                }
            }
        }
        for f in &mut out {
            // Kept, and it is not redundant: two catalogue factions can share
            // one name -- Citizens of Takish-Hiz, Deklean Korgad -- and only
            // the first of each pair takes the observations. Without this the
            // second would report the first's counts as its own.
            if f.creatures == 0 && f.items == 0 {
                continue;
            }
            if let Some((raises, lowers)) = moves.get(&key(&f.name)) {
                f.raises = *raises;
                f.lowers = *lowers;
            }
        }
        // By name. It used to lead with whatever had been seen most, on the
        // argument that a page opening with 624 untouched factions would
        // bury the dozen anybody had met — but a faction list is something
        // a reader scans for a name they already have in mind, and an order
        // that moves as evidence arrives is one they cannot scan. The
        // "seen" columns are still there to sort by.
        //
        // `natural_cmp` rather than a plain compare, so a name carrying a
        // number lands where a reader expects it.
        out.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(out)
    }

    /// Everything that moves one faction.
    /// What the client's own table says about a faction.
    ///
    /// The list of factions comes from that table and the *page* was built
    /// from observations, so 122 of the 185 answered 404 — the same shape as
    /// the skills problem: a catalogue enumerates and a page requires
    /// evidence, and the two disagree about what exists.
    ///
    /// There is plenty to say without a single kill. The client gives the
    /// range standing moves between, which is what makes a number mean
    /// anything, and the starting standing: a race, a class and a deity each
    /// shift it before a character has done anything, which is why a Troll
    /// cannot walk into Kelethin and no log would ever show it — a log
    /// carries the one row belonging to the character who wrote it.
    pub fn faction_profile(&self, name: &str) -> Result<Option<FactionProfile>> {
        let row: Option<(i64, String, i64, i64, String)> = self
            .conn
            .query_row(
                "SELECT id, name, floor, ceiling, category FROM factions
                  WHERE name_key = $1 LIMIT 1",
                &params![key(name)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((id, display, floor, ceiling, category)) = row else {
            return Ok(None);
        };
        // Grouped by band and worst first inside it. Worst first rather than
        // largest: the reader's question is "can I go there", and -1,000 is
        // the answer to it in a way +100 is not.
        let mut q = self.conn.prepare(
            "SELECT who, kind, adjust FROM faction_base
              WHERE faction = $1
              ORDER BY CASE kind WHEN 'race' THEN 0 WHEN 'class' THEN 1
                                 WHEN 'deity' THEN 2 ELSE 3 END,
                       adjust, who",
        )?;
        let starting = q
            .query_map(&params![id], |r| {
                Ok(FactionStart {
                    who: r.get(0)?,
                    kind: r.get(1)?,
                    adjust: r.get(2)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // Only an achievement the window names: the catalogue holds both
        // games' tables and the window is the one that describes this game.
        let achievement = self
            .conn
            .query_row(
                "SELECT a.name, a.points FROM achievement_catalogue a
                  WHERE a.description =
                        'This achievement is completed by reaching maximum '
                        || 'faction standing with ' || $1 || '.'
                    AND a.name_key IN (SELECT name_key FROM achievements)
                  LIMIT 1",
                &params![display],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        // The other half of `FACTION_ALSO_CALLED`. The description names the
        // faction by the achievement window's spelling, so a faction whose
        // own page is filed under the client's spelling finds nothing --
        // which is how the link came to work in one direction only.
        let achievement = match achievement {
            Some(a) => Some(a),
            None => {
                let alias = Self::FACTION_ALSO_CALLED
                    .iter()
                    .find(|(_, real)| key(real) == key(&display))
                    .map(|(alias, _)| *alias);
                match alias {
                    Some(alias) => self
                        .conn
                        .query_row(
                            "SELECT a.name, a.points FROM achievement_catalogue a
                              WHERE lower(a.description) =
                                    lower('This achievement is completed by reaching '
                                    || 'maximum faction standing with ' || $1 || '.')
                                AND a.name_key IN (SELECT name_key FROM achievements)
                              LIMIT 1",
                            &params![alias],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                        )
                        .optional()?,
                    None => None,
                }
            }
        };
        Ok(Some(FactionProfile {
            name: display,
            floor,
            ceiling,
            category,
            starting,
            achievement,
        }))
    }

    pub fn faction(&self, name: &str) -> Result<Vec<FactionRow>> {
        self.faction_where("faction_key = $1", &key(name))
    }

    /// Everything one creature's death moves.
    pub fn faction_for_creature(&self, npc: &str) -> Result<Vec<FactionRow>> {
        self.faction_where("creature_key = $1", &key(npc))
    }

    pub(crate) fn faction_where(&self, pred: &str, arg: &str) -> Result<Vec<FactionRow>> {
        let sql = format!(
            "SELECT MIN(creature), MIN(faction), MIN(adjustments), CAST(SUM(kills) AS BIGINT),
             MIN(zone)
             FROM faction_hits WHERE {pred}
             GROUP BY creature_key, zone_key, faction_key"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut v = stmt
            .query_map(&params![arg], |r| {
                Ok(FactionRow {
                    creature: r.get(0)?,
                    faction: r.get(1)?,
                    adjustments: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    kills: r.get::<_, i64>(3)?.max(0) as u64,
                    zone: r.get(4)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // Grouped by place first, then biggest movers within it: a creature's
        // faction only means anything alongside where it was killed.
        v.sort_by(|a, b| {
            a.zone
                .cmp(&b.zone)
                .then(b.peak().abs().cmp(&a.peak().abs()))
                .then(b.peak().cmp(&a.peak()))
                .then(a.creature.cmp(&b.creature))
        });
        Ok(v)
    }
}

impl Store {
    pub fn faction_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT name FROM factions WHERE name <> ''")?;
        let v = stmt
            .query_map(&[], |r| r.get(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}
