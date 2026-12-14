//! Characters: profiles, snapshots and gear.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Load one inventory snapshot.
    ///
    /// Keyed on the character, the server and the moment, so re-running the
    /// importer over the same dump replaces that snapshot rather than
    /// doubling its gear. Loading a second dump taken at a different moment
    /// adds a second snapshot: the point of the feature is the sequence.
    pub fn load_profile(&mut self, file: &ProfileFile) -> Result<ProfileLoad> {
        check_file_game(&file.game, "a character profile")?;
        anyhow::ensure!(
            !file.character.trim().is_empty() && !file.server.trim().is_empty(),
            "a profile needs both a character and a server: two servers can \
             hold a Corwin and they are not the same character"
        );
        anyhow::ensure!(
            !file.gear.is_empty(),
            "{} on {} has no gear in it; refusing to record an empty snapshot",
            file.character,
            file.server
        );

        let ck = key(&file.character);
        let sk = key(&file.server);
        let tx = self.conn.transaction()?;

        // Replaced, not merged. A dump is a complete statement about one
        // moment, so a row that has gone from it has been taken off rather
        // than left unmentioned.
        let old: Option<i64> = tx
            .query_row(
                "SELECT id FROM character_snapshots
                  WHERE character_key = $1 AND server_key = $2 AND taken_at = $3",
                &params![ck, sk, file.taken_at],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = old {
            tx.execute(
                "DELETE FROM character_gear WHERE snapshot_id = $1",
                &params![id],
            )?;
            tx.execute(
                "DELETE FROM character_snapshots WHERE id = $1",
                &params![id],
            )?;
        }

        // `RETURNING`, not `last_insert_rowid()`. The row id of the last
        // insert is a SQLite idea; RETURNING is how both databases hand back
        // a generated key, and SQLite has had it since 3.35 against a
        // bundled 3.53.
        let id: i64 = tx.query_row(
            "INSERT INTO character_snapshots
                 (character, character_key, server, server_key, taken_at,
                  build, build_from, build_context, build_away, level, source)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
             RETURNING id",
            &params![
                file.character.trim(),
                ck,
                file.server.trim(),
                sk,
                file.taken_at,
                file.build.trim(),
                file.build_from.trim(),
                file.build_context.trim(),
                file.build_away,
                file.level,
                file.source,
            ],
            |r| r.get(0),
        )?;

        let (mut worn, mut carried) = (0usize, 0usize);
        {
            let mut ins = tx.prepare(
                "INSERT INTO character_gear
                     (snapshot_id, slot, slot_key, worn, aug, slots, seq,
                      item, base_key, grade, item_id, count)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
            )?;
            for (seq, g) in file.gear.iter().enumerate() {
                let slot = g.slot.trim();
                let at = parse_slot(slot);
                if at.worn {
                    worn += 1;
                } else {
                    carried += 1;
                }
                ins.execute(&params![
                    id,
                    slot,
                    key(at.equipment),
                    at.worn as i64,
                    at.aug,
                    g.slots,
                    seq as i64,
                    g.item.trim(),
                    base_key(&g.item),
                    g.grade,
                    g.item_id,
                    g.count,
                ])?;
            }
        }
        tx.commit()?;
        Ok(ProfileLoad {
            worn,
            carried,
            replaced: old.is_some(),
        })
    }

    /// Every character the site knows, most recently seen first.
    pub fn characters(&self) -> Result<Vec<CharacterRow>> {
        let mut q = self.conn.prepare(
            "SELECT MIN(character), character_key, MIN(server), server_key,
                    COUNT(*), MAX(taken_at),
                    -- Zero, not NULL: the views read a level above zero as
                    -- known and print an em dash otherwise.
                    COALESCE(MAX(level), 0)
               FROM character_snapshots
              GROUP BY character_key, server_key
              ORDER BY MAX(taken_at) DESC, character_key, server_key",
        )?;
        let rows = q
            .query_map(&[], |r| {
                Ok(CharacterRow {
                    character: r.get(0)?,
                    character_key: r.get(1)?,
                    server: r.get(2)?,
                    server_key: r.get(3)?,
                    snapshots: r.get(4)?,
                    last_seen: r.get(5)?,
                    level: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One character's snapshots, newest first.
    pub fn character_snapshots(&self, character: &str, server: &str) -> Result<Vec<Snapshot>> {
        let mut q = self.conn.prepare(
            "SELECT id, character, server, taken_at, build, build_from,
                    build_context, build_away, level, source
               FROM character_snapshots
              WHERE character_key = $1 AND server_key = $2
              ORDER BY taken_at DESC",
        )?;
        let rows = q
            .query_map(&params![key(character), key(server)], |r| {
                Ok(Snapshot {
                    id: r.get(0)?,
                    character: r.get(1)?,
                    server: r.get(2)?,
                    taken_at: r.get(3)?,
                    build: r.get(4)?,
                    build_from: r.get(5)?,
                    build_context: r.get(6)?,
                    build_away: r.get(7)?,
                    level: r.get(8)?,
                    source: r.get(9)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// What one snapshot held. Worn first, then the rest, in dump order.
    pub fn character_gear(&self, snapshot: i64) -> Result<Vec<GearRow>> {
        let mut q = self.conn.prepare(
            "SELECT g.slot, g.slot_key, g.worn, g.aug, g.slots,
                    g.item, g.base_key, g.grade, g.item_id, g.count,
                    (SELECT i.icon FROM item_icons i
                      WHERE i.base_key = g.base_key AND i.icon > 0
                      ORDER BY CASE WHEN i.contributor = 'site-pick' THEN 0 ELSE 1 END
                      LIMIT 1),
                    EXISTS (SELECT 1 FROM drops   d WHERE d.base_key = g.base_key)
                 OR EXISTS (SELECT 1 FROM vendors v WHERE v.base_key = g.base_key)
                 OR EXISTS (SELECT 1 FROM recipes c WHERE c.product_base_key = g.base_key)
               FROM character_gear g
              WHERE g.snapshot_id = $1
              ORDER BY g.worn DESC, g.seq",
        )?;
        let rows = q
            .query_map(&params![snapshot], |r| {
                Ok(GearRow {
                    slot: r.get(0)?,
                    slot_key: r.get(1)?,
                    worn: r.get::<_, i64>(2)? != 0,
                    aug: r.get(3)?,
                    slots: r.get(4)?,
                    item: r.get(5)?,
                    base_key: r.get(6)?,
                    grade: r.get(7)?,
                    item_id: r.get(8)?,
                    count: r.get(9)?,
                    // The community catalogue's icon number, where it has one
                    // for an item we have met. Absent is the common case and
                    // renders nothing rather than a hole.
                    icon: r.get(10)?,
                    // Whether the site has a page for it. Most worn gear will
                    // not, early on, and a link to a 404 is worse than plain
                    // text.
                    known: r.get::<_, i64>(11)? != 0,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}
