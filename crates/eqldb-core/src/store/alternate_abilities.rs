//! Alternate abilities: the list, a page, and filling prices from what logs saw.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// The AA browser's list, optionally narrowed.
    ///
    /// Abilities the parses saw but the catalogue does not list are included
    /// too, with nothing but a name and what was observed. Dropping them would
    /// quietly assert the catalogue is complete, and it demonstrably is not.
    pub fn aa_list(
        &self,
        category: &str,
        q: &str,
        class: &str,
        expansion: &str,
    ) -> Result<Vec<AaSummary>> {
        let like = format!("%{}%", aa_key(q));
        let cat = category.trim();
        // The class column is '|'-joined, so a class is matched as a whole
        // element rather than as a substring: "Ranger" must not find
        // "Ranger|Rogue" by luck and must not be found inside another name.
        let class = class.trim();
        let expansion = expansion.trim();
        let mut stmt = self.conn.prepare(
            "SELECT name, name_key, category, expansion, class, ranks, costs, description,
                    (SELECT COUNT(*) FROM aa_observed o
                      WHERE o.name_key = a.name_key) AS seen
             FROM aa a
             WHERE ($1 = '' OR a.category = $1) AND a.name_key LIKE $2
               AND ($3 = '' OR length('|' || a.class || '|')
                          <> length(replace('|' || a.class || '|',
                                            '|' || $3 || '|', '')))
               AND ($4 = '' OR a.expansion = $4)
             UNION ALL
             SELECT MIN(o.ability), o.name_key, '', '', '', 0, '[]', '', COUNT(*)
             FROM aa_observed o
             WHERE $1 IN ('', 'Uncatalogued') AND o.name_key LIKE $2
               AND $3 = '' AND $4 = ''
               AND o.name_key NOT IN (SELECT name_key FROM aa)
             GROUP BY o.name_key
             -- By position, because this ORDER BY belongs to the UNION and
             -- not to either arm: `o` is out of scope here. SQLite accepted
             -- the qualified name anyway; PostgreSQL refuses it, saying there
             -- is no FROM-clause entry for o, and is right. Column 2 is
             -- `name_key`, which is unique across both arms -- the second
             -- excludes every name the first carries.
             ORDER BY 3, 5, 1, 2",
        )?;
        let v = stmt
            .query_map(&params![cat, like, class, expansion], |r| {
                let costs: Vec<Option<u32>> =
                    serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
                Ok(AaSummary {
                    name: r.get(0)?,
                    key: r.get(1)?,
                    category: r.get(2)?,
                    expansion: r.get(3)?,
                    classes: split_zones(&r.get::<_, String>(4)?),
                    ranks: r.get(5)?,
                    costs,
                    description: r.get(7)?,
                    observed_rows: r.get::<_, i64>(8)? as u64,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn aa_classes(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT class, COUNT(DISTINCT name_key) FROM aa
             WHERE class <> '' GROUP BY class",
        )?;
        let mut counts: std::collections::BTreeMap<String, i64> = Default::default();
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (joined, n) = row?;
            for c in split_zones(&joined) {
                *counts.entry(c).or_insert(0) += n;
            }
        }
        Ok(counts.into_iter().collect())
    }

    pub fn aa_expansions(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT expansion, COUNT(DISTINCT name_key) FROM aa
             WHERE expansion <> '' GROUP BY expansion ORDER BY 2 DESC, 1, expansion",
        )?;
        let v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// The AA window's tabs, in the order the window puts them.
    ///
    /// Alphabetical is the wrong order for something a reader already knows
    /// by sight: the client shows General, Archetype, Class, Special, Focus,
    /// Merc, left to right, and a page that reorders them makes somebody hunt
    /// for a tab they could have pointed at. Anything not on this list — the
    /// wiki catalogue's own names, or a tab added by a later expansion —
    /// follows, alphabetically, rather than being dropped.
    pub fn aa_categories(&self) -> Result<Vec<(String, i64)>> {
        const WINDOW_ORDER: [&str; 6] =
            ["General", "Archetype", "Class", "Special", "Focus", "Merc"];
        let rank = |name: &str| {
            WINDOW_ORDER
                .iter()
                .position(|w| w.eq_ignore_ascii_case(name))
                .unwrap_or(WINDOW_ORDER.len())
        };
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(DISTINCT name_key) FROM aa
             WHERE category <> '' GROUP BY category ORDER BY 1, category",
        )?;
        let mut v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<(String, i64)>>>()?;

        v.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.cmp(&b.0)));

        let orphans: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM (SELECT DISTINCT name_key FROM aa_observed o
              WHERE o.name_key NOT IN
                (SELECT name_key FROM aa))",
            &[],
            |r| r.get(0),
        )?;
        if orphans > 0 {
            v.push(("Uncatalogued".to_string(), orphans));
        }
        Ok(v)
    }

    /// One ability, with the catalogue and the observations reconciled.
    pub fn aa(&self, name: &str) -> Result<Option<AaPage>> {
        let k = aa_key(name);

        type Catalogue = (
            String,
            String,
            String,
            u32,
            Vec<Option<u32>>,
            String,
            String,
            Option<u32>,
            Vec<String>,
            String,
        );
        let catalogue: Option<Catalogue> = self
            .conn
            .query_row(
                "SELECT name, category, class, ranks, costs, description, requirements,
                        ability_id, rank_descriptions, expansion
                 FROM aa WHERE name_key = $1",
                &params![k],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
                        r.get(5)?,
                        r.get(6)?,
                        r.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
                        serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
                        r.get(9)?,
                    ))
                },
            )
            .optional()?;

        let mut stmt = self.conn.prepare(
            "SELECT MIN(ability), rank, invested, CAST(SUM(observations) AS BIGINT)
             FROM aa_observed WHERE name_key = $1
             GROUP BY rank, invested ORDER BY rank, invested",
        )?;
        let observed = stmt
            .query_map(&params![k], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, i64>(3)? as u32,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        if catalogue.is_none() && observed.is_empty() {
            return Ok(None);
        }

        let triples: Vec<(u32, u32, u32)> =
            observed.iter().map(|(_, r, i, c)| (*r, *i, *c)).collect();

        let (
            name,
            category,
            class,
            ranks,
            costs,
            description,
            requirements,
            ability_id,
            rank_descriptions,
            expansion,
        ) = catalogue.unwrap_or_else(|| {
            // Known only from play. Its rank count is however far anybody
            // has been seen to take it, which is a floor, not the cap.
            let top = triples.iter().map(|(r, _, _)| *r).max().unwrap_or(0);
            (
                observed
                    .first()
                    .map(|(n, _, _, _)| n.clone())
                    .unwrap_or_else(|| name.to_string()),
                String::new(),
                String::new(),
                top,
                Vec::new(),
                String::new(),
                String::new(),
                None,
                Vec::new(),
                String::new(),
            )
        });

        let in_catalogue = !category.is_empty() || !costs.is_empty();
        let rows = crate::aa::reconcile(&costs, ranks, &triples);

        Ok(Some(AaPage {
            name,
            category,
            expansion,
            classes: split_zones(&class),
            ranks,
            description,
            requirements,
            rows,
            in_catalogue,
            ability_id,
            rank_descriptions,
        }))
    }
}

impl Store {
    /// Fill unpriced ranks from what the parses actually saw.
    ///
    /// The wiki writes `?` for a rank nobody has bought, because nobody who
    /// has not bought it can know what it cost. `tools/import-aa.py` keeps
    /// those as null rather than zero for exactly this step -- and until now
    /// nothing performed it.
    ///
    /// # Only rank one, and why
    ///
    /// `aa_observed.invested` is not the price of a rank. It is the total the
    /// parser *saw* spent on the ability, and the parser's own type carries an
    /// `unlogged_ranks` field for the ranks bought before the log began, which
    /// the history does not persist. So a figure at rank 4 is a floor on the
    /// cumulative cost, and differencing two of them assumes no gap between —
    /// which is the one thing that cannot be checked.
    ///
    /// Rank one has no such gap. Nothing precedes it, so nothing can be
    /// missing from it, and the total observed spend on an ability whose
    /// highest observed rank is one *is* the price of that rank. That is the
    /// whole of what the observations entail, and it is what this fills.
    ///
    /// A stated cost is never overwritten. Where the two disagree the wiki is
    /// kept and the disagreement is counted, because a rank price the wiki got
    /// wrong and a purchase this site misread look identical from here.
    pub(crate) fn fold_aa_observations(tx: &db::Tx, who: &str) -> Result<AaFold> {
        let mut out = AaFold::default();
        let mut rows: Vec<(String, i64, Vec<Option<u32>>)> = Vec::new();
        {
            let mut q = tx.prepare(
                "SELECT a.name_key, o.invested, a.costs
                   FROM aa a JOIN aa_observed o
                     ON o.contributor = a.contributor AND o.name_key = a.name_key
                  WHERE a.contributor = $1 AND o.rank = 1",
            )?;
            for r in q.query_map(&params![who], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (key, invested, costs) = r?;
                rows.push((
                    key,
                    invested,
                    serde_json::from_str(&costs).unwrap_or_default(),
                ));
            }
        }

        let mut upd =
            tx.prepare("UPDATE aa SET costs = $1 WHERE contributor = $2 AND name_key = $3")?;
        for (key, invested, mut costs) in rows {
            if costs.is_empty() {
                continue;
            }
            match costs[0] {
                Some(stated) if i64::from(stated) != invested => {
                    out.disagreed += 1;
                    continue;
                }
                Some(_) => {
                    out.confirmed += 1;
                    continue;
                }
                None => {
                    costs[0] = Some(invested.max(0) as u32);
                    upd.execute(&params![serde_json::to_string(&costs)?, who, key])?;
                    out.filled += 1;
                }
            }
        }
        Ok(out)
    }
}
