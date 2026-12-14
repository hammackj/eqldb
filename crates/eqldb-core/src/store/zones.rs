//! Zones, and the expansions they are filed under.
//!
//! A zone name from the client carries three facts at once — the
//! place, the mode, and the difficulty — and `zone_fold` is what
//! reduces "Befallen 4 (Refined)" to the dungeon. Splitting them
//! files one creature's kills under three headings with a fraction of
//! the count each, and invents a distinction the game does not make.
//!
//! What must not fold is two places sharing a creature name: an orc
//! centurion in Clan Crushbone moves four Faydwer factions and one in
//! West Commonlands moves five Freeport ones.

use super::*;

impl Store {
    pub fn zone(&self, name: &str) -> Result<Option<ZonePage>> {
        let k = key(name);
        let display: Option<String> = self
            .conn
            .query_row(
                "SELECT zone FROM (
                    SELECT zone FROM creatures  WHERE zone_key = $1
                    UNION ALL
                    SELECT zone FROM drop_places WHERE zone_key = $1
                    UNION ALL
                    SELECT zone FROM vendors    WHERE lower(zone) = $1
                    UNION ALL
                    -- A zone the game has and nobody has walked into yet.
                    -- A stub saying nobody has been there is worth more than
                    -- a 404, which says nothing at all.
                    SELECT zone FROM zone_roster WHERE zone_key = $1
                 ) LIMIT 1",
                &params![k],
                |r| r.get(0),
            )
            .optional()?;
        let Some(display) = display else {
            return Ok(None);
        };

        // One row per creature, not one per creature-and-tier. A zone played
        // at three difficulties otherwise lists the same ghoul knight three
        // times, and reading down the column you cannot tell how many
        // creatures the place actually has.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {spoken}, c.name_key, CAST(SUM(c.kills) AS BIGINT),
                    CAST(SUM(c.deaths_to_it) AS BIGINT),
                    MIN(c.health_min), MAX(c.health_max), MAX(c.max_hit),
                    -- Every contributor's levels, not one of them.
                    --
                    -- This was `(SELECT n.levels FROM considers n WHERE ...)`,
                    -- and `considers` is keyed on contributor *and* creature:
                    -- two people who considered the same orc are two rows, so
                    -- the scalar subquery returned whichever the engine
                    -- reached. 412 creatures have been considered by more
                    -- than one person and on 145 of them the level sets
                    -- differ -- `an alligator` was shown as 28 or as
                    -- 24, 26, 28, 29 depending on nothing at all.
                    --
                    -- PostgreSQL refuses a scalar subquery that returns more
                    -- than one row, which is how it was found. Aggregating is
                    -- both the portable answer and the right one: a level
                    -- somebody saw is a level the creature spawns at, and the
                    -- reader dedupes.
                    (SELECT string_agg(CAST(cl.level AS TEXT), ',')
                       FROM consider_levels cl WHERE cl.creature_key = c.name_key),
                    COALESCE((SELECT MAX(n.rare) FROM considers n
                               WHERE n.creature_key = c.name_key), 0),
                    -- 1 or 0, not a boolean and not a bigint. SQLite reads
                    -- EXISTS as an integer and ORs it with one happily;
                    -- PostgreSQL refuses to OR a boolean with a bigint, and
                    -- would hand back a boolean if it did. CASE is the one
                    -- spelling that means the same thing to both and comes
                    -- back the integer this column is read as.
                    CASE WHEN EXISTS (SELECT 1 FROM spawn_rules s
                                       WHERE s.creature_key = c.name_key
                                         AND s.kind = 'instanced')
                           OR COALESCE((SELECT MAX(n.raid) FROM considers n
                                         WHERE n.creature_key = c.name_key), 0) <> 0
                         THEN 1 ELSE 0 END
             FROM creatures c WHERE c.zone_key = $1
             GROUP BY c.name_key ORDER BY SUM(c.kills) DESC, MIN(c.name), c.name_key",
            spoken = spoken("c.name", "c.name_key")
        ))?;
        let mut creatures = stmt
            .query_map(&params![k], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    ZoneCreature {
                        name: r.get(0)?,
                        levels: {
                            let raw: Option<String> = r.get(7)?;
                            let mut v: Vec<u32> = raw
                                .unwrap_or_default()
                                .split(',')
                                .filter_map(|n| n.trim().parse().ok())
                                .collect();
                            v.sort_unstable();
                            v.dedup();
                            v
                        },
                        rare: r.get::<_, i64>(8)? != 0,
                        raid: r.get::<_, i64>(9)? != 0,
                        kills: r.get::<_, i64>(2)? as u64,
                        deaths_to_it: r.get::<_, i64>(3)? as u64,
                        health_min: r.get::<_, i64>(4)? as u64,
                        health_max: r.get::<_, i64>(5)? as u64,
                        max_hit: r.get::<_, i64>(6)? as u64,
                        tiers: Vec::new(),
                    },
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT name_key, mode, difficulty, CAST(SUM(kills) AS BIGINT),
                    CAST(SUM(deaths_to_it) AS BIGINT),
                    MIN(health_min), MAX(health_max), MAX(max_hit)
             FROM creatures WHERE zone_key = $1
             GROUP BY name_key, mode, difficulty ORDER BY mode, difficulty, name_key",
        )?;
        let mut by_name: std::collections::HashMap<String, Vec<ZoneCreatureTier>> =
            std::collections::HashMap::new();
        let rows = stmt.query_map(&params![k], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ZoneCreatureTier {
                    mode: r.get(1)?,
                    difficulty: r.get(2)?,
                    kills: r.get::<_, i64>(3)? as u64,
                    deaths_to_it: r.get::<_, i64>(4)? as u64,
                    health_min: r.get::<_, i64>(5)? as u64,
                    health_max: r.get::<_, i64>(6)? as u64,
                    max_hit: r.get::<_, i64>(7)? as u64,
                },
            ))
        })?;
        for row in rows {
            let (nk, tier) = row?;
            by_name.entry(nk).or_default().push(tier);
        }
        for (nk, c) in &mut creatures {
            c.tiers = by_name.remove(nk).unwrap_or_default();
        }
        let creatures: Vec<ZoneCreature> = creatures.into_iter().map(|(_, c)| c).collect();

        // Loot is grouped by item, with the creatures that dropped it hanging
        // underneath. The alternative — one row per item-and-creature — makes
        // a zone read as though it drops the same thing four times, when what
        // it really means is that four creatures there drop it.
        //
        // Two queries rather than one: the item totals decide which items make
        // the cut, and the per-creature rows are then attached in Rust. Doing
        // it in SQL would need the top-N items back inside the second query.
        let mut stmt = self.conn.prepare(
            "SELECT MIN(d.item), d.item_key, CAST(SUM(d.looted) AS BIGINT),
             CAST(SUM(d.quantity) AS BIGINT), MAX(d.last_seen)
             FROM drops d
             -- EXISTS rather than a join: `drop_places` holds one row per
             -- server, mode and tier of a place, so joining counts a pairing
             -- seen three ways three times. The question here is whether the
             -- pairing was seen in this zone at all, which is an existence
             -- test.
             WHERE EXISTS (SELECT 1 FROM drop_places z
                            WHERE z.contributor = d.contributor
                              AND z.item_key = d.item_key
                              AND z.npc_key = d.npc_key
                              AND z.zone_key = $1)
               -- The reward chest is not a creature; it has its own list
               -- below (EQLDB-251).
               AND d.npc_key <> $2
             GROUP BY d.item_key
             ORDER BY SUM(d.looted) DESC, MIN(d.item) ASC, d.item_key LIMIT 200",
        )?;
        let mut drops = stmt
            .query_map(&params![k, REWARD_CHEST_KEY], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    ZoneLoot {
                        item: r.get(0)?,
                        looted: r.get::<_, i64>(2)? as u64,
                        quantity: r.get::<_, i64>(3)? as u64,
                        last_seen: r.get(4)?,
                        sources: Vec::new(),
                    },
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // `spoken`, not `MIN(d.npc)`. The rows are grouped by `npc_key`,
        // which folds the article away, and six keys in the database really do
        // carry both spellings -- `a dry bones skeleton` beside `dry bones
        // skeleton`, `an orc centurion` beside `orc centurion`. MIN would
        // decide between them by alphabet, which is not a judgement about
        // anything; the article is evidence and the spelling that has one
        // wins. See `keys::spoken`.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT d.item_key, {npc}, CAST(SUM(d.looted) AS BIGINT),
             CAST(SUM(d.quantity) AS BIGINT), MAX(d.last_seen)
             FROM drops d
             WHERE EXISTS (SELECT 1 FROM drop_places z
                            WHERE z.contributor = d.contributor
                              AND z.item_key = d.item_key
                              AND z.npc_key = d.npc_key
                              AND z.zone_key = $1)
               AND d.npc_key <> $2
             GROUP BY d.item_key, d.npc_key
             ORDER BY SUM(d.looted) DESC, {npc} ASC, d.item_key, d.npc_key",
            npc = spoken("d.npc", "d.npc_key"),
        ))?;
        let mut by_item: std::collections::HashMap<String, Vec<ZoneLootSource>> =
            std::collections::HashMap::new();
        let rows = stmt.query_map(&params![k, REWARD_CHEST_KEY], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ZoneLootSource {
                    npc: r.get(1)?,
                    looted: r.get::<_, i64>(2)? as u64,
                    quantity: r.get::<_, i64>(3)? as u64,
                    last_seen: r.get(4)?,
                },
            ))
        })?;
        for row in rows {
            let (item_key, src) = row?;
            by_item.entry(item_key).or_default().push(src);
        }
        for (item_key, loot) in &mut drops {
            loot.sources = by_item.remove(item_key).unwrap_or_default();
        }
        let drops: Vec<ZoneLoot> = drops.into_iter().map(|(_, loot)| loot).collect();

        // The reward chest, by mode and difficulty (EQLDB-251). From
        // `drop_places`, which is where the difficulty is; the item's name
        // from `drops`, which `drop_places` does not carry.
        let mut stmt = self.conn.prepare(
            "SELECT z.mode, z.difficulty, n.item,
                    CAST(SUM(z.looted) AS BIGINT), CAST(SUM(z.quantity) AS BIGINT)
               FROM drop_places z
               JOIN (SELECT item_key, MIN(item) AS item FROM drops
                      WHERE npc_key = $2 GROUP BY item_key) n
                 ON n.item_key = z.item_key
              WHERE z.zone_key = $1 AND z.npc_key = $2
              GROUP BY z.mode, z.difficulty, z.item_key, n.item
              ORDER BY z.mode, z.difficulty DESC, SUM(z.looted) DESC, n.item, z.item_key",
        )?;
        let chest = stmt
            .query_map(&params![k, REWARD_CHEST_KEY], |r| {
                Ok(ZoneChestLoot {
                    mode: r.get(0)?,
                    difficulty: r.get(1)?,
                    item: r.get(2)?,
                    looted: r.get::<_, i64>(3)? as u64,
                    quantity: r.get::<_, i64>(4)? as u64,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT MIN(merchant), COUNT(DISTINCT item_key) FROM vendors
             WHERE lower(zone) = $1 GROUP BY merchant_key
             ORDER BY 2 DESC, MIN(merchant) ASC, merchant_key",
        )?;
        let merchants = stmt
            .query_map(&params![k], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;

        let quests = self.quests_in_zone(&display)?;

        // The map, if anybody has walked this zone and run /who in it. Two
        // lookups rather than a join: the display name gives the archive, and
        // the archive gives the markers. That direction is a function; the
        // other is not, since difficulty variants of a zone share one archive.
        let zone_short: Option<String> = self
            .conn
            .query_row(
                "SELECT zone_short FROM zone_shortnames
                 WHERE zone_key = $1 LIMIT 1",
                &params![k],
                |r| r.get(0),
            )
            .optional()?;
        let mut markers = Vec::new();
        if let Some(short) = &zone_short {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT name, x, y, z, kind, role FROM markers
                 WHERE zone_short = $1 AND {placed}
                 -- Then the position, because two markers can share a kind
                 -- and a name and still be two places: The City of Guk has a
                 -- pair, and which came first was the engine's choice. Every
                 -- other column here is a fact about that position, so this
                 -- is as total as the row gets.
                 ORDER BY kind, name, x, y, z",
                placed = super::keys::marker_is_not_superseded(""),
            ))?;
            markers = stmt
                .query_map(&params![short], |r| {
                    Ok(ZoneMarkerView {
                        name: r.get(0)?,
                        x: r.get(1)?,
                        y: r.get(2)?,
                        z: r.get(3)?,
                        kind: r.get(4)?,
                        role: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        // Filled below: the name to link to, if the site
                        // has a page. A marker for a creature nobody has
                        // recorded still belongs on the map, just not as a
                        // link to a page that would be empty.
                        page: None,
                    })
                })?
                .collect::<db::Result<Vec<_>>>()?;

            // The same test the page itself makes. Checking only `creatures`
            // meant a marker linked to nothing whenever the thing had never
            // been killed — which is every guildmaster, banker and merchant
            // the cartographer walks up to. Oggok drew seven markers and
            // linked none of them.
            let mut has = self.conn.prepare(&format!(
                "SELECT 1 FROM (
                    SELECT npc_key AS k FROM kills
                    UNION ALL SELECT npc_key FROM drops
                    UNION ALL SELECT name_key FROM creatures
                    UNION ALL SELECT npc_key FROM turnins
                    UNION ALL SELECT name_key FROM markers WHERE {thing}
                 ) WHERE k = $1 LIMIT 1",
                thing = super::keys::marker_names_a_thing(""),
            ))?;
            for m in &mut markers {
                // The article is the client's, not the creature's, so the
                // link drops it while the label on the map keeps what was
                // actually seen written above the thing's head.
                let canonical = eqlparser_core::drops::canonical_npc(&m.name);
                if has.exists(&params![key(canonical)])? {
                    m.page = Some(canonical.to_string());
                }
            }
        }

        // What forage yields here, pooled over every contributor. The empty
        // `item` row is the attempts that found nothing; see the schema for
        // why it is a row. Kept even when nothing was ever found, because
        // "foraged here, got nothing in 4 attempts" is what the page has to
        // be able to say instead of falling silent.
        let mut forage = ZoneForage::default();
        {
            let mut stmt = self.conn.prepare(
                // CAST, because PostgreSQL sums a BIGINT to `numeric` and
                // this store reads integers. SQLite does not care and would
                // have let this ship.
                "SELECT item, item_key, CAST(SUM(times) AS BIGINT) FROM forage
                 WHERE zone_key = $1
                 GROUP BY item, item_key
                 ORDER BY SUM(times) DESC, item",
            )?;
            for row in stmt
                .query_map(&params![k], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<db::Result<Vec<_>>>()?
            {
                let (item, item_key, times) = row;
                if item.is_empty() {
                    forage.empty += times as u64;
                } else {
                    forage.hits += times as u64;
                    forage.items.push(ZoneForagedItem {
                        item,
                        item_key,
                        times: times as u64,
                    });
                }
            }
        }

        Ok(Some(ZonePage {
            name: display,
            creatures,
            drops,
            chest,
            merchants,
            quests,
            forage,
            zone_short,
            markers,
        }))
    }
    /// The expansions, in release order, with how many zones each names and
    /// how many of those this site has anything about.
    /// The expansions this game has, which is one.
    ///
    /// `assets/expansions.json` is EverQuest's — 33 expansions and 390 zones —
    /// and the export refuses it here on purpose, because an expansion
    /// catalogue is a zone list and the two games do not share theirs. So the
    /// table it fills is empty and always will be.
    ///
    /// Legends is Classic and nothing else, and every zone it has belongs to
    /// it. That makes the roster the zone list: derived rather than written
    /// down again, so it cannot drift from `/zones`, and it grows on its own
    /// as the roster does. If the game ever ships a second expansion this
    /// falls back to whatever the catalogue says, which is the right way round
    /// — the derived answer is only correct while there is one.
    pub fn expansions(&self, today: &str) -> Result<Vec<ExpansionView>> {
        if self.one_expansion()? {
            let roster = self.roster_zones()?;
            let mut out = Vec::new();
            for e in self.legends_expansions(today) {
                let zones = self.legends_expansion_zones(e, &roster)?;
                out.push(ExpansionView {
                    name: e.name.to_string(),
                    sort_order: e.sort_order,
                    out: e.is_out(today),
                    released: e.released.to_string(),
                    zones: zones.len() as u64,
                    zones_known: zones.iter().filter(|z| z.known).count() as u64,
                });
            }
            return Ok(out);
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.name, e.sort_order,
                    (SELECT COUNT(*) FROM expansion_zones z
                      WHERE z.expansion = e.name),
                    (SELECT COUNT(*) FROM expansion_zones z
                      WHERE z.expansion = e.name
                        AND EXISTS (SELECT 1 FROM creatures c
                                     WHERE {cz} = {zz}))
             FROM expansions e
             ORDER BY e.sort_order, e.name",
            cz = zone_fold("c.zone_key"),
            zz = zone_fold("z.zone_key")
        ))?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok(ExpansionView {
                    name: r.get(0)?,
                    sort_order: r.get(1)?,
                    out: true,
                    // From the catalogue, which does not carry one yet. Only
                    // the synthesised single expansion has a date today.
                    released: String::new(),
                    zones: r.get::<_, i64>(2)? as u64,
                    zones_known: r.get::<_, i64>(3)? as u64,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rows)
    }
    /// The expansions this reader may see: the ones out by `today`, and the
    /// announced ones too where the store is ungated, which is an editor.
    fn legends_expansions(&self, today: &str) -> Vec<LegendsExpansion> {
        LEGENDS_EXPANSIONS
            .iter()
            .copied()
            .filter(|e| e.is_out(today) || self.show_unpublished)
            .collect()
    }

    /// Every shown roster zone, once per folded key: its name, its group, and
    /// whether anything has been seen there.
    ///
    /// The same folded key and the same hidden groups the zone list uses, so
    /// an expansion's count and `/zones`' own count cannot disagree.
    fn roster_zones(&self) -> Result<Vec<(String, String, bool)>> {
        let sql = format!(
            // The 1-or-0 inside MAX, not a bare EXISTS: the subquery matches
            // on the folded key, which is the GROUP BY expression, and
            // PostgreSQL will not read a bare EXISTS in the select list as
            // grouped -- `subquery uses ungrouped column "r.zone_key" from
            // outer query`, and the expansion page 500s.
            "SELECT MIN(r.zone), MIN(r.continent),
                    MAX(CASE WHEN EXISTS (SELECT 1 FROM creatures c
                                           WHERE {cz} = {rz})
                             THEN 1 ELSE 0 END)
               FROM zone_roster r WHERE {shown}
              GROUP BY {rz} ORDER BY MIN(r.zone)",
            rz = zone_fold("r.zone_key"),
            cz = zone_fold("c.zone_key"),
            shown = shown_groups("r.continent"),
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One Legends expansion's zones, in name order.
    ///
    /// A later expansion's are its roster group plus the zones its
    /// announcement names, once each. Classic's are every shown group no
    /// later expansion claims, less any zone a later one announced -- a
    /// zone cannot be in two expansions, and the announcement is the
    /// publisher saying which.
    fn legends_expansion_zones(
        &self,
        e: LegendsExpansion,
        roster: &[(String, String, bool)],
    ) -> Result<Vec<ExpansionZoneView>> {
        let later: Vec<&LegendsExpansion> = LEGENDS_EXPANSIONS
            .iter()
            .filter(|l| l.continent.is_some())
            .collect();
        let announced_later = |z: &str| {
            let f = |x: &str| {
                let k = key(x);
                k.strip_prefix("the ").map(str::to_string).unwrap_or(k)
            };
            later
                .iter()
                .any(|l| l.announced_zones.iter().any(|a| f(a) == f(z)))
        };
        // One zone however the source spells its article: the roster and the
        // achievements write "The Field of Bone", the announcement "Field of
        // Bone". The same rule as ZONE_FOLD, in Rust.
        let fold = |z: &str| {
            let k = key(z);
            k.strip_prefix("the ").map(str::to_string).unwrap_or(k)
        };
        let mut out: Vec<ExpansionZoneView> = Vec::new();
        for (zone, group, known) in roster {
            let mine = match e.continent {
                Some(c) => group == c,
                None => {
                    !later.iter().any(|l| l.continent == Some(group.as_str()))
                        && !announced_later(zone)
                }
            };
            if mine {
                out.push(ExpansionZoneView {
                    zone: zone.clone(),
                    known: *known,
                });
            }
        }
        let mut extra: Vec<String> = Vec::new();
        if let Some(root) = e.achievement_root {
            let mut stmt = self.conn.prepare(
                "SELECT name FROM achievement_catalogue
                  WHERE root = $1 AND name LIKE '% Traveler' ORDER BY name",
            )?;
            let names = stmt
                .query_map(&params![root], |r| r.get::<_, String>(0))?
                .collect::<db::Result<Vec<_>>>()?;
            extra.extend(
                names
                    .into_iter()
                    .filter_map(|n| n.strip_suffix(" Traveler").map(str::to_string)),
            );
        }
        extra.extend(e.announced_zones.iter().map(|a| a.to_string()));
        for a in &extra {
            if out.iter().any(|z| fold(&z.zone) == fold(a)) {
                continue;
            }
            let known: bool = self.conn.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM creatures c WHERE {cz} = {az})",
                    cz = zone_fold("c.zone_key"),
                    az = zone_fold("$1"),
                ),
                &params![key(a)],
                |r| r.get(0),
            )?;
            out.push(ExpansionZoneView {
                zone: a.clone(),
                known,
            });
        }
        out.sort_by_key(|z| fold(&z.zone));
        Ok(out)
    }

    /// Whether the catalogue is empty, so the one-expansion answer applies.
    pub fn one_expansion(&self) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM expansions", &[], |r| r.get(0))?;
        Ok(n == 0)
    }
    pub fn expansion(&self, name: &str, today: &str) -> Result<Option<ExpansionPage>> {
        // Classic, by either of its names: the label a reader is given and
        // the word the client's own column uses, which is what a link built
        // before the relabel would still carry.
        let asked = name.trim().to_lowercase();
        if self.one_expansion()? {
            let shown = self.legends_expansions(today);
            let Some(e) = shown.iter().copied().find(|e| {
                asked == e.name.to_lowercase() || asked == expansion_label(e.name).to_lowercase()
            }) else {
                return Ok(None);
            };
            let roster = self.roster_zones()?;
            let zones = self.legends_expansion_zones(e, &roster)?;
            if zones.is_empty() {
                return Ok(None);
            }
            return Ok(Some(ExpansionPage {
                name: e.name.to_string(),
                released: e.released.to_string(),
                out: e.is_out(today),
                later_out: LEGENDS_EXPANSIONS
                    .iter()
                    .any(|l| l.sort_order > e.sort_order && l.is_out(today)),
                zones,
            }));
        }
        let display: Option<String> = self
            .conn
            .query_row(
                "SELECT name FROM expansions WHERE lower(name) = $1",
                &params![name.trim().to_lowercase()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(display) = display else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT z.zone,
                    EXISTS (SELECT 1 FROM creatures c
                             WHERE {cz} = {zz})
             FROM expansion_zones z
             WHERE z.expansion = $1
             ORDER BY z.zone",
            cz = zone_fold("c.zone_key"),
            zz = zone_fold("z.zone_key")
        ))?;
        let zones = stmt
            .query_map(&params![&display], |r| {
                Ok(ExpansionZoneView {
                    zone: r.get(0)?,
                    known: r.get::<_, i64>(1)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(Some(ExpansionPage {
            name: display,
            released: String::new(),
            out: true,
            later_out: false,
            zones,
        }))
    }
    /// Every achievement, from the client's table and from what was seen.
    ///
    /// The two sources answer different questions and are folded onto one
    /// list. The client's table says what exists — 6,574 of them, with
    /// points, a category path and the components each is made of. A log
    /// says which of them somebody announced completing, and occasionally
    /// names one the catalogue does not, which is kept rather than dropped:
    /// it means the catalogue is stale or the name differs, and both are
    /// worth seeing.
    /// The release order of every expansion, by name, for sorting things
    /// whose categories are expansion names — achievements and AA both.
    ///
    /// From the spells table, which carries the client's own numbering, so
    /// the order is the game's rather than a catalogue's guess. Names the
    /// client does not know sort last.
    /// The achievement keys belonging to hidden zone groups.
    ///
    /// `<Zone> Traveler` for every zone in one, and `<Group> Explorer` for
    /// the group itself. Derived from `HIDDEN_ZONE_GROUPS` and the roster so
    /// that hiding a group is a single edit and the zone list and the
    /// achievement list cannot come to disagree about what is hidden.
    pub(super) fn hidden_zone_achievements(&self) -> Result<std::collections::BTreeSet<String>> {
        let mut out = std::collections::BTreeSet::new();
        for (_, explorer) in HIDDEN_ZONE_GROUPS {
            out.insert(key(&format!("{explorer} Explorer")));
        }
        let list = HIDDEN_ZONE_GROUPS
            .iter()
            .map(|(c, _)| format!("'{}'", c.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT zone FROM zone_roster WHERE continent IN ({list})"
        ))?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            out.insert(key(&format!("{} Traveler", row?)));
        }
        Ok(out)
    }
    pub fn expansion_order(&self) -> Result<BTreeMap<String, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT expansion, MIN(expansion_order) FROM spells
              WHERE expansion <> '' AND expansion_order > 0
              GROUP BY expansion",
        )?;
        let mut out = BTreeMap::new();
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, order) = row?;
            out.insert(name, order);
        }
        Ok(out)
    }
    /// Every zone whose shortname is known, as (game, display name,
    /// shortname).
    ///
    /// The shortname is what the client calls a zone in its own files —
    /// gukbottom for the Ruins of Old Guk — and it is learned from logs
    /// rather than shipped: nothing in the client states the pair. Only the
    /// zones somebody has actually stood in have one.
    pub fn zone_shortnames(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(zone), MIN(zone_short) FROM zone_shortnames
             WHERE zone_short <> '' GROUP BY zone_key",
        )?;
        let v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// The zone a shortname refers to, or nothing.
    pub fn zone_by_short(&self, short: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT MIN(zone) FROM zone_shortnames
                 WHERE zone_short = $1",
                &params![short.trim().to_lowercase()],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }
    /// Every zone key that has a page.
    pub fn zone_page_keys(&self) -> Result<std::collections::BTreeSet<String>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT k FROM ({ZONE_KEYS}) WHERE k <> ''"
        ))?;
        let v = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<std::collections::BTreeSet<_>>>()?;
        Ok(v)
    }

    /// The same set, narrowed to the keys the caller is going to ask about.
    /// See [`Store::item_pages_among`] for why the filter sits outside the
    /// union rather than inside its arms.
    pub fn zone_pages_among(
        &self,
        wanted: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeSet<String>> {
        if wanted.is_empty() {
            return Ok(Default::default());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT k FROM ({ZONE_KEYS}) q WHERE k <> '' AND k IN ({holes})",
            holes = crate::store::keys::holes(1, wanted.len()),
        ))?;
        let args: Vec<db::Val> = wanted.iter().map(|k| db::Val::from(k.as_str())).collect();
        let v = stmt
            .query_map(&args, |r| r.get::<_, String>(0))?
            .collect::<db::Result<std::collections::BTreeSet<_>>>()?;
        Ok(v)
    }
    /// What level the creatures are, per zone, for the zones anybody has
    /// considered anything in.
    ///
    /// Derived from [`Self::zones`] rather than from a query of its own. The
    /// aggregation there is not simple -- four unioned arms, a fold that
    /// merges "The Innothule Swamp" onto "Innothule Swamp", and a sum and a
    /// count carried separately so the mean survives that fold -- and a
    /// second copy of it would be a second number for the same question,
    /// free to drift from the one on the zone list until somebody noticed
    /// the page and the API disagreed. One query, one answer.
    ///
    /// Keyed on the display name, because that is what a caller holds: the
    /// wanted list names an item's zones and nothing in it carries a key.
    ///
    /// Zones with no levels on file are absent rather than present and
    /// empty. Nobody has considered anything there, which is not the same as
    /// a zone full of level 1 creatures, and a caller sorting on this should
    /// have to decide where "unknown" goes.
    pub fn zone_levels(&self) -> Result<std::collections::BTreeMap<String, ZoneLevels>> {
        Ok(self
            .zones()?
            .into_iter()
            .filter_map(|z| z.levels.map(|l| (z.name, l)))
            .collect())
    }

    pub fn zones(&self) -> Result<Vec<ZoneSummary>> {
        let mut stmt = self.conn.prepare(
            // The roster is unioned in so the list is the game's zones and
            // not only the ones somebody has walked into. A roster zone with
            // no rows behind it contributes zeroes and still gets a line —
            // "36 zones" says nothing, "36 of 92" says a great deal.
            //
            // Grouped on the folded key, because the achievement and the log
            // do not always agree about the article: the roster says "The
            // Innothule Swamp" and a log says "Innothule Swamp", and
            // ungrouped that is one place listed twice — once with data and
            // once as a stub. Only the article is folded; "Clan Crushbone"
            // against "Crushbone" needs somebody to write the pair down.
            // The level columns ride in as a fourth branch of the same
            // union. `lo` and `hi` are NULL in the other three rather than
            // zero: a padding zero would win MIN and put every zone's floor
            // at level 0, which is a level no creature in the game is.
            //
            // The sum and the count travel separately so the mean survives
            // the fold — `zone_fold` can merge two keys into one row, and
            // averaging two averages is not the average.
            &format!(
                "SELECT MIN(zone), MAX(creatures), MAX(kills), MAX(items),
                    COALESCE(MAX(continent), ''),
                    MIN(lo), MAX(hi), CAST(SUM(lsum) AS BIGINT), CAST(SUM(lcount) AS BIGINT),
                MAX(lseen) FROM (
                SELECT zone_key, MIN(zone) AS zone, COUNT(DISTINCT name_key) AS creatures,
                       CAST(SUM(kills) AS BIGINT) AS kills, 0 AS items, '' AS continent,
                       -- Typed, because the level arm below supplies a
                       -- bigint and two untyped NULLs in a row resolve to
                       -- text before it is reached. Naming it in the first
                       -- arm settles the column for all four.
                       CAST(NULL AS BIGINT) AS lo, CAST(NULL AS BIGINT) AS hi,
                       0 AS lsum, 0 AS lcount, 0 AS lseen
                  FROM creatures GROUP BY zone_key
                UNION ALL
                SELECT zone_key, MIN(zone), 0, 0, COUNT(DISTINCT item_key), '',
                       NULL, NULL, 0, 0, 0
                  FROM drop_places GROUP BY zone_key
                UNION ALL
                SELECT zone_key, zone, 0, 0, 0, continent, NULL, NULL, 0, 0, 0
                  FROM zone_roster WHERE {shown}
                UNION ALL
                -- One row per creature-and-level pair, deduplicated first:
                -- `considers` is per contributor, so two people who
                -- considered the same orc would otherwise weight it twice.
                --
                -- Joined on the creature's name alone, because that is the
                -- only key `considers` has -- a level is read from a consider
                -- line and the line does not say where the player was
                -- standing. A name in two zones lends its levels to both,
                -- which is the same join the zone page's own creature list
                -- already makes.
                SELECT zone_key, MIN(zone), 0, 0, 0, '',
                       MIN(level), MAX(level), CAST(SUM(level) AS BIGINT), COUNT(*),
                       COUNT(DISTINCT name_key)
                  FROM (SELECT DISTINCT c.zone_key AS zone_key, c.zone AS zone,
                               c.name_key AS name_key,
                               cc.level AS level
                          FROM creatures c
                          JOIN consider_levels cc
                            ON cc.creature_key = c.name_key)
                 GROUP BY zone_key
             )
             GROUP BY {fold}
             ORDER BY MAX(kills) DESC, MAX(items) DESC, MIN(zone) ASC",
                fold = zone_fold("zone_key"),
                shown = shown_groups("continent")
            ),
        )?;
        let v = stmt
            .query_map(&[], |r| {
                let count: i64 = r.get(8)?;
                Ok(ZoneSummary {
                    name: r.get(0)?,
                    creatures: r.get(1)?,
                    kills: r.get(2)?,
                    items: r.get(3)?,
                    visited: r.get::<_, i64>(1)? > 0 || r.get::<_, i64>(3)? > 0,
                    continent: r.get::<_, String>(4)?,
                    levels: match (r.get::<_, Option<i64>>(5)?, r.get::<_, Option<i64>>(6)?) {
                        (Some(low), Some(high)) if count > 0 => Some(ZoneLevels {
                            low: low as u32,
                            high: high as u32,
                            mean: r.get::<_, i64>(7)? as f64 / count as f64,
                            creatures: r.get(9)?,
                        }),
                        _ => None,
                    },
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// The name of every zone the site has a page for, and nothing else.
    ///
    /// The same set [`Store::zones`] returns, asked without the rollup.
    /// `/achievements` wants it to turn "Visit Befallen" in an achievement's
    /// prose into a link, and was calling `zones()` --- which counts distinct
    /// creatures per zone, sums kills, and joins `consider_levels` to every
    /// creature to derive a level band --- and then reading `.name` off each
    /// row and throwing the rest away. 90ms on eqldb-dev against 10ms for
    /// this.
    ///
    /// # Why dropping the fourth arm cannot change the set
    ///
    /// `zones()` unions four sources and groups on the folded key. The
    /// fourth is `creatures` joined to `consider_levels`, so every key it
    /// contributes is a key the first arm already contributed, and the
    /// `zone` it carries is read off the same `creatures` rows --- it can
    /// neither add a group nor win `MIN(zone)` inside one. The other three
    /// are here unchanged, fold and roster filter included.
    ///
    /// `zone_names_are_the_names_zones_gives` holds the two together, on
    /// both engines.
    pub fn zone_names(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(zone) FROM (
                SELECT zone_key, MIN(zone) AS zone FROM creatures GROUP BY zone_key
                UNION ALL
                SELECT zone_key, MIN(zone) FROM drop_places GROUP BY zone_key
                UNION ALL
                SELECT zone_key, zone FROM zone_roster WHERE {shown}
             )
             GROUP BY {fold}
             ORDER BY MIN(zone) ASC",
            fold = zone_fold("zone_key"),
            shown = shown_groups("continent"),
        ))?;
        let v = stmt
            .query_map(&[], |r| r.get(0))?
            .collect::<db::Result<Vec<String>>>()?;
        Ok(v)
    }
}
