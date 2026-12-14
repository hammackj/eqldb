//! Spells, and the two things that are not spells but live with them.
//!
//! The spell table is 73,971 rows against the site's next largest at
//! 3,424, and almost none of it is this game's: the client ships every
//! spell the engine has ever had, at every level, for every expansion.
//! So nearly every query here carries a level cap and an expansion
//! filter, and the one that forgot is the bug — the skill page listed
//! Beguile at level 119 under 1H Blunt for exactly that reason.
//!
//! Grants and the wiki tags sit here because they are read against the
//! same table, and three files nobody can change apart is worse than
//! one file with three subjects in it.

use super::*;

/// What [`Store::load_spell_release`] wrote: the spells, and what each tag
/// file it was given did.
#[derive(Debug, Clone)]
pub struct SpellRelease {
    pub loaded: usize,
    pub tagged: Option<WikiTagged>,
    /// Marked, and listed ids this database does not hold.
    pub marked: Option<(usize, usize)>,
}

impl Store {
    /// Every class that can buy something, from the '|'-joined column.
    ///
    /// Split in Rust rather than in SQL. SQLite can be made to split a string
    /// with a recursive CTE, and the result is a query nobody can read for a
    /// list of sixteen short words computed once a page.
    /// The expansions that own a spell, in release order.
    ///
    /// Not alphabetically, which opens on Call of the Forsaken, and not by
    /// how many spells each holds, which is a fact about the file rather
    /// than about the game. A reader picking an expansion is thinking about
    /// when it came out.
    pub fn spell_expansions(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT expansion, COUNT(*) FROM spells
              WHERE expansion <> ''
              GROUP BY expansion ORDER BY MIN(expansion_order), 1",
        )?;
        let v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Load the game's spell database, replacing whatever was there.
    ///
    /// Replace rather than merge, and per game rather than per contributor.
    /// This is not somebody's observation to be reconciled with somebody
    /// else's — it is a file that ships with the client, so the only
    /// meaningful question is which patch it came from, and the answer is
    /// always "the most recent one loaded".
    pub fn load_spells(&mut self, file: &SpellFile) -> Result<usize> {
        check_file_game(&file.game, "the spell file")?;
        let tx = self.conn.transaction()?;
        let n = Self::write_spells(&tx, file)?;
        tx.commit()?;
        Ok(n)
    }

    /// A spell release in one transaction: the table, then the wiki's
    /// expansion tags and the unobtainable marks that the table replace
    /// takes away (EQLDB-297).
    ///
    /// Run as three commands, a failure after the first left the new spells
    /// live with every tag and mark gone until somebody re-ran the rest.
    /// Every file is checked before anything is written, and nothing is
    /// visible to a reader until all three have landed.
    pub fn load_spell_release(
        &mut self,
        spells: &SpellFile,
        wiki: Option<&WikiSpellFile>,
        unobtainable: Option<&UnobtainableFile>,
    ) -> Result<SpellRelease> {
        check_file_game(&spells.game, "the spell file")?;
        anyhow::ensure!(
            !spells.spells.is_empty(),
            "the spell file holds no spells; refusing to replace the ones already loaded with nothing"
        );
        if let Some(w) = wiki {
            Self::check_wiki_file(w)?;
        }
        if let Some(u) = unobtainable {
            check_file_game(&u.game, "the unobtainable spell list")?;
        }
        let tx = self.conn.transaction()?;
        let n = Self::write_spells(&tx, spells)?;
        let tagged = match wiki {
            Some(w) => Some(Self::write_wiki_tags(&tx, w)?),
            None => None,
        };
        let marked = match unobtainable {
            Some(u) => Some(Self::write_unobtainable(&tx, u)?),
            None => None,
        };
        tx.commit()?;
        Ok(SpellRelease {
            loaded: n,
            tagged,
            marked,
        })
    }

    fn write_spells(tx: &db::Tx<'_>, file: &SpellFile) -> Result<usize> {
        tx.execute("DELETE FROM spells", &[])?;
        tx.execute("DELETE FROM spell_classes", &[])?;

        for s in &file.spells {
            let min_level = s.classes.values().copied().min().unwrap_or(0);
            // A plain INSERT, with no conflict clause: both tables were
            // emptied at the top of this function, so nothing is here to
            // conflict with. A spell file is the whole truth about spells and
            // replaces them wholesale rather than merging into what is there.
            //
            // It is also why leaving `obtainable` out of the column list is
            // right. The marks in assets/unobtainable-spells.json are applied
            // afterwards, against a table that starts fresh every time.
            tx.execute(
                "INSERT INTO spells
                 (id, name, name_key, loose_key, mana, range_, aoe_range, cast_ms, recovery_ms, recast_ms, duration_formula, duration_ticks, resist, target, skill, icon, gem_icon, description, effects, reagents, messages, min_level, class_count, line, expansion, expansion_order, upgrade_of, recourse, hate, hit_number, max_targets, endurance, discipline, bonus_hate, aoe_duration)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31,$32,$33,$34,$35)",
                &params![s.id as i64, s.name, key(&s.name),
                    crate::spells::loose_key(&s.name), s.mana, s.range,
                    s.aoe_range, s.cast_ms, s.recovery_ms, s.recast_ms,
                    s.duration_formula, s.duration_ticks, s.resist, s.target,
                    s.skill, s.icon as i64, s.gem_icon as i64, s.description,
                    serde_json::to_string(&s.effects)?,
                    serde_json::to_string(&s.reagents)?,
                    serde_json::to_string(&s.messages)?,
                    min_level, s.classes.len() as i64, s.line, s.expansion,
                    s.expansion_order, s.upgrade_of,
                    s.recourse, s.hate, s.hit_number, s.max_targets,
                    s.endurance, s.discipline, s.bonus_hate, s.aoe_duration,
                ],
            )?;
            for (class, level) in &s.classes {
                tx.execute(
                    "INSERT INTO spell_classes (id, class, level)
                     VALUES ($1,$2,$3)",
                    &params![s.id as i64, class, level],
                )?;
            }
        }
        Ok(file.spells.len())
    }
    /// Spells matching a search, newest-style filters applied in SQL.
    ///
    /// `class` narrows to what one class can cast, which is the question the
    /// page is nearly always asked. `castable` drops the forty thousand rows
    /// no player class can reach — creature abilities, event scripts and the
    /// studio's own test spells — which are real entries and worth being able
    /// to see, but are noise for anyone browsing.
    // One argument per filter on the /spells page; a struct holding them would
    // be this signature under another name.
    #[allow(clippy::too_many_arguments)]
    pub fn spells(
        &self,
        needle: &str,
        classes: &[&str],
        castable: bool,
        // Only the spells the game hands over, where true.
        granted_only: bool,
        sort: SpellSort,
        live: &[&str],
        level: Option<(i64, bool)>,
        era: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<SpellRow>, usize)> {
        // The SQL and its arguments are built together, one appending to the
        // other. rusqlite counts parameters by the highest index the query
        // mentions, so a bound argument the WHERE clause happens not to
        // reference is not ignored — it is an error, and building the two
        // halves separately is how you get one.
        let mut args: Vec<db::Val> = Vec::new();
        let mut where_: Vec<String> = Vec::new();
        let mut n = 0;

        // The classes are bound first, before anything else needs a number,
        // because two separate pieces of SQL below refer to the same ones and
        // SQLite is happy to have `$1` read twice.
        let mut holes: Vec<String> = Vec::new();
        for c in classes {
            n += 1;
            holes.push(format!("${n}"));
            args.push(db::Val::from(&c.to_string()));
        }
        let holes = holes.join(",");

        // Which level this list is about.
        //
        // `s.min_level` is the earliest level *any* class reaches a spell,
        // which is the right number for an unfiltered list and the wrong one
        // the moment a class is named. Banish Summoned is Cleric 56, Druid 43,
        // Magician 48: its min_level is 43, so a Cleric list showed "Cleric
        // 43" — the Druid's level, under the Cleric's name — sorted it among
        // the 43s while the sort key said 56, and let it through a level-50
        // era filter that a Cleric cannot in fact reach it under.
        //
        // With several classes named it is the earliest *those* classes reach
        // it, which is a third number again: a character who is Cleric, Druid
        // and Shaman gets Banish Summoned at 43, because they are a Druid, and
        // saying 56 would be as wrong for them as 43 was for a Cleric. Neither
        // `s.min_level` nor any single class's level answers that, so it is a
        // MIN over the chosen classes and nothing else.
        //
        // A correlated subquery rather than a join, because a join multiplies:
        // a spell all three classes can cast would otherwise be three rows.
        // The primary key on `spell_classes` is (id, class), so this is an
        // index seek per row rather than a scan.
        //
        // One expression, read by the display, both level filters and the
        // sort, so they cannot disagree again.
        let level_col = if classes.is_empty() {
            "s.min_level".to_string()
        } else {
            format!(
                "(SELECT MIN(x.level) FROM spell_classes x \
                  WHERE x.id = s.id AND x.class IN ({holes}))"
            )
        };

        // Only the ones the game gives you.
        //
        // `spell_grants` is an observation and this is the one filter here
        // that narrows to something somebody watched happen rather than to
        // something the client's own file states. So a spell missing from the
        // list is a spell nobody has been seen to be given, not one the game
        // withholds -- 68 of 73,971 have been observed, and there is no
        // reason to think that is all of them.
        if granted_only {
            where_.push("EXISTS (SELECT 1 FROM spell_grants g WHERE g.id = s.id)".to_string());
        }

        let needle_key = key(needle);
        if !needle_key.is_empty() {
            n += 1;
            if needle_key.chars().count() >= TRIGRAM_MIN {
                // The trigram index, which is the only kind that can find a
                // substring. Quoted as an FTS5 string so a needle containing
                // its query syntax is a needle and not an expression; the
                // doubling is FTS5's own escape for a quote.
                //
                // A subquery rather than a join, and the difference is not
                // stylistic. Written as `JOIN spells_fts f ON f.rowid = s.rowid`
                // the planner takes spells_browse as the driving table — it
                // covers game and class_count, so it looks cheap — and then
                // re-runs the MATCH for each of the 34,000 rows it walks.
                // That measured 5.2 seconds a page. As a subquery the MATCH
                // is evaluated once into a list, and the same page is 4ms.
                //
                // The two indexes added here can defeat each other, in other
                // words, and this is the shape where they do not.
                let (sql, arg) = self.spell_name_like(&needle_key, n);
                where_.push(sql);
                args.push(db::Val::from(&arg));
            } else {
                // Under three characters there are no trigrams to look up, so
                // this is the scan it always was. It is also the case where a
                // scan matters least: one or two letters match most of the
                // table, and nobody searching "ar" is looking for a spell.
                where_.push(format!("s.name_key LIKE ${n}"));
                args.push(db::Val::from(&format!("%{needle_key}%")));
            }
        }
        if castable {
            where_.push("s.class_count > 0".into());
        }
        // Never offered, and not optional. A spell nobody can obtain is not a
        // spell somebody might want to browse for; it is an entry in a file.
        // Its page still answers — see [`Store::mark_unobtainable`].
        where_.push("s.obtainable = 1".into());
        // The expansions this server actually has.
        //
        // A list rather than a chooser, and site-wide rather than per-query.
        // EverQuest Legends runs the base game and nothing else so far, and
        // the client's file carries every expansion's spells — so without
        // this the list offers Omens of War content to a server that has no
        // Omens of War. It is the same kind of fact as the level cap: true of
        // the server on a given day, and it moves.
        //
        // Empty means no restriction, which is what the tests and any future
        // caller wanting the whole file get.
        if !live.is_empty() {
            let mut holes = Vec::new();
            for x in live {
                n += 1;
                holes.push(format!("${n}"));
                args.push(db::Val::from(&x.to_string()));
            }
            where_.push(format!("s.expansion IN ({})", holes.join(",")));
        }
        // At or above a level, or at or below it. Measured against whichever
        // level the list is about — the named class's, or the earliest anybody
        // reaches it — which is the same number the rows show, and never
        // against the values that are not levels, so "level 100 and below"
        // does not sweep in the 254s.
        if let Some((at, at_or_above)) = level {
            n += 1;
            where_.push(format!(
                "({level_col} > 0 AND {level_col} < {} AND {level_col} {} ${n})",
                not_a_level!(),
                if at_or_above { ">=" } else { "<=" }
            ));
            args.push(db::Val::from(&at));
        }
        // Out of era: above the level the server currently caps characters at.
        //
        // A cap is a fact about the server on a given day, not about a spell —
        // EverQuest Legends stops at 50 for now and will not always — so it
        // arrives as an argument rather than living here as a constant. What
        // stays true is the shape of the test.
        //
        // `BETWEEN 1 AND cap` excludes two things at once, and both are meant.
        // Above the cap is out of era. Level 0 and the 250s are not levels at
        // all, so a spell carrying one has not been *shown* to be in era
        // either — see [`Store::spell_era_census`], which counts them
        // separately so the page can say which is which instead of implying
        // that everything hidden is too high.
        if let Some(cap) = era {
            n += 1;
            where_.push(format!("({level_col} BETWEEN 1 AND ${n})"));
            args.push(db::Val::from(&cap));
        }
        // Membership, asked separately from the level above.
        //
        // The level expression alone would very nearly do it — a spell none of
        // these classes can cast has no rows to take a MIN over, so it comes
        // back NULL and fails every comparison. But only comparisons: with no
        // level filter in force there is nothing to fail, and the spell would
        // list with a blank level. So membership is stated outright.
        if !classes.is_empty() {
            where_.push(format!(
                "EXISTS (SELECT 1 FROM spell_classes x \
                  WHERE x.id = s.id AND x.class IN ({holes}))"
            ));
        }
        // The whole clause rather than its contents, because with the game
        // filter gone every condition here is optional: browsing the spell
        // list with no search term, no class and no level now genuinely has
        // nothing to say, and `WHERE` followed by nothing is a syntax error.
        let cond = if where_.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_.join(" AND "))
        };

        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM spells s {cond}"),
            &args,
            |r| r.get(0),
        )?;

        let sql = format!(
            // Wrapped, so that `lvl` is a column and not an output name.
            //
            // PostgreSQL lets an output name stand alone in an ORDER BY and
            // refuses it inside an expression, and the level-descending sort
            // is `CASE WHEN lvl = 0 OR lvl >= 250 ...`. The alternative was
            // to repeat `level_col` there, which is the thing the comment on
            // it forbids: one expression, read by the display, both filters
            // and the sort, so they cannot disagree again.
            //
            // `min_level` and `cast_ms` come out too because the sort names
            // them and the outer query can only order by what the inner one
            // returns. Nothing reads them; the row is read by position and
            // they are past the end.
            "SELECT * FROM (
                SELECT s.id, s.name, s.mana, s.icon, s.duration_formula,
                       s.duration_ticks, s.resist, s.target, s.skill,
                       {level_col} AS lvl, s.class_count, s.description, s.effects,
                       s.recourse, s.hate, s.bonus_hate, s.aoe_duration,
                       s.hit_number, s.max_targets,
                       s.min_level, s.cast_ms
                  FROM spells s {cond}
             ) s
             ORDER BY {order} LIMIT ${} OFFSET ${}",
            n + 1,
            n + 2,
            order = sort.sql(!classes.is_empty()),
        );
        args.push(db::Val::from(limit as i64));
        args.push(db::Val::from(offset as i64));
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(&args, |r| {
                Ok(SpellRow {
                    id: r.get::<_, i64>(0)? as u32,
                    name: r.get(1)?,
                    mana: r.get(2)?,
                    icon: r.get::<_, i64>(3)? as u32,
                    duration_formula: r.get(4)?,
                    duration_ticks: r.get(5)?,
                    resist: r.get(6)?,
                    target: r.get(7)?,
                    skill: r.get(8)?,
                    min_level: r.get(9)?,
                    class_count: r.get::<_, i64>(10)? as usize,
                    description: r.get(11)?,
                    effects: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
                    recourse: r.get(13)?,
                    hate: r.get(14)?,
                    bonus_hate: r.get(15)?,
                    aoe_duration: r.get(16)?,
                    hit_number: r.get(17)?,
                    max_targets: r.get(18)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok((rows, total.max(0) as usize))
    }
    /// Whether the two passes that run after a spell load appear to have run.
    ///
    /// `--spells` replaces the spell table, which resets the expansion tags
    /// `--wiki-spells` writes and the marks `--unobtainable` writes. Both
    /// failures are silent: nothing errors, no page 404s, and the site simply
    /// shows a different number of spells than it should — 822 rather than
    /// 1,136 for the first, which looks like a plausible spell count rather
    /// than a symptom.
    ///
    /// So the answer is counted rather than trusted. Returns how many spells
    /// carry each mark, and the caller compares that against the files it can
    /// see. Zero-with-spells-loaded is the case worth shouting about; this
    /// only reports, because a site deliberately running without either file
    /// is a legitimate thing to be.
    pub fn spell_marks(&self) -> Result<(i64, i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*),
                    CAST(SUM(CASE WHEN obtainable = 0 THEN 1 ELSE 0 END) AS BIGINT),
                    CAST(SUM(CASE WHEN expansion <> '' THEN 1 ELSE 0 END) AS BIGINT)
               FROM spells",
            &[],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                ))
            },
        )?)
    }
    /// Price the abilities the game grants rather than sells.
    ///
    /// The Unbound line — one per class, `Unbound Wrath` for a warrior,
    /// `Unbound Nature` for a druid — is handed over free at levels 12, 30 and
    /// 50 rather than bought. Every one of the sixteen already reads 0 at rank
    /// one, three of them read `[0,0,0]` outright, and the requirements column
    /// says `12/30/50` across the set. The log agrees where it can: `You have
    /// gained the ability "Unbound Wrath" at a cost of 0 ability points`.
    ///
    /// **Stated, not derived.** This is a player's account of the mechanic,
    /// like [`GRANT_CEILING`]. What the observations give is corroboration on
    /// the classes somebody has played, and the wiki's nulls elsewhere are an
    /// absence of transcribers rather than of an answer.
    ///
    /// So it is applied, and made falsifiable: any Unbound rank ever observed
    /// costing something is counted and left alone rather than overwritten.
    /// One of those means the rule is wrong.
    pub(super) fn price_granted_abilities(tx: &super::db::Tx, who: &str) -> Result<AaFold> {
        let mut out = AaFold::default();
        let mut rows: Vec<(String, Vec<Option<u32>>)> = Vec::new();
        {
            let mut q = tx.prepare(
                "SELECT name_key, costs FROM aa
                  WHERE contributor = $1 AND (name LIKE 'Unbound %' OR name LIKE 'Unbounded %')",
            )?;
            for r in q.query_map(&params![who], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (key, costs) = r?;
                rows.push((key, serde_json::from_str(&costs).unwrap_or_default()));
            }
        }

        let mut paid = tx.prepare(
            "SELECT COUNT(*) FROM aa_observed
              WHERE contributor = $1 AND name_key = $2 AND invested > 0",
        )?;
        let mut upd =
            tx.prepare("UPDATE aa SET costs = $1 WHERE contributor = $2 AND name_key = $3")?;
        for (key, mut costs) in rows {
            // The check that could catch the rule out.
            let bought: i64 = paid.query_row(&params![who, key], |r| r.get(0))?;
            if bought > 0 {
                out.disagreed += 1;
                continue;
            }
            let mut changed = 0;
            for c in costs.iter_mut() {
                if c.is_none() {
                    *c = Some(0);
                    changed += 1;
                }
            }
            if changed > 0 {
                upd.execute(&params![serde_json::to_string(&costs)?, who, key])?;
                out.filled += changed;
            }
        }
        Ok(out)
    }
    /// Record the spells the game hands players, and match them to spells.
    ///
    /// The rows arrive already aggregated past the player: a spell, the level
    /// it was granted at, and how many times that was seen. What is added
    /// here is the match to a spell in the database, by the same rules the
    /// wiki list is matched by — exact key first, then a punctuation-blind
    /// one, and only where that is unambiguous.
    ///
    /// A name that matches nothing is kept anyway, with no id. The grant
    /// happened; failing to find the spell is a fact about this database
    /// rather than about the game, and dropping the row would hide the case
    /// worth looking at — a spell the client grants that the site has never
    /// heard of.
    pub(super) fn load_grants(
        tx: &super::db::Tx,
        who: &str,
        rows: &[crate::bundle::SpellGrant],
    ) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let index = SpellIndex::build(tx)?;
        let mut ins = tx.prepare(
            "INSERT INTO spell_grants
                 (contributor, spell, spell_key, id, level, observations)
             VALUES ($1,$2,$3,$4,$5,$6)
             ON CONFLICT (contributor, spell_key, level) DO UPDATE SET
                    spell = excluded.spell,
                    id = excluded.id,
                    observations = excluded.observations",
        )?;
        for g in rows {
            // One name, one spell. A grant line names the spell the player
            // was given, so a name covering several ids is a name this
            // database cannot resolve, not a grant of all of them.
            let id = match index.resolve(&g.spell) {
                Resolved::Exact(ids) | Resolved::Loose(ids) if ids.len() == 1 => Some(ids[0]),
                _ => None,
            };
            ins.execute(&params![
                who,
                g.spell.trim(),
                key(&g.spell),
                id,
                g.level,
                g.observations
            ])?;
        }
        Ok(())
    }
    /// How the game hands one spell over, pooled across contributors.
    ///
    /// One row per level it was seen granted at, so a spell given at 4 on
    /// levelling and again at no level on a change of invocation reads as the
    /// two separate statements it is.
    pub fn spell_grant(&self, id: u32) -> Result<Vec<GrantedAt>> {
        let mut q = self.conn.prepare(
            "SELECT level, CAST(SUM(observations) AS BIGINT), COUNT(DISTINCT contributor)
               FROM spell_grants WHERE id = $1
              GROUP BY level ORDER BY level DESC",
        )?;
        let rows = q
            .query_map(&params![id as i64], |r| {
                Ok(GrantedAt {
                    level: r.get(0)?,
                    observations: r.get(1)?,
                    contributors: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
    /// Which of these spells the game is known to grant.
    ///
    /// Asked for a whole page at once rather than per row: a list of fifty
    /// spells is one query, the same way the description references are.
    pub fn granted_among(&self, ids: &[u32]) -> Result<std::collections::HashSet<u32>> {
        if ids.is_empty() {
            return Ok(Default::default());
        }
        let holes = holes(1, ids.len());
        let mut q = self.conn.prepare(&format!(
            "SELECT DISTINCT id FROM spell_grants WHERE id IN ({holes})"
        ))?;
        let args: Vec<db::Val> = ids.iter().map(|i| db::Val::from(*i as i64)).collect();
        let rows = q
            .query_map(&args, |r| r.get::<_, i64>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().map(|i| i as u32).collect())
    }
    /// What the grant log came to, including the parts that disagree with
    /// what the site believes.
    ///
    /// Three of the four numbers are there to be printed when they are not
    /// zero. `unmatched` means a name the client granted that this database
    /// cannot find, so either the spell file is not loaded or the two
    /// disagree. The other two test [`GRANT_CEILING`], which is a player's
    /// account of the mechanic rather than anything the logs establish, and
    /// is therefore worth being able to catch out:
    ///
    /// * `above_ceiling` — a grant recorded at a level past it. One of these
    ///   falsifies the rule outright.
    /// * `beyond_reach` — a grant with no level of its own, matched to a
    ///   spell no class can cast until past the ceiling. Either the rule is
    ///   wrong or the name matched the wrong spell, and both are worth
    ///   looking at.
    pub fn grant_census(&self) -> Result<GrantCensus> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT g.id),
                        COALESCE(CAST(SUM(CASE WHEN g.id IS NULL THEN 1 ELSE 0 END) AS BIGINT), 0),
                        COUNT(*),
                        COALESCE(CAST(SUM(CASE WHEN g.level > {ceiling} THEN 1 ELSE 0 END) AS BIGINT), 0),
                        COALESCE(CAST(SUM(CASE WHEN
                            g.level = 0 AND g.id IS NOT NULL AND NOT EXISTS (
                                SELECT 1 FROM spell_classes c
                                 WHERE c.id = g.id AND c.level BETWEEN 1 AND {ceiling})
                        THEN 1 ELSE 0 END) AS BIGINT), 0)
                   FROM spell_grants g",
                ceiling = GRANT_CEILING
            ),
            &[],
            |r| {
                Ok(GrantCensus {
                    spells: r.get(0)?,
                    unmatched: r.get(1)?,
                    rows: r.get(2)?,
                    above_ceiling: r.get(3)?,
                    beyond_reach: r.get(4)?,
                })
            },
        )?)
    }
    /// Tag every spell the wiki lists as belonging to the base game.
    ///
    /// # What this writes, and what it costs
    ///
    /// `expansion` is the client's own column, read straight out of
    /// `spells_us.txt`. This **overwrites** it: a spell the wiki lists and the
    /// client files under Ruins of Kunark comes out saying EverQuest. On the
    /// data as it stands that is 525 spells changed, 66 filled in where the
    /// client said nothing, and 908 already agreeing.
    ///
    /// That is a deliberate choice and not a cheap one, so it is worth being
    /// plain about: after this runs, the expansion shown on a spell page is
    /// not always what the client says. It is what the wiki's spell list
    /// implies — that everything a Legends character can get is base-game
    /// content, because this server runs Classic plus its own additions and
    /// has no expansions to file anything under. The site's expansion filter
    /// then reads the way the game does, which is the point.
    ///
    /// Rerun it after every `--spells` load. Loading the spell file replaces
    /// the table wholesale and takes these tags with it; the count this
    /// returns is how you tell it has been run.
    ///
    /// # Matching
    ///
    /// Exactly, then loosely, and never ambiguously — the same order
    /// [`Store::resolve_spell`] uses and for the same reason. A name is
    /// matched against *castable* spells alone: `Abolish Disease` is both a
    /// Cleric spell and a copy nobody can cast, and the wiki page is about the
    /// first. Tagging the second would file something the wiki never listed.
    pub fn tag_wiki_spells(&mut self, file: &WikiSpellFile) -> Result<WikiTagged> {
        Self::check_wiki_file(file)?;
        let tx = self.conn.transaction()?;
        let out = Self::write_wiki_tags(&tx, file)?;
        tx.commit()?;
        Ok(out)
    }

    fn check_wiki_file(file: &WikiSpellFile) -> Result<()> {
        check_file_game(&file.game, "the wiki spell list")?;
        anyhow::ensure!(
            !file.names.is_empty(),
            "the wiki spell list holds no names; refusing to retag nothing"
        );
        Ok(())
    }

    /// Inside the caller's transaction, so the index reads the spells that
    /// transaction has just written.
    fn write_wiki_tags(tx: &db::Tx<'_>, file: &WikiSpellFile) -> Result<WikiTagged> {
        let index = SpellIndex::build(tx)?;

        let mut out = WikiTagged {
            names: file.names.len(),
            ..Default::default()
        };
        let mut want: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
        for raw in &file.names {
            match index.resolve(raw) {
                Resolved::Exact(ids) => {
                    out.matched += 1;
                    want.extend(ids);
                }
                Resolved::Loose(ids) => {
                    out.matched += 1;
                    out.loosely += 1;
                    want.extend(ids);
                }
                Resolved::Ambiguous => out.ambiguous += 1,
                Resolved::Unknown => {}
            }
        }

        {
            let mut upd = tx.prepare(
                "UPDATE spells SET expansion = $1, expansion_order = $2
                  WHERE id = $3 AND expansion <> $1",
            )?;
            let mut was = tx.prepare("SELECT expansion FROM spells WHERE id = $1")?;
            for id in &want {
                let before: String = was.query_row(&params![id], |r| r.get(0))?;
                if upd.execute(&params![BASE_EXPANSION, BASE_EXPANSION_ORDER, id])? > 0 {
                    out.retagged += 1;
                    if !before.trim().is_empty() {
                        out.overwritten += 1;
                    }
                }
            }
        }
        Ok(out)
    }
    /// How the castable spells fall either side of a level cap.
    ///
    /// Counted over castable spells alone, which is what the list shows by
    /// default. The forty thousand rows no class can cast are a separate
    /// question with its own toggle, and folding them in here would make the
    /// hidden count read as though the era filter were responsible for them.
    pub fn spell_era_census(&self, cap: i64, live: &[&str]) -> Result<SpellEra> {
        // Restricted the same way the list is, or the front page card counts
        // spells the page behind it will not show.
        let mut args: Vec<db::Val> = params![cap].into();
        let mut n = 1;
        let mut holes = Vec::new();
        for x in live {
            n += 1;
            holes.push(format!("${n}"));
            args.push(db::Val::from(&x.to_string()));
        }
        let only = if live.is_empty() {
            String::new()
        } else {
            format!(" AND expansion IN ({})", holes.join(","))
        };
        let (in_era, above, unlevelled) = self.conn.query_row(
            &format!(
                "SELECT
                   CAST(SUM(CASE WHEN min_level BETWEEN 1 AND $1 THEN 1 ELSE 0 END) AS BIGINT),
                   CAST(SUM(CASE WHEN min_level > $1 AND min_level < {} THEN 1 ELSE 0 END) AS BIGINT),
                   CAST(SUM(CASE WHEN min_level < 1 OR min_level >= {} THEN 1 ELSE 0 END) AS BIGINT)
                 FROM spells WHERE class_count > 0 AND obtainable = 1{only}",
                not_a_level!(),
                not_a_level!(),
            ),
            &args,
            |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                ))
            },
        )?;
        Ok(SpellEra {
            cap,
            in_era,
            above,
            unlevelled,
        })
    }
    /// The ids of every spell in this game with exactly this name.
    ///
    /// Case and surrounding space are forgiven, because those are typing, not
    /// naming. Nothing else is: a guide that says "Boil Blood" and gets back
    /// something merely similar has published a wrong number as a fact, which
    /// is worse for the reader than getting nothing back.
    ///
    /// Several ids is the normal answer, not the exception — every rank of a
    /// spell carries the base name, and both games number their own copies.
    /// Ordered lowest level first so a caller taking the head of the list
    /// gets the earliest version rather than an arbitrary one.
    pub fn spell_ids_named(&self, name: &str, limit: i64) -> Result<Vec<u32>> {
        let key = name.trim().to_lowercase();
        if key.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT id FROM spells
             WHERE name_key = $1
             ORDER BY CASE WHEN min_level = 0 OR min_level >= 250 THEN 1 ELSE 0 END,
                      min_level, id
             LIMIT $2",
        )?;
        let ids = stmt
            .query_map(&params![key, limit], |r| r.get::<_, i64>(0))?
            .collect::<db::Result<Vec<i64>>>()?;
        Ok(ids.into_iter().map(|i| i as u32).collect())
    }
    pub fn spell(&self, id: u32) -> Result<Option<SpellPage>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, name, mana, range_, aoe_range, cast_ms, recovery_ms,
                        recast_ms, duration_formula, duration_ticks, resist,
                        target, skill, icon, gem_icon, description, effects,
                        reagents, messages, line, expansion, upgrade_of,
                        recourse, hate, hit_number, max_targets,
                        endurance, discipline, bonus_hate, aoe_duration,
                        obtainable
                 FROM spells WHERE id = $1",
                &params![id as i64],
                |r| {
                    Ok(SpellPage {
                        id: r.get::<_, i64>(0)? as u32,
                        name: r.get(1)?,
                        line: r.get(19)?,
                        upgrade_of: r.get(21)?,
                        refs: Vec::new(),
                        recourse: r.get(22)?,
                        hate: r.get(23)?,
                        hit_number: r.get(24)?,
                        max_targets: r.get(25)?,
                        endurance: r.get(26)?,
                        discipline: r.get(27)?,
                        bonus_hate: r.get(28)?,
                        aoe_duration: r.get(29)?,
                        obtainable: r.get::<_, i64>(30)? != 0,
                        expansion: r.get(20)?,
                        line_members: Vec::new(),
                        on_items: Vec::new(),
                        on_items_total: 0,
                        mana: r.get(2)?,
                        range: r.get(3)?,
                        aoe_range: r.get(4)?,
                        cast_ms: r.get(5)?,
                        recovery_ms: r.get(6)?,
                        recast_ms: r.get(7)?,
                        duration_formula: r.get(8)?,
                        duration_ticks: r.get(9)?,
                        resist: r.get(10)?,
                        target: r.get(11)?,
                        skill: r.get(12)?,
                        icon: r.get::<_, i64>(13)? as u32,
                        gem_icon: r.get::<_, i64>(14)? as u32,
                        description: r.get(15)?,
                        effects: serde_json::from_str(&r.get::<_, String>(16)?).unwrap_or_default(),
                        reagents: serde_json::from_str(&r.get::<_, String>(17)?)
                            .unwrap_or_default(),
                        messages: serde_json::from_str(&r.get::<_, String>(18)?)
                            .unwrap_or_default(),
                        classes: Vec::new(),
                        items: SpellItems::default(),
                        reagent_names: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut page) = row else { return Ok(None) };

        let mut stmt = self.conn.prepare(
            "SELECT class, level FROM spell_classes
             WHERE id = $1 ORDER BY level, class",
        )?;
        page.classes = stmt
            .query_map(&params![id as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        page.items = self.spell_items(&page.name)?;

        // A reagent is an item id, and eqldb learns item ids from inventory
        // dumps. Where the two meet, the page can name the component and link
        // to it; where they do not, the number is shown as the number it is.
        for r in &page.reagents {
            let name: Option<String> = self
                .conn
                .query_row(
                    "SELECT MIN(item) FROM item_ids WHERE item_id = $1",
                    &params![r.item_id as i64],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            page.reagent_names.push(name);
        }

        // The rest of the ranks, in rank order, which is id order: Knee
        // Strike I is 16096 and XVII is 73800. Not by level and not by name.
        // Every rank of Knee Strike reads level 254, so a level sort left
        // them in name order, and roman numerals sort as text — I, II, III,
        // IV, IX, V. The client numbers the ranks; this follows it.
        //
        // A level at or past the sentinel is reported as none, because 254
        // is what the column holds for "no class learns this" and printing
        // it as a level says the spell needs a character 124 levels past the
        // cap.
        //
        // Grouped on the rank group and not on `line`. `line` reads like the
        // right column and is not: 398 of its values are small numbers that
        // group nothing, so Knee Strike II listed 2,083 spells as its
        // progression, Rampage and Shield of Songs among them.
        if page.upgrade_of != 0 {
            let mut stmt = self.conn.prepare(concat!(
                "SELECT id, name,
                            CASE WHEN min_level >= ",
                not_a_level!(),
                " THEN 0 ELSE min_level END
                     FROM spells
                     WHERE upgrade_of = $1
                     ORDER BY id"
            ))?;
            page.line_members = stmt
                .query_map(&params![page.upgrade_of], |r| {
                    Ok((
                        r.get::<_, i64>(0)? as u32,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<db::Result<Vec<_>>>()?;
        }

        // How many to name before the list is a wall. Use Ability is on 40
        // items eqldb has met and thousands in the catalogue; a reader wants
        // to see that it is common and click one, not scroll past hundreds.
        // The spells its effect slots trigger ride along, so the effects
        // table can name them with the same one query.
        let mut extra = vec![page.recourse];
        extra.extend(page.effects.iter().filter_map(|e| e.spell()).map(i64::from));
        page.refs = self.spell_refs(
            &[(page.description.as_str(), page.effects.as_slice())],
            &extra,
        )?;

        const MOST_ITEMS: usize = 40;
        let (on_items, on_items_total) = self.items_with_effect(id, MOST_ITEMS)?;
        page.on_items = on_items;
        page.on_items_total = on_items_total;

        Ok(Some(page))
    }
    /// The spell id a name refers to, if exactly one spell answers to it.
    ///
    /// Matching is exact first. Only when nothing matches exactly does the
    /// punctuation-insensitive key get a turn, and then only if it covers a
    /// single spell name — item names and spell names are transcribed by
    /// different hands and drift on apostrophes, but collapsing punctuation
    /// also merges Frost Bolt with Frostbolt, and a link to the wrong spell
    /// is worse than no link.
    ///
    /// A name shared by several spells returns the lowest id, which is the
    /// original of a line rather than one of its later ranks.
    pub fn spell_by_name(&self, name: &str) -> Result<Option<u32>> {
        Ok(self.resolve_spell(name)?.map(|(id, _)| id))
    }
    /// The spell a name refers to, and the upgrade rank the name carried.
    ///
    /// EverQuest Legends upgrades spells the way it upgrades gear, writing the
    /// rank into the name — and, as with an item's `+4`, the rank is not in
    /// the game's files. `Chords of Dissonance IV` therefore matches nothing
    /// exactly, and stripping the numeral is what lets it reach the spell it
    /// is a copy of.
    ///
    /// Stripping happens last, after both the exact and the
    /// punctuation-insensitive lookups have failed, so a spell whose real name
    /// ends in something numeral-shaped is found as itself first.
    /// The spell a scroll teaches, when the name alone cannot say.
    ///
    /// 17 of the 99 scroll readings name a spell that matches more than one
    /// row: `Flash of Light` matches four, `Dazzle` three. The window's
    /// `Level Needed` line settles it — `ENC(32)` picks the Anarchy that
    /// enchanters learn at 32 and rules out the other.
    ///
    /// Every pair the line gives has to match, not just one. A line naming
    /// four classes describes one row exactly, and accepting a single hit
    /// would let a row that shares one class through.
    ///
    /// Returns `None` where the line is absent, unparseable, or matches no
    /// row or several — all of which mean the same thing here, which is that
    /// this cannot say which spell it is and something else had better.
    pub(super) fn spell_by_level_line(&self, name: &str, line: &str) -> Result<Option<u32>> {
        use eqlparser_core::class::Class;
        let mut want: Vec<(String, i64)> = Vec::new();
        for part in line.split_whitespace() {
            let Some((abbrev, rest)) = part.split_once('(') else {
                continue;
            };
            let Some(level) = rest.trim_end_matches(')').parse::<i64>().ok() else {
                continue;
            };
            let Some(class) = Class::ALL
                .iter()
                .find(|c| c.abbrev().eq_ignore_ascii_case(abbrev))
            else {
                continue;
            };
            want.push((class.name().to_string(), level));
        }
        if want.is_empty() {
            return Ok(None);
        }
        let mut hits: Vec<u32> = Vec::new();
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM spells WHERE name_key = $1 OR loose_key = $2")?;
        let ids = stmt
            .query_map(&params![key(name), crate::spells::loose_key(name)], |r| {
                r.get::<_, i64>(0)
            })?
            .collect::<db::Result<Vec<_>>>()?;
        for id in ids {
            let mut ok = true;
            for (class, level) in &want {
                let found: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT level FROM spell_classes WHERE id = $1 AND class = $2",
                        &params![id, class],
                        |r| r.get(0),
                    )
                    .optional()?;
                if found != Some(*level) {
                    ok = false;
                    break;
                }
            }
            if ok {
                hits.push(id.max(0) as u32);
            }
        }
        Ok((hits.len() == 1).then(|| hits[0]))
    }
    pub fn resolve_spell(&self, name: &str) -> Result<Option<(u32, Option<u8>)>> {
        if let Some(id) = self.spell_exactly(name)? {
            return Ok(Some((id, None)));
        }
        let (base, rank) = crate::spells::split_rank(name);
        if rank.is_some() {
            if let Some(id) = self.spell_exactly(base)? {
                return Ok(Some((id, rank)));
            }
        }
        Ok(None)
    }
    pub(super) fn spell_exactly(&self, name: &str) -> Result<Option<u32>> {
        let exact: Option<i64> = self
            .conn
            .query_row(
                "SELECT MIN(id) FROM spells WHERE name_key = $1",
                &params![key(name)],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if let Some(id) = exact {
            return Ok(Some(id.max(0) as u32));
        }
        let loose: Option<i64> = self
            .conn
            .query_row(
                "SELECT MIN(id) FROM spells WHERE loose_key = $1
                 HAVING COUNT(DISTINCT name_key) = 1",
                &params![crate::spells::loose_key(name)],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(loose.map(|id| id.max(0) as u32))
    }
    /// How many spells are on file for a game, for the front page census.
    pub fn spell_count(&self) -> Result<u64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM spells", &[], |r| r.get::<_, i64>(0))?
            as u64)
    }
    /// The spells a batch of descriptions refer to with `*<id>`.
    ///
    /// One query for a whole page rather than one per row: references are
    /// rare — thirteen in four thousand spells — but a search page renders a
    /// hundred descriptions and should not do a hundred lookups to find that
    /// out. Reads the ids straight out of the text, since that is where the
    /// client puts them.
    pub fn spell_refs(
        &self,
        rows: &[(&str, &[crate::spells::Effect])],
        // Ids the text points at without writing them down anywhere the
        // scanner can see. `*%R` is the recourse, which lives in its own
        // column rather than in an effect slot.
        extra: &[i64],
    ) -> Result<Vec<crate::spells::SpellRef>> {
        // The id is usually not written out: `*$3` points at the effect slot
        // holding it, which is where a trigger keeps it. Both forms are read
        // here so the lookup asks for the same spells the renderer will want.
        let mut want: Vec<u32> = Vec::new();
        for (d, effects) in rows {
            let mut rest = *d;
            while let Some(at) = rest.find('*') {
                rest = &rest[at + 1..];
                let mut it = rest.chars();
                let id = match it.next() {
                    Some(c) if c.is_ascii_digit() => rest
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse::<u32>()
                        .ok(),
                    Some(w @ ('#' | '$' | '@')) => {
                        let n: i64 = it
                            .take_while(|c| c.is_ascii_digit())
                            .collect::<String>()
                            .parse()
                            .unwrap_or(-1);
                        effects.iter().find(|e| e.slot == n).map(|e| match w {
                            '#' => e.base,
                            '@' => {
                                if e.max == 0 {
                                    e.base
                                } else {
                                    e.max
                                }
                            }
                            _ => e.base2,
                        }
                            as u32)
                    }
                    _ => None,
                };
                if let Some(id) = id {
                    if id > 0 && !want.contains(&id) {
                        want.push(id);
                    }
                }
            }
        }
        for id in extra {
            if let Ok(id) = u32::try_from(*id) {
                if id > 0 && !want.contains(&id) {
                    want.push(id);
                }
            }
        }
        if want.is_empty() {
            return Ok(Vec::new());
        }
        let holes = holes(1, want.len());
        let sql = format!(
            "SELECT id, name, effects, duration_formula, duration_ticks
             FROM spells WHERE id IN ({holes})"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut args: Vec<db::Val> = Vec::new();
        for id in &want {
            args.push(db::Val::from(*id as i64));
        }
        let refs = stmt
            .query_map(&args, |r| {
                Ok(crate::spells::SpellRef {
                    id: r.get::<_, i64>(0)? as u32,
                    name: r.get(1)?,
                    effects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    duration_formula: r.get(3)?,
                    duration_ticks: r.get(4)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(refs)
    }
    /// What every patch did to one spell, newest first.
    ///
    /// The point of writing patches down: a spell page can say what it used to
    /// be, which no snapshot on disk is required to answer.
    pub fn spell_history(&self, id: i64) -> Result<Vec<SpellChange>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.date, p.label, s.kind, s.field, s.said
             FROM patch_spells s JOIN patches p ON p.label = s.label
             WHERE s.spell_id = $1
             ORDER BY p.date DESC, s.field",
        )?;
        let v = stmt
            .query_map(&params![id], |r| {
                let kind: String = r.get(2)?;
                let field: String = r.get(3)?;
                let said: String = r.get(4)?;
                Ok(SpellChange {
                    date: r.get(0)?,
                    label: r.get(1)?,
                    field: if kind == "changed" {
                        field
                    } else {
                        kind.clone()
                    },
                    said: if kind == "changed" {
                        said
                    } else if kind == "added" {
                        "added to the game".into()
                    } else {
                        "removed from the game".into()
                    },
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}
