//! Search across every kind of page.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    pub fn search(&self, q: &str, cap: i64, live: &[&str], limit: usize) -> Result<Vec<Hit>> {
        let needle = key(q);
        let like = format!("%{needle}%");

        // The spell arm, which is the one that cannot afford a scan.
        //
        // The other tables here are thousands of rows and a LIKE over them
        // costs nothing worth measuring. `spells` is 73,963, and the spell
        // list already learned what that costs: see the comment in
        // [`Store::spells`] about the trigram index, where the wrong shape
        // measured 5.2 seconds a page against 4ms for the right one.
        //
        // Under three characters there are no trigrams to look up, so it
        // falls back to the scan — which is also the case where a scan
        // matters least, since one or two letters match most of the table and
        // nobody typing "ar" is looking for a particular spell.
        let (spell_where, fts) = if needle.chars().count() >= TRIGRAM_MIN {
            let (sql, arg) = self.spell_name_like(&needle, 3);
            (sql, Some(arg))
        } else {
            ("s.name_key LIKE $1".to_string(), None)
        };

        // Bound after the limit, so the numbering above is untouched.
        let first_live = if fts.is_some() { 5 } else { 4 };
        // The item arms match on `base_key`, which has the grade folded off,
        // so the needle they want is the query with its grade folded off too.
        //
        // They used the raw `$1` and so could not find a graded name at all:
        // `Adamantite Epaulets +4` keys to `adamantite epaulets +4` and no
        // `base_key` on file is ever spelled that way. Pasting a name
        // straight out of your own inventory -- the most obvious thing a
        // reader does with this box -- returned "Nothing on file by that
        // name" for every item anybody had photographed at a grade.
        //
        // `base_key` is the same function the storage side keys with. One
        // rule, one implementation: matching a folded column against an
        // unfolded needle is the same defect as `key`/`sql_key` disagreeing
        // about a backtick.
        let base_idx = first_live + live.len();
        let base_like = format!("%{}%", base_key(q));
        let only_live = if live.is_empty() {
            String::new()
        } else {
            format!("AND s.expansion IN ({})", holes(first_live, live.len()))
        };

        let sql = format!(
            // Items collapse to their base grade: a search for "fine steel
            // dagger" should offer one item, not the same item eleven times
            // under eleven grades that all lead to the same page.
            "SELECT kind, name, n, id FROM (
                -- The id is typed here and nowhere else, because two
                -- untyped NULLs in a row resolve to text and then the spell
                -- arm's bigint at the bottom has nothing to match. Naming it
                -- once in the first arm settles the column for all nine.
                SELECT 'item' AS kind, MIN(item) AS name, CAST(SUM(looted) AS BIGINT) AS n,
                       base_key AS k, CAST(NULL AS BIGINT) AS id
                  FROM drops WHERE base_key LIKE ${base_idx} GROUP BY base_key
                UNION ALL
                SELECT 'item', MIN(item), CAST(SUM(bought) AS BIGINT), base_key, NULL
                  FROM vendors WHERE base_key LIKE ${base_idx}
                   AND base_key NOT IN (SELECT base_key FROM drops)
                 GROUP BY base_key
                UNION ALL
                SELECT 'item', MIN(product), 0, product_base_key, NULL
                  FROM recipes WHERE product_base_key LIKE ${base_idx}
                   AND product_base_key NOT IN (SELECT base_key FROM drops)
                   AND product_base_key NOT IN (SELECT base_key FROM vendors)
                 GROUP BY product_base_key
                UNION ALL
                -- An item nobody has looted, sold or crafted, but somebody
                -- photographed. These were missing, and they are the ones
                -- that cost the most to get: a tooltip is a screenshot and a
                -- person reading it. 84 items were addressable at /item/ and
                -- listed on /items while search said 'Nothing on file by that
                -- name' -- Fangol, Guise of the Deceiver, Bladestopper.
                SELECT 'item', MIN(item), 0, base_key, NULL
                  FROM item_facts WHERE base_key LIKE ${base_idx}
                   AND base_key NOT IN (SELECT base_key FROM drops)
                   AND base_key NOT IN (SELECT base_key FROM vendors)
                   AND base_key NOT IN (SELECT product_base_key FROM recipes)
                 GROUP BY base_key
                UNION ALL
                -- And one known only from an inventory dump, which is the
                -- weakest evidence that an item exists and still enough: the
                -- game gave it an id and somebody was carrying it.
                SELECT 'item', MIN(item), 0, base_key, NULL
                  FROM item_ids WHERE base_key LIKE ${base_idx}
                   AND base_key NOT IN (SELECT base_key FROM drops)
                   AND base_key NOT IN (SELECT base_key FROM vendors)
                   AND base_key NOT IN (SELECT product_base_key FROM recipes)
                   AND base_key NOT IN (SELECT base_key FROM item_facts)
                 GROUP BY base_key
                UNION ALL
                -- MIN, like every other arm, rather than `spoken`.
                --
                -- Which spelling a creature is shown under is not settled
                -- anywhere: the zone page uses `spoken` and says `an orc
                -- centurion`, while the creature page takes the first row of
                -- an unordered UNION and says `orc centurion`. This arm used
                -- a bare column and got whichever row the engine reached,
                -- which is the thing PostgreSQL refuses -- so it has to pick
                -- deliberately, and MIN is the smallest change: it agrees
                -- with the item and zone arms beside it and does not add an
                -- article that the page it opens does not have.
                SELECT 'creature', MIN(npc), CAST(SUM(kills) AS BIGINT), npc_key, NULL
                  FROM kills WHERE npc_key LIKE $1 GROUP BY npc_key
                UNION ALL
                SELECT 'zone', MIN(zone), CAST(SUM(kills) AS BIGINT), zone_key, NULL
                  FROM creatures WHERE zone_key LIKE $1 GROUP BY zone_key
                UNION ALL
                SELECT 'zone', MIN(zone), 0, zone_key, NULL
                  FROM drop_places WHERE zone_key LIKE $1
                   AND zone_key NOT IN (SELECT zone_key FROM creatures)
                 GROUP BY zone_key
                UNION ALL
                -- One row per spell rather than per name: two spells can share
                -- a name and they are two pages, so collapsing them would
                -- offer one link to whichever won the MIN.
                --
                -- Weight is the level, which is the closest a spell has to the
                -- 'how much is on file' the other kinds sort by, and puts the
                -- capstone above the level-one version of the same line.
                SELECT 'spell', s.name, s.min_level, s.name_key, s.id
                  FROM spells s
                 WHERE {spell_where}
                   AND s.class_count > 0
                   AND s.obtainable = 1
                   AND s.min_level BETWEEN 1 AND $2
                   {only_live}
             )
             ORDER BY n DESC, name ASC LIMIT ${limit_hole}",
            limit_hole = if fts.is_some() { 4 } else { 3 },
        );

        let mut args: Vec<db::Val> = vec![db::Val::from(&like), db::Val::from(&cap)];
        if let Some(f) = fts {
            args.push(db::Val::from(&f));
        }
        args.push(db::Val::from(limit as i64));
        for x in live {
            args.push(db::Val::from(&x.to_string()));
        }
        // Last, at `base_idx`.
        args.push(db::Val::from(&base_like));

        let mut stmt = self.conn.prepare(&sql)?;
        let v = stmt
            .query_map(&args, |r| {
                let kind: String = r.get(0)?;
                let name: String = r.get(1)?;
                // The grouped row may have been named by a graded spelling if
                // no ungraded one exists; the result should still read as the
                // item, which is what the page it links to is titled.
                let name = if kind == "item" {
                    split_variant(&name).0
                } else {
                    name
                };
                Ok(Hit {
                    kind,
                    name,
                    weight: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    id: r.get::<_, Option<i64>>(3)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}
