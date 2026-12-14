//! Raids: encounters, health, places and loot, and the raids editors state.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// A raid, its encounters, and what they drop.
#[derive(Debug, Clone, Serialize)]
pub struct RaidView {
    pub expansion: String,
    pub raid: String,
    pub zone: String,
    pub encounters: Vec<RaidEncounter>,
    pub loot: Vec<RaidLoot>,
    /// Loot the class filter could not judge, because nobody has read a
    /// tooltip for it. Counted rather than dropped: telling a Cleric a raid
    /// drops nothing for them when half its loot is unread is the failure
    /// this page is most able to commit.
    pub unread: usize,
}

/// One creature in a raid, as the bestiary knows it.
#[derive(Debug, Clone, Serialize)]
pub struct RaidEncounter {
    pub name: String,
    /// One row per place the fight has been had — zone, mode and instance
    /// tier. Nine of them for Lord of Ire, which is what the client offers.
    pub places: Vec<RaidPlace>,
    /// Health averaged per mode, because one figure for all of them is a
    /// figure for none. See [`RaidHealth`].
    pub health: Vec<RaidHealth>,
    /// The hardest it has been seen to hit, over everything.
    ///
    /// A maximum, unlike the health, and deliberately: "how hard can this
    /// land on me" is a question a maximum answers and an average does not.
    pub max_hit: u64,
}

/// What a creature's health comes to in one mode.
///
/// Health scales with the instance tier and the mode, hard. Lady Vox reads
/// 31,753 at solo tier 0 and 445,426 at group tier 4 — fourteen times — so
/// `MAX(health_max)` across everything described the hardest fight anybody
/// has had and printed it as though it were the creature's.
///
/// Averaged per mode instead, weighted by how many readings each tier
/// contributed, so a tier fought once does not weigh the same as one fought
/// ten times. The tier span is carried too: an average over five tiers is a
/// different kind of number from one over a single tier, and the page can
/// say which it is holding.
#[derive(Debug, Clone, Serialize)]
pub struct RaidHealth {
    pub mode: String,
    pub average: u64,
    pub low: u64,
    pub high: u64,
    pub lowest_tier: u8,
    pub highest_tier: u8,
    pub samples: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RaidPlace {
    pub zone: String,
    pub mode: String,
    pub difficulty: u8,
    pub kills: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RaidLoot {
    pub item: String,
    pub from: String,
    pub slot: String,
    pub classes: String,
    pub looted: u64,
    /// Kills of the creature it comes off, over every mode and tier — so the
    /// rate is normalised rather than being one character's tally.
    pub kills: u64,
    /// Nothing has ever been read off this item, so nothing can be said
    /// about whether it is worth having.
    ///
    /// **Not the same as [`Self::not_equipment`]**, and the distinction is
    /// the whole care here: an item nobody has photographed has no slot for
    /// the same reason a lump of charcoal has none, and hiding both as
    /// clutter would hide gear.
    pub unread: bool,
    /// Cash loot: a gem, a component, coin in item form.
    ///
    /// The mark where somebody has made one, and otherwise the guess that
    /// something read with no slot and no effect is not equipment. EverQuest
    /// Live tags these and Legends does not, so the mark is stated — see
    /// `Store::mark_cash_loot` — and the guess is what the marking page
    /// offers as a shortlist.
    ///
    /// The order matters: an explicit mark wins, including an explicit
    /// *absence* of one on something the guess would have caught. A person
    /// who has looked at an item and declined to mark it has said something,
    /// and the heuristic must not overrule them.
    pub cash_loot: bool,
}

impl Store {
    /// Every raid the site shows, narrowed to what a class can use.
    ///
    /// `classes` empty is no filter. Otherwise the loot is filtered — option
    /// (a), decided 24 Aug 2026 — and an encounter left with nothing drops
    /// out of the raid rather than sitting there empty.
    pub fn raids(&self, classes: &[String]) -> Result<Vec<RaidView>> {
        let gate = self.raid_gate();
        let sql = format!(
            "SELECT MIN(expansion), MIN(sort_order), MIN(raid), raid_key, MIN(zone)
               FROM raids r WHERE 1=1{gate}
              GROUP BY raid_key
              ORDER BY MIN(sort_order), MIN(expansion), MIN(raid), raid_key"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let heads = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let marked_cash = self.cash_loot_keys()?;
        let mut out = Vec::new();
        for (expansion, raid, raid_key, zone) in heads {
            let mut names = self.conn.prepare(
                "SELECT MIN(creature), creature_key FROM raid_encounters
                  WHERE raid_key = $1 GROUP BY creature_key ORDER BY MIN(seq), creature_key",
            )?;
            let creatures = names
                .query_map(&params![raid_key], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<db::Result<Vec<_>>>()?;

            let mut encounters = Vec::new();
            let mut loot: Vec<RaidLoot> = Vec::new();
            let mut unread = 0usize;
            for (name, ckey) in &creatures {
                // An encounter naming a creature the bestiary has never met
                // draws an empty row -- no kills, no health, no loot -- which
                // reads as "we fought it and learned nothing" rather than as
                // "this name matches nothing". A near miss is the way that
                // happens: the client says `Innoruuk, the Prince of Hate` and
                // a raid stating `Innoruuk` joins to nothing.
                //
                // Left out here and named on the review page, which is where
                // somebody can fix the asset.
                let known: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM creatures WHERE name_key = $1",
                    &params![ckey],
                    |r| r.get(0),
                )?;
                if known == 0 {
                    continue;
                }
                // Per place, because a raid encounter is fought at several
                // instance tiers and they are different fights. hammackj:
                // "let's see them and see how it looks".
                let mut ps = self.conn.prepare(
                    "SELECT MIN(zone), mode, difficulty, CAST(SUM(kills) AS BIGINT) FROM creatures
                      WHERE name_key = $1 GROUP BY zone_key, mode, difficulty
                      ORDER BY mode, difficulty, MIN(zone), zone_key",
                )?;
                let mut places = ps
                    .query_map(&params![ckey], |r| {
                        Ok(RaidPlace {
                            zone: r.get(0)?,
                            mode: r.get(1)?,
                            difficulty: r.get(2)?,
                            kills: r.get::<_, i64>(3)?.max(0) as u64,
                        })
                    })?
                    .collect::<db::Result<Vec<_>>>()?;
                // A row with no kills is a creature *seen* somewhere and not
                // killed there — a health reading, or a death to it. Real,
                // and not a place you have fought it, which is what this
                // column is about. `dracoliche` had a `group T4 ×0`.
                places.retain(|p| p.kills > 0);
                // Busiest first: eleven tiers in stated order read as a wall
                // and say nothing about where the fight actually happens.
                places.sort_by(|a, b| {
                    b.kills
                        .cmp(&a.kills)
                        .then(a.mode.cmp(&b.mode))
                        .then(a.difficulty.cmp(&b.difficulty))
                });
                let (kills, max_hit) = self.conn.query_row(
                    "SELECT COALESCE(CAST(SUM(kills) AS BIGINT),0), COALESCE(MAX(max_hit),0)
                       FROM creatures WHERE name_key = $1",
                    &params![ckey],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?.max(0) as u64,
                            r.get::<_, i64>(1)?.max(0) as u64,
                        ))
                    },
                )?;

                // Health per mode, weighted by readings.
                //
                // Each row holds a range rather than the readings themselves,
                // so its midpoint stands for it — and rows are weighted by
                // `health_samples`, so a tier fought once does not count the
                // same as one fought ten times.
                let mut hs = self.conn.prepare(
                    "SELECT mode, difficulty, CAST(SUM(health_samples) AS BIGINT),
                            MIN(health_min), MAX(health_max)
                       FROM creatures
                      WHERE name_key = $1 AND health_samples > 0
                      GROUP BY mode, difficulty ORDER BY mode, difficulty",
                )?;
                let rows = hs
                    .query_map(&params![ckey], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, u8>(1)?,
                            r.get::<_, i64>(2)?.max(0) as u64,
                            r.get::<_, i64>(3)?.max(0) as u64,
                            r.get::<_, i64>(4)?.max(0) as u64,
                        ))
                    })?
                    .collect::<db::Result<Vec<_>>>()?;
                let mut by_mode: std::collections::BTreeMap<String, Vec<(u8, u64, u64, u64)>> =
                    Default::default();
                for (mode, tier, samples, lo, hi) in rows {
                    by_mode
                        .entry(mode)
                        .or_default()
                        .push((tier, samples, lo, hi));
                }
                let mut health: Vec<RaidHealth> = by_mode
                    .into_iter()
                    .map(|(mode, rs)| {
                        let weight: u64 = rs.iter().map(|r| r.1).sum();
                        let total: u128 = rs
                            .iter()
                            .map(|(_, n, lo, hi)| (*lo as u128 + *hi as u128) / 2 * *n as u128)
                            .sum();
                        RaidHealth {
                            mode,
                            average: if weight == 0 {
                                0
                            } else {
                                (total / weight as u128) as u64
                            },
                            low: rs.iter().map(|r| r.2).min().unwrap_or(0),
                            high: rs.iter().map(|r| r.3).max().unwrap_or(0),
                            lowest_tier: rs.iter().map(|r| r.0).min().unwrap_or(0),
                            highest_tier: rs.iter().map(|r| r.0).max().unwrap_or(0),
                            samples: weight,
                        }
                    })
                    .collect();
                // Hardest last, which is the order somebody works up through.
                health.sort_by_key(|h| h.average);

                encounters.push(RaidEncounter {
                    name: name.clone(),
                    places,
                    health,
                    max_hit,
                });

                // What it drops, with the slot and classes off the least
                // graded reading there is.
                //
                // Not `tier = 0`, which is what this asked for and is the
                // same mistake the class armour page already had to correct.
                // A slot and a class line are the item's, not the grade's --
                // `Leatherfoot Sandals +2` goes on the same feet the plain
                // ones do -- so restricting to a base reading discarded them
                // for no gain. **82 looted items are on file only at a
                // grade**, and every one read as though nobody had ever
                // photographed it.
                //
                // Lowest tier rather than any tier, so a base reading still
                // wins where there is one.
                let mut ds = self.conn.prepare(
                    // Both orders are total, and neither was.
                    //
                    // `ORDER BY f.tier LIMIT 1` picks one reading out of
                    // several at the same tier, and `ORDER BY SUM(looted)`
                    // leaves items looted the same number of times in
                    // whatever order the engine reached them. Under SQLite
                    // that was stable by luck; PostgreSQL answered the same
                    // question differently and two items swapped places on
                    // /raids with neither of them wrong.
                    //
                    // A tie broken by the group's own key is broken the same
                    // way by both, forever.
                    "SELECT MIN(d.item), d.base_key, CAST(SUM(d.looted) AS BIGINT),
                            COALESCE((SELECT f.slot FROM item_facts f
                                       WHERE f.base_key = d.base_key
                                       ORDER BY f.tier, f.contributor, f.source LIMIT 1), ''),
                            COALESCE((SELECT f.classes FROM item_facts f
                                       WHERE f.base_key = d.base_key
                                       ORDER BY f.tier, f.contributor, f.source LIMIT 1), '')
                       FROM drops d WHERE d.npc_key = $1
                      GROUP BY d.base_key
                      ORDER BY SUM(d.looted) DESC, d.base_key",
                )?;
                for row in ds.query_map(&params![ckey], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })? {
                    let (item, looted, slot, cls) = row?;
                    let bk = base_key(&item);
                    // Read at all, at any grade. Asking only about tier 0
                    // made `unread` mean "no ungraded reading", which is a
                    // different and much weaker thing than "nobody has ever
                    // looked at this" -- and `unread` is what the page turns
                    // into the words "not read".
                    let read: i64 = self.conn.query_row(
                        "SELECT COUNT(*) FROM item_facts WHERE base_key = $1",
                        &params![bk],
                        |r| r.get(0),
                    )?;
                    // Not equipment: somebody has read it, and what they read
                    // has no slot and no effect on it. The reading is what
                    // makes this sayable -- without one, "no slot" only means
                    // nobody has looked.
                    let effects: i64 = self.conn.query_row(
                        "SELECT COUNT(*) FROM item_effects WHERE base_key = $1",
                        &params![bk],
                        |r| r.get(0),
                    )?;
                    let cash_loot = if marked_cash.contains(&bk) {
                        true
                    } else {
                        // Only guess where nothing has been said. `looked_at`
                        // is every item somebody has been through on the
                        // marking page, so declining to mark one is a
                        // decision the guess does not get to reverse.
                        read > 0 && slot.trim().is_empty() && effects == 0
                    };
                    if !classes.is_empty() && cls.is_empty() {
                        // Nobody has read this item's tooltip, so the filter
                        // has no opinion. Counted, never silently dropped.
                        unread += 1;
                        continue;
                    }
                    if !wearable_by(&cls, classes) {
                        continue;
                    }
                    loot.push(RaidLoot {
                        item,
                        from: name.clone(),
                        slot,
                        classes: cls,
                        looted,
                        kills,
                        unread: read == 0,
                        cash_loot,
                    });
                }
            }
            // An encounter the filter emptied is not shown as an encounter
            // with no loot -- it is not an answer to the question asked.
            if !classes.is_empty() {
                let kept: std::collections::HashSet<&str> =
                    loot.iter().map(|l| l.from.as_str()).collect();
                encounters.retain(|e| kept.contains(e.name.as_str()));
            }
            if !classes.is_empty() && loot.is_empty() {
                continue;
            }
            out.push(RaidView {
                expansion,
                raid,
                zone,
                encounters,
                loot,
                unread,
            });
        }
        Ok(out)
    }

    /// Every expansion with a raid on file, in stated order.
    pub fn raid_expansions(&self) -> Result<Vec<String>> {
        let gate = self.raid_gate();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT expansion FROM raids r WHERE 1=1{gate}
              GROUP BY expansion ORDER BY MIN(sort_order), expansion"
        ))?;
        let v = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}

impl Store {
    /// Every raid on file with its marks — the review worklist.
    ///
    /// Ungated, like the recipe worklist: this is the page whose job is
    /// releasing things, so the release condition cannot apply to it.
    pub fn raid_marks(&self) -> Result<Vec<RaidMarks>> {
        let mut stmt = self.conn.prepare(
            "SELECT raid_key, MIN(raid), MIN(expansion), MIN(zone),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'raid' AND p.key = raid_key),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'raid-verified' AND p.key = raid_key),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'raid-draft' AND p.key = raid_key)
               FROM raids GROUP BY raid_key
              ORDER BY MIN(sort_order), MIN(expansion), MIN(raid), raid_key",
        )?;
        let mut out = stmt
            .query_map(&[], |r| {
                Ok(RaidMarks {
                    key: r.get(0)?,
                    raid: r.get(1)?,
                    expansion: r.get(2)?,
                    zone: r.get(3)?,
                    encounters: 0,
                    missing: Vec::new(),
                    published: r.get::<_, i64>(4)? != 0,
                    verified: r.get::<_, i64>(5)? != 0,
                    draft: r.get::<_, i64>(6)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        for m in &mut out {
            let mut es = self.conn.prepare(
                "SELECT MIN(creature), creature_key FROM raid_encounters
                  WHERE raid_key = $1 GROUP BY creature_key ORDER BY MIN(seq), creature_key",
            )?;
            let names = es
                .query_map(&params![m.key], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            m.encounters = names.len();
            for (name, ckey) in names {
                let known: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM creatures WHERE name_key = $1",
                    &params![ckey],
                    |r| r.get(0),
                )?;
                if known == 0 {
                    m.missing.push(name);
                }
            }
        }
        Ok(out)
    }

    /// One raid's marks, or `None` when no raid on file has that name.
    pub fn raid_mark(&self, raid: &str) -> Result<Option<RaidMarks>> {
        let k = key(raid);
        Ok(self.raid_marks()?.into_iter().find(|m| m.key == k))
    }

    /// Set or clear one of a raid's marks.
    pub fn mark_raid(&self, raid: &str, mark: RaidMark, yes: bool) -> Result<bool> {
        let k = key(raid);
        let n = if yes {
            self.conn.execute(
                "INSERT INTO published (kind, key, marked) VALUES ($1, $2, $3)
                 ON CONFLICT (kind, key) DO NOTHING",
                &params![
                    mark.kind(),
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
                &params![mark.kind(), k],
            )?
        };
        Ok(n > 0)
    }
}

/// A raid somebody is stating, on its way into `assets/raids.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatedRaid {
    #[serde(default)]
    pub expansion: String,
    #[serde(default)]
    pub order: i64,
    #[serde(default)]
    pub raid: String,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub encounters: Vec<String>,
}

impl StatedRaid {
    /// The raid's name, which is what its marks hang on -- so correcting an
    /// encounter list does not detach a release. Unlike a recipe, no two
    /// raids in the asset share one.
    pub fn key(&self) -> String {
        self.raid.trim().to_string()
    }

    /// The same entry, written over the one it replaces. See
    /// `StatedRecipe::entry_over` -- the raid form happens to cover every
    /// field `assets/raids.json` uses today, and this is here so that stays
    /// true when it does not.
    pub fn entry_over(&self, base: Option<&serde_json::Value>) -> serde_json::Value {
        let mut m = match base.and_then(|b| b.as_object()) {
            Some(o) => o.clone(),
            None => serde_json::Map::new(),
        };
        for (k, v) in self.entry().as_object().into_iter().flatten() {
            m.insert(k.clone(), v.clone());
        }
        serde_json::Value::Object(m)
    }

    /// The raid as the asset writes it, which is also the stored payload.
    pub fn entry(&self) -> serde_json::Value {
        let mut entry = serde_json::Map::new();
        entry.insert("expansion".into(), self.expansion.trim().into());
        entry.insert("order".into(), self.order.into());
        entry.insert("raid".into(), self.raid.trim().into());
        entry.insert("zone".into(), self.zone.trim().into());
        entry.insert(
            "encounters".into(),
            self.encounters
                .iter()
                .map(|e| e.trim())
                .filter(|e| !e.is_empty())
                .map(serde_json::Value::from)
                .collect::<Vec<_>>()
                .into(),
        );
        serde_json::Value::Object(entry)
    }
}

impl Store {
    /// Add or replace a stated raid in the asset the export reads.
    ///
    /// Keyed on the raid's name, which is also what its marks hang on — so
    /// correcting an encounter list does not detach a release. The same
    /// whole-file write with a temporary and a rename the recipes use, and
    /// the same one-space indent, so editing one raid is one raid's worth of
    /// diff.
    pub fn state_raid(path: &std::path::Path, r: &StatedRaid) -> Result<usize> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut doc: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as raids", path.display()))?;
        let list = doc
            .get_mut("raids")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| anyhow::anyhow!("{} has no raids array", path.display()))?;

        let entry = r.entry();
        let same = |v: &serde_json::Value| {
            v.get("raid")
                .and_then(|x| x.as_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(&r.key()))
        };
        match list.iter().position(same) {
            Some(i) => list[i] = entry,
            None => list.push(entry),
        }
        let total = list.len();

        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        doc.serialize(&mut ser)?;
        buf.push(b'\n');
        let tmp = path.with_extension("json.new");
        std::fs::write(&tmp, &buf).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(total)
    }

    /// Which of these creature names the bestiary does not have.
    pub fn unknown_creature_names(&self, names: &[String]) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        for n in names.iter().filter(|n| !n.trim().is_empty()) {
            let known: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM creatures WHERE name_key = $1",
                &params![key(n)],
                |r| r.get(0),
            )?;
            if known == 0 {
                missing.push(n.clone());
            }
        }
        Ok(missing)
    }
}
