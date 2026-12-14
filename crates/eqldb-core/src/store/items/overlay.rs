//! The site's overlay on the game cache: flags, icon picks, and laying
//! authored content again after a publish.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// One item somebody has flagged as wrong.
#[derive(Debug, Clone, Serialize)]
pub struct ItemFlag {
    pub item: String,
    pub base_key: String,
    pub note: String,
    pub flagged_at: i64,
}

impl Store {
    /// Mark an item as wanting a second look, with a note saying why.
    ///
    /// An empty note is allowed and is worse than a good one — see the table's
    /// own comment — but refusing it would mean a flag nobody could raise in
    /// the moment they noticed something, which is when they will raise it.
    pub fn flag_item(&self, item: &str, note: &str, at: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO item_flags (base_key, note, flagged_at)
             VALUES ($1, $2, $3)
             ON CONFLICT (base_key) DO UPDATE SET
                    note = excluded.note,
                    flagged_at = excluded.flagged_at",
            &params![base_key(item), note.trim(), at],
        )?;
        Ok(())
    }

    pub fn unflag_item(&self, item: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM item_flags WHERE base_key = $1",
            &params![base_key(item)],
        )?;
        Ok(())
    }

    /// The flag on one item, if it carries one.
    pub fn item_flag(&self, item: &str) -> Result<Option<ItemFlag>> {
        let k = base_key(item);
        Ok(self
            .conn
            .query_row(
                "SELECT note, flagged_at FROM item_flags WHERE base_key = $1",
                &params![&k],
                |r| {
                    Ok(ItemFlag {
                        item: item.to_string(),
                        base_key: k.clone(),
                        note: r.get(0)?,
                        flagged_at: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Every flagged item, newest first — the worklist.
    ///
    /// The display name comes from the same union every other item list uses,
    /// so a flag on an item known only from a tooltip still shows a name
    /// rather than its key.
    pub fn flagged_items(&self) -> Result<Vec<ItemFlag>> {
        // `ITEM_NAME` reads a column called `k`, so the flags are given one.
        // It is the same expression every other item list titles rows with,
        // which is what makes a flag on an item known only from a tooltip
        // show a name rather than its key.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT k, COALESCE({ITEM_NAME}, k), note, flagged_at
               FROM (SELECT base_key AS k, note, flagged_at FROM item_flags)
              ORDER BY flagged_at DESC"
        ))?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok(ItemFlag {
                    base_key: r.get(0)?,
                    item: split_variant(&r.get::<_, String>(1)?).0,
                    note: r.get(2)?,
                    flagged_at: r.get(3)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// The contributor a promoted overlay row is filed under.
///
/// Its own name, not the person who typed it and not the workstation's. Three
/// things follow from that and each of them is the reason:
///
///   * an ingest deletes the contributor's rows before writing a bundle's, so
///     filing the overlay under `hammackj` would make the next refresh from
///     that machine delete every recipe stated on the site;
///   * `COUNT(DISTINCT id)` is how the counts are taken, and `recipe_id`
///     folds product, skill and components -- so a recipe that is both stated
///     on the site and carried by a bundle is one recipe with two
///     contributors, which is what it is;
///   * `DELETE FROM recipes WHERE contributor = 'site'` is then a clean way to
///     lay the overlay down again, which is what `--promote-content` does
///     after a publish rebuilds the schema without it.
pub const OVERLAY_CONTRIBUTOR: &str = "site";

/// The contributor a person's icon choice is filed under, and the order that
/// makes the choice win.
///
/// `item_icons` is keyed on `(contributor, base_key)`, so an item can carry
/// several rows: one per person who photographed it, plus at most one chosen
/// on the site. Every read of an icon asks for `LIMIT 1`, and before this
/// there was no `ORDER BY` — the row that came back was whichever the engine
/// reached first, which is stable enough to look deliberate and is not.
///
/// That is fine while the rows only disagree about a matcher's confidence.
/// It is not fine once one of them is a decision: somebody looking at the
/// window and choosing the icon must not be overruled by a match they were
/// correcting, and "the picker did nothing" is exactly what it would look
/// like. So a pick sorts first, everywhere.
///
/// Spelled as a `CASE` rather than `ORDER BY (contributor = ...) DESC`
/// because the two backends disagree about what comparing text yields --
/// SQLite an integer, PostgreSQL a boolean -- and this reads the same in
/// both. `$1`-free on purpose: it is concatenated into queries that number
/// their own parameters.
pub const ICON_PICK_FIRST: &str = "ORDER BY CASE WHEN contributor = 'site-pick' THEN 0 ELSE 1 END";

impl Store {
    /// Copy one stated recipe into the game schema, where the reader's pages
    /// look for it.
    ///
    /// # Why a copy and not a read of `site.content`
    ///
    /// Because a recipe is reached by half a dozen paths -- the tradeskill
    /// list, the item page, the counts on the front page, `ITEM_KEYS`, the
    /// search weights -- and every one of them is SQL over `recipes` and
    /// `recipe_components`. Teaching each of those to union in a second
    /// source is six chances to miss one, and a missed one is a page that is
    /// silently short rather than an error anybody sees.
    ///
    /// The copy is derived and disposable: `site.content` is the source, this
    /// is a cache, and a publish is allowed to destroy it because
    /// `--promote-content` lays it down again.
    ///
    /// # Why it is byte-identical to the bundle's row
    ///
    /// The payload is parsed back through `eqlparser_core::recipe::Recipe`,
    /// which is the type `--game-recipes` reads the asset into. So the row
    /// this writes and the row an export-and-ingest would write come from the
    /// same struct through the same `recipe_id`, and the same recipe stated
    /// twice is one id rather than two near-identical ones.
    /// # Why the payload and not a `StatedRecipe`
    ///
    /// Because the payload is the whole entry and `StatedRecipe` is the part
    /// the form edits. Going through the struct dropped `containers`, and
    /// `recipe_id` hashes containers -- so a promoted recipe hashed to a
    /// different id from the identical one the bundle carried, and 163
    /// promoted recipes met 164 imported ones and the site counted 318
    /// instead of 164. Measured on the dev box before it reached production.
    /// # `release`
    ///
    /// Whether to also mark the recipe published and verified. True for a
    /// recipe an editor typed into the builder: they are the person who
    /// decides, and both marks are true by construction of somebody writing
    /// the ingredient list down.
    ///
    /// False for anything imported, and this is not a detail. The asset holds
    /// 163 recipes and only 33 had been released --- the rest are a review
    /// backlog, one editorial decision per recipe. Releasing them because
    /// they were imported took 130 held-back recipes and published them in
    /// one command: measured on the dev box, where Alchemy went from 24 to
    /// 154 and nothing said so.
    pub fn promote_recipe(&self, payload: &serde_json::Value, release: bool) -> Result<String> {
        let parsed: eqlparser_core::recipe::Recipe = serde_json::from_value(payload.clone())
            .with_context(|| "this is not a recipe the export could read".to_string())?;
        let id = recipe_id(&parsed);
        let who = OVERLAY_CONTRIBUTOR;
        self.conn.execute(
            "INSERT INTO recipes
             (contributor, id, product, product_key, product_base_key, product_tier,
              skill, skill_key, yields, trivial, containers, notes, has_components)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT (contributor, id) DO UPDATE SET
                    product = excluded.product,
                    product_key = excluded.product_key,
                    product_base_key = excluded.product_base_key,
                    product_tier = excluded.product_tier,
                    skill = excluded.skill,
                    skill_key = excluded.skill_key,
                    yields = excluded.yields,
                    trivial = excluded.trivial,
                    containers = excluded.containers,
                    notes = excluded.notes,
                    has_components = excluded.has_components",
            &params![
                who,
                id,
                parsed.product,
                key(&parsed.product),
                base_key(&parsed.product),
                split_variant(&parsed.product).1,
                parsed.skill,
                key(&parsed.skill),
                parsed.yields,
                parsed.trivial,
                parsed.containers.join("|"),
                parsed.notes.join("\n"),
                parsed.components.is_some() as i64
            ],
        )?;
        // Laid down whole rather than merged: a correction that drops a
        // component has to drop the row, and the ingest's `qty + excluded.qty`
        // is for two contributors reporting the same combine, not for one
        // contributor stating the same recipe twice.
        self.conn.execute(
            "DELETE FROM recipe_components WHERE contributor = $1 AND recipe_id = $2",
            &params![who, id],
        )?;
        for c in parsed.components.iter().flatten() {
            self.conn.execute(
                "INSERT INTO recipe_components
                 (contributor, recipe_id, item, item_key, base_key, tier, qty, vendor)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT(contributor, recipe_id, item_key)
                 DO UPDATE SET qty = excluded.qty",
                &params![
                    who,
                    id,
                    c.item,
                    key(&c.item),
                    base_key(&c.item),
                    split_variant(&c.item).1,
                    c.qty,
                    c.vendor as i64
                ],
            )?;
        }
        if release {
            // The two marks mean "worth showing" and "this is the recipe, not
            // what a log watched come out of a depot". Both are true by
            // construction of somebody typing the ingredient list, and the
            // gate hides a recipe that has neither -- so without this a
            // recipe would be stated, saved, promoted, and still not appear.
            self.mark_recipe(&parsed.product, &parsed.skill, RecipeMark::Published, true)?;
            self.mark_recipe(&parsed.product, &parsed.skill, RecipeMark::Verified, true)?;
            // And not a draft: a stated recipe is the thing a draft was
            // waiting for. Left standing, the page would carry a "draft" tag
            // over an ingredient list somebody wrote down.
            self.mark_recipe(&parsed.product, &parsed.skill, RecipeMark::Draft, false)?;
        }
        //
        // One caveat, which is the mark key's and not this function's: a mark
        // hangs on a product and a skill, and three recipes can share that
        // pair. Holding one of the salvage recipes back holds all three, and
        // re-stating any of them releases all three. Worth knowing before
        // reaching for the hold-back button on a product with alternates.
        Ok(id)
    }

    /// Copy one stated raid into the game schema. See `promote_recipe`.
    /// `release` as `promote_recipe`: an editor's own statement is released,
    /// and an import leaves whatever decision was already recorded.
    pub fn promote_raid(&self, payload: &serde_json::Value, release: bool) -> Result<()> {
        let r: StatedRaid = serde_json::from_value(payload.clone())
            .context("this is not a raid the export could read")?;
        let r = &r;
        let who = OVERLAY_CONTRIBUTOR;
        let raid = r.raid.trim();
        anyhow::ensure!(!raid.is_empty(), "a raid needs a name");
        let rk = key(raid);
        self.conn.execute(
            "INSERT INTO raids
             (contributor, expansion, sort_order, raid, raid_key, zone, zone_key)
             VALUES ($1,$2,$3,$4,$5,$6,$7)
             ON CONFLICT (contributor, raid_key) DO UPDATE SET
                    expansion = excluded.expansion,
                    sort_order = excluded.sort_order,
                    raid = excluded.raid,
                    zone = excluded.zone,
                    zone_key = excluded.zone_key",
            &params![
                who,
                r.expansion.trim(),
                r.order,
                raid,
                rk,
                r.zone.trim(),
                key(r.zone.trim())
            ],
        )?;
        self.conn.execute(
            "DELETE FROM raid_encounters WHERE contributor = $1 AND raid_key = $2",
            &params![who, rk],
        )?;
        for (n, e) in r
            .encounters
            .iter()
            .map(|e| e.trim())
            .filter(|e| !e.is_empty())
            .enumerate()
        {
            self.conn.execute(
                "INSERT INTO raid_encounters
                 (contributor, raid_key, creature, creature_key, seq)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT (contributor, raid_key, creature_key)
                 DO UPDATE SET creature = excluded.creature, seq = excluded.seq",
                &params![who, rk, e, key(e), n as i64],
            )?;
        }
        if release {
            self.mark_raid(raid, RaidMark::Published, true)?;
            self.mark_raid(raid, RaidMark::Verified, true)?;
            self.mark_raid(raid, RaidMark::Draft, false)?;
        }
        Ok(())
    }

    /// Take one stated recipe's overlay rows back out.
    ///
    /// What a correction needs: the corrected version is a different `id`,
    /// because `recipe_id` folds the components in, so promoting it leaves
    /// the version it replaced standing beside it. The site would then show
    /// the mistake and the fix as two recipes.
    ///
    /// The marks are left alone, for the reason `clear_overlay` gives.
    pub fn demote_recipe(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(parsed) = serde_json::from_value::<eqlparser_core::recipe::Recipe>(payload.clone())
        else {
            // Nothing to take down: a payload this cannot read was never
            // promoted, because `promote_recipe` reads it the same way.
            return Ok(());
        };
        let id = recipe_id(&parsed);
        self.conn.execute(
            "DELETE FROM recipe_components WHERE contributor = $1 AND recipe_id = $2",
            &params![OVERLAY_CONTRIBUTOR, id.clone()],
        )?;
        self.conn.execute(
            "DELETE FROM recipes WHERE contributor = $1 AND id = $2",
            &params![OVERLAY_CONTRIBUTOR, id],
        )?;
        Ok(())
    }

    /// Take one stated raid's overlay rows back out. See `demote_recipe`.
    /// Copy one quest written on the site into the game schema.
    ///
    /// The same arrangement as `promote_recipe` and `promote_raid`, with one
    /// difference worth stating plainly: `quests` is the only overlay table a
    /// **bundle** also writes. A quest parsed out of somebody's log and a
    /// quest typed into the builder land in the same table.
    ///
    /// They do not collide, and the reason is the primary key. It is
    /// `(contributor, name_key)`, this writes only the `OVERLAY_CONTRIBUTOR`
    /// row, and `quests_where` has always aggregated across contributors --
    /// picking, per field, the first one who said anything. So stating a
    /// quest adds a voice rather than overwriting three; a field the builder
    /// leaves blank falls back to whatever a log saw, which is the behaviour
    /// wanted and not a compromise.
    ///
    /// # `release`
    ///
    /// As `promote_recipe`: true for a quest an editor typed, because the
    /// gate wants `quest` *and* `quest-verified` and both are true by
    /// construction of somebody writing the walkthrough down. Without it the
    /// quest would be stated, saved, promoted and still invisible -- which is
    /// exactly how the recipe builder shipped, and the reason this argument
    /// exists rather than being assumed.
    pub fn promote_quest(&self, payload: &serde_json::Value, release: bool) -> Result<()> {
        let q: crate::bundle::Quest = serde_json::from_value(payload.clone())
            .context("this is not a quest the export could read")?;
        let name = q.name.trim();
        anyhow::ensure!(!name.is_empty(), "a quest needs a name");
        let nk = key(name);
        let who = OVERLAY_CONTRIBUTOR;

        // The same columns the ingest writes, because the reader does not
        // know which of the two put a row here and must not be able to tell.
        self.conn.execute(
            "INSERT INTO quests
             (contributor, name, name_key, giver, zone, zone_key, classes,
              start, steps, items, reward, notes, dialogue, source, task,
              weekly, updated, achievement, verified, reward_coin, reward_one_of)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21)
             ON CONFLICT (contributor, name_key) DO UPDATE SET
                    name = excluded.name,
                    giver = excluded.giver,
                    zone = excluded.zone,
                    zone_key = excluded.zone_key,
                    classes = excluded.classes,
                    start = excluded.start,
                    steps = excluded.steps,
                    items = excluded.items,
                    reward = excluded.reward,
                    notes = excluded.notes,
                    dialogue = excluded.dialogue,
                    source = excluded.source,
                    task = excluded.task,
                    weekly = excluded.weekly,
                    updated = excluded.updated,
                    achievement = excluded.achievement,
                    verified = excluded.verified,
                    reward_coin = excluded.reward_coin,
                    reward_one_of = excluded.reward_one_of",
            &params![
                who,
                name,
                nk.clone(),
                q.giver.trim(),
                q.zone.trim(),
                key(q.zone.trim()),
                q.classes.join("|"),
                q.start,
                serde_json::to_string(&q.steps)?,
                serde_json::to_string(&q.items)?,
                q.reward,
                q.notes,
                serde_json::to_string(&q.dialogue)?,
                // "web" and not "manual": the page says where a description
                // came from, and "somebody typed it into the builder" is a
                // different provenance from "somebody wrote it in an asset
                // file", even though both are a person's word.
                if q.source.trim().is_empty() {
                    "web"
                } else {
                    q.source.trim()
                },
                q.task as i64,
                q.weekly as i64,
                time::OffsetDateTime::now_utc().unix_timestamp(),
                q.achievement.trim(),
                q.verified as i64,
                match &q.reward_coin {
                    Some(c) => serde_json::to_string(c)?,
                    None => String::new(),
                },
                if q.reward_one_of.is_empty() {
                    String::new()
                } else {
                    serde_json::to_string(&q.reward_one_of)?
                }
            ],
        )?;

        // Laid down whole, like a recipe's components: a correction that
        // drops an item has to drop the row, and this contributor's list is
        // the whole of what this contributor claims.
        self.conn.execute(
            "DELETE FROM quest_items WHERE contributor = $1 AND name_key = $2",
            &params![who, nk.clone()],
        )?;
        for entry in &q.items {
            // Through the same two rules the ingest uses, or the builder's
            // "Metal Bits x400" would index an item the ingest never would
            // and the two rows would disagree about what the quest wants.
            let item = crate::store::trim_quest_item(entry);
            if item.is_empty() {
                continue;
            }
            let item = crate::store::split_quest_item(item, name);
            self.conn.execute(
                "INSERT INTO quest_items (contributor, name_key, item, base_key)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (contributor, name_key, base_key)
                 DO UPDATE SET item = excluded.item",
                &params![who, nk.clone(), &item, base_key(&item)],
            )?;
        }

        if release {
            self.publish_quest(name, true)?;
            self.verify_quest(name, true)?;
            // And not a draft. A draft is the note that says this quest is
            // waiting to be written; left standing over a walkthrough
            // somebody just wrote, it says the opposite of the truth.
            self.draft_quest(name, false)?;
        }
        Ok(())
    }

    /// Copy one editor's note about a creature into the game schema.
    ///
    /// Two tables, because the note is two different kinds of claim:
    ///
    /// `npc_notes` takes the subtitle, the prose and the pictures. Those hang
    /// off the creature's page and have no position.
    ///
    /// `markers` takes the positions, as `OVERLAY_CONTRIBUTOR` rows beside
    /// the contributors' own. Where the site has placed a creature in a zone,
    /// the observations for that creature in that zone are **not also drawn**
    /// — see [`crate::store::keys::marker_is_not_superseded`]. A correction
    /// that added a pin next to the one it corrected would be a duplicate,
    /// which is the opposite of what an editor pressing save meant.
    ///
    /// A zone with no shortname on file cannot carry a marker, because a
    /// shortname is what names the map a position is plotted against. The
    /// note is still written; the positions are refused, loudly, rather than
    /// stored against an empty archive where they would be drawn on nothing.
    pub fn promote_npc(&self, payload: &serde_json::Value) -> Result<()> {
        let n: crate::store::types::NpcNote = serde_json::from_value(payload.clone())
            .context("this is not a note about a creature")?;
        let name = n.name.trim();
        let zone = n.zone.trim();
        anyhow::ensure!(!name.is_empty(), "a note needs the creature it is about");
        anyhow::ensure!(
            !zone.is_empty(),
            "a note needs the zone whose page it is on"
        );
        // The parser's own folding, not a second copy of it: a note about
        // `a shadowknight` has to reach the page filed under `shadowknight`.
        let nk = key(eqlparser_core::drops::canonical_npc(name));
        let zk = key(zone);
        let who = OVERLAY_CONTRIBUTOR;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();

        self.conn.execute(
            "INSERT INTO npc_notes
             (contributor, name, name_key, zone, zone_key, role, note, shots, updated)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
             ON CONFLICT (contributor, name_key, zone_key) DO UPDATE SET
                    name = excluded.name,
                    zone = excluded.zone,
                    role = excluded.role,
                    note = excluded.note,
                    shots = excluded.shots,
                    updated = excluded.updated",
            &params![
                who,
                name,
                nk.clone(),
                zone,
                zk.clone(),
                n.role.trim(),
                n.note.trim(),
                serde_json::to_string(&n.shots)?,
                now
            ],
        )?;

        // Laid down whole. An editor who deletes a position has to have the
        // row go, and this contributor's list is the whole of what it claims.
        self.conn.execute(
            "DELETE FROM markers WHERE contributor = $1 AND name_key = $2",
            &params![who, nk.clone()],
        )?;
        if n.spots.is_empty() {
            return Ok(());
        }
        let short: Option<String> = self
            .conn
            .query_row(
                "SELECT MIN(zone_short) FROM zone_shortnames WHERE lower(zone) = $1",
                &params![zk],
                |r| r.get(0),
            )
            .optional()?
            .flatten()
            .filter(|s: &String| !s.is_empty());
        let Some(short) = short else {
            anyhow::bail!(
                "{zone} has no map archive on file, so a position in it cannot \
                 be plotted. The pairing comes from a `/who` line; the note \
                 itself is saved."
            )
        };
        // `craft` where the editor said so, `npc` otherwise. Never empty: the
        // creature page reads the word and `""` is not one of the four it
        // knows.
        let kind = match n.kind.trim() {
            "" => "npc",
            k => k,
        };
        for sp in &n.spots {
            self.conn.execute(
                "INSERT INTO markers
                 (contributor, name, name_key, zone_short, x, y, z, kind, role)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT (contributor, zone_short, name_key, x, y) DO UPDATE SET
                        name = excluded.name,
                        z = excluded.z,
                        kind = excluded.kind,
                        role = excluded.role",
                &params![
                    who,
                    name,
                    nk.clone(),
                    short.clone(),
                    sp.x,
                    sp.y,
                    sp.z,
                    kind,
                    n.role.trim()
                ],
            )?;
        }
        Ok(())
    }

    /// Lift a note the site stated, leaving every observation behind it.
    ///
    /// Both tables, unlike `demote_quest`: a note whose row went but whose
    /// markers stayed would leave a creature standing where an editor put it
    /// with nothing on the site saying anybody had.
    pub fn demote_npc(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(n) = serde_json::from_value::<crate::store::types::NpcNote>(payload.clone()) else {
            return Ok(());
        };
        let nk = key(eqlparser_core::drops::canonical_npc(n.name.trim()));
        if nk.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "DELETE FROM npc_notes WHERE contributor = $1 AND name_key = $2 AND zone_key = $3",
            &params![OVERLAY_CONTRIBUTOR, nk.clone(), key(n.zone.trim())],
        )?;
        self.conn.execute(
            "DELETE FROM markers WHERE contributor = $1 AND name_key = $2",
            &params![OVERLAY_CONTRIBUTOR, nk],
        )?;
        Ok(())
    }

    /// Lift a quest the site stated, leaving anything a log said about it.
    ///
    /// Only the overlay row: the marks stay. Taking a name out of the builder
    /// is not the same decision as un-releasing the quest, and a demote that
    /// silently unpublished one would make renaming a quest an act of
    /// hiding it.
    pub fn demote_quest(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(q) = serde_json::from_value::<crate::bundle::Quest>(payload.clone()) else {
            return Ok(());
        };
        let nk = key(q.name.trim());
        if nk.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "DELETE FROM quest_items WHERE contributor = $1 AND name_key = $2",
            &params![OVERLAY_CONTRIBUTOR, nk.clone()],
        )?;
        self.conn.execute(
            "DELETE FROM quests WHERE contributor = $1 AND name_key = $2",
            &params![OVERLAY_CONTRIBUTOR, nk],
        )?;
        Ok(())
    }

    pub fn demote_raid(&self, payload: &serde_json::Value) -> Result<()> {
        let Ok(r) = serde_json::from_value::<StatedRaid>(payload.clone()) else {
            return Ok(());
        };
        let rk = key(r.raid.trim());
        if rk.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "DELETE FROM raid_encounters WHERE contributor = $1 AND raid_key = $2",
            &params![OVERLAY_CONTRIBUTOR, rk.clone()],
        )?;
        self.conn.execute(
            "DELETE FROM raids WHERE contributor = $1 AND raid_key = $2",
            &params![OVERLAY_CONTRIBUTOR, rk],
        )?;
        Ok(())
    }

    /// Every editorial mark this schema holds, for the one-time carry into
    /// `site`. `(kind, key, marked)`.
    pub fn all_marks(&self) -> Result<Vec<(String, String, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT kind, key, marked FROM published ORDER BY kind, key")?;
        let rows = st.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The same for item flags. `(base_key, note, flagged_at)`.
    pub fn all_flags(&self) -> Result<Vec<(String, String, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT base_key, note, flagged_at FROM item_flags ORDER BY base_key")?;
        let rows = st.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Put `site`'s marks in front of the reader, replacing what is there.
    ///
    /// # Why replaced and not merged
    ///
    /// Because an un-mark has to work. A publish loads the workstation's
    /// snapshot, marks and all, so a merge would leave every row the snapshot
    /// carries standing --- and a recipe taken down on the site would come
    /// back at the next deploy. Which is the bug this whole move exists to
    /// remove, not a smaller version of it.
    ///
    /// Replacing is also why the caller must check that `site` has actually
    /// been imported first. This function will happily delete 376 marks and
    /// write none, because that is exactly what "the editor removed them all"
    /// looks like from here. `Site::marks_imported` is what tells the two
    /// apart, and `--promote-content` asks it.
    ///
    /// Returns `(removed, written)`.
    pub fn replace_marks(&mut self, marks: &[(String, String, i64)]) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;
        let removed = tx.execute("DELETE FROM published", &[])?;
        for (kind, key, marked) in marks {
            tx.execute(
                "INSERT INTO published (kind, key, marked) VALUES ($1, $2, $3)
                 ON CONFLICT (kind, key) DO UPDATE SET marked = excluded.marked",
                &params![kind, key, *marked],
            )?;
        }
        tx.commit()?;
        Ok((removed, marks.len()))
    }

    /// The same for item flags. See `replace_marks`.
    pub fn replace_flags(&mut self, flags: &[(String, String, i64)]) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;
        let removed = tx.execute("DELETE FROM item_flags", &[])?;
        for (base_key, note, at) in flags {
            tx.execute(
                "INSERT INTO item_flags (base_key, note, flagged_at) VALUES ($1, $2, $3)
                 ON CONFLICT (base_key) DO UPDATE SET
                        note = excluded.note, flagged_at = excluded.flagged_at",
                &params![base_key, note, *at],
            )?;
        }
        tx.commit()?;
        Ok((removed, flags.len()))
    }

    /// Lay the site's icon choices into `item_icons`, replacing the ones
    /// laid last time and nothing else.
    ///
    /// Unlike `replace_marks` this does *not* clear the table. `published`
    /// and `item_flags` hold only editorial decisions, so replacing all of
    /// them is replacing what the site said. `item_icons` holds two different
    /// kinds of row that happen to share a table: what somebody photographed,
    /// which belongs to a contributor and arrives in a bundle, and what
    /// somebody chose, which belongs to the site. Clearing the table would
    /// delete the first kind on the way to relaying the second, and a publish
    /// would not put it back — the bundles are not re-ingested.
    ///
    /// So the delete is narrowed to [`crate::site::icons::PICKED_BY`], which
    /// is the same arrangement `clear_overlay` uses and the reason that
    /// contributor name is reserved.
    ///
    /// Returns (removed, laid).
    pub fn replace_icon_picks(
        &mut self,
        picks: &[(String, String, i64, f64, f64, String)],
    ) -> Result<(usize, usize)> {
        let picked_by = crate::site::icons::PICKED_BY;
        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM item_icons WHERE contributor = $1",
            &params![picked_by],
        )?;
        for (base_key, item, icon, score, gap, evidence) in picks {
            tx.execute(
                "INSERT INTO item_icons
                     (contributor, item, base_key, icon, score, gap, evidence)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (contributor, base_key) DO UPDATE SET
                        item = excluded.item, icon = excluded.icon,
                        score = excluded.score, gap = excluded.gap,
                        evidence = excluded.evidence",
                &params![picked_by, item, base_key, *icon, *score, *gap, evidence],
            )?;
        }
        tx.commit()?;
        Ok((removed, picks.len()))
    }

    /// Write one chosen icon straight into the cache, so the pick shows now.
    ///
    /// `site.icon_picks` is the source and `replace_icon_picks` is what lays
    /// the whole of it down after a publish. This is the other half of the
    /// same arrangement the item tags use: the source is written, and then
    /// the cache is written too, because an editor who picks an icon and sees
    /// the old one still on the page has no way to tell a saved pick from a
    /// lost one. The promote is what makes it survive; this is what makes it
    /// visible.
    ///
    /// One row, under [`crate::site::icons::PICKED_BY`], replacing whatever
    /// that contributor said before. Nothing photographed is touched.
    pub fn set_icon_pick(
        &self,
        item: &str,
        icon: i64,
        score: f64,
        gap: f64,
        evidence: &str,
    ) -> Result<()> {
        anyhow::ensure!(icon > 0, "an icon number must be positive, not {icon}");
        let key = base_key(item);
        anyhow::ensure!(
            !key.is_empty(),
            "{item:?} has no base key to hang an icon on"
        );
        self.conn.execute(
            "INSERT INTO item_icons
                 (contributor, item, base_key, icon, score, gap, evidence)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (contributor, base_key) DO UPDATE SET
                    item = excluded.item, icon = excluded.icon,
                    score = excluded.score, gap = excluded.gap,
                    evidence = excluded.evidence",
            &params![
                crate::site::icons::PICKED_BY,
                item.trim(),
                &key,
                icon,
                score,
                gap,
                evidence
            ],
        )?;
        Ok(())
    }

    /// Take one chosen icon back out of the cache. See `set_icon_pick`.
    pub fn clear_icon_pick(&self, item: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM item_icons WHERE contributor = $1 AND base_key = $2",
            &params![crate::site::icons::PICKED_BY, base_key(item)],
        )?;
        Ok(n > 0)
    }

    /// Which icon a person chose for this item, if one did.
    ///
    /// Distinct from `item_icon`, which answers "what should the page draw"
    /// and will happily give back a photographed icon. This answers "has
    /// somebody decided", which is what the picker needs to show its state.
    pub fn chosen_icon(&self, item: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT icon FROM item_icons WHERE contributor = $1 AND base_key = $2",
                &params![crate::site::icons::PICKED_BY, base_key(item)],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Take the whole overlay down, so it can be laid again.
    ///
    /// The marks are deliberately left: a mark is an editor's decision about
    /// a product and a skill, not about a row, and clearing them would make
    /// re-promoting a recipe an act that silently un-holds one somebody had
    /// held back. The rows are what this owns.
    /// # Every table an overlay writes has to be here
    ///
    /// `quests` and `quest_items` were not, for the first four months they
    /// existed. A walkthrough typed into the builder was written straight
    /// into the game schema and never laid again, so the next publish -- which
    /// replaces the whole schema from the bundles -- dropped it, while
    /// `site.content` still held it and the marks still said it was released
    /// and verified. What a reader saw afterwards was a quest marked
    /// **verified** with no walkthrough on it.
    ///
    /// The list to check this against is [`crate::pg::OVERLAY_TABLES`], which
    /// is what the site is *granted* to write. A table granted there and
    /// absent here is a row nothing ever puts back.
    pub fn clear_overlay(&self) -> Result<()> {
        for t in [
            "recipes",
            "recipe_components",
            "raids",
            "raid_encounters",
            "quests",
            "quest_items",
            "markers",
            "npc_notes",
            "book_pages",
            "book_tags",
            "book_recipes",
        ] {
            self.conn.execute(
                &format!("DELETE FROM {t} WHERE contributor = $1"),
                &params![OVERLAY_CONTRIBUTOR],
            )?;
        }
        Ok(())
    }

    /// Add or replace a stated recipe in the asset the export reads.
    ///
    /// Keyed on product and skill together, because the same product can be
    /// made by two skills and replacing on the product alone would silently
    /// discard one of them.
    ///
    /// Written whole rather than appended: the file is a JSON document and a
    /// half-written one is worse than an unwritten one. The temporary file and
    /// rename are what make a crash mid-write leave the previous version in
    /// place rather than nothing at all.
    pub fn state_recipe(path: &std::path::Path, r: &StatedRecipe) -> Result<usize> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut doc: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as recipes", path.display()))?;
        let list = doc
            .get_mut("recipes")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| anyhow::anyhow!("{} has no recipes array", path.display()))?;

        let want = r.key();
        let same = |v: &serde_json::Value| {
            serde_json::from_value::<StatedRecipe>(v.clone())
                .is_ok_and(|e| e.key().eq_ignore_ascii_case(&want))
        };
        match list.iter().position(same) {
            // Written over the entry it replaces, not in place of it: the
            // form does not know about `containers`, `source` or `notes`, and
            // 153 of the recipes in this file name a container.
            Some(i) => list[i] = r.entry_over(Some(&list[i])),
            None => list.push(r.entry()),
        }
        let total = list.len();

        // One space, which is the indent the file is already written with --
        // `to_string_pretty` uses two, and reindenting the whole document to
        // add one recipe would bury the change in a 180-line diff. Together
        // with serde_json's `preserve_order`, adding a recipe now shows up in
        // git as the recipe that was added.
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
}

impl Store {
    /// Every item name the site has a page for, sorted.
    ///
    /// For the recipe builder's autocomplete. `ITEM_KEYS` is the set of things
    /// with a page and `ITEM_NAME` is how each is spelled, so a name offered
    /// here is a name that resolves -- which is the whole point of offering
    /// it. Typing `Fish Scale` where the item is `Fish Scales` files a recipe
    /// against a key nothing else uses, and nothing downstream complains.
    pub fn item_names(&self) -> Result<Vec<String>> {
        // # Why this is three layers and not one
        //
        // It was one, and it was SQLite-only in three separate ways -- which
        // mattered the day the recipe builder stopped being unreachable in
        // production. `EQLDB_SHOW_UNPUBLISHED` gated the page, so nothing
        // ever ran this against PostgreSQL, and the link checker could not
        // reach it either: it walks the pages a reader can get to.
        //
        //   `WHERE nm IS NOT NULL`   SQLite lets WHERE see a SELECT alias.
        //                            PostgreSQL does not, because WHERE is
        //                            evaluated before the select list, and
        //                            answers `column "nm" does not exist`.
        //   `FROM (SELECT ...)`      a derived table needs a name in
        //                            PostgreSQL; SQLite lets it go unnamed.
        //   `COLLATE NOCASE`         a SQLite collation. PostgreSQL has no
        //                            collation by that name at all.
        //
        // So: a wrapping select gives `nm` a scope WHERE can see, every
        // derived table is named, and the ordering is `lower()`, which both
        // engines have. NOCASE folds ASCII only, which is what `lower()`
        // does to this data too -- item names are ASCII -- so the order is
        // the same and not merely similar.
        let sql = format!(
            "SELECT nm FROM (
                 SELECT {name} AS nm
                   FROM (SELECT DISTINCT base_key AS k FROM ({keys})) AS ks
             ) AS named
              WHERE nm IS NOT NULL AND nm <> ''
              ORDER BY lower(nm)",
            name = crate::store::keys::ITEM_NAME,
            keys = crate::store::keys::item_keys(&self.recipe_gate()),
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let v = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Which of these names no item on file answers to.
    ///
    /// Matched on the item key, not the string, so capitalisation and
    /// punctuation differences do not read as a different item -- the same
    /// rule the rest of the site files items under.
    pub fn unknown_item_names(&self, names: &[String]) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        for n in names {
            let k = base_key(n);
            if k.is_empty() {
                continue;
            }
            let found: Option<i64> = self
                .conn
                .query_row(
                    &format!(
                        "SELECT 1 FROM (SELECT DISTINCT base_key AS k FROM ({keys}))
                          WHERE k = $1 LIMIT 1",
                        keys = crate::store::keys::item_keys(&self.recipe_gate())
                    ),
                    &params![k],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_none() {
                missing.push(n.clone());
            }
        }
        Ok(missing)
    }
}
