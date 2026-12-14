//! Creatures: the bestiary, and where the count comes from.
//!
//! A creature has a page from six sources plus a folded expression
//! over the Hunter achievements, and 208 of the 911 pages exist only
//! because an achievement names them — nobody has met those. Any count
//! that asks a narrower question than `npc_page_keys` disagrees with
//! the list it links to, which is how the front page came to say 571
//! while 899 pages answered.
//!
//! The article is the other trap. The parser strips it when it records
//! a consider and `key()` at ingest does not, so the stored keys are
//! not consistent about it and `creature_key` is applied on the way
//! out rather than the way in.

use super::*;

impl Store {
    /// Everything known about one creature, across every place it was met.
    ///
    /// `difficulty` narrows the loot to one tier; `None` pools every tier,
    /// which is the default because most creatures only appear at one.
    /// Every zone this creature stands in, most-killed first.
    ///
    /// The list a bare `/npc/{name}` uses to decide whether it is a page or a
    /// question. One zone and it is the page; several and the reader picks,
    /// because the site has no evidence that a name in two places is one
    /// creature -- and where it has evidence, it is often evidence of the
    /// opposite: `a goblin warrior` measures 94-224 health in Misty Thicket
    /// and 995-1,340 in Najena.
    ///
    /// Only zones with a creature row. A name known solely from a kill line
    /// or a Hunter achievement has no zone at all, and comes back empty --
    /// which the caller reads as "one page, no zone", the behaviour it had
    /// before there were zone pages.
    pub fn creature_zones(&self, name: &str) -> Result<Vec<(String, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(zone), CAST(SUM(kills) AS BIGINT) FROM creatures
              WHERE name_key = $1 AND zone <> ''
              GROUP BY zone_key ORDER BY SUM(kills) DESC, MIN(zone), zone_key",
        )?;
        let v = stmt
            .query_map(&params![creature_key(name)], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// One creature, in one zone where a zone is given.
    ///
    /// The zone is part of the creature's identity now, not a filter on it.
    /// `a goblin warrior` measures 94-224 health in Misty Thicket and
    /// 995-1,340 in Najena, and `Tentacle Terror` in Najena casts spells that
    /// `a tentacle terror` in Unrest never casts — one page pooling those was
    /// describing two creatures at once, and its health range, loot and
    /// melee were the union of both.
    ///
    /// `None` for the zone still answers, pooled, which is what a link that
    /// does not know where it means resolves to: an item's drop row knows the
    /// zone, a quest's prose does not.
    ///
    /// What cannot be scoped is said plainly rather than faked. Levels come
    /// from consider lines, which do not say where the player was standing;
    /// kills from the `kills` table, which has no zone either. Those stay
    /// whole-creature facts and the page labels them as such.
    pub fn creature(
        &self,
        name: &str,
        zone: Option<&str>,
        difficulty: Option<u8>,
        ruleset: Option<&str>,
    ) -> Result<Option<CreaturePage>> {
        // `creature_key`, which folds the article off. This used to be
        // `key()` and the comment here explained why: the stored keys were
        // inconsistent about the article, because the parser folded it on a
        // consider and the ingest did not, so folding the input found
        // nothing for the creatures whose stored key kept its "a ". That was
        // true and it was a symptom. The ingest now keys every creature
        // reference on the identity, so there is one convention and this can
        // ask in it — which is also what lets a name that arrives *with* an
        // article, from a walkthrough or a faction line, reach the page.
        let k = creature_key(name);
        // Empty where no zone was asked for, so the same statement serves
        // both. Interpolated rather than bound because it has to disappear
        // entirely for the pooled case, and a bound parameter cannot.
        let zk = zone.map(key).unwrap_or_default();
        let in_zone = |col: &str| -> String {
            if zk.is_empty() {
                String::new()
            } else {
                format!(" AND {col} = '{}'", zk.replace('\'', "''"))
            }
        };
        let rs = ruleset_filter("d.", ruleset);
        let display: Option<String> = self
            .conn
            .query_row(
                &format!(
                    "SELECT name FROM (
                    SELECT npc AS name FROM kills WHERE npc_key=$1
                    UNION ALL SELECT npc FROM drops WHERE npc_key=$1
                    UNION ALL SELECT name FROM creatures WHERE name_key=$1
                    -- Somebody you trade with rather than fight. Crusader
                    -- Iktra has never been killed and never will be, but the
                    -- page still has something to say about her: what she
                    -- takes and what it is worth. Leaving her out made every
                    -- quest page's link to its own giver a dead end.
                    UNION ALL SELECT npc FROM turnins WHERE npc_key=$1
                    -- Somebody you walked up to. A cartographer marker is a
                    -- hail, a /loc and a /who, which is evidence the thing
                    -- exists and where it stands — and a guildmaster or a
                    -- merchant is never killed, so nothing else here will
                    -- ever name them. Same reasoning as the turn-in line
                    -- above, one step further out.
                    --
                    -- Zone lines are excluded: a line is a place on a map
                    -- rather than a thing standing in one, and giving it a
                    -- creature page would file `Zone Line: sro` in the
                    -- bestiary.
                    UNION ALL SELECT name FROM markers
                              WHERE name_key=$1 AND {thing}
                    -- Something the game says is worth hunting. A
                    -- `Hunter of <Zone>` achievement enumerates a zone's
                    -- named mobs, and it is the only enumeration of them
                    -- Legends has: 268 creatures across 46 achievements, of
                    -- which 28 had ever been killed by anybody here. The
                    -- other 240 existed as unlinkable text and nothing else.
                    --
                    -- The same split as the factions and the zone roster. A
                    -- catalogue says what exists and evidence says what
                    -- happened; a page that waits for evidence answers 404
                    -- for everything the game has and nobody has reached.
                    UNION ALL SELECT {shown}
                              FROM achievements a JOIN achievement_requirements r
                                     ON r.contributor = a.contributor
                                    AND r.name_key = a.name_key
                              WHERE a.name LIKE 'Hunter of %' AND {fold} = $1
                 )
                 -- Longest first, not whichever row came out of the union
                 -- first. Every row here is a spelling of the same creature —
                 -- they all matched one key — and the longest is the one that
                 -- kept the client's article: `a ghoul` over `ghoul`. The
                 -- article is evidence that the game uses one, and its
                 -- absence on a given line is evidence of nothing.
                 ORDER BY length(name) DESC LIMIT 1",
                    // Folded with its capitals kept for display and folded
                    // again in lower case to match the key. SQLite's LIKE is
                    // case-insensitive over ASCII, so one expression does
                    // both jobs; taking the lowered form for the name gave
                    // 240 pages titled "ashenpaw".
                    shown = creature_fold("trim(r.requirement)"),
                    fold = creature_fold(&sql_key("r.requirement")),
                    thing = marker_names_a_thing(""),
                ),
                &params![k],
                |r| r.get(0),
            )
            .optional()?;
        let Some(display) = display else {
            return Ok(None);
        };

        // Two tallies of one thing, and they are not the same thing.
        //
        // `kills` is every death the parser saw. `creatures` is the deaths it
        // could file against a place, which is fewer: across the bestiary
        // today it is 61,386 against 61,302, and 31 creatures differ by
        // between 4 and 15. A death the log recorded before it said which
        // zone you were in, or one the export left out of the bestiary as a
        // summoned pet, is in the first number and not the second.
        //
        // A zone page can only mean the second — `kills` has no zone column —
        // so it counts from `creatures` and the two can never disagree there.
        // A pooled page keeps the whole tally, and carries the shortfall so
        // the page can say why its places do not add up to its header
        // instead of leaving a reader to find the gap themselves.
        let placed: u64 = self.conn.query_row(
            &format!(
                "SELECT COALESCE(CAST(SUM(kills) AS BIGINT), 0) FROM creatures
                  WHERE name_key = $1{}",
                in_zone("zone_key")
            ),
            &params![k],
            |r| r.get::<_, i64>(0),
        )? as u64;
        let kills: u64 = if zk.is_empty() {
            self.conn.query_row(
                "SELECT COALESCE(CAST(SUM(kills) AS BIGINT), 0) FROM kills WHERE npc_key = $1",
                &params![k],
                |r| r.get::<_, i64>(0),
            )? as u64
        } else {
            placed
        };
        // The whole creature's shortfall, wherever this page is scoped.
        //
        // A zone page shows it only when this zone is the creature's *only*
        // zone — then the two views are the same page and hiding 15 deaths
        // would simply lose them. Where a creature stands in several zones
        // the unplaced ones cannot be attributed to any of them, so they are
        // stated once, on the pooled page, rather than repeated on each.
        //
        // Saturating, not subtracting: `creatures` can exceed `kills` where a
        // bundle carried a profile and no tally, and a page reporting "-3
        // unplaced" would be reporting a bug as a fact.
        let whole_tally: u64 = self.conn.query_row(
            "SELECT COALESCE(CAST(SUM(kills) AS BIGINT), 0) FROM kills WHERE npc_key = $1",
            &params![k],
            |r| r.get::<_, i64>(0),
        )? as u64;
        let whole_placed: u64 = self.conn.query_row(
            "SELECT COALESCE(CAST(SUM(kills) AS BIGINT), 0) FROM creatures WHERE name_key = $1",
            &params![k],
            |r| r.get::<_, i64>(0),
        )? as u64;
        let only_zone = self.conn.query_row(
            "SELECT COUNT(DISTINCT zone_key) FROM creatures
              WHERE name_key = $1 AND zone <> ''",
            &params![k],
            |r| r.get::<_, i64>(0),
        )? <= 1;
        let unplaced = if zk.is_empty() || only_zone {
            whole_tally.saturating_sub(whole_placed)
        } else {
            0
        };

        // One row per place-and-difficulty, because a creature in a group
        // instance at tier 3 is not the same fight as the open-world one.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(zone), mode, difficulty,
                    CAST(SUM(kills) AS BIGINT), CAST(SUM(deaths_to_it) AS BIGINT),
                    CAST(SUM(health_samples) AS BIGINT),
                    MIN(health_min), MAX(health_max), MAX(max_hit),
                    MIN(first_seen), MAX(last_seen),
                    COUNT(DISTINCT contributor), MIN(health_median)
             FROM creatures WHERE name_key = $1{zone}
             GROUP BY zone_key, mode, difficulty
             ORDER BY SUM(kills) DESC, zone_key, mode, difficulty",
            zone = in_zone("zone_key")
        ))?;
        let places = stmt
            .query_map(&params![k], |r| {
                let contributors = r.get::<_, i64>(11)? as u64;
                Ok(CreaturePlace {
                    zone: r.get(0)?,
                    mode: r.get(1)?,
                    difficulty: r.get(2)?,
                    kills: r.get::<_, i64>(3)? as u64,
                    deaths_to_it: r.get::<_, i64>(4)? as u64,
                    health_samples: r.get::<_, i64>(5)? as u64,
                    health_min: r.get::<_, i64>(6)? as u64,
                    health_max: r.get::<_, i64>(7)? as u64,
                    max_hit: r.get::<_, i64>(8)? as u64,
                    first_seen: r.get(9)?,
                    last_seen: r.get(10)?,
                    contributors,
                    // Medians do not merge. With one contributor the stored
                    // median is that contributor's own and can be shown; with
                    // several, the honest answer is the range and no middle.
                    health_median: if contributors == 1 {
                        Some(r.get::<_, i64>(12)? as u64)
                    } else {
                        None
                    },
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Per difficulty and stance, not per character and level.
        //
        // A row used to be one character at one level in one stance, which
        // gave a table of a dozen near-identical lines with a player's name
        // down the side. What a reader wants is what this creature does, and
        // the difficulty is the axis it varies on — the same axis the loot
        // above is already split by.
        //
        // Rows were kept apart in the first place because how often a
        // creature lands a hit is as much about the armour in front of it as
        // about the creature. That is still true and pooling makes it an
        // average over whoever fought it, which is what the figure now is.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT mode, difficulty, stance, CAST(SUM(swings) AS BIGINT),
                    CAST(SUM(hits) AS BIGINT), CAST(SUM(misses) AS BIGINT),
                    CAST(SUM(avoided) AS BIGINT), CAST(SUM(damage) AS BIGINT), MAX(max_hit)
             FROM creature_melee WHERE name_key = $1{zone}
             GROUP BY mode, difficulty, stance
             ORDER BY difficulty, mode, SUM(swings) DESC, stance",
            zone = in_zone("zone_key")
        ))?;
        let melee = stmt
            .query_map(&params![k], |r| {
                Ok(MeleeRow {
                    mode: r.get(0)?,
                    difficulty: r.get::<_, i64>(1)?.max(0) as u8,
                    stance: r.get(2)?,
                    swings: r.get::<_, i64>(3)? as u64,
                    hits: r.get::<_, i64>(4)? as u64,
                    misses: r.get::<_, i64>(5)? as u64,
                    avoided: r.get::<_, i64>(6)? as u64,
                    damage: r.get::<_, i64>(7)? as u64,
                    max_hit: r.get::<_, i64>(8)? as u64,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // What it cast. Pooled across contributors the way melee is; the
        // damage floor only over rows that saw a hit, since a row with none
        // states 0. The spells by that name come along so the page can link
        // one, or say plainly that the name is several.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT mode, difficulty, MAX(spell),
                    CAST(SUM(casts) AS BIGINT), CAST(SUM(hits) AS BIGINT),
                    COALESCE(MIN(CASE WHEN hits > 0 THEN damage_min END), 0),
                    MAX(damage_max), MAX(element),
                    CAST(SUM(ticks) AS BIGINT), CAST(SUM(tick_damage) AS BIGINT),
                    COALESCE((SELECT string_agg(CAST(s.id AS TEXT), ',' ORDER BY s.id)
                                FROM spells s WHERE s.name_key = c.spell_key), '')
             FROM creature_casts c WHERE name_key = $1{zone}
             GROUP BY mode, difficulty, spell_key
             ORDER BY difficulty, mode,
                      SUM(casts) + SUM(hits) + SUM(ticks) DESC, spell_key",
            zone = in_zone("zone_key")
        ))?;
        let casts = stmt
            .query_map(&params![k], |r| {
                let n = |i: usize| -> db::Result<u64> { Ok(r.get::<_, i64>(i)?.max(0) as u64) };
                let ids: String = r.get(10)?;
                Ok(CastRow {
                    mode: r.get(0)?,
                    difficulty: r.get::<_, i64>(1)?.max(0) as u8,
                    spell: r.get(2)?,
                    casts: n(3)?,
                    hits: n(4)?,
                    damage_min: n(5)?,
                    damage_max: n(6)?,
                    element: r.get(7)?,
                    ticks: n(8)?,
                    tick_damage: n(9)?,
                    spell_ids: ids.split(',').filter_map(|i| i.parse().ok()).collect(),
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        let encounter: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM raid_encounters WHERE creature_key = $1)",
            &params![k],
            |r| r.get(0),
        )?;

        // Grouped by base item, with the grades underneath. A creature that
        // drops five grades of one sword drops one sword, five ways; listing
        // them flat buries the other things it drops under a wall of the same
        // name.
        // Difficulty lives on drop_places, so narrowing means requiring a
        // matching place row rather than filtering the drop itself.
        //
        // It used to read `drop_zones`, whose `difficulty` column was added
        // by a migration and never filled: every one of its 19,913 rows held
        // 0, so this filter could only ever match tier 0 and the selector
        // below never rendered at all. `drop_places` carries the tier the
        // client actually reported.
        let tier_filter = match difficulty {
            Some(_) => "AND EXISTS (SELECT 1 FROM drop_places z
                          WHERE z.contributor = d.contributor AND z.item_key = d.item_key AND z.npc_key = d.npc_key
                            AND z.difficulty = $2)",
            None => "",
        };
        // Two sources for one question, because only one of them can answer
        // it per zone. `drops` is the pooled tally and carries the dates and
        // the contributor count; `drop_places` is the same loot split by
        // where it fell, and is the only place a per-zone `looted` exists.
        //
        // A zone page has to use the second or it prints the whole
        // creature's loot under one zone's kill count -- 11 kills in Unrest
        // against every Najena drop as well, which reads as a drop rate and
        // is not one. The dates come back off `drops` for the same base,
        // which is a fact about the item rather than about the place.
        let sql = if zk.is_empty() {
            format!(
                "SELECT MIN(d.item), d.base_key, string_agg(d.zones, '|'),
                    CAST(SUM(d.looted) AS BIGINT),
                    CAST(SUM(d.quantity) AS BIGINT), MIN(d.first_seen), MAX(d.last_seen),
                    COUNT(DISTINCT d.contributor)
             FROM drops d WHERE d.npc_key = $1 {tier_filter}{rs}
             GROUP BY d.base_key ORDER BY SUM(d.looted) DESC, MIN(d.item) ASC, d.base_key"
            )
        } else {
            let tier_here = match difficulty {
                Some(_) => "AND p.difficulty = $2",
                None => "",
            };
            format!(
                "SELECT (SELECT MIN(d.item) FROM drops d
                       WHERE d.npc_key = $1 AND d.base_key = p.base_key),
                    p.base_key, MIN(p.zone), CAST(SUM(p.looted) AS BIGINT),
                    CAST(SUM(p.quantity) AS BIGINT),
                    (SELECT MIN(d.first_seen) FROM drops d
                      WHERE d.npc_key = $1 AND d.base_key = p.base_key),
                    (SELECT MAX(d.last_seen) FROM drops d
                      WHERE d.npc_key = $1 AND d.base_key = p.base_key),
                    COUNT(DISTINCT p.contributor)
             FROM drop_places p
             WHERE p.npc_key = $1{zone} {tier_here}
             GROUP BY p.base_key ORDER BY SUM(p.looted) DESC, MIN(p.base_key) ASC",
                zone = in_zone("p.zone_key")
            )
        };
        let mut stmt = self.conn.prepare(&sql)?;
        let tier = difficulty.unwrap_or(0);
        let bind: Vec<db::Val> = match difficulty {
            Some(_) => params![k, tier].into(),
            None => params![k].into(),
        };
        let mut drops = stmt
            .query_map(&bind, |r| {
                let zones: Option<String> = r.get(2)?;
                Ok((
                    r.get::<_, String>(1)?,
                    CreatureDrop {
                        item: split_variant(&r.get::<_, String>(0)?).0,
                        zones: split_zones(zones.as_deref().unwrap_or_default()),
                        looted: r.get::<_, i64>(3)? as u64,
                        quantity: r.get::<_, i64>(4)? as u64,
                        first_seen: r.get(5)?,
                        last_seen: r.get(6)?,
                        contributors: r.get::<_, i64>(7)? as u64,
                        grades: Vec::new(),
                    },
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Which grades the creature rolled.
        //
        // This used to come from grouping the rows by `tier`, because a
        // graded drop was its own row. It is not any more: the parser files
        // an item under its own name and carries the grades as counts
        // alongside, so every row is tier 0 and that grouping now collapses
        // to one entry saying nothing. The `grades` column is where the
        // breakdown lives, and the old grouping stays as the fallback for a
        // contributor whose rows predate it.
        let sql = format!(
            "SELECT d.base_key, d.tier, CAST(SUM(d.looted) AS BIGINT),
                    CAST(SUM(d.quantity) AS BIGINT), MAX(d.last_seen),
                    string_agg(d.grades, ',')
             FROM drops d WHERE d.npc_key = $1 {tier_filter}{rs}
             GROUP BY d.base_key, d.tier ORDER BY d.tier ASC, d.base_key"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut by_base: std::collections::HashMap<String, Vec<DropGrade>> =
            std::collections::HashMap::new();
        let rows = stmt.query_map(&bind, |r| {
            Ok((
                r.get::<_, String>(0)?,
                DropGrade {
                    tier: r.get(1)?,
                    looted: r.get::<_, i64>(2)? as u64,
                    quantity: r.get::<_, i64>(3)? as u64,
                    last_seen: r.get(4)?,
                },
                r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            ))
        })?;
        for row in rows {
            let (base, g, packed) = row?;
            let parsed = parse_grades(&packed, g.last_seen);
            if parsed.is_empty() {
                by_base.entry(base).or_default().push(g);
            } else {
                by_base.entry(base).or_default().extend(parsed);
            }
        }
        // One creature can yield the same grade on two rows — two servers, or
        // two rulesets — so they are summed rather than listed twice.
        for gs in by_base.values_mut() {
            let mut by_tier: std::collections::BTreeMap<u8, DropGrade> =
                std::collections::BTreeMap::new();
            for g in gs.drain(..) {
                let e = by_tier.entry(g.tier).or_insert(DropGrade {
                    tier: g.tier,
                    looted: 0,
                    quantity: 0,
                    last_seen: 0,
                });
                e.looted += g.looted;
                e.quantity += g.quantity;
                e.last_seen = e.last_seen.max(g.last_seen);
            }
            gs.extend(by_tier.into_values());
        }
        for (base, d) in &mut drops {
            d.grades = by_base.remove(base).unwrap_or_default();
        }
        let drops: Vec<CreatureDrop> = drops.into_iter().map(|(_, d)| d).collect();

        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT z.difficulty FROM drop_places z
             WHERE z.npc_key = $1 ORDER BY z.difficulty",
        )?;
        let difficulties = stmt
            .query_map(&params![&*k], |r| r.get::<_, u8>(0))?
            .collect::<db::Result<Vec<u8>>>()?;

        let faction = self.faction_for_creature(&display)?;
        let turnins = self.turnins_for_npc(&display)?;
        let considered = self
            .conn
            .query_row(
                "SELECT levels, rare, considers, raid FROM considers
                 WHERE creature_key = $1",
                &params![key(&display)],
                |r| {
                    Ok(ConsiderView {
                        levels: serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default(),
                        rare: r.get::<_, i64>(1)? != 0,
                        raid: r.get::<_, i64>(3)? != 0,
                        considers: r.get::<_, i64>(2)?.max(0) as u64,
                    })
                },
            )
            .optional()?;
        let spawn = self.spawn_rule(&display)?;
        // Matched on the name as the achievement writes it and as the log
        // does — the achievement keeps the article ("a froglok priest") and
        // the bestiary drops it, so both spellings are asked for.
        //
        // The requirements are read here rather than walked by the database.
        // `json_each` is SQLite's, and it also only ever saw half of what the
        // column can hold: a requirement is stored either as a bare string or
        // as an object carrying whether the client marked it optional, and
        // `r.requirement` on the object form is the object. All 51 Hunter rows are
        // the string form today, so nothing was wrong on this page -- but the
        // shape that would have broken it is already stored elsewhere in the
        // same column. `AchievementRequirement::parse` knows both.
        let mut hunt = self.conn.prepare(
            "SELECT name, requirements FROM achievements
              WHERE name LIKE 'Hunter of %' ORDER BY name",
        )?;
        let want = [display.trim().to_lowercase(), k.to_string()];
        let mut hunters: Vec<String> = hunt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?
            .into_iter()
            .filter(|(_, req)| {
                crate::store::types::AchievementRequirement::parse(req)
                    .iter()
                    .any(|r| want.iter().any(|w| r.text.to_lowercase() == *w))
            })
            .map(|(name, _)| name)
            .collect();
        // DISTINCT, as it was: `achievements` is keyed on the contributor, so
        // one achievement named by two of them is two rows.
        hunters.dedup();
        // Where somebody actually stood next to it. Joined through the zone
        // name table because a marker knows only the archive it belongs to,
        // and the page wants the zone as a player names it.
        //
        // Grouped by the marker rather than the name so the Plane of Hate
        // does not appear twice: its Solo and group forms share an archive,
        // so the join finds both display names for one position. MIN takes
        // the shorter, which is the base name in every case the suffix is a
        // qualifier.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(z.zone), m.x, m.y, MIN(m.z), MIN(m.role), MIN(m.kind)
             FROM markers m
             JOIN zone_shortnames z
               ON z.zone_short = m.zone_short
             WHERE m.name_key = $1 AND {placed}
             GROUP BY m.zone_short, m.x, m.y
             ORDER BY 1, m.x, m.y, m.zone_short",
            placed = marker_is_not_superseded("m."),
        ))?;
        let markers = stmt
            .query_map(&params![k], |r| {
                Ok(CreatureMarker {
                    zone: r.get(0)?,
                    x: r.get(1)?,
                    y: r.get(2)?,
                    z: r.get(3)?,
                    role: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    kind: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Every kill that had a `/loc` beside it, in the order they happened.
        // Deliberately not grouped, averaged or deduped: two readings at one
        // place are two sightings, and whether a cluster is one wandering
        // spawn or several spawn points is not a question this can answer --
        // the answer changes as more arrive.
        // The shortname falls back to the zone's own pairing. The parser
        // stamps each reading with whatever it knew at that moment, and it
        // does not always know: two of the first eleven spots arrived blank
        // in zones that were paired -- one `froglok gaz knight` in The City of
        // Guk carried `guktop` and the other carried nothing, from the same
        // zone in the same log. Taking the pairing here rather than trusting
        // the stamp costs nothing and is the same answer `zone_shortnames`
        // gives the zone page.
        let mut stmt = self.conn.prepare(
            "SELECT sp.zone,
                    CASE WHEN sp.zone_short <> '' THEN sp.zone_short
                         ELSE COALESCE((SELECT MIN(z.zone_short)
                                        FROM zone_shortnames z
                                        WHERE z.zone_key = sp.zone_key), '')
                    END,
                    sp.x, sp.y, sp.z, sp.gap, sp.at
             FROM creature_spots sp
             WHERE sp.name_key = $1
             ORDER BY sp.at",
        )?;
        let spots = stmt
            .query_map(&params![k], |r| {
                Ok(CreatureKillSpot {
                    zone: r.get(0)?,
                    zone_short: r.get(1)?,
                    x: r.get(2)?,
                    y: r.get(3)?,
                    z: r.get(4)?,
                    gap: r.get(5)?,
                    at: r.get(6)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // The page's own zone, not the one asked for: a link with no zone
        // resolves to the pooled page, and a note is written about a page.
        let page_zone = zone
            .and_then(|_| places.first().map(|pl| pl.zone.clone()))
            .unwrap_or_default();
        let note = self.npc_note(&display, &page_zone)?;

        Ok(Some(CreaturePage {
            id: npc_id(&display),
            note,
            name: display,
            // Which zone this page is about, spelt the way the rows spell it
            // rather than the way the URL did. The slug comes in lowercased
            // and echoing it back put "In najena" in the header.
            //
            // `None` where there are no rows to spell it from, rather than
            // the empty string `unwrap_or_default` gave: the header renders
            // `In <zone>` as a link, and an empty name built the address
            // `/zone/`, which is the one address in the zone section that
            // cannot resolve. `/npc/the_steamfont_mountains/giant_rat` was
            // the single 404 of 10,560 crawled pages for exactly this.
            //
            // Dropping the line costs nothing here. It says which of several
            // same-named creatures the page is, and a page with no rows at
            // all -- this one says "No creature profile on file" and "0
            // kills on file" -- has nothing to be distinguished from.
            unplaced,
            zone: zone.and_then(|_| {
                places
                    .first()
                    .map(|pl| pl.zone.clone())
                    .filter(|z| !z.is_empty())
            }),
            kills,
            markers,
            spots,
            places,
            melee,
            casts,
            encounter,
            drops,
            faction,
            turnins,
            considered,
            spawn,
            hunters,
            difficulties,
            difficulty,
        }))
    }
    /// How a creature comes back, with the game's default already applied.
    ///
    /// The default is resolved here rather than on the page so that every
    /// reader gets the same answer: a timed creature with no number of its own
    /// takes the ordinary timer, and the view is told which of the two it got
    /// through `seconds_is_default`. A page that had to work that out itself
    /// would be a second place for the rule to drift.
    pub fn spawn_rule(&self, creature: &str) -> Result<Option<SpawnView>> {
        // The row exactly as the SELECT below returns it, read once.
        #[allow(clippy::type_complexity)]
        let row: Option<(
            String,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            String,
            String,
        )> = self
            .conn
            .query_row(
                "SELECT kind, seconds, resets_weekday, daily_kills, evidence, note
                   FROM spawn_rules WHERE creature_key = $1",
                &params![key(creature)],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((kind, seconds, weekday, daily, evidence, note)) = row else {
            return Ok(None);
        };
        let kind = crate::bundle::SpawnKind::parse(&kind);
        let default = self.spawn_default_seconds()?;
        let (seconds, is_default) = match (kind, seconds) {
            (crate::bundle::SpawnKind::Timed, Some(s)) => (Some(s as u32), false),
            (crate::bundle::SpawnKind::Timed, None) => (default, true),
            _ => (None, false),
        };
        Ok(Some(SpawnView {
            kind,
            seconds,
            seconds_is_default: is_default,
            lockout: match kind {
                crate::bundle::SpawnKind::Instanced => Some(crate::bundle::Lockout {
                    resets_weekday: weekday.unwrap_or(2).clamp(0, 6) as u8,
                    daily_kills: daily.unwrap_or(0).max(0) as u32,
                }),
                _ => None,
            },
            evidence,
            note,
        }))
    }
    /// The game's ordinary respawn timer, stated once rather than per creature.
    pub fn spawn_default_seconds(&self) -> Result<Option<u32>> {
        Ok(self
            .conn
            .query_row(
                "SELECT seconds FROM spawn_defaults WHERE seconds IS NOT NULL LIMIT 1",
                &[],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .map(|s| s.max(0) as u32))
    }
    /// Faction names in a game, for finding them inside prose.
    /// Every creature with a page, for linking prose that names one.
    ///
    /// The Hunter achievements are 46 lists of creatures to kill — 268 names
    /// between them, and the only enumeration of named mobs Legends has. None
    /// of it linked, because the link table carried factions, items and zones
    /// and not the things the achievements are mostly about.
    ///
    /// Longest first, so `link_named` matching on a substring cannot pick
    /// "a froglok" out of "a froglok priest".
    pub fn creature_names(&self) -> Result<Vec<String>> {
        // Only names that resolve. A marker stores what was hailed, article
        // and all -- "a froglok gaz squire" -- while its key is the parser's
        // canonical form without one, and `/npc/` looks up by key. Linking
        // the stored name built /npc/a%20kobold%20king and fifteen others
        // that 404, which is the achievement text's article leaking into a
        // URL. Requiring the name to be its own key drops those and keeps
        // every form that answers.
        //
        // The Hunter requirements are folded before they come in, for the
        // reason `CREATURE_FOLD` gives: the achievement writes the article
        // and the bestiary does not, so the folded form is both the name
        // that resolves and the one `/npc/` is keyed on.
        let mut q = self.conn.prepare(&format!(
            // The Hunter arm is a materialised CTE rather than a fifth
            // `UNION SELECT`, and that is worth 14ms of the 31ms this
            // query cost on eqldb-dev.
            //
            // Inline, the `WHERE {name_key} = k` below is pushed into every
            // arm -- which is what makes the other four cheap -- and in this
            // one it lands *before* the join. So PostgreSQL evaluated the
            // double-`CASE` fold on all 772 requirement rows, then probed
            // `achievements` 756 times to find the 46 that are Hunters.
            // Materialising fences the arm: the join runs first, 166 rows
            // come out, and the fold is evaluated on those.
            //
            // `MIN(name)`, and the ORDER BY over it too. Every name in a
            // group folds to the same key -- the WHERE says so -- so they
            // differ only in case or a backtick and any one of them is the
            // same name. Bare, it was the engine's pick; PostgreSQL refuses
            // it outright.
            "WITH hunter AS MATERIALIZED (
                SELECT {shown} AS name, {fold} AS k
                  FROM achievements a JOIN achievement_requirements r
                                     ON r.contributor = a.contributor
                                    AND r.name_key = a.name_key
                 WHERE a.name LIKE 'Hunter of %'
             )
             SELECT MIN(name) FROM (
                SELECT npc AS name, npc_key AS k FROM kills
                UNION SELECT name, name_key FROM creatures
                UNION SELECT npc, npc_key FROM turnins
                UNION SELECT name, name_key FROM markers WHERE {thing}
                UNION SELECT name, k FROM hunter
             ) WHERE {name_key} = k
             GROUP BY k ORDER BY LENGTH(MIN(name)) DESC, k",
            shown = creature_fold("trim(r.requirement)"),
            fold = creature_fold(&sql_key("r.requirement")),
            name_key = sql_key("name"),
            thing = marker_names_a_thing(""),
        ))?;
        let v = q
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// The creature an id belongs to, by name. As [`Store::item_named_by_id`].
    pub fn npc_named_by_id(&self, id: &str) -> Result<Option<String>> {
        let want = id.trim().to_lowercase();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT name_key, {spoken} FROM (
                 SELECT name_key, name FROM creatures
                 UNION ALL SELECT npc_key, npc FROM kills
                 UNION ALL SELECT npc_key, npc FROM drops
             ) GROUP BY name_key",
            spoken = spoken("name", "name_key")
        ))?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        for (nkey, display) in rows {
            if npc_id(&nkey) == want {
                return Ok(Some(display));
            }
        }
        Ok(None)
    }
    /// Creatures whose name contains this, most killed first.
    pub fn npc_names_matching(&self, needle: &str, limit: i64) -> Result<Vec<String>> {
        let like = format!("%{}%", key(needle));
        let mut stmt = self.conn.prepare(&npc_search())?;
        let v = stmt
            .query_map(&params![like, limit], |r| r.get(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// The bestiary, as a page of its own.
    ///
    /// Creatures were the one thing with detail pages and no list: reachable
    /// from a zone, from a quest, from an achievement or by searching, and
    /// from nowhere if you simply wanted to see what the game has. The front
    /// page's "571 Creatures" was a plain box for exactly that reason.
    ///
    /// The key set is `npc_page_keys` and nothing narrower — the same set the
    /// router serves and the slug index is built from — so a name that has a
    /// page is in this list, including the 208 that are only named by a
    /// Hunter achievement. A list that quietly held those back would disagree
    /// with the count on the front page, which is the bug
    /// `every_count_of_an_item_is_the_same_count` exists to prevent for
    /// items.
    /// Every zone a creature has been seen in, for the bestiary's own filter.
    ///
    /// Display names, because that is what a reader picks from and what the
    /// zone pages are titled. Only zones something actually lives in: the
    /// roster has 98 and offering the 58 nobody has met anything in would be
    /// a list of choices that all answer nothing.
    pub fn creature_zone_vocabulary(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT zone FROM creatures
              WHERE zone <> '' ORDER BY zone",
        )?;
        let out = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(out)
    }

    pub fn creature_list(
        &self,
        q: &str,
        having: &str,
        zones: &[String],
        limit: i64,
        offset: i64,
    ) -> Result<CreatureList> {
        // Zones, an any-of like the item list's classes and slots: somebody
        // asking for Befallen and Oggok wants either.
        //
        // Matched on `zone_key`. The difficulty variants are already one
        // zone by the time they arrive -- the parser resolves "Befallen 4
        // (Refined)" to Befallen before a bundle is written, and zero rows
        // here carry a parenthesised zone. `zone_fold` in `keys.rs` is the
        // faction table's own SQL and is not in this path.
        //
        // Worth saying because it is a dependency on something upstream that
        // nothing here would notice breaking: if the parser stopped folding,
        // this filter would split a dungeon by tier and show a third of it.
        let known = self.creature_zone_vocabulary()?;
        // The vocabulary's spelling, not the caller's, so nothing a caller
        // typed reaches the SQL. The escape stays as well: three zones have
        // an apostrophe -- Solusek's Eye, Nagafen's Lair, Dagnor's Cauldron --
        // so this is a filter that genuinely has to quote, not one where it
        // is theoretical.
        let picked: Vec<String> = zones
            .iter()
            .filter_map(|z| known.iter().find(|k| k.eq_ignore_ascii_case(z)))
            .map(|z| key(z).replace('\'', "''"))
            .collect();
        let zone_filter = if picked.is_empty() {
            String::new()
        } else {
            // On the row's own zone, not on the creature's. A row is one
            // zone now, so `EXISTS (... WHERE name_key = k ...)` matched the
            // creature and then returned every row it has — asking for
            // Najena listed `a greater skeleton` under Befallen, because the
            // skeleton is in both and the filter only ever looked at the name.
            let ors = picked
                .iter()
                .map(|z| format!("{} = '{z}'", sql_key("z")))
                .collect::<Vec<_>>()
                .join(" OR ");
            format!(" AND ({ors})")
        };
        // From a closed set of names, so there is nothing a caller could
        // smuggle in.
        let filter = match having {
            "killed" => "AND kills > 0",
            "unmet" => "AND kills = 0",
            "rare" => "AND rare > 0",
            "named" => "AND named > 0",
            _ => "",
        };
        let like = format!("%{}%", key(q));

        let body = format!(
            // `MATERIALIZED` is load-bearing and this is the whole reason
            // the creature list is not a second long.
            //
            // The Hunter achievements name their quarry inside a JSON array,
            // so reading them means expanding 46 achievements into 278 rows
            // and folding each name the way a creature key is folded --
            // `replace(lower(trim(...)))` up to seven times inside a CASE.
            //
            // That fold used to sit in a correlated subquery, evaluated once
            // per key. 719 keys x 278 rows is about 200,000 evaluations of it
            // for one page, and it cost 236ms of a 474ms request.
            //
            // Lifting it into a CTE is not enough on its own and is *worse*:
            // SQLite inlines a CTE by default, so the expansion simply moved
            // and ran per reference instead -- measured at 340ms, slower than
            // the subquery it replaced. `MATERIALIZED` is what makes it happen
            // once. 236ms -> 15ms.
            "WITH hunters(hk, shown) AS MATERIALIZED (
                 SELECT {hunter_fold}, MIN({hunter_shown})
                   FROM achievements a JOIN achievement_requirements r
                                     ON r.contributor = a.contributor
                                    AND r.name_key = a.name_key
                  WHERE a.name LIKE 'Hunter of %'
                  GROUP BY 1
             ),
             -- One row per creature *per zone*, because that is what a page
             -- is now. `a tentacle terror` in Najena and the one in The
             -- Estate of Unrest have different loot, different health and
             -- different pages, and a list with one row for both is an index
             -- that cannot reach half of what it indexes.
             --
             -- The second and third arms are the creatures with no zone at
             -- all: known from a kill line, a drop, a turn-in, a marker or a
             -- Hunter achievement, and never filed anywhere. They keep the
             -- one row they always had, with an empty zone, and the page they
             -- link to is the pooled one.
             keys(k, z) AS (
                 SELECT DISTINCT name_key, zone FROM creatures
                  WHERE name_key <> '' AND zone <> ''
                 UNION
                 SELECT k, '' FROM ({keys}) WHERE k <> ''
                   AND NOT EXISTS (SELECT 1 FROM creatures c
                                    WHERE c.name_key = k AND c.zone <> '')
                 UNION
                 SELECT hk, '' FROM hunters
                  WHERE NOT EXISTS (SELECT 1 FROM creatures c
                                     WHERE c.name_key = hk AND c.zone <> '')
             ),
             scored AS (
                 SELECT k, z,
                     COALESCE(
                         (SELECT {c_spoken} FROM creatures c
                           WHERE c.name_key = k AND (z = '' OR c.zone = z)),
                         (SELECT {k_spoken} FROM kills     x WHERE x.npc_key  = k),
                         (SELECT {d_spoken} FROM drops     d WHERE d.npc_key  = k),
                         (SELECT MIN(npc)  FROM turnins   t WHERE t.npc_key  = k),
                         (SELECT MIN(name) FROM markers   m WHERE m.name_key = k AND {m_thing}),
                         (SELECT shown FROM hunters WHERE hk = k)
                     ) AS name,
                     COALESCE((SELECT CAST(SUM(kills) AS BIGINT) FROM creatures c
                                WHERE c.name_key = k AND (z = '' OR c.zone = z)), 0) AS kills,
                     -- The whole creature's spread, not this row's. A row is
                     -- one zone by construction, so counting its own zones
                     -- would print 1 on every line and say nothing; what a
                     -- reader wants to know is that this name is also filed
                     -- somewhere else.
                     (SELECT COUNT(DISTINCT zone_key) FROM creatures c
                       WHERE c.name_key = k AND c.zone_key <> '') AS zones,
                     -- `drops` has no zone, so a zoned row counts from
                     -- `drop_places`, which does. Counting from `drops` gave
                     -- the Najena tentacle terror the six items only the
                     -- Unrest one has ever dropped.
                     (CASE WHEN z = ''
                           THEN (SELECT COUNT(DISTINCT base_key) FROM drops d
                                  WHERE d.npc_key = k)
                           ELSE (SELECT COUNT(DISTINCT base_key) FROM drop_places p
                                  WHERE p.npc_key = k AND p.zone = z)
                      END) AS items,
                     (SELECT MIN(level) FROM consider_levels cc
                       WHERE cc.creature_key = k) AS level,
                     (SELECT MAX(rare) FROM considers cc WHERE cc.creature_key = k) AS rare,
                     -- A name the game capitalises is one it named on purpose.
                     -- `a guard` is furniture; `Lord Nagafen` is not, and a
                     -- reader looking for something to hunt wants the second.
                     --
                     -- Asked as: the first letter has a lower-case form
                     -- and is not already it. Not with GLOB -- GLOB is
                     -- SQLite's alone -- the skill ladder gave up its own
                     -- `GLOB '<skill> ([0-9]*)'` for the same reason -- and
                     -- the two spellings agree on every name here, which are
                     -- ASCII but for the backtick.
                     (SELECT CASE WHEN lower(substr(MIN(name), 1, 1))
                                    <> substr(MIN(name), 1, 1)
                                  THEN 1 ELSE 0 END
                        FROM creatures c WHERE c.name_key = k) AS named
                 FROM keys WHERE k LIKE $1
                  -- A reward chest is not a creature (EQLDB-251): its page
                  -- is a 404, so a row here is a link to one.
                  AND k <> '{chest}'
             )",
            chest = REWARD_CHEST_KEY,
            c_spoken = spoken("c.name", "c.name_key"),
            k_spoken = spoken("x.npc", "x.npc_key"),
            d_spoken = spoken("d.npc", "d.npc_key"),
            hunter_fold = creature_fold(&sql_key("r.requirement")),
            hunter_shown = creature_fold("trim(r.requirement)"),
            keys = npc_keys(),
            m_thing = marker_names_a_thing("m."),
        );

        // `prepare_cached`, and it is worth a word.
        //
        // These two statements are large -- a materialised CTE, a union of
        // five key sources and a dozen correlated subqueries -- and SQLite
        // recompiles a statement every time it is prepared. Measured on this
        // page: 6ms of query behind 45ms of call, and 27ms behind 91ms. The
        // difference is the planner doing the same work again for every
        // request.
        //
        // The cache is keyed by the SQL text, which is why it works here even
        // though the text is built with `format!`: the filters change the
        // string only when the reader changes the filters, so the ordinary
        // unfiltered page hits one entry forever. A page nobody asks for twice
        // costs one compile, which is what it cost before.
        // One execution, not two. The count and the page used to be separate
        // statements over the same `scored`, and `scored` is the expensive
        // thing here -- eight correlated subqueries and a JSON expansion per
        // key, over every key, twice per request. `COUNT(*) OVER ()` is
        // evaluated across the whole filtered set before LIMIT takes its
        // slice, so the total is the same total, arriving on the rows that
        // were being computed anyway. 221ms -> 119ms.
        //
        // It also removes a copy of the rule. The count query repeated
        // `WHERE name IS NOT NULL {filter}{zone_filter}` and had to go on
        // agreeing with the row query's copy of it forever; a predicate
        // written twice is how this codebase produces pages whose header
        // disagrees with the list beneath it.
        //
        // No rows means no window to read a total from. That is right for a
        // search nothing matches and wrong for `?page=999`, where the total
        // is 1,335 and an empty slice would report none -- the header telling
        // a reader the site holds nothing while they are simply past the end.
        // So an empty page with an offset asks the same statement for the
        // first row and takes the total off that. Still one rule: the second
        // ask is the same prepared statement with the same predicate, not a
        // count query carrying its own copy of it.
        let mut stmt = self.conn.prepare_cached(&format!(
            "{body}
             SELECT name, kills, zones, items, level, rare, named, z,
                    COUNT(*) OVER () AS total
             FROM scored WHERE name IS NOT NULL {filter}{zone_filter}
             ORDER BY kills DESC, name ASC, z ASC
             LIMIT $2 OFFSET $3"
        ))?;
        // Named once because it is read on two paths and they disagreed.
        // The row path had 8, which is right; the empty-page path below had
        // 7, which is `z` -- a string. So *every* page past the end of the
        // creature list answered 500 instead of an empty page: `?page=18`
        // was enough, no overflow required, and the fallback existed
        // precisely to make that case work.
        const TOTAL: usize = 8;
        let mut total: i64 = 0;
        let rows = stmt
            .query_map(&params![&like, limit, offset], |r| {
                Ok((
                    CreatureListRow {
                        name: r.get(0)?,
                        kills: r.get::<_, i64>(1)?.max(0) as u64,
                        zones: r.get::<_, i64>(2)?.max(0) as u64,
                        items: r.get::<_, i64>(3)?.max(0) as u64,
                        level: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u32),
                        rare: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                        zone: r.get::<_, String>(7)?,
                    },
                    r.get::<_, i64>(TOTAL)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?
            .into_iter()
            .map(|(row, n)| {
                total = n;
                row
            })
            .collect::<Vec<_>>();
        if rows.is_empty() && offset > 0 {
            total = stmt
                .query_row(&params![&like, 1, 0], |r| r.get::<_, i64>(TOTAL))
                .optional()?
                .unwrap_or(0);
        }
        Ok(CreatureList { rows, total })
    }
    /// Every creature key that has a page.
    ///
    /// The `Hunter of %` arm is a folded expression over a JSON array rather
    /// than a column, so it is a second query rather than another UNION arm.
    /// It is the arm that matters most here: 240 of the creatures it names
    /// have never been killed by anybody, and a walkthrough saying "kill
    /// Cazic-Thule" is exactly the prose that wants to reach them.
    pub fn npc_page_keys(&self) -> Result<std::collections::BTreeSet<String>> {
        let mut out = std::collections::BTreeSet::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT k FROM ({keys}) WHERE k <> ''",
            keys = npc_keys()
        ))?;
        for k in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            out.insert(k?);
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT {fold} FROM achievements a JOIN achievement_requirements r
                                     ON r.contributor = a.contributor
                                    AND r.name_key = a.name_key
             WHERE a.name LIKE 'Hunter of %'",
            fold = creature_fold(&sql_key("r.requirement"))
        ))?;
        for k in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            let k = k?;
            if !k.is_empty() {
                out.insert(k);
            }
        }
        Ok(out)
    }

    /// The same set, narrowed to the keys the caller is going to ask about.
    ///
    /// See [`Store::item_pages_among`] for why the filter sits outside the
    /// union: PostgreSQL pushes it into the arms and each one reaches its
    /// index.
    ///
    /// The `Hunter of %` arm is narrowed too, and there it is a plain filter
    /// on a folded expression -- no index to reach, because there is no
    /// column to index. It stays narrowed anyway: the point is the same set
    /// of keys, and a second query that answered about every creature would
    /// put them back.
    pub fn npc_pages_among(
        &self,
        wanted: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeSet<String>> {
        if wanted.is_empty() {
            return Ok(Default::default());
        }
        let holes = crate::store::keys::holes(1, wanted.len());
        let args: Vec<db::Val> = wanted.iter().map(|k| db::Val::from(k.as_str())).collect();

        let mut out = std::collections::BTreeSet::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT k FROM ({keys}) q WHERE k <> '' AND k IN ({holes})",
            keys = npc_keys(),
        ))?;
        for k in stmt.query_map(&args, |r| r.get::<_, String>(0))? {
            out.insert(k?);
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT {fold} FROM achievements a JOIN achievement_requirements r
                                     ON r.contributor = a.contributor
                                    AND r.name_key = a.name_key
             WHERE a.name LIKE 'Hunter of %' AND {fold} IN ({holes})",
            fold = creature_fold(&sql_key("r.requirement"))
        ))?;
        for k in stmt.query_map(&args, |r| r.get::<_, String>(0))? {
            let k = k?;
            if !k.is_empty() {
                out.insert(k);
            }
        }
        Ok(out)
    }

    /// Every creature with a pin on a map, and which zone's page it is on.
    ///
    /// The roster the creature editor offers, because a subtitle and a
    /// position are about a thing that stands somewhere -- a creature known
    /// only from a kill line has no pin to move and no shop to name.
    ///
    /// Joined through `zone_shortnames` because a marker knows only the
    /// archive it belongs to, and the editor writes about a page, which is
    /// keyed on the zone as a player names it. A marker whose archive has no
    /// pairing on file is left out: there is no page for it to be about.
    pub fn creatures_with_a_marker(&self) -> Result<Vec<(String, String, bool)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(m.name), MIN(z.zone), m.name_key, MIN(z.zone_short),
                    MAX(CASE WHEN n.name_key IS NULL THEN 0 ELSE 1 END)
               FROM markers m
               JOIN zone_shortnames z ON z.zone_short = m.zone_short
               LEFT JOIN npc_notes n
                      ON n.name_key = m.name_key AND n.zone_key = {zone_key}
              WHERE {thing}
              GROUP BY m.name_key, m.zone_short
              ORDER BY MIN(z.zone), MIN(m.name)",
            thing = crate::store::keys::marker_names_a_thing("m."),
            zone_key = sql_key("z.zone"),
        ))?;
        let rows = stmt.query_map(&[], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                r.get::<_, i64>(4)? != 0,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (name, zone, noted) = row?;
            if !name.is_empty() && !zone.is_empty() {
                out.push((name, zone, noted));
            }
        }
        Ok(out)
    }

    /// Every marker a contributor recorded for this creature in this zone.
    ///
    /// The site's own rows are left out: this is what was *observed*, which
    /// is the thing a placement stands in front of. Reads past
    /// `marker_is_not_superseded` on purpose -- the editor has to be able to
    /// see what it is hiding.
    pub fn observed_markers(&self, name: &str, zone: &str) -> Result<Vec<CreatureMarker>> {
        let nk = key(eqlparser_core::drops::canonical_npc(name.trim()));
        if nk.is_empty() || zone.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(z.zone), m.x, m.y, MIN(m.z), MIN(m.role), MIN(m.kind)
               FROM markers m
               JOIN zone_shortnames z ON z.zone_short = m.zone_short
              WHERE m.name_key = $1 AND {zone_key} = $2 AND m.contributor <> $3
              GROUP BY m.zone_short, m.x, m.y
              ORDER BY m.x, m.y",
            zone_key = sql_key("z.zone"),
        ))?;
        let rows = stmt.query_map(
            &params![
                nk,
                key(zone.trim()),
                crate::store::items::OVERLAY_CONTRIBUTOR
            ],
            |r| {
                Ok(CreatureMarker {
                    zone: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    x: r.get(1)?,
                    y: r.get(2)?,
                    z: r.get::<_, Option<f64>>(3)?.unwrap_or_default(),
                    role: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    kind: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                })
            },
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Where the site has placed this creature in this zone.
    pub fn placed_markers(&self, name: &str, zone: &str) -> Result<Vec<NpcSpot>> {
        let nk = key(eqlparser_core::drops::canonical_npc(name.trim()));
        if nk.is_empty() || zone.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.x, m.y, m.z FROM markers m
               JOIN zone_shortnames z ON z.zone_short = m.zone_short
              WHERE m.name_key = $1 AND {zone_key} = $2 AND m.contributor = $3
              ORDER BY m.x, m.y",
            zone_key = sql_key("z.zone"),
        ))?;
        let rows = stmt.query_map(
            &params![
                nk,
                key(zone.trim()),
                crate::store::items::OVERLAY_CONTRIBUTOR
            ],
            |r| {
                Ok(NpcSpot {
                    x: r.get(0)?,
                    y: r.get(1)?,
                    z: r.get(2)?,
                })
            },
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// What an editor has said about this creature on this zone's page.
    ///
    /// # The pooled page
    ///
    /// `zone` empty is the page a link with no zone in hand resolves to. A
    /// note is written *about a page*, so strictly there is none for that
    /// one — but it is also the page a reader reaches by searching a
    /// merchant's name, and refusing to show the subtitle there would hide it
    /// exactly where somebody went looking.
    ///
    /// So the pooled page takes the note when there is exactly one. Two notes
    /// for one name are two different creatures — `a tentacle terror` in
    /// Najena and the one in Unrest — and showing either would be picking one
    /// without saying so.
    pub fn npc_note(&self, name: &str, zone: &str) -> Result<Option<NpcNote>> {
        let nk = key(eqlparser_core::drops::canonical_npc(name.trim()));
        if nk.is_empty() {
            return Ok(None);
        }
        let who = crate::store::items::OVERLAY_CONTRIBUTOR;
        let cols = "SELECT name, zone, role, note, shots FROM npc_notes";
        let read = |r: &crate::store::db::DbRow<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        };
        let row = if zone.trim().is_empty() {
            let mut q = self.conn.prepare(&format!(
                "{cols} WHERE contributor = $1 AND name_key = $2 LIMIT 2"
            ))?;
            let mut all = Vec::new();
            for r in q.query_map(&params![who, nk], read)? {
                all.push(r?);
            }
            // Exactly one, or none: see the note above about two creatures
            // sharing a name.
            (all.len() == 1).then(|| all.remove(0))
        } else {
            self.conn
                .query_row(
                    &format!("{cols} WHERE contributor = $1 AND name_key = $2 AND zone_key = $3"),
                    &params![who, nk, key(zone.trim())],
                    read,
                )
                .optional()?
        };
        let Some((name, zone, role, note, shots)) = row else {
            return Ok(None);
        };
        Ok(Some(NpcNote {
            name,
            zone,
            role,
            note,
            // A shots column that will not parse is no pictures rather than
            // an error. A page that 500s because somebody wrote a bad row is
            // worse than one that shows the subtitle and no picture.
            shots: serde_json::from_str(&shots).unwrap_or_default(),
            // Not read back. The positions live in `markers`, which is the
            // table the map and the page already read; a second copy here
            // would be a second answer to where the thing stands.
            kind: String::new(),
            spots: Vec::new(),
        }))
    }

    /// Whether this shot key is one an editor has attached to a creature.
    ///
    /// The check a public picture route makes, and the only thing standing
    /// between the uploads directory and the open internet. Asked per key
    /// rather than by reading [`Self::public_shot_keys`] and searching it,
    /// because this runs once per image request and that reads every note.
    ///
    /// The `LIKE` is a narrowing and the parse is the test, the same shape
    /// `site::content::reading_for_crop` uses and for the same reason: the
    /// key lives inside a JSON array, so there is no column to seek on, and
    /// a key appearing as a substring of a longer one must not answer yes.
    pub fn shot_is_public(&self, shot_key: &str) -> Result<bool> {
        let want = shot_key.trim().to_lowercase();
        if want.is_empty() || want.len() > 128 || !want.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(false);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT shots FROM npc_notes WHERE shots LIKE $1 ESCAPE '\\'")?;
        let like = format!("%{}%", crate::site::content::json_needle(&want));
        for row in stmt.query_map(&params![like], |r| r.get::<_, String>(0))? {
            let Ok(keys) = serde_json::from_str::<Vec<String>>(&row?) else {
                continue;
            };
            if keys.iter().any(|k| k.trim().eq_ignore_ascii_case(&want)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Every picture an editor has attached to a creature, by shot key.
    ///
    /// **This is the whole of what makes a picture public.** The uploads
    /// directory is not a public directory — everything else in it is behind
    /// a sign-in — and attaching a shot to a note is the decision that puts
    /// one on a page anybody can read. Detaching it takes that back, because
    /// the answer is computed from the notes rather than stored beside them.
    ///
    /// Read as a set rather than asked per request so that serving a picture
    /// is one lookup in memory and not a scan of every note.
    pub fn public_shot_keys(&self) -> Result<std::collections::BTreeSet<String>> {
        let mut out = std::collections::BTreeSet::new();
        let mut stmt = self
            .conn
            .prepare("SELECT shots FROM npc_notes WHERE shots <> ''")?;
        for row in stmt.query_map(&[], |r| r.get::<_, String>(0))? {
            let Ok(keys) = serde_json::from_str::<Vec<String>>(&row?) else {
                continue;
            };
            for k in keys {
                let k = k.trim().to_lowercase();
                // A digest, checked as one: this set is what a public route
                // trusts, and a value that is not a digest cannot name a
                // stored file anyway.
                if !k.is_empty() && k.len() <= 128 && k.chars().all(|c| c.is_ascii_hexdigit()) {
                    out.insert(k);
                }
            }
        }
        Ok(out)
    }
}
