//! Taking a bundle in.
//!
//! One method, and the one place the contract that holds everything
//! else together is enforced:
//!
//! **A bundle replaces everything its contributor has ever asserted.**
//! Thirty tables are cleared for that contributor and refilled from
//! what arrived. That is what makes a re-export idempotent and a
//! contributor's data removable in one step, and it is why an AA-only
//! bundle cannot be loaded beside a full one under the same name: it
//! would take the drops, kills and achievements with it.
//!
//! Editorial marks live outside it, in `published`, for the same
//! reason. A mark stored here would be rewritten by the next refresh.

use super::*;

/// Every table a **complete** bundle empties for its contributor.
///
/// Thirty-six, and the five that are missing are the whole of the exception:
/// `bundle::NEVER_CLEARED` names them and says why. Everything here is
/// re-derived by the exporter from its own files on every run, so a complete
/// bundle is a complete statement about it and replacing is correct -- and
/// idempotent, which is the property that made all the other machinery
/// unnecessary. Send the same complete bundle twice and the site lands in the
/// same state.
///
/// # What this list used to be
///
/// Thirty-nine, unconditional, and the source of the sentence at the top of
/// this file: *a bundle replaces everything its contributor has ever
/// asserted.* Authorisation was then made per table -- `sources`,
/// `TABLE_SOURCES` and `may_replace`, thirty-nine declarations with two
/// defaults that both answered *yes*, which is the shape behind three
/// data-loss incidents on this board.
///
/// It is now one question, `Bundle::complete`, asked once per bundle in
/// `ingest` below. An incomplete bundle clears nothing at all: the worst it
/// can do is add something wrong, which is retractable, rather than remove
/// something right, which was not.
pub const INGEST_CLEARS: &[&str] = &[
    "logs",
    "drops",
    "drop_places",
    "raids",
    "raid_encounters",
    "class_armor",
    "class_armor_slots",
    "kills",
    "vendors",
    "creatures",
    "creature_melee",
    "creature_casts",
    "recipes",
    "recipe_components",
    "recipe_tools",
    "quests",
    "quest_items",
    "achievements",
    "faction_hits",
    "turnins",
    "considers",
    "forage",
    "spawn_rules",
    "spawn_defaults",
    "markers",
    "books",
    "book_pages",
    "creature_spots",
    "zone_shortnames",
    "aa",
    "aa_observed",
    "spell_grants",
    "skills_seen",
    "abilities",
    "observed_recipes",
    "observed_components",
];

/// The share of a contributor's rows in one table that a complete bundle may
/// remove before somebody has to say so.
///
/// A share and not a count, because the two ends look nothing alike: three
/// drops of 5,623 is a machine that parsed a log the other one never saw, and
/// three rows of four is a bundle that has forgotten what it knows. Only a
/// share separates them.
///
/// Ten percent rather than something tighter because a complete bundle *is*
/// allowed to remove things --- that is what completeness means --- and a
/// guard that fires on every ordinary re-export is a guard that gets
/// `--allow-shrink` typed into the operator's shell alias.
pub const SHRINK_SHARE: f64 = 0.10;

/// How many removed keys a refusal names before it starts counting instead.
const SHRINK_SAMPLE: usize = 5;

impl Store {
    /// Take a bundle in, refusing one that would remove more than
    /// [`SHRINK_SHARE`] of what this contributor holds in any table.
    /// Take out of `who`'s bestiary what is not a creature, and say how much.
    ///
    /// `eqldb-export` has culled these since August, and on 23 Sep production
    /// held 450 of them anyway: eqlparserd builds its own bundles and never
    /// ran the export, so its three from 10--12 Sep brought 535 summoned pets
    /// and put both of the operator's characters in the bestiary. A rule one
    /// generator keeps is a rule the next one does not, so it is kept here,
    /// where every bundle arrives.
    ///
    /// The same two rules as the export, and the same exceptions:
    ///
    /// * **A summoned pet**, a name ending in the whole word `pet`, unless
    ///   something was looted from it or it has killed somebody. Asked of
    ///   every contributor's rows, not just this one's: a drop anybody saw
    ///   makes it a thing you can farm.
    /// * **A character somebody's log belongs to.** Every contributor's, not
    ///   only this one's: the export only knows the logs in its own bundle,
    ///   and a groupmate who contributes dies in your log like anybody else.
    ///
    /// * **Something nothing was ever seen to kill**, and that never killed
    ///   anybody and sells nothing. A melee line files a profile without
    ///   knowing what it is looking at, so standing in a group fills the
    ///   bestiary with the group. Profiles only: a kill tally is a name and a
    ///   count, and judging it by its own count would take every creature.
    ///   Evidence from any contributor keeps a name.
    ///
    /// Only `who`'s rows, because only `who` is being re-stated. Another
    /// contributor's copy goes the next time they send anything.
    pub(super) fn cull_bestiary(tx: &db::Tx, who: &str) -> Result<usize> {
        let mut n = tx.execute(
            &format!(
                "DELETE FROM creatures t WHERE t.contributor = $1
                    AND NOT EXISTS (SELECT 1 FROM creatures c WHERE c.name_key = t.name_key
                                       AND (c.kills > 0 OR c.deaths_to_it > 0))
                    AND NOT EXISTS (SELECT 1 FROM kills k
                                     WHERE k.npc_key = t.name_key AND k.kills > 0)
                    AND NOT EXISTS (SELECT 1 FROM vendors v
                                     WHERE {merchant} = t.name_key)",
                merchant = crate::store::keys::creature_fold("v.merchant_key"),
            ),
            &params![who],
        )?;
        for (table, k) in [("creatures", "name_key"), ("kills", "npc_key")] {
            n += tx.execute(
                &format!(
                    "DELETE FROM {table} t WHERE t.contributor = $1
                        AND t.{k} LIKE '% pet'
                        AND NOT EXISTS (SELECT 1 FROM drops d WHERE d.npc_key = t.{k})
                        AND NOT EXISTS (SELECT 1 FROM creatures c
                                         WHERE c.name_key = t.{k} AND c.deaths_to_it > 0)"
                ),
                &params![who],
            )?;
            n += tx.execute(
                &format!(
                    "DELETE FROM {table} t WHERE t.contributor = $1
                        AND t.{k} IN (SELECT {folded} FROM logs WHERE trim(character) <> '')",
                    folded = crate::store::keys::sql_key("character"),
                ),
                &params![who],
            )?;
        }
        Ok(n)
    }

    /// Replace everything `bundle.contributor` has previously asserted with
    /// what this bundle says.
    ///
    /// The whole substitution is one transaction: a bundle that fails halfway
    /// leaves the site exactly as it was, rather than with a contributor's
    /// facts deleted and not yet replaced.
    pub fn ingest(&mut self, bundle: &Bundle, id: &str, now: i64) -> Result<IngestStats> {
        self.ingest_inner(bundle, id, now, false, false, false)
    }

    /// The same, letting a complete bundle replace a newer one.
    ///
    /// For an operator who means to go back: `--allow-rollback` on their own
    /// command, never a bundle field, for the reason `ingest_allowing_shrink`
    /// gives. `allow_shrink` rides along because a rollback usually shrinks.
    pub fn ingest_allowing_rollback(
        &mut self,
        bundle: &Bundle,
        id: &str,
        now: i64,
        dry: bool,
        allow_shrink: bool,
    ) -> Result<IngestStats> {
        self.ingest_inner(bundle, id, now, dry, allow_shrink, true)
    }

    /// The same, with the shrink guard stood down.
    ///
    /// The override belongs to a person and never to the wire. There is no
    /// bundle field that reaches this: a document must not be able to
    /// authorise its own deletions, which is the whole lesson of `sources`
    /// and `may_replace`. It is `--allow-shrink` on the operator's own
    /// command, spelled the way `rebuild.sh` already spells it.
    pub fn ingest_allowing_shrink(
        &mut self,
        bundle: &Bundle,
        id: &str,
        now: i64,
    ) -> Result<IngestStats> {
        self.ingest_inner(bundle, id, now, false, true, false)
    }

    /// What `ingest` would do, without doing it.
    ///
    /// Does the whole thing in a transaction and rolls it back, rather than
    /// reimplementing the arithmetic beside it. A second implementation of
    /// "what would this replace" is a second thing to get wrong, and it would
    /// be wrong in the direction that matters: reassuring.
    ///
    /// Worth having because the interesting half of an ingest is the
    /// deleting. A bundle that declares a source and carries no rows for it
    /// is *stating that the source is empty* -- see
    /// `a_source_read_and_found_empty_still_clears_the_table` -- so a
    /// hand-made bundle with a plausible `sources` list and no data is a
    /// deletion with a friendly name. Sending one to `POST /api/bundle`
    /// cleared 3,303 of the operator's rows on the test box, which is how
    /// this came to exist.
    pub fn ingest_dry(&mut self, bundle: &Bundle, id: &str, now: i64) -> Result<IngestStats> {
        self.ingest_inner(bundle, id, now, true, false, false)
    }

    /// A rehearsal that reports a shrink instead of refusing over it.
    ///
    /// What the inspector and `--dry-run` want: *show me what this would do*,
    /// including the part that would stop it. A rehearsal that refuses tells
    /// the operator less than one that lays the removal out and lets them
    /// decide.
    pub fn ingest_dry_allowing_shrink(
        &mut self,
        bundle: &Bundle,
        id: &str,
        now: i64,
    ) -> Result<IngestStats> {
        self.ingest_inner(bundle, id, now, true, true, false)
    }

    fn ingest_inner(
        &mut self,
        bundle: &Bundle,
        id: &str,
        now: i64,
        dry: bool,
        allow_shrink: bool,
        allow_rollback: bool,
    ) -> Result<IngestStats> {
        crate::check_bundle(bundle)?;
        // Before anything is written, and before the contributor's existing
        // facts are deleted below: a bundle from the wrong game must not cost
        // a contributor the rows they already had.
        bundle.check_game()?;
        let who = bundle.contributor.trim();
        anyhow::ensure!(!who.is_empty(), "bundle has no contributor");
        refuse_unplayed_logs(bundle)?;

        let tx = self.conn.transaction()?;
        let mut stats = IngestStats::default();

        // A complete bundle replaces its contributor's rows, so an older one
        // arriving after a newer one rolls the newer facts back: a retried
        // upload, or one accepted late, finished on the stale snapshot, and
        // the shrink guard cannot see it when the keys are the same and only
        // the counts went down (EQLDB-274). So a complete bundle must be at
        // least as new as every bundle this contributor has had ingested.
        // The same bundle again is not older than itself, and an incomplete
        // one merges as it always did.
        //
        // Locked per contributor for the length of the transaction, so two
        // workers cannot both pass the check and then both write.
        if bundle.complete {
            tx.execute(
                "SELECT pg_advisory_xact_lock(hashtext('eqldb-ingest:' || $1))",
                &params![who],
            )?;
            let newer: Option<(String, i64)> = tx
                .query_row(
                    "SELECT id, generated_at FROM bundles
                      WHERE contributor = $1 AND id <> $2 AND generated_at > $3
                      ORDER BY generated_at DESC LIMIT 1",
                    &params![who, id, bundle.generated_at],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?;
            if let Some((newer_id, newer_at)) = newer {
                anyhow::ensure!(
                    allow_rollback,
                    "{id} from {who} was generated {} and {newer_id}, already \
                     ingested, was generated {}. A complete bundle replaces \
                     everything {who} holds, so this would roll the newer \
                     facts back. Nothing was written. If going back is meant, \
                     ingest it with --allow-rollback.",
                    crate::fmt::datetime(bundle.generated_at),
                    crate::fmt::datetime(newer_at),
                );
                stats.rolled_back_from = Some(newer_id);
            }
        }

        // What this contributor holds, by key, before any of it is deleted.
        //
        // Keys and not counts. The measurement that prompted the guard had
        // the counts going the wrong way: a complete export from the
        // operator's own live parser history added 1,673 drops and removed 3,
        // so the table grew by 1,670 and three rows disappeared inside the
        // increase. Nothing watching sizes can see that.
        //
        // Only for a complete bundle: an incomplete one deletes nothing, so
        // there is nothing to compare against and no reason to pay for the
        // snapshot.
        let held = if bundle.complete {
            snapshot_keys(&tx, who)?
        } else {
            Vec::new()
        };

        // One question, asked once. `bundle.complete` says this export
        // re-derived everything from its own files, so its contributor's rows
        // are that bundle's to re-lay. Anything else merges.
        //
        // What is not here any more: a `may_replace` call per table, reading
        // a `sources` list against `TABLE_SOURCES`. That answered *yes* for a
        // table it had never heard of and *yes* for a bundle too old to state
        // its sources, and both defaults are behind incidents on file. There
        // is no default to get wrong when there is one flag and it is false.
        if bundle.complete {
            for table in INGEST_CLEARS {
                let n = tx.execute(
                    &format!("DELETE FROM {table} WHERE contributor = $1"),
                    &params![who],
                )?;
                stats.replaced += n;
            }
        } else {
            // Reported rather than silent: an incomplete bundle leaving rows
            // standing is the ordinary case now, and an operator watching a
            // number go up wants to know it was kept rather than counted.
            for table in INGEST_CLEARS {
                let held = tx.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE contributor = $1"),
                    &params![who],
                    |r| r.get::<_, i64>(0),
                )?;
                if held > 0 {
                    stats.kept.push((table.to_string(), held as usize));
                }
            }
        }

        for l in &bundle.logs {
            tx.execute(
                "INSERT INTO logs (contributor, id, character, server, bytes, last_seen)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (contributor, id) DO UPDATE SET
                        character = excluded.character,
                        server = excluded.server,
                        bytes = excluded.bytes,
                        last_seen = excluded.last_seen",
                &params![
                    who,
                    l.id,
                    l.character,
                    l.server,
                    l.bytes as i64,
                    l.last_seen
                ],
            )?;
            stats.logs += 1;
        }

        for d in &bundle.drops {
            tx.execute(
                "INSERT INTO drops
                 (contributor, server, ruleset, item, item_key, base_key, tier, npc, npc_key, zones, looted, quantity, first_seen, last_seen, grades)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
                 ON CONFLICT (contributor, server, item_key, npc_key) DO UPDATE SET
                        ruleset = excluded.ruleset,
                        item = excluded.item,
                        base_key = excluded.base_key,
                        tier = excluded.tier,
                        npc = excluded.npc,
                        zones = excluded.zones,
                        looted = excluded.looted,
                        quantity = excluded.quantity,
                        first_seen = excluded.first_seen,
                        last_seen = excluded.last_seen,
                        grades = excluded.grades",
                &params![
                    who, d.server.to_lowercase(),
                    if d.ruleset.is_empty() { "standard" } else { &d.ruleset },
                    d.item, key(&d.item), base_key(&d.item),
                    split_variant(&d.item).1, d.npc, creature_key(&d.npc),
                    // Folded to the place, and deduplicated. The client
                    // writes the tier into the zone string -- "Befallen 1
                    // (Awakened)" -- and an item looted at three tiers
                    // otherwise tags three zones that are one place, each
                    // linking to a page of its own.
                    {
                        let mut zs: Vec<String> = Vec::new();
                        for z in d.zones.iter().filter(|z| !not_a_zone(z)) {
                            let base = eqlparser_core::zone::Zone::parse(z).name;
                            if !zs.iter().any(|k| key(k) == key(&base)) {
                                zs.push(base);
                            }
                        }
                        zs.join("|")
                    },
                    d.looted as i64, d.quantity as i64,
                    d.first_seen, d.last_seen,
                    d.grades.iter().map(|(g, n)| format!("{g}:{n}"))
                        .collect::<Vec<_>>().join(","),
                ],
            )?;
            stats.drops += 1;

            // How many of those loots happened where. Empty for a bundle
            // exported before this existed, and left empty rather than
            // guessed: an absent breakdown is unknown, not open-world tier 0.
            for pl in d.places.iter().filter(|p| !not_a_zone(&p.zone)) {
                tx.execute(
                    "INSERT INTO drop_places
                     (contributor, server, item_key, base_key, npc_key,
                      zone, zone_key, mode, difficulty, looted, quantity)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                     ON CONFLICT (contributor, server, item_key, npc_key, zone_key, mode, difficulty) DO UPDATE SET
                            base_key = excluded.base_key,
                            zone = excluded.zone,
                            looted = excluded.looted,
                            quantity = excluded.quantity",
                    &params![
                        who, d.server.to_lowercase(), key(&d.item), base_key(&d.item),
                        creature_key(&d.npc), pl.zone, key(&pl.zone), pl.mode,
                        pl.difficulty as i64, pl.looted as i64, pl.quantity as i64,
                    ],
                )?;
            }

            if d.places.is_empty() && d.zones.iter().any(|z| !not_a_zone(z)) {
                stats.drops_without_places += 1;
            }
            // `d.zones` is deliberately not stored. It was `drop_zones`, a
            // second table holding the same pairings as `drop_places` with
            // the server, mode and counts dropped -- and measured on the
            // whole database, the two covered exactly the same
            // (contributor, item_key, npc_key, zone_key) set, 19,913 rows,
            // with nothing on either side the other lacked. Every drop in
            // every bundle that carries `zones` carries `places` too.
            //
            // Two of its three columns were dead: `zone_base` was identical
            // to `zone_key` in all 19,913 rows, and `difficulty` was 0 in all
            // of them, which is what kept the per-tier loot filter on every
            // creature page from ever rendering.
        }

        for k in &bundle.kills {
            tx.execute(
                "INSERT INTO kills (contributor, npc, npc_key, kills)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (contributor, npc_key) DO UPDATE SET
                        npc = excluded.npc,
                        kills = excluded.kills",
                &params![who, k.npc, creature_key(&k.npc), k.kills as i64],
            )?;
            stats.kills += 1;
        }

        for v in &bundle.vendors {
            tx.execute(
                "INSERT INTO vendors
                 (contributor, item, item_key, base_key, tier, merchant, merchant_key, zone, unit_copper, bought, quoted, last_bought)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                 ON CONFLICT (contributor, item_key, merchant_key) DO UPDATE SET
                        item = excluded.item,
                        base_key = excluded.base_key,
                        tier = excluded.tier,
                        merchant = excluded.merchant,
                        zone = excluded.zone,
                        unit_copper = excluded.unit_copper,
                        bought = excluded.bought,
                        quoted = excluded.quoted,
                        last_bought = excluded.last_bought",
                &params![
                    who, v.item, key(&v.item), base_key(&v.item),
                    split_variant(&v.item).1, v.merchant, key(&v.merchant),
                    // The place, with the instance marker taken off --
                    // `East Freeport 1 (Awakened)` is East Freeport.
                    //
                    // This is the `drop_zones` bug in the one table that was
                    // missed when it was fixed there. Left whole, the string
                    // became a zone in its own right: the vendor block linked
                    // to `/zone/east_freeport_1_awakened`, a page reachable
                    // from nowhere else, headed with the instance's name and
                    // reading "nobody has been there yet" -- about East
                    // Freeport, where six contributors have shopped. 211 of
                    // 3,647 rows across six such strings.
                    //
                    // No mode or difficulty column comes with this, unlike
                    // drops. What a merchant charges moves with the buyer's
                    // charisma and faction, not with which copy of the zone
                    // they are standing in, so recording the instance here
                    // would offer it as an explanation for a difference it
                    // does not cause. The client's whole string stays in the
                    // bundle if that turns out to be wrong.
                    //
                    // The price is still a fact if the zone was a notice; only
                    // the place is unknown.
                    if not_a_zone(&v.zone) {
                        String::new()
                    } else {
                        eqlparser_core::zone::Zone::parse(&v.zone).name
                    },
                    v.unit_copper as i64, v.bought as i64, v.quoted as i64,
                    v.last_bought
                ],
            )?;
            stats.vendors += 1;
        }

        for c in &bundle.creatures {
            // A creature filed under a notice is filed in the wrong zone, not
            // in a new one: these were Commonlands mobs. Dropping the row
            // loses the sighting; keeping it invents a place. It is skipped,
            // and the same creature seen in a real zone still lands.
            if not_a_zone(&c.zone) {
                continue;
            }
            // The key is the creature's identity, which is the name with the
            // client's article folded off — `key(&c.name)` was that until the
            // parser started keeping the article, and would now file "a fire
            // goblin" and "fire goblin" as two creatures and give the first a
            // URL of `/npc/a_fire_goblin`. `identity()` is the parser's own
            // answer, and falls back to folding the name for a bundle written
            // before the two were separated.
            let (zk, nk, mode) = (key(&c.zone), creature_key(&c.identity()), c.mode.as_str());
            tx.execute(
                "INSERT INTO creatures
                 (contributor, name, name_key, zone, zone_key, mode, difficulty, kills, deaths_to_it, health_samples, health_min, health_median, health_max, max_hit, first_seen, last_seen)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
                 ON CONFLICT (contributor, name_key, zone_key, mode, difficulty) DO UPDATE SET
                        name = excluded.name,
                        zone = excluded.zone,
                        kills = excluded.kills,
                        deaths_to_it = excluded.deaths_to_it,
                        health_samples = excluded.health_samples,
                        health_min = excluded.health_min,
                        health_median = excluded.health_median,
                        health_max = excluded.health_max,
                        max_hit = excluded.max_hit,
                        first_seen = excluded.first_seen,
                        last_seen = excluded.last_seen",
                &params![
                    who, c.name, nk, c.zone, zk, mode, c.difficulty,
                    c.kills as i64, c.deaths_to_it as i64, c.health_samples as i64,
                    c.health_min as i64, c.health_median as i64, c.health_max as i64,
                    c.max_hit as i64, c.first_seen, c.last_seen
                ],
            )?;
            stats.creatures += 1;

            for m in &c.melee {
                tx.execute(
                    "INSERT INTO creature_melee
                     (contributor, name_key, zone_key, mode, difficulty, character, level, stance, swings, hits, misses, avoided, damage, max_hit)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                     ON CONFLICT (contributor, name_key, zone_key, mode, difficulty, character, level, stance) DO UPDATE SET
                            swings = excluded.swings,
                            hits = excluded.hits,
                            misses = excluded.misses,
                            avoided = excluded.avoided,
                            damage = excluded.damage,
                            max_hit = excluded.max_hit",
                    &params![
                        who, nk, zk, mode, c.difficulty, m.character,
                        m.level, m.stance, m.swings as i64, m.hits as i64,
                        m.misses as i64, m.avoided as i64, m.damage as i64,
                        m.max_hit as i64
                    ],
                )?;
            }
            // What it cast: three counts kept apart (EQLDB-197). Keyed on the
            // spell's folded name, because a cast line carries a name and
            // nothing else -- which of several same-named spells it was is a
            // question for the page, not for the ingest.
            for k in &c.casts {
                tx.execute(
                    "INSERT INTO creature_casts
                     (contributor, name_key, zone_key, mode, difficulty, spell, spell_key, casts, hits, damage_total, damage_min, damage_max, element, ticks, tick_damage)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
                     ON CONFLICT (contributor, zone_key, mode, difficulty, name_key, spell_key) DO UPDATE SET
                            spell = excluded.spell,
                            casts = excluded.casts,
                            hits = excluded.hits,
                            damage_total = excluded.damage_total,
                            damage_min = excluded.damage_min,
                            damage_max = excluded.damage_max,
                            element = excluded.element,
                            ticks = excluded.ticks,
                            tick_damage = excluded.tick_damage",
                    &params![
                        who, nk, zk, mode, c.difficulty, k.spell, key(&k.spell),
                        k.casts as i64, k.hits as i64, k.damage_total as i64,
                        k.damage_min as i64, k.damage_max as i64,
                        k.element.clone().unwrap_or_default(),
                        k.ticks as i64, k.tick_damage as i64
                    ],
                )?;
            }
        }

        // The one guarded table whose rows have to be refused as well as
        // kept. Everywhere else "the source was not consulted" and "the
        // bundle carries no rows" arrive together, so declining to delete is
        // the whole of the guard. An export given no recipe file still ships
        // the embedded crawl's one surviving recipe, and writing that beside
        // the book it was not allowed to replace would grow the book by a row
        // nobody asserted.
        for r in &bundle.raids {
            let rk = key(&r.raid);
            tx.execute(
                "INSERT INTO raids
                 (contributor, expansion, sort_order, raid, raid_key, zone, zone_key)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT (contributor, raid_key) DO UPDATE SET
                        expansion = excluded.expansion,
                        sort_order = excluded.sort_order,
                        raid = excluded.raid,
                        zone = excluded.zone,
                        zone_key = excluded.zone_key",
                &params![who, r.expansion, r.order, r.raid, rk, r.zone, key(&r.zone)],
            )?;
            for (n, e) in r.encounters.iter().enumerate() {
                tx.execute(
                    "INSERT INTO raid_encounters
                     (contributor, raid_key, creature, creature_key, seq)
                     VALUES ($1,$2,$3,$4,$5)
                     ON CONFLICT (contributor, raid_key, creature_key) DO UPDATE SET
                            creature = excluded.creature,
                            seq = excluded.seq",
                    &params![who, rk, e, key(e), n as i64],
                )?;
            }
        }

        // Ungated now, and the gate is worth a sentence because removing one
        // usually is not.
        //
        // It read: an export not given the file carries no sets and no slots,
        // and writing that would empty the page rather than leave it as it
        // was. True while the write began with a clear. It does not any more,
        // so an export carrying nothing writes nothing and empties nothing --
        // and the gate had stopped being a guard and become a refusal to
        // accept sets from a bundle that declared a different subject.
        for a in &bundle.class_armor {
            tx.execute(
                "INSERT INTO class_armor
                 (contributor, class, set_name, set_key, expansion, sort_order)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (contributor, class, set_key) DO UPDATE SET
                        set_name = excluded.set_name,
                        expansion = excluded.expansion,
                        sort_order = excluded.sort_order",
                &params![who, a.class, a.set, key(&a.set), a.expansion, a.order],
            )?;
        }
        for (n, slot) in bundle.class_armor_slots.iter().enumerate() {
            tx.execute(
                "INSERT INTO class_armor_slots
                 (contributor, slot, seq) VALUES ($1,$2,$3)
                 ON CONFLICT (contributor, slot) DO UPDATE SET
                        seq = excluded.seq",
                &params![who, slot, n as i64],
            )?;
        }

        // Ungated, for the reason the class armour above is.
        for r in &bundle.recipes {
            let id = recipe_id(r);
            tx.execute(
                "INSERT INTO recipes
                 (contributor, id, product, product_key, product_base_key, product_tier, skill, skill_key, yields, trivial, containers, notes, has_components)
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
                    who, id, r.product, key(&r.product),
                    base_key(&r.product), split_variant(&r.product).1, r.skill,
                    key(&r.skill), r.yields, r.trivial, r.containers.join("|"),
                    r.notes.join("\n"), r.components.is_some() as i64
                ],
            )?;
            stats.recipes += 1;

            if let Some(cs) = &r.components {
                // A recipe listing the same item twice is folded rather than
                // dropped: the quantities are what matters.
                //
                // Folded **here**, in memory, rather than by the database on
                // conflict. It was `qty = recipe_components.qty +
                // excluded.qty`, which is the same arithmetic and is only
                // correct once: it cannot tell a second mention of an item
                // within one bundle from the same bundle arriving twice, and
                // adds in both cases. That was invisible while every ingest
                // cleared the table first and became a silent doubling of the
                // whole recipe book the moment one did not -- a wrong number
                // rather than a missing row, which is the harder kind to
                // notice.
                //
                // Summing before the write instead makes the statement
                // idempotent: the row says what the recipe takes, and writing
                // it again says the same thing.
                let mut folded: Vec<(String, &_)> = Vec::new();
                let mut qty: std::collections::HashMap<String, i64> =
                    std::collections::HashMap::new();
                for c in cs {
                    let k = key(&c.item);
                    if qty
                        .insert(k.clone(), qty.get(&k).copied().unwrap_or(0) + c.qty as i64)
                        .is_none()
                    {
                        folded.push((k, c));
                    }
                }
                for (k, c) in folded {
                    tx.execute(
                        "INSERT INTO recipe_components
                         (contributor, recipe_id, item, item_key, base_key, tier, qty, vendor)
                         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                         ON CONFLICT(contributor, recipe_id, item_key)
                         DO UPDATE SET qty = excluded.qty,
                                       item = excluded.item,
                                       base_key = excluded.base_key,
                                       tier = excluded.tier,
                                       vendor = excluded.vendor",
                        &params![
                            who,
                            id,
                            c.item,
                            k,
                            base_key(&c.item),
                            split_variant(&c.item).1,
                            qty[&key(&c.item)],
                            c.vendor as i64
                        ],
                    )?;
                }
            }
        }

        for q in &bundle.quests {
            let nk = key(&q.name);
            tx.execute(
                "INSERT INTO quests
                 (contributor, name, name_key, giver, zone, zone_key, classes, start, steps, items, reward, notes, dialogue, source, task, weekly, updated, achievement, verified, reward_coin, reward_one_of)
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
                    who, q.name, nk, q.giver, q.zone, key(&q.zone),
                    q.classes.join("|"), q.start,
                    serde_json::to_string(&q.steps)?,
                    serde_json::to_string(&q.items)?,
                    q.reward, q.notes,
                    serde_json::to_string(&q.dialogue)?,
                    q.source, q.task as i64, q.weekly as i64, q.updated,
                    q.achievement, q.verified as i64,
                    // Empty rather than "null" when there is nothing, so the
                    // aggregate that picks a contributor who said something
                    // sees silence for what it is.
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
            stats.quests += 1;

            // "Metal Bits ×400" names an item and a count in one string. Only
            // the item is indexed; the count stays in the displayed text,
            // because parsing it into a number would invent a precision the
            // walkthrough's prose does not claim.
            for entry in &q.items {
                // Stripped as a *trailing* count, not by splitting on the
                // letter. Splitting indexed "Bixie Chitin" as "Bi", "Sphinx
                // Hide" as "Sphin" and "Box of Abu-Kar" as "Bo", because a
                // lowercase x is a letter far more often than it is a
                // multiplication sign — and those went into the database as
                // the item a quest wants.
                //
                // The Sky chain's own source hint goes too: it writes
                // "Glowing Diamond (7-SotS)" and the parenthetical is where
                // the thing drops, not part of what it is called.
                let item = trim_quest_item(entry);
                if item.is_empty() {
                    continue;
                }
                // Where the game gives two items one name, which one a quest
                // wants is decided by the quest — see `ITEM_SPLITS`. The
                // Rogue Test of Deception is given in The Plane of Sky and
                // the log has the Sky one handed to its giver by name.
                let item = crate::store::split_quest_item(item, &q.name);
                tx.execute(
                    "INSERT INTO quest_items
                     (contributor, name_key, item, base_key)
                     VALUES ($1,$2,$3,$4)
                     ON CONFLICT (contributor, name_key, base_key) DO UPDATE SET
                            item = excluded.item",
                    &params![who, nk, &item, base_key(&item)],
                )?;
            }
        }

        for f in &bundle.item_facts {
            if Self::write_item_reading(&tx, who, f)? {
                stats.item_facts += 1;
            }
        }

        for (_, h) in merge_faction(&bundle.faction_hits) {
            tx.execute(
                "INSERT INTO faction_hits
                 (contributor, creature, creature_key, zone, zone_key, faction, faction_key, adjustments, kills)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT (contributor, creature_key, zone_key, faction_key) DO UPDATE SET
                        creature = excluded.creature,
                        zone = excluded.zone,
                        faction = excluded.faction,
                        adjustments = excluded.adjustments,
                        kills = excluded.kills",
                &params![
                    who, h.creature, creature_key(&h.creature), h.zone, key(&h.zone),
                    h.faction, key(&h.faction), serde_json::to_string(&h.adjustments)?,
                    h.kills as i64
                ],
            )?;
            stats.faction_hits += 1;
        }

        for t in &bundle.turnins {
            tx.execute(
                "INSERT INTO turnins
                 (contributor, npc, npc_key, item, base_key, faction, faction_key, adjustments, offered, handins)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
                 ON CONFLICT (contributor, npc_key, base_key, faction_key) DO UPDATE SET
                        npc = excluded.npc,
                        item = excluded.item,
                        faction = excluded.faction,
                        adjustments = excluded.adjustments,
                        offered = excluded.offered,
                        handins = excluded.handins",
                &params![
                    who, t.npc, creature_key(&t.npc), t.item, base_key(&t.item),
                    t.faction, key(&t.faction), serde_json::to_string(&t.adjustments)?,
                    t.offered as i64, t.handins as i64
                ],
            )?;
            stats.turnins += 1;
        }

        for i in &bundle.item_ids {
            tx.execute(
                "INSERT INTO item_ids
                 (contributor, item, base_key, item_id, grades_held)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT (base_key, item_id) DO UPDATE SET
                        contributor = excluded.contributor,
                        item = excluded.item,
                        grades_held = excluded.grades_held",
                &params![
                    who,
                    i.item,
                    base_key(&i.item),
                    i.item_id,
                    serde_json::to_string(&i.grades_held)?
                ],
            )?;
            stats.item_ids += 1;
        }

        for sp in &bundle.spots {
            tx.execute(
                "INSERT INTO creature_spots
                 (contributor, name, name_key, zone, zone_key, zone_short,
                  x, y, z, gap, at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 ON CONFLICT (contributor, name_key, x, y, at) DO UPDATE SET
                        name = excluded.name,
                        zone = excluded.zone,
                        zone_key = excluded.zone_key,
                        zone_short = excluded.zone_short,
                        z = excluded.z,
                        gap = excluded.gap",
                // Keyed through `canonical_npc` for the same reason a marker
                // is: the parser files a kill under its own folded name, and
                // a spot that keyed the raw "a shadowknight" would sit beside
                // the creature page instead of on it.
                &params![
                    who,
                    sp.name,
                    key(eqlparser_core::drops::canonical_npc(&sp.name)),
                    sp.zone,
                    key(&sp.zone),
                    sp.zone_short,
                    sp.x,
                    sp.y,
                    sp.z,
                    sp.gap,
                    sp.at
                ],
            )?;
            stats.spots += 1;
        }

        for m in &bundle.markers {
            tx.execute(
                "INSERT INTO markers
                 (contributor, name, name_key, zone_short, x, y, z, kind, role)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT (contributor, name_key, zone_short, x, y) DO UPDATE SET
                        name = excluded.name,
                        z = excluded.z,
                        kind = excluded.kind,
                        role = excluded.role",
                // The display name is what was hailed, article and all; the
                // key drops it. `canonical_npc` is the parser's own rule
                // rather than a second copy of it here, which is what makes
                // a marker for "a shadowknight" find the creature page the
                // parser filed under "shadowknight".
                &params![
                    who,
                    m.name,
                    key(eqlparser_core::drops::canonical_npc(&m.name)),
                    m.zone_short,
                    m.x,
                    m.y,
                    m.z,
                    m.kind,
                    m.role
                ],
            )?;
            stats.markers += 1;
        }

        // Books, and their pages under them.
        //
        // The page rows are written from inside the book's loop rather than
        // from a flat list, which is what carries the bundle's nesting into
        // the two tables: a page cannot be written without the book it
        // belongs to having been written first, and the key it references is
        // the one just computed rather than a second folding of a name typed
        // again.
        for b in &bundle.books {
            let title = b.name.trim();
            if title.is_empty() {
                continue;
            }
            // `base_key`, not `key`, so the lookup on the item page finds
            // it: `store::books::book_pages` keys the item name the way
            // every other item table does.
            let bk = base_key(title);
            tx.execute(
                "INSERT INTO books (contributor, title, book_key)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (contributor, book_key) DO UPDATE SET
                        title = excluded.title",
                &params![who, title, &bk],
            )?;
            for p in &b.pages {
                // A page with no text is not a page. The blank right-hand
                // side of a book that ends on the left is a real thing to
                // photograph and nothing to record, and storing it would put
                // an empty page in the middle of the reading.
                if p.text.trim().is_empty() {
                    continue;
                }
                // A numbered page is its number, so a re-sent page replaces
                // what this contributor said it read there -- a corrected
                // transcription is not a disagreement with the old one. An
                // unnumbered page has only its text to tell it apart from
                // the next unnumbered one, so that stays in its identity.
                let sql = if p.page > 0 {
                    "INSERT INTO book_pages
                     (contributor, book_key, page, text, evidence)
                     VALUES ($1, $2, $3, $4, $5)
                     ON CONFLICT (contributor, book_key, page) WHERE page > 0 DO UPDATE SET
                            text = excluded.text,
                            evidence = excluded.evidence"
                } else {
                    "INSERT INTO book_pages
                     (contributor, book_key, page, text, evidence)
                     VALUES ($1, $2, $3, $4, $5)
                     ON CONFLICT (contributor, book_key, page, text) DO UPDATE SET
                            evidence = excluded.evidence"
                };
                tx.execute(
                    sql,
                    &params![who, &bk, p.page.max(0), p.text.trim(), p.evidence],
                )?;
                stats.book_pages += 1;
            }
        }

        // The registry is not contributor-keyed and is not cleared with a
        // contributor's rows: which ruleset Mischief plays by is a fact about
        // the game. Two bundles asserting it agree or one of them is wrong,
        // and REPLACE keeps the newest statement either way.
        for sv in &bundle.servers {
            tx.execute(
                // `observed` accumulates; everything else is replaced.
                //
                // The table is not contributor-keyed -- which ruleset Mischief
                // plays by is not a matter of opinion -- so a plain REPLACE
                // takes the whole row from whichever bundle arrived last. That
                // is right for the rules and wrong for the observation: a
                // server somebody has played on does not stop having been
                // played on because a different contributor has not.
                //
                // Caught the moment the worker started passing --servers:
                // ingesting Brannoc's bundle set `qeynos` observed and cleared
                // `erudin`, which hammackj's own logs had established.
                "INSERT INTO servers
                 (server, display, ruleset, client_ruleset, expansion, true_box, all_access, random_loot, free_trade, observed)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
                 ON CONFLICT(server) DO UPDATE SET
                     display        = excluded.display,
                     ruleset        = excluded.ruleset,
                     client_ruleset = excluded.client_ruleset,
                     expansion      = excluded.expansion,
                     true_box       = excluded.true_box,
                     all_access     = excluded.all_access,
                     random_loot    = excluded.random_loot,
                     free_trade     = excluded.free_trade,
                     -- Written out rather than MAX(a, b). SQLite's MAX
                     -- takes two arguments and PostgreSQL's does not -- there
                     -- it is GREATEST, which SQLite lacks. The CASE is in
                     -- both, and says the same thing: an observation stands
                     -- once made.
                     observed       = CASE WHEN excluded.observed > servers.observed
                                           THEN excluded.observed
                                           ELSE servers.observed END",
                &params![sv.server.to_lowercase(),
                        if sv.display.is_empty() { &sv.server } else { &sv.display },
                        sv.ruleset, sv.client_ruleset, sv.expansion,
                        sv.true_box as i64, sv.all_access as i64,
                        sv.random_loot as i64, sv.free_trade as i64,
                        sv.observed as i64],
            )?;
        }
        for e in &bundle.expansions {
            tx.execute(
                "INSERT INTO expansions (name, sort_order)
                 VALUES ($1,$2)
                 ON CONFLICT (name) DO UPDATE SET
                        sort_order = excluded.sort_order",
                &params![e.name, e.sort_order],
            )?;
        }
        for z in &bundle.expansion_zones {
            tx.execute(
                "INSERT INTO expansion_zones (expansion, zone, zone_key)
                 VALUES ($1,$2,$3)
                 ON CONFLICT (expansion, zone_key) DO UPDATE SET
                        zone = excluded.zone",
                &params![z.expansion, z.zone, key(&z.zone)],
            )?;
        }

        for r in &bundle.rulesets {
            tx.execute(
                "INSERT INTO rulesets (id, display, note, random_loot)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (id) DO UPDATE SET
                        display = excluded.display,
                        note = excluded.note,
                        random_loot = excluded.random_loot",
                &params![r.id, r.display, r.note, r.random_loot as i64],
            )?;
        }

        for z in &bundle.zone_shortnames {
            tx.execute(
                "INSERT INTO zone_shortnames
                 (contributor, zone, zone_key, zone_short)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (contributor, zone_key) DO UPDATE SET
                        zone = excluded.zone,
                        zone_short = excluded.zone_short",
                &params![who, z.zone, key(&z.zone), z.zone_short],
            )?;
        }

        for c in &bundle.considers {
            tx.execute(
                "INSERT INTO considers
                 (contributor, creature, creature_key, levels, rare, raid, considers)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT (contributor, creature_key) DO UPDATE SET
                        creature = excluded.creature,
                        levels = excluded.levels,
                        rare = excluded.rare,
                        raid = excluded.raid,
                        considers = excluded.considers",
                &params![
                    who,
                    c.creature,
                    creature_key(&c.creature),
                    serde_json::to_string(&c.levels)?,
                    c.rare as i64,
                    c.raid as i64,
                    c.considers as i64
                ],
            )?;
            stats.considers += 1;
        }

        // Forage. A zone with no items still gets its empty row written, so
        // "foraged here, found nothing" survives the trip; see the schema.
        for z in &bundle.forage {
            let write = |item: &str, times: u64| -> Result<()> {
                tx.execute(
                    "INSERT INTO forage
                     (contributor, zone, zone_key, item, item_key, times,
                      first_seen, last_seen)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                     ON CONFLICT (contributor, zone_key, item_key) DO UPDATE SET
                            zone = excluded.zone,
                            item = excluded.item,
                            times = excluded.times,
                            first_seen = excluded.first_seen,
                            last_seen = excluded.last_seen",
                    &params![
                        who,
                        z.zone,
                        key(&z.zone),
                        item,
                        key(item),
                        times as i64,
                        z.first_seen,
                        z.last_seen
                    ],
                )?;
                Ok(())
            };
            for i in &z.items {
                write(&i.item, i.times)?;
                stats.forage += 1;
            }
            if z.empty > 0 {
                write("", z.empty)?;
                stats.forage += 1;
            }
        }

        for r in &bundle.spawn_rules {
            // `seconds` is dropped for anything but a timer. An instanced
            // target has no duration, and carrying one would let a page print
            // it. The kind decides which columns mean anything.
            let seconds = match r.kind {
                crate::bundle::SpawnKind::Timed => r.seconds,
                _ => None,
            };
            let lock = match r.kind {
                crate::bundle::SpawnKind::Instanced => r.lockout.clone(),
                _ => None,
            };
            tx.execute(
                "INSERT INTO spawn_rules
                 (contributor, creature, creature_key, kind, seconds,
                  resets_weekday, daily_kills, evidence, note)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT (contributor, creature_key) DO UPDATE SET
                        creature = excluded.creature,
                        kind = excluded.kind,
                        seconds = excluded.seconds,
                        resets_weekday = excluded.resets_weekday,
                        daily_kills = excluded.daily_kills,
                        evidence = excluded.evidence,
                        note = excluded.note",
                &params![
                    who,
                    r.creature,
                    creature_key(&r.creature),
                    r.kind.as_str(),
                    seconds,
                    lock.as_ref().map(|l| l.resets_weekday as i64),
                    lock.as_ref().map(|l| l.daily_kills as i64),
                    r.evidence,
                    r.note
                ],
            )?;
            stats.spawn_rules += 1;
        }
        roster::replace(&tx, &bundle.zone_roster, who, allow_shrink)?;
        for ic in &bundle.item_icons {
            tx.execute(
                "INSERT INTO item_icons
                 (contributor, item, base_key, icon, score, gap, evidence)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT (contributor, base_key) DO UPDATE SET
                        item = excluded.item,
                        icon = excluded.icon,
                        score = excluded.score,
                        gap = excluded.gap,
                        evidence = excluded.evidence",
                &params![
                    who,
                    ic.item,
                    base_key(&ic.item),
                    ic.icon as i64,
                    ic.score,
                    ic.gap,
                    ic.evidence
                ],
            )?;
            stats.item_icons += 1;
        }
        if let Some(secs) = bundle.spawn_default_seconds {
            tx.execute(
                "INSERT INTO spawn_defaults (contributor, seconds)
                 VALUES ($1,$2)
                 ON CONFLICT (contributor) DO UPDATE SET
                        seconds = excluded.seconds",
                &params![who, secs],
            )?;
        }

        for a in &bundle.achievements {
            tx.execute(
                "INSERT INTO achievements
                 (contributor, name, name_key, category, requirements, window_order)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT(contributor, name_key) DO UPDATE SET
                   window_order = CASE WHEN excluded.window_order < 0
                                       THEN achievements.window_order
                                       ELSE excluded.window_order END,
                   -- A row from the achievement window knows what a row from
                   -- a log line cannot, so detail is only ever added. The
                   -- reverse order of ingest must not blank it again.
                   category = CASE WHEN excluded.category = ''
                                   THEN achievements.category
                                   ELSE excluded.category END,
                   requirements = CASE WHEN excluded.requirements = '[]'
                                       THEN achievements.requirements
                                       ELSE excluded.requirements END",
                &params![
                    who,
                    a.name,
                    key(&a.name),
                    a.category,
                    serde_json::to_string(&a.requirements)?,
                    a.window_order
                ],
            )?;
            stats.achievements += 1;
        }

        for r in &bundle.observed_recipes {
            let (pk, sk) = (key(&r.product), key(&r.skill));
            tx.execute(
                "INSERT INTO observed_recipes
                 (contributor, product, product_key, base_key, skill, skill_key, basis, combines, costed, successes, failures, skill_ups, unpriced)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
                 ON CONFLICT (contributor, product_key, skill_key) DO UPDATE SET
                        product = excluded.product,
                        base_key = excluded.base_key,
                        skill = excluded.skill,
                        basis = excluded.basis,
                        combines = excluded.combines,
                        costed = excluded.costed,
                        successes = excluded.successes,
                        failures = excluded.failures,
                        skill_ups = excluded.skill_ups,
                        unpriced = excluded.unpriced",
                &params![
                    who, r.product, pk, base_key(&r.product), r.skill, sk,
                    r.basis, r.combines as i64, r.costed as i64, r.successes as i64,
                    r.failures as i64, r.skill_ups as i64, r.unpriced.join("|")
                ],
            )?;
            stats.observed_recipes += 1;

            for c in &r.components {
                tx.execute(
                    "INSERT INTO observed_components
                     (contributor, product_key, skill_key, item, item_key,
                      base_key, per_combine, seen_in)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                     ON CONFLICT (contributor, product_key, skill_key, item_key) DO UPDATE SET
                            item = excluded.item,
                            base_key = excluded.base_key,
                            per_combine = excluded.per_combine,
                            seen_in = excluded.seen_in",
                    &params![
                        who,
                        pk,
                        sk,
                        c.item,
                        key(&c.item),
                        base_key(&c.item),
                        c.per_combine,
                        c.seen_in as i64
                    ],
                )?;
            }
        }

        write_aa(&tx, who, &bundle.aa)?;

        // Counted from the table rather than the loop: an ability tabled once
        // per class merges into a single row, so attempts and rows differ and
        // the caller wants to know the difference.
        if !bundle.aa.is_empty() {
            stats.aa = tx.query_row(
                "SELECT COUNT(*) FROM aa WHERE contributor = $1",
                &params![who],
                |r| r.get::<_, i64>(0),
            )? as usize;
        }

        for o in &bundle.aa_observed {
            tx.execute(
                "INSERT INTO aa_observed
                 (contributor, ability, name_key, rank, invested, observations)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (contributor, name_key, rank, invested) DO UPDATE SET
                        ability = excluded.ability,
                        observations = excluded.observations",
                &params![
                    who,
                    o.ability,
                    aa_key(&o.ability),
                    o.rank,
                    o.invested,
                    o.observations
                ],
            )?;
        }

        Self::load_grants(&tx, who, &bundle.spell_grants)?;

        for a in &bundle.abilities {
            tx.execute(
                "INSERT INTO abilities
                     (contributor, name, name_key, tooltip_title, category, classes,
                      reuse_seconds, reuse_text, reuse_column, description,
                      macro_command, note)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                 ON CONFLICT (contributor, name_key) DO UPDATE SET
                        name = excluded.name,
                        tooltip_title = excluded.tooltip_title,
                        category = excluded.category,
                        classes = excluded.classes,
                        reuse_seconds = excluded.reuse_seconds,
                        reuse_text = excluded.reuse_text,
                        reuse_column = excluded.reuse_column,
                        description = excluded.description,
                        macro_command = excluded.macro_command,
                        note = excluded.note",
                &params![
                    who,
                    a.name.trim(),
                    key(&a.name),
                    a.tooltip_title,
                    a.category,
                    a.classes.join("|"),
                    a.reuse_seconds,
                    a.reuse_text,
                    a.reuse_column,
                    a.description.join("\n"),
                    a.macro_command,
                    a.note
                ],
            )?;
        }

        for sk in &bundle.skills {
            tx.execute(
                "INSERT INTO skills_seen
                     (contributor, skill, skill_key, at_least)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (contributor, skill_key) DO UPDATE SET
                        skill = excluded.skill,
                        at_least = excluded.at_least",
                &params![who, sk.skill.trim(), key(&sk.skill), sk.at_least],
            )?;
        }

        // Now that both the catalogue and the observations are in, let one
        // answer the other. Re-derived on every ingest rather than stored, so
        // a better observation always wins over an older fill.
        if !bundle.aa.is_empty() {
            stats.aa_filled = Self::fold_aa_observations(&tx, who)?;
            let granted = Self::price_granted_abilities(&tx, who)?;
            stats.aa_filled.filled += granted.filled;
            stats.aa_filled.disagreed += granted.disagreed;
        }

        stats.culled = Self::cull_bestiary(&tx, who)?;

        for t in &bundle.recipe_tools {
            tx.execute(
                "INSERT INTO recipe_tools (contributor, item_key) VALUES ($1,$2)
                 ON CONFLICT (contributor, item_key) DO NOTHING",
                &params![who, key(t)],
            )?;
        }

        tx.execute(
            "INSERT INTO bundles
             (id, contributor, generator, generated_at, ingested_at, note)
             VALUES ($1,$2,$3,$4,$5,$6)
             ON CONFLICT (id) DO UPDATE SET
                    contributor = excluded.contributor,
                    generator = excluded.generator,
                    generated_at = excluded.generated_at,
                    ingested_at = excluded.ingested_at,
                    note = excluded.note",
            &params![
                id,
                who,
                bundle.generator,
                bundle.generated_at,
                now,
                bundle.note
            ],
        )?;

        // The `observed` ledger is not written any more, and the table is
        // left in place on both boxes rather than dropped.
        //
        // It recorded which byte spans a bundle had read, so a count could be
        // added to what was already held without being added twice. A
        // complete bundle makes that question unaskable: it states a total
        // rather than an increment, so applying it twice lands in the same
        // place. Genesis, `covers`, `supersedes`, span-overlap refusal and
        // replay all existed to buy that idempotence, and `complete` buys it
        // outright.
        //
        // Withdrawal went with them and got shorter: every one of the
        // thirty-nine primary keys begins with `contributor`, so removing
        // somebody is one DELETE per table, needing no replay and no retained
        // bundles.

        // Stamp every item this ingest has made known with the expansion that
        // was current when it arrived. OR IGNORE, so an item keeps the first
        // expansion it was ever seen in and a later ingest cannot move it.
        //
        // Runs last, after every table `ITEM_KEYS` reads from has been
        // written, or the items this bundle just introduced would be stamped
        // on the next run instead of this one.
        tx.execute(
            // A CTE, not `FROM (...) AS keys(k)`. SQLite does not take a
            // column alias list on a subquery there; `items()` names the same
            // set the same way, which is the form that works.
            &format!(
                "WITH keys(k) AS ({ITEM_KEYS})
                 INSERT INTO item_expansion (base_key, expansion, first_at)
                 SELECT k, $1, $2 FROM keys WHERE k <> ''
                  ON CONFLICT (base_key) DO NOTHING"
            ),
            &params![BASE_EXPANSION, now],
        )?;

        // And when it first got *facts*, which is the other question the
        // front page is asked and could not answer. A key arrives the first
        // time something drops the item; its facts arrive when somebody
        // photographs the window, weeks later and sometimes never --- so
        // filling one in never moved `first_at`, and 15 items going from a
        // bare name to a real page showed up nowhere.
        //
        // # Why this is an UPDATE, and why it runs here
        //
        // After the stamp above, never before it and never as an INSERT. The
        // stamp above is `ON CONFLICT DO NOTHING`, so a row inserted here
        // first would keep `first_at = 0` and the item would be missing from
        // "recently added" instead --- one list fixed by breaking the other.
        // By this point every key this bundle knows has a row.
        //
        // # Why it needs no list of what this bundle brought
        //
        // `facts_at = 0` means "no facts have ever been here": the migration
        // marked everything that already had facts as `-1`. So a key with
        // facts and a zero stamp is one whose facts arrived in this ingest,
        // by definition, and the set does not have to be carried down from
        // the loop that wrote them. One statement instead of one round trip
        // per item, which on PostgreSQL is the difference that matters.
        tx.execute(
            "UPDATE item_expansion SET facts_at = $1
              WHERE facts_at = 0
                AND base_key IN (SELECT base_key FROM item_facts WHERE base_key <> '')",
            &params![now],
        )?;

        // The two JSON columns, taken apart into rows. Last, because it
        // reads what every write above has settled.
        Self::refill_unpacked(&tx)?;

        // What of the snapshot did not come back. Last, after every write, so
        // it is asking about the state the ingest actually leaves rather than
        // a state part-way through it.
        stats.shrank = compare_keys(&tx, &held)?;
        let refuse = (!allow_shrink)
            .then(|| stats.shrank.iter().find(|s| s.share() > SHRINK_SHARE))
            .flatten();
        if let Some(s) = refuse {
            // Refused, not warned. A warning is what this already had --- the
            // summary line printed *after* the ingest said `replaced 37845
            // existing rows`, which is a number nobody can act on because by
            // then it has happened.
            //
            // Dropped rather than committed: `Tx` rolls back on drop, so the
            // bail below leaves the contributor exactly as they were.
            let names = if s.sample.is_empty() {
                String::new()
            } else {
                format!(
                    "\n  starting with: {}{}",
                    s.sample.join(", "),
                    if s.removed > s.sample.len() {
                        ", ..."
                    } else {
                        ""
                    }
                )
            };
            drop(tx);
            anyhow::bail!(
                "this bundle would remove {} of the {} row(s) {who} holds in `{}` \
                 ({:.0}% of them){names}\n\
                 A complete bundle is allowed to remove things --- that is what \
                 complete means --- but not this much without somebody saying so.\n\
                 If it is right, run it again with --allow-shrink.",
                s.removed,
                s.held,
                s.table,
                s.share() * 100.0,
            );
        }

        // A dry run drops the transaction instead, which rolls it back. The
        // numbers in `stats` were produced by the same statements a real run
        // executes, against the same rows, so they describe what would
        // happen rather than what somebody thought would.
        if dry {
            drop(tx);
        } else {
            tx.commit()?;
        }
        Ok(stats)
    }

    /// Write one reading of one Item Display window, and its detail rows.
    ///
    /// Extracted from the ingest loop so that a reading accepted on the site
    /// lands as exactly the same rows as one that arrived in a bundle. Two
    /// implementations of "what a tooltip becomes" would disagree eventually,
    /// and they would disagree about the thing hardest to notice: which of
    /// the forty-odd columns a sparse reading blanks.
    ///
    /// Returns whether this counted as a tooltip reading. A Lore tab applied
    /// to a row somebody else photographed is one field, not a reading, and
    /// the ingest's report says so.
    ///
    /// Takes a transaction rather than opening one: the caller decides what
    /// else lands or rolls back with it.
    pub(super) fn write_item_reading(
        tx: &db::Tx,
        who: &str,
        f: &crate::bundle::ItemFacts,
    ) -> Result<bool> {
        // A reading that fails its own arithmetic is refused rather than
        // stored with a warning nobody will read.
        let problems = crate::items::check(f);
        if !problems.is_empty() {
            anyhow::bail!(
                "item facts for {:?} ({}): {}",
                f.item,
                if f.evidence.is_empty() {
                    "no evidence given"
                } else {
                    &f.evidence
                },
                problems
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
            );
        }
        // Where the reading says which of two same-named items it is,
        // file it under that one. `item` stays the client's own spelling;
        // only the key moves, which is what decides the page.
        //
        // Ignored unless it names a known split: a disambiguator nobody
        // can resolve would silently file the reading under a page that
        // does not exist, which is worse than filing it under the
        // ambiguous name it came with.
        let (f, bk) = crate::store::filed_reading(f);
        let f = f.as_ref();
        // A Lore tab is a reading of one field, so it is applied to the
        // row on file rather than substituted for it.
        //
        // Without this it was substituted. `item_facts` is keyed on
        // `(base_key, tier)` (EQLDB-194; it was `(contributor, base_key, tier)`) and the `ON CONFLICT` below
        // sets every column from the incoming row, so a Lore tab arriving
        // for an item already photographed blanked its slot, size, flags
        // and classes and left nothing but the lore.
        //
        // Not usually by the OCR pipeline's route. `finalize_all.py`
        // folds a Lore window into the Description row of the same name,
        // and it runs over the whole corpus rather than a batch, so an
        // item ever photographed has its lore folded in and no row of its
        // own is emitted -- the seven that do are the ones with no
        // Description tab anywhere.
        //
        // It used to be unreachable from that direction for a second
        // reason: the bundle declares `item_facts`, so the ingest emptied
        // the contributor's rows first and there was nothing left to
        // conflict with. That is no longer true and this branch is now on
        // every path into the table, which is the point --
        // `item_facts` is in `bundle::NEVER_CLEARED`, so a re-read window
        // meets whatever is already on file rather than a table the
        // bundle just emptied.
        //
        // The other shape is a bundle carrying tooltip rows for a source
        // it does not declare, which is how `POST /api/bundle` sees most
        // of them. That is the path both incidents in `TABLE_SOURCES`'s
        // comment came down. Demonstrated in `lore_tab_tests`.
        //
        // The `ON CONFLICT` is left as it is. Replacing every column is
        // right for a re-reading of the *window*: a correction has to be
        // able to clear a field the reader wrongly filled, and a merge
        // there would make a wrong value permanent.
        if f.lore_only() {
            // One row, always, on both engines -- `query_row` on a miss
            // is an error, and a missing item is the ordinary case here,
            // not a failure.
            let (held, evidence) = tx.query_row(
                "SELECT COUNT(*), COALESCE(MAX(evidence), '') FROM item_facts
                  WHERE base_key = $1 AND tier = $2",
                &params![bk, f.tier],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )?;
            if held > 0 {
                // Both screenshots, the way the batch fold spells it: the
                // Description tab is what the stats are checked against
                // and the Lore tab is what the lore is checked against,
                // and dropping either leaves half the row uncheckable.
                let mut shots: Vec<&str> = evidence
                    .split(", ")
                    .map(str::trim)
                    .filter(|e| !e.is_empty())
                    .collect();
                for e in f.evidence.split(", ").map(str::trim) {
                    if !e.is_empty() && !shots.contains(&e) {
                        shots.push(e);
                    }
                }
                shots.sort_unstable();
                tx.execute(
                    // `COALESCE`, not a plain set: a Lore window states
                    // that the tab exists, but an older reading that
                    // states nothing must not erase what the Description
                    // window already established.
                    "UPDATE item_facts
                        SET lore = $1, evidence = $2,
                            has_lore_tab = COALESCE($3, has_lore_tab)
                      WHERE base_key = $4 AND tier = $5",
                    &params![f.lore, shots.join(", "), f.has_lore_tab, bk, f.tier],
                )?;
                // Not counted as a tooltip reading, because it is not one: it
                // is one field applied to a reading somebody else took.
                return Ok(false);
            }
            // Nothing on file for it, so the lore is all there is to say
            // and the ordinary insert below says it. This is how the
            // seven items whose only reading is a Lore tab -- the motes
            // and the unlock tokens, which print no stats at all -- got
            // onto the site in the first place.
        }
        tx.execute(
            "INSERT INTO item_facts
             (contributor, server, ruleset, item, base_key, tier, source, evidence, flags, classes, races, slot, size, weight, skill, base_dmg, delay, dmg_bon, ratio, effects, note, lore, value_copper, unmodified, level_needed, description, augment_slots, converts_to,
              value_text, type_line, upgradeable, tier_progress, tier_observed, tier_note, capacity, size_capacity, weight_reduction, backstab_dmg, fire_dmg, cold_dmg, range_to, deities, socket_note, granted_effects, container, has_lore_tab)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,$28,
                     $29,$30,$31,$32,$33,$34,$35,$36,$37,$38,$39,$40,$41,$42,$43,$44,$45,$46)
             ON CONFLICT (base_key, tier) DO UPDATE SET
                    contributor = excluded.contributor,
                    server = excluded.server,
                    ruleset = excluded.ruleset,
                    item = excluded.item,
                    source = excluded.source,
                    evidence = excluded.evidence,
                    flags = excluded.flags,
                    classes = excluded.classes,
                    races = excluded.races,
                    slot = excluded.slot,
                    size = excluded.size,
                    weight = excluded.weight,
                    skill = excluded.skill,
                    base_dmg = excluded.base_dmg,
                    delay = excluded.delay,
                    dmg_bon = excluded.dmg_bon,
                    ratio = excluded.ratio,
                    effects = excluded.effects,
                    note = excluded.note,
                    lore = CASE WHEN excluded.lore = '' THEN item_facts.lore ELSE excluded.lore END,
                    value_copper = excluded.value_copper,
                    unmodified = excluded.unmodified,
                    level_needed = excluded.level_needed,
                    description = excluded.description,
                    augment_slots = excluded.augment_slots,
                    converts_to = excluded.converts_to,
                    value_text = excluded.value_text,
                    type_line = excluded.type_line,
                    upgradeable = excluded.upgradeable,
                    tier_progress = excluded.tier_progress,
                    tier_observed = excluded.tier_observed,
                    tier_note = excluded.tier_note,
                    capacity = excluded.capacity,
                    size_capacity = excluded.size_capacity,
                    weight_reduction = excluded.weight_reduction,
                    backstab_dmg = excluded.backstab_dmg,
                    fire_dmg = excluded.fire_dmg,
                    cold_dmg = excluded.cold_dmg,
                    range_to = excluded.range_to,
                    deities = excluded.deities,
                    socket_note = excluded.socket_note,
                    granted_effects = excluded.granted_effects,
                    container = excluded.container,
                    has_lore_tab = excluded.has_lore_tab",
            &params![
                who, f.server.to_lowercase(),
                if f.ruleset.is_empty() { "standard" } else { &f.ruleset },
                f.item, bk, f.tier, f.source, f.evidence,
                f.flags.join("|"), f.classes.join("|"), f.races.join("|"), f.slot,
                f.size, f.weight, f.skill, f.base_dmg, f.delay, f.dmg_bon, f.ratio,
                serde_json::to_string(&f.effects)?, f.note, f.lore,
                f.value_copper.map(|v| v as i64),
                f.unmodified, f.level_needed, f.description,
                // The slots, not what is in them. `f.augments` is the
                // copy's business and is deliberately not stored.
                serde_json::to_string(&f.augment_slots)?,
                f.converts_to,
                f.value_text, f.type_line, f.upgradeable, f.tier_progress,
                f.tier_observed, f.tier_note,
                f.capacity, f.size_capacity, f.weight_reduction,
                f.backstab_dmg, f.fire_dmg, f.cold_dmg, f.range,
                // Joined like `classes` and `races` beside them, which
                // is what a reader of this table already expects a list
                // to look like.
                f.deities.join("|"),
                f.socket_note,
                serde_json::to_string(&f.granted_effects)?,
                f.container,
                f.has_lore_tab
            ],
        )?;

        // The three detail tables, emptied for *this item* before they
        // are refilled.
        //
        // `item_facts` is no longer cleared for the contributor, and the
        // three tables under it must not be either -- but they also
        // cannot simply be upserted into. Their rows are keyed on what
        // they name, so a reading that no longer mentions a stat leaves
        // the old row standing: correct a tooltip that was read as
        // `STA: 5` when it says nothing of the kind, and the 5 is
        // permanent. `item_facts` itself does not have that problem,
        // because its `ON CONFLICT` sets every column and a field the
        // reader wrongly filled comes back empty.
        //
        // So the clear survives at the granularity the bundle is actually
        // entitled to: the window it re-read. Everything else the
        // contributor ever photographed is untouched, which is the whole
        // change.
        //
        // Skipped for a Lore-tab reading, which is a reading of one field
        // and never looked at the stats. The `held > 0` case returned
        // above; this is the one where the item had no row at all, so
        // there is nothing to preserve and nothing to delete either --
        // but the guard is on the *reading*, not on what happens to be on
        // file, because that is the sentence that stays true.
        if !f.lore_only() {
            for t in ["item_facts_stats", "item_augments", "item_effects"] {
                tx.execute(
                    &format!("DELETE FROM {t} WHERE base_key = $1 AND tier = $2"),
                    &params![bk, f.tier],
                )?;
            }
        }
        for line in &f.effects {
            let Some(e) = crate::spells::parse_effect(line) else {
                continue;
            };
            tx.execute(
                "INSERT INTO item_effects
                 (contributor, item, base_key, tier, kind, spell, spell_key, detail)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (base_key, tier, kind, spell_key) DO UPDATE SET
                        contributor = excluded.contributor,
                        item = excluded.item,
                        spell = excluded.spell,
                        detail = excluded.detail",
                &params![
                    who,
                    f.item,
                    bk,
                    f.tier,
                    e.kind.label(),
                    e.spell,
                    key(&e.spell),
                    e.detail
                ],
            )?;
        }
        for a in &f.augments {
            tx.execute(
                "INSERT INTO item_augments
                 (contributor, base_key, tier, slot, item, source_key)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (base_key, tier, slot) DO UPDATE SET
                        contributor = excluded.contributor,
                        item = excluded.item,
                        source_key = excluded.source_key",
                &params![
                    who,
                    bk,
                    f.tier,
                    a.slot,
                    a.item,
                    exaltation_source_key(&a.item)
                ],
            )?;
        }
        for st in &f.stats {
            tx.execute(
                "INSERT INTO item_facts_stats
                 (contributor, base_key, tier, name, value, heroic)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (base_key, tier, name) DO UPDATE SET
                        contributor = excluded.contributor,
                        value = excluded.value,
                        heroic = excluded.heroic",
                &params![who, bk, f.tier, st.name, st.value, st.heroic],
            )?;
        }
        Ok(true)
    }

    /// Release one reviewed reading into the live tables.
    ///
    /// The other end of `POST /api/reviews`. A reading is photographed by a
    /// contributor, queued, corrected and accepted by an editor -- and until
    /// this existed it stopped there: `review_act` published it into
    /// `site.content` and nothing carried it into `game`. Forty-one readings
    /// were accepted and invisible, and the route that existed went back
    /// through the workstation, which is the round trip the queue was built
    /// to remove.
    ///
    /// # Why it is not `promote_overlay`'s usual shape
    ///
    /// The four authored kinds are cleared and laid again on every promote,
    /// under `OVERLAY_CONTRIBUTOR`, so unpublishing one on the site removes
    /// it from `game` too. This cannot work that way. A tooltip is written
    /// under **the contributor who photographed it**, beside the readings
    /// they sent in bundles, and there is no way to tell one from the other
    /// afterwards -- so a clear would delete ingested data. `clear_overlay`
    /// therefore does not name `item_facts`, and this must never be added to
    /// it.
    ///
    /// The cost is real and is the same one the additive change carries: a
    /// reading unpublished on the site stays in `game` until something
    /// removes it by name. That is withdrawal's job.
    ///
    /// Returns whether it counted as a tooltip reading -- see
    /// [`Self::write_item_reading`]. A Lore tab merges into the row somebody
    /// else photographed and is not a second reading.
    pub fn promote_item(&mut self, f: &crate::bundle::ItemFacts, who: &str) -> Result<bool> {
        let who = who.trim();
        anyhow::ensure!(
            !who.is_empty(),
            "a reading has to be released under a contributor"
        );
        let tx = self.conn.transaction()?;
        let counted = Self::write_item_reading(&tx, who, f)?;
        tx.commit()?;
        Ok(counted)
    }

    /// Stamp the expansion and the facts date on items that have neither.
    ///
    /// The two statements an ingest runs at its end, run once for a batch of
    /// promotes rather than once per reading: both are set-based over the
    /// whole `ITEM_KEYS` union, and forty of them in a row would be forty
    /// scans to do the work of one.
    ///
    /// Without it a released reading is on its item's page and missing from
    /// every list that asks *when did this arrive*: `first_at` decides
    /// "recently added" and `facts_at` decides when an item stopped being a
    /// bare name. An item that appears on the site and in none of the lists
    /// that announce new items is the shape of a promote nobody notices
    /// worked.
    pub fn stamp_new_items(&mut self, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "WITH keys(k) AS ({ITEM_KEYS})
                 INSERT INTO item_expansion (base_key, expansion, first_at)
                 SELECT k, $1, $2 FROM keys WHERE k <> ''
                  ON CONFLICT (base_key) DO NOTHING"
            ),
            &params![BASE_EXPANSION, now],
        )?;
        // After the stamp and never before it, for the reason the ingest
        // gives: the stamp above does nothing on conflict, so a row inserted
        // here first would keep `first_at = 0` and the item would be missing
        // from "recently added" instead -- one list fixed by breaking the
        // other.
        tx.execute(
            "UPDATE item_expansion SET facts_at = $1
              WHERE facts_at = 0
                AND base_key IN (SELECT base_key FROM item_facts WHERE base_key <> '')",
            &params![now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Unpack `considers.levels` and `achievements.requirements` into rows.
    ///
    /// Three queries used to walk those arrays with `json_each`, which is
    /// SQLite's — and which also read only half of what the requirements
    /// column can hold, because a requirement is stored either as a bare
    /// string or as an object carrying whether the client marked it optional,
    /// and `value` on the object form is the object. `parse` knows both.
    ///
    /// **Derived, and rebuilt whole rather than maintained.** The column stays
    /// the fact; this is that column taken apart. Keeping the two in step by
    /// writing both at every upsert would mean repeating the `requirements`
    /// upsert's own rule — that detail is only ever added, never blanked — in
    /// a second place, and a rule in two places is one that disagrees with
    /// itself eventually. Rebuilding reads whatever actually landed.
    ///
    /// Affordable because it is small: 2,415 levels and 772 requirements
    /// across the whole database, which costs less to redo than to decide
    /// not to.
    pub(super) fn refill_unpacked(tx: &db::Tx) -> Result<()> {
        let levels: Vec<(String, String, String)> = tx
            .prepare("SELECT contributor, creature_key, levels FROM considers")?
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        tx.execute("DELETE FROM consider_levels", &[])?;
        for (who, k, json) in levels {
            let parsed: Vec<crate::bundle::ConsiderLevel> =
                serde_json::from_str(&json).unwrap_or_default();
            for l in parsed {
                // ON CONFLICT DO UPDATE rather than a plain insert: one array
                // may name a level twice, and the primary key says a level
                // appears once per creature per contributor.
                tx.execute(
                    "INSERT INTO consider_levels
                     (contributor, creature_key, level, times)
                     VALUES ($1,$2,$3,$4)
                     ON CONFLICT (contributor, creature_key, level) DO UPDATE SET
                            times = consider_levels.times + excluded.times",
                    &params![who, k, l.level as i64, l.times as i64],
                )?;
            }
        }

        let reqs: Vec<(String, String, String)> = tx
            .prepare("SELECT contributor, name_key, requirements FROM achievements")?
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        tx.execute("DELETE FROM achievement_requirements", &[])?;
        for (who, k, json) in reqs {
            for (i, req) in crate::store::types::AchievementRequirement::parse(&json)
                .into_iter()
                .enumerate()
            {
                tx.execute(
                    "INSERT INTO achievement_requirements
                     (contributor, name_key, seq, requirement, optional)
                     VALUES ($1,$2,$3,$4,$5)
                     ON CONFLICT (contributor, name_key, seq) DO NOTHING",
                    &params![who, k, i as i64, req.text, req.optional as i64],
                )?;
            }
        }
        Ok(())
    }
}

impl Store {
    /// Remove everything one contributor asserted.
    ///
    /// The correction path, and it is a `DELETE` because of how the schema is
    /// shaped rather than because anybody built it that way: **every one of
    /// the thirty-nine primary keys begins with `contributor`**, so one
    /// person's claims are separable from everyone else's by construction and
    /// removing them touches nobody.
    ///
    /// # What this replaced
    ///
    /// A design, until 8 Sep 2026, in which withdrawal meant *replay*:
    /// restore a frozen genesis baseline into a fresh schema, re-apply every
    /// retained bundle in `generated_at` order, verify, and swap it in. That
    /// was the hardest thing on the board, and it existed to rebuild a total
    /// out of increments -- which is what a span ledger needs and a complete
    /// bundle does not. When a bundle states a total, the correction for a
    /// wrong one is the next bundle, and the correction for a person is this.
    ///
    /// # What it does not reach
    ///
    /// `site`, deliberately and not by oversight. `eqldb_ingest` has no
    /// rights on that schema at all -- an ingest running as the importer must
    /// not be able to touch accounts, sessions or authored content -- so a
    /// contributor's *accepted screenshot readings* are outside this
    /// transaction. They live in `site.content`, and `--promote-content`
    /// writes them back into `item_facts` under the contributor's own name.
    ///
    /// So this deletes those rows and the next promote restores them. That is
    /// not a bug to be worked around here; it is two credentials doing what
    /// they are separated to do. The caller is told, in as many words, with
    /// the count.
    pub fn withdraw(&mut self, who: &str, dry: bool) -> Result<Vec<(String, usize)>> {
        let who = who.trim();
        anyhow::ensure!(!who.is_empty(), "a withdrawal needs somebody to withdraw");
        // `bundles` last and included: leaving the arrival rows behind counts
        // a withdrawn person among the site's contributors for ever, with no
        // rows to show for it. The record that they sent something is the
        // operator's to keep outside the database.
        // Three sources, and the third is the one a reader will not guess.
        //
        // `INGEST_CLEARS` is what a complete bundle replaces and
        // `NEVER_CLEARED` the five a complete bundle still does not empty ---
        // between them, every table a bundle writes and an ingest can undo.
        // `bundles` because leaving the arrival rows behind counts a withdrawn
        // person among the site's contributors for ever with no rows to show
        // for it; the record that they sent something is the operator's to
        // keep outside the database.
        //
        // And `item_ids`, which is in neither list because it is **append
        // only**: a bundle cannot retract an item id, deliberately, since an
        // id is a fact about the game rather than a claim about a
        // contributor. A withdrawal is not a bundle. It is the one operation
        // that means *take back everything this person said*, and leaving
        // their ids behind kept every item they named alive in `ITEM_KEYS` --
        // which silently defeated the stamp sweep below, because a key
        // nothing else mentions was still "known" through a row the
        // withdrawal could not reach.
        let tables: Vec<&str> = INGEST_CLEARS
            .iter()
            .copied()
            .chain(crate::bundle::NEVER_CLEARED.iter().copied())
            .chain(["bundles", "item_ids"])
            .collect();

        let tx = self.conn.transaction()?;

        // The stamps that were already pointing at nothing before this
        // withdrawal started. A site holds these for reasons that have
        // nothing to do with anybody leaving --- an item renamed, a key that
        // changed shape --- and there were 78 of them on the test box against
        // one this withdrawal actually caused. Sweeping all 78 under one
        // person's name would be a general cleanup reported against somebody
        // who did not cause it, so the sweep below takes the difference.
        const ALREADY: &str = "eqldb_orphaned_before";
        tx.execute_batch(&format!(
            "CREATE TEMP TABLE {ALREADY} ON COMMIT DROP AS
                  SELECT base_key FROM item_expansion
                   WHERE base_key NOT IN ({ITEM_KEYS});"
        ))?;

        let mut removed = Vec::new();
        for t in tables {
            // Counted before the delete rather than from its return value, so
            // a dry run and a real one report the same number by the same
            // means. A dry run that measured differently would be a rehearsal
            // of something else.
            let n: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {t} WHERE contributor = $1"),
                &params![who],
                |r| r.get(0),
            )?;
            if n > 0 {
                removed.push((t.to_string(), n as usize));
            }
            // Deleted even on a dry run. The sweep below has to see the
            // schema as it will be *after* the withdrawal -- an orphan is a
            // stamp with nothing left behind it, and nothing is left behind
            // it only once the rows are gone. Counting before would rehearse
            // a different withdrawal, which is the failure the counts above
            // are careful to avoid. Nothing commits; see below.
            if n > 0 {
                tx.execute(
                    &format!("DELETE FROM {t} WHERE contributor = $1"),
                    &params![who],
                )?;
            }
        }

        // `item_expansion` is the one table in the item family with no
        // `contributor` column --- its key is `base_key` alone --- so the
        // loop above cannot reach it, and after withdrawing the only person
        // who ever asserted an item the stamp outlives the item.
        //
        // That is not harmless. `stamp_new_items` is `ON CONFLICT DO NOTHING`
        // with a `WHERE facts_at = 0` guard, both deliberately write-once, so
        // an item contributed again inherits the withdrawn stamp: `first_at`
        // is the old date and it never appears in "recently added",
        // `facts_at` is the old date and it never appears in "recently
        // photographed". The item is on the site and absent from every list
        // whose job is to say it arrived --- which is the exact failure
        // `stamp_new_items` documents itself as existing to prevent, reached
        // by a different door.
        //
        // Swept against `ITEM_KEYS` rather than against `item_facts` alone,
        // because that is the site's own answer to *do we know this item* and
        // is what `stamp_new_items` writes from. Using the same predicate in
        // both directions is the point: a key that would be stamped is a key
        // that is kept, and the two cannot drift into disagreeing about what
        // an item is.
        //
        // Decided 8 Sep 2026, over giving the table a contributor: the stamp
        // means "first seen among facts that still stand", which is checkable,
        // rather than "first seen, remembered", which nothing can verify and
        // nothing will ever correct.
        // Only when this withdrawal actually took something. A site can hold
        // orphaned stamps for reasons that have nothing to do with anybody
        // leaving --- an item renamed, a key that changed shape --- and
        // sweeping those under `--withdraw somebody-who-has-nothing-here`
        // would be a general cleanup wearing a withdrawal's name, reported
        // against a person who did not cause it. This is part of the
        // withdrawal or it does not happen.
        // The two tables that are unpacked from their parents rather than
        // written directly --- `consider_levels` from `considers.levels` and
        // `achievement_requirements` from `achievements.requirements`. The
        // loop above cannot reach them: they are rebuilt wholesale from
        // whatever survived, which is exactly what a withdrawal needs and
        // exactly what nothing was calling. Before this, a withdrawn
        // contributor's consider levels and achievement requirements stayed
        // on the site with their parents gone.
        if !removed.is_empty() {
            Self::refill_unpacked(&tx)?;
        }

        let newly = format!(
            "FROM item_expansion
              WHERE base_key NOT IN ({ITEM_KEYS})
                AND base_key NOT IN (SELECT base_key FROM {ALREADY})"
        );
        let orphans: i64 = if removed.is_empty() {
            0
        } else {
            tx.query_row(&format!("SELECT COUNT(*) {newly}"), &[], |r| r.get(0))?
        };
        if orphans > 0 {
            tx.execute(&format!("DELETE {newly}"), &[])?;
            removed.push(("item_expansion".to_string(), orphans as usize));
        }

        if dry {
            // Dropped, not committed, which is what `ingest_dry` does and for
            // the same reason: `Tx` rolls back on drop, and a dry run that
            // ended any other way would be a rehearsal of something else.
            drop(tx);
        } else {
            tx.commit()?;
        }
        Ok(removed)
    }
}

/// One table's snapshot: its name, its primary key columns, and the temporary
/// table holding what this contributor had in it.
struct Held {
    table: &'static str,
    key: Vec<String>,
    temp: String,
}

/// The primary key columns of a table, in order, asked of the database.
///
/// Derived rather than kept in a list beside `INGEST_CLEARS`. A hand-written
/// map of thirty-four tables to their keys is a second statement of the
/// schema, and the failure it produces is the quiet one: a table whose key
/// gains a column compares on the old key, matches rows that are not the same
/// row, and reports nothing removed. The catalogue cannot drift from the
/// table it describes.
///
/// The table names are `INGEST_CLEARS` entries and never anything a caller
/// supplied, which is why they are formatted in rather than bound ---
/// PostgreSQL takes no parameter where an identifier goes.
fn primary_key(tx: &db::Tx, table: &str) -> Result<Vec<String>> {
    let sql = format!(
        "SELECT a.attname FROM pg_index i
           JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey)
          WHERE i.indrelid = to_regclass('{table}') AND i.indisprimary
          ORDER BY array_position(i.indkey, a.attnum)"
    );
    let mut st = tx.prepare(&sql)?;
    let cols: Vec<String> = st
        .query_map(&[], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    anyhow::ensure!(
        !cols.is_empty(),
        "`{table}` has no primary key to compare on"
    );
    Ok(cols)
}

/// Copy every key this contributor holds, across `INGEST_CLEARS`, into
/// temporary tables.
///
/// One statement per table --- thirty-four round trips, not one per row,
/// which is the distinction that decides whether this is affordable on
/// PostgreSQL. The rows never leave the server.
/// Servers whose logs are not the game this site describes.
///
/// The test server runs changes before they ship, and they do not all ship.
/// eqldb-export has left it out since August (`exclude_servers` in
/// eqldb.json). eqlparserd did not, and its 10--12 Sep bundles merged 2,728
/// drop pairings and 522 kill tallies from `eqlog_Nomeregard_test.txt` into
/// production.
pub const UNPLAYED_SERVERS: &[&str] = &["test"];

/// Refuse a bundle built from a log that is not somebody playing the game.
///
/// Refused rather than filtered, because once a bundle is built it cannot be
/// filtered: its drops and kills are totals over every log it read, and only
/// `logs` says which logs those were. The builder has to leave them out.
///
/// Two kinds: a log from a server in [`UNPLAYED_SERVERS`], and a log read out
/// of `/tmp`, which is a fixture somebody wrote for a test. eqlparserd's
/// history held six of those, as `Capped`, `Charmer`, `Harness`, `Paladin`,
/// `Timeline` and `Testchar`, and sent them as the operator's own.
///
/// The `/tmp` half only catches a producer that still sends a path as the
/// id. eqldb-export has sent a content digest since `2d3185a`, so it leaves
/// fixture logs out itself, along with classic EverQuest ones (EQLDB-254).
pub(super) fn refuse_unplayed_logs(bundle: &Bundle) -> Result<()> {
    let bad: Vec<String> = bundle
        .logs
        .iter()
        .filter(|l| {
            UNPLAYED_SERVERS.contains(&l.server.trim().to_lowercase().as_str())
                || l.id.starts_with("/tmp/")
        })
        .map(|l| format!("{} ({})", l.id, l.server))
        .collect();
    anyhow::ensure!(
        bad.is_empty(),
        "this bundle was built from {} log(s) that are not the game being played -- \
         a test server or a file under /tmp:\n  {}\n\
         Its drops and kills are totals over every log it read, so they cannot be \
         separated here. Rebuild it without them.",
        bad.len(),
        bad.join("\n  ")
    );
    Ok(())
}

fn snapshot_keys(tx: &db::Tx, who: &str) -> Result<Vec<Held>> {
    let mut out = Vec::new();
    for table in INGEST_CLEARS.iter().copied() {
        let key = primary_key(tx, table)?;
        let temp = format!("eqldb_held_{table}");
        let cols = key.join(", ");
        // Dropped at commit, which a rolled-back dry run never reaches and
        // does not need.
        tx.execute_batch(&format!(
            "CREATE TEMP TABLE {temp} ON COMMIT DROP AS
                  SELECT {cols} FROM {table} WHERE contributor = '{esc}';",
            esc = who.replace('\'', "''")
        ))?;
        out.push(Held { table, key, temp });
    }
    Ok(out)
}

/// Which of the snapshotted keys have no row any more.
///
/// `NOT EXISTS` on the whole key rather than a count difference, for the
/// reason [`Shrink`] states: the counts can rise while rows go away.
fn compare_keys(tx: &db::Tx, held: &[Held]) -> Result<Vec<crate::store::Shrink>> {
    let mut out = Vec::new();
    for h in held {
        let on = h
            .key
            .iter()
            .map(|c| format!("t.{c} = s.{c}"))
            .collect::<Vec<_>>()
            .join(" AND ");
        let gone = format!(
            "FROM {temp} s WHERE NOT EXISTS
                 (SELECT 1 FROM {table} t WHERE {on})",
            temp = h.temp,
            table = h.table,
        );
        let removed: i64 = tx.query_row(&format!("SELECT COUNT(*) {gone}"), &[], |r| r.get(0))?;
        if removed == 0 {
            continue;
        }
        let total: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {}", h.temp), &[], |r| {
            r.get(0)
        })?;

        // The key as one string, cast in SQL rather than read column by
        // column: a key mixes text and integers, and the message wants it
        // readable, not typed.
        let label = h
            .key
            .iter()
            .map(|c| format!("COALESCE(CAST(s.{c} AS TEXT), '')"))
            .collect::<Vec<_>>()
            .join(" || ' / ' || ");
        let mut st = tx.prepare(&format!("SELECT {label} {gone} LIMIT {SHRINK_SAMPLE}"))?;
        let sample: Vec<String> = st
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;

        out.push(crate::store::Shrink {
            table: h.table.to_string(),
            held: total as usize,
            removed: removed as usize,
            sample,
        });
    }
    Ok(out)
}

/// Write an AA catalogue for one contributor.
///
/// Shared by the bundle path and by `eqldb-ingest --aa`, which loads
/// `assets/aa.json` on its own so a corrected catalogue can reach the site
/// without a full refresh. One function, so the two cannot come to disagree
/// about what an update to an ability already on file does.
pub(crate) fn write_aa(
    tx: &crate::store::db::Tx<'_>,
    who: &str,
    abilities: &[crate::bundle::AaAbility],
) -> Result<()> {
    for a in abilities {
        tx.execute(
            "INSERT INTO aa
             (contributor, name, name_key, category, class, ranks, costs, description, requirements, ability_id, rank_descriptions, expansion)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
             ON CONFLICT(contributor, name_key) DO UPDATE SET
               class = CASE
                 WHEN excluded.class = '' THEN aa.class
                 WHEN aa.class = '' THEN excluded.class
                 WHEN length('|' || aa.class || '|')
                   <> length(replace('|' || aa.class || '|',
                                     '|' || excluded.class || '|', ''))
                   THEN aa.class
                 ELSE aa.class || '|' || excluded.class
               END,
               -- The catalogue is the authority on the shape of an ability,
               -- and until now this clause updated `class` and nothing
               -- else. So a corrected catalogue could not reach a row that
               -- already existed: `assets/aa.json` had Symphonic Aura at 4
               -- ranks for days while the site kept showing 10, and no
               -- amount of re-ingesting moved it. That read as a problem
               -- with the refresh path, and it was here.
               --
               -- Ranks and costs take what arrives outright. Everything
               -- else keeps what it has when the incoming value is empty,
               -- for the same reason a patch's notes does: one source
               -- knowing less than another must not delete the difference.
               -- The AA dump supplies `rank_descriptions` and `ability_id`
               -- and the wiki does not; the wiki supplies `requirements`
               -- and the dump does not.
               ranks = excluded.ranks,
               costs = excluded.costs,
               description = CASE WHEN excluded.description = ''
                                  THEN aa.description
                                  ELSE excluded.description END,
               requirements = CASE WHEN excluded.requirements = ''
                                   THEN aa.requirements
                                   ELSE excluded.requirements END,
               ability_id = COALESCE(excluded.ability_id, aa.ability_id),
               rank_descriptions = CASE WHEN excluded.rank_descriptions = '[]'
                                        THEN aa.rank_descriptions
                                        ELSE excluded.rank_descriptions END,
               expansion = CASE WHEN excluded.expansion = ''
                                THEN aa.expansion
                                ELSE excluded.expansion END",
            &params![
                who, a.name, aa_key(&a.name), a.category, a.class, a.ranks,
                serde_json::to_string(&a.costs)?, a.description, a.requirements,
                a.ability_id.map(|v| v as i64),
                serde_json::to_string(&a.rank_descriptions)?,
                // An ability with no expansion of its own belongs to the
                // base game, because that is all this server runs.
                //
                // Not an inference about the ability: a statement about
                // the server. Every AA reachable here today arrived with
                // the base game, so a blank is the base game rather than
                // an unknown. Where a reading does carry one -- the AA
                // window's own Category column names it, and nothing has
                // captured that column yet -- it wins, so the day an
                // expansion lands the abilities that come with it label
                // themselves and this default stops applying to them.
                if a.expansion.trim().is_empty() {
                    BASE_EXPANSION
                } else {
                    a.expansion.trim()
                }
            ],
        )?;
    }
    // The class merge above appends whatever arrives if it does not find
    // it whole, and what arrives is itself a list — so a row already
    // holding `Ranger` met an incoming `Ranger|Shaman`, failed to find
    // that exact string, and appended it: `Ranger|Ranger|Shaman`. SQL
    // cannot split a string, so the list is normalised here instead,
    // once, after every row is in.
    if !abilities.is_empty() {
        let mut rows: Vec<(String, String)> = Vec::new();
        {
            let mut q = tx.prepare(
                "SELECT name_key, class FROM aa
                  WHERE contributor = $1 AND class LIKE '%|%'",
            )?;
            for r in q.query_map(&params![who], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                rows.push(r?);
            }
        }
        let mut upd =
            tx.prepare("UPDATE aa SET class = $1 WHERE contributor = $2 AND name_key = $3")?;
        for (key, class) in rows {
            let mut all: Vec<&str> = class
                .split('|')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect();
            all.sort_unstable();
            all.dedup();
            let tidy = all.join("|");
            if tidy != class {
                upd.execute(&params![tidy, who, key])?;
            }
        }
    }
    Ok(())
}
