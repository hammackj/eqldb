//! Recipes, tradeskills, and the combines a log saw.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Recipes matching an arbitrary predicate over `recipes r`, deduplicated
    /// across contributors by recipe id.
    ///
    /// # Why a recipe with no inputs can be hidden
    ///
    /// A log records *combines*, not recipes: it says somebody made a thing
    /// with a skill and says nothing about what went in. That is a real
    /// observation and it is how a product reaches the tradeskill list before
    /// anybody photographs the recipe, so it is kept --- and given an id of
    /// its own, because it is not the same statement as a recipe that names
    /// three components.
    ///
    /// Two ids, two cards. `/tradeskill/alchemy` showed **Kilva's Skin of
    /// Flame** twice: once with trivial 136, a Medicine Bag and clover,
    /// clubmoss and jatamasi, and once as a card with a name and nothing
    /// else. The second one is not a second recipe and it is not a shorter
    /// version of the first --- it is the *absence* of the first, drawn.
    ///
    /// So an id with no components is dropped where the same product and
    /// skill has one that does. Where it is all there is, it still shows,
    /// because "this is made by Alchemy and nobody has written down how" is
    /// worth a line.
    ///
    /// Decided per id and not per row. `has_components` can differ between
    /// two contributors' rows carrying the same id, and filtering the bare
    /// row away would lose that contributor from `COUNT(DISTINCT
    /// r.contributor)` --- the count under the "2 contributors" tag.
    pub(crate) fn recipes_where(&self, pred: &str, arg: &str) -> Result<Vec<RecipeView>> {
        let sql = format!(
            "SELECT r.id, MIN(r.product), MIN(r.skill), MIN(r.yields), MIN(r.trivial),
                    MIN(r.containers), MIN(r.notes), MAX(r.has_components),
                    COUNT(DISTINCT r.contributor)
             FROM recipes r
             WHERE {pred}{gate}
               AND {drawn}
             GROUP BY r.id
             ORDER BY MIN(r.skill), MIN(r.trivial), MIN(r.product), r.id",
            gate = self.recipe_gate().on("r"),
            drawn = crate::store::keys::recipe_is_drawn("r")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut out = stmt
            .query_map(&params![arg], |r| {
                Ok(RecipeView {
                    id: r.get(0)?,
                    product: r.get(1)?,
                    skill: r.get(2)?,
                    yields: r.get(3)?,
                    trivial: r.get(4)?,
                    containers: split_zones(&r.get::<_, String>(5)?),
                    notes: r
                        .get::<_, String>(6)?
                        .lines()
                        .filter(|l| !l.is_empty())
                        .map(str::to_string)
                        .collect(),
                    has_components: r.get::<_, i64>(7)? != 0,
                    contributors: r.get::<_, i64>(8)? as u64,
                    components: Vec::new(),
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Every recipe's components in one statement, not one per recipe
        // (EQLDB-324): /api/recipes loads the whole released catalogue, and a
        // query each held a pooled connection for as many round trips as
        // there were recipes. The ids are hex digests, so a comma is a safe
        // separator; one text parameter keeps the statement's shape the same
        // whatever the count, for the cache.
        let ids: Vec<&str> = out.iter().map(|rv| rv.id.as_str()).collect();
        let mut by_id = self.components_for(&ids)?;
        for rv in &mut out {
            rv.components = by_id.remove(&rv.id).unwrap_or_default();
        }
        Ok(out)
    }

    /// `components_of` for many recipes at once, keyed by recipe id.
    fn components_for(
        &self,
        ids: &[&str],
    ) -> Result<std::collections::HashMap<String, Vec<Component>>> {
        let mut by_id: std::collections::HashMap<String, Vec<Component>> = Default::default();
        if ids.is_empty() {
            return Ok(by_id);
        }
        debug_assert!(ids.iter().all(|i| !i.contains(',')));
        let mut stmt = self.conn.prepare(
            "SELECT recipe_id, MIN(item), MAX(qty), MAX(vendor) FROM recipe_components
             WHERE recipe_id = ANY(string_to_array($1, ','))
             GROUP BY recipe_id, item_key ORDER BY recipe_id, MIN(item), item_key",
        )?;
        let rows = stmt
            .query_map(&params![ids.join(",")], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Component {
                        item: r.get(1)?,
                        qty: r.get::<_, i64>(2)? as u32,
                        vendor: r.get::<_, i64>(3)? != 0,
                    },
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        for (id, c) in rows {
            by_id.entry(id).or_default().push(c);
        }
        Ok(by_id)
    }

    pub fn recipe(&self, id: &str) -> Result<Option<RecipeView>> {
        Ok(self.recipes_where("r.id = $1", id)?.into_iter().next())
    }

    /// Every recipe the release gate lets through, across all tradeskills.
    ///
    /// For `/api/recipes`, which the parser reads to say which tradeskill a
    /// combine belongs to when the log has no skill-up to infer it from
    /// (EQLDB-258). Same gate and same dedup as a tradeskill page, so the
    /// API can never say more than the site does.
    ///
    /// `r.id <> ''` is a predicate that holds for every row --- an id is a
    /// digest and never empty --- written as one so the statement has the
    /// `$1` that [`Self::recipes_where`] binds.
    pub fn recipes(&self) -> Result<Vec<RecipeView>> {
        self.recipes_where("r.id <> $1", "")
    }

    /// The recipes of one tradeskill.
    ///
    /// Named for what it is. "Skill" here has always meant Smithing and
    /// Tailoring, never Kick and Parry, and the two collided the moment
    /// anybody wanted a page for the second kind.
    pub fn tradeskill(&self, skill: &str) -> Result<Vec<RecipeView>> {
        self.recipes_where("r.skill_key = $1", &key(skill))
    }
}

impl Store {
    pub fn tradeskills(&self) -> Result<Vec<(String, i64)>> {
        // Skills are drawn from both books and combines: a skill nobody has
        // written a recipe for is still a skill somebody has practised.
        //
        // Rows on the page, which is neither a sum of the two sources nor a
        // count of distinct products.
        //
        // Summing them counted Kilva's Skin of Flame twice for Alchemy, once
        // from the book and once from the combines that made it, so the list
        // said 4 where the page shows 3. Counting distinct products then said
        // 5 for Blacksmithing where the page shows 7, because Small Brick of
        // High Quality Ore has three recipes and they are three rows.
        //
        // So: every stated recipe, plus every observed product no stated
        // recipe covers. That is what the page draws, for the reason its own
        // comment gives.
        // The same statement the front page's tile adds up. It was written
        // out here and again in `keys.rs`, and the two disagreed: the tile
        // said 46 where this list totalled 34, because that copy counted rows
        // rather than recipes and counted nine products the log never
        // attributed to any skill -- which have no page here to sit on.
        //
        // See `TRADESKILL_ROWS` for why the identity is `id` and neither the
        // row nor the product.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT skill, n FROM ({}) ORDER BY 1",
            crate::store::keys::tradeskill_rows(&self.recipe_gate())
        ))?;
        let v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}

impl Store {
    /// Every zone with a page, from whichever evidence knows about it.
    ///
    /// Creature profiles are the richer source but the newer one. A zone that
    /// only ever appeared on a loot line still gets a row, with the creature
    /// and kill columns honestly at zero rather than the zone being missing.
    /// Recipes reconstructed from combines, matching a predicate.
    pub(crate) fn observed_where(&self, pred: &str, arg: &str) -> Result<Vec<ObservedView>> {
        let sql = format!(
            "SELECT MIN(o.product), o.product_key, MIN(o.skill), o.skill_key, MIN(o.basis),
                    CAST(SUM(o.combines) AS BIGINT), CAST(SUM(o.costed) AS BIGINT),
                    CAST(SUM(o.successes) AS BIGINT), CAST(SUM(o.failures) AS BIGINT),
                    MIN(o.unpriced), COUNT(DISTINCT o.contributor),
                    CAST(SUM(o.skill_ups) AS BIGINT),
                    -- The trivial from a stated recipe for the same product,
                    -- which no combine could supply.
                    --
                    -- Only where there is exactly one such recipe. Small Brick
                    -- of High Quality Ore has three and they go trivial at 29,
                    -- 21 and 21; a log records that a combine happened and not
                    -- which of the three was being run, so no single number
                    -- belongs on the aggregate row. With alternates the stated
                    -- recipes are rows of their own instead.
                    (SELECT CASE WHEN COUNT(*) = 1 THEN MIN(b.trivial) END
                       FROM recipes b
                      WHERE b.product_key = o.product_key
                        AND b.skill_key = o.skill_key)
             FROM observed_recipes o
             WHERE {pred}{gate}
             GROUP BY o.product_key, o.skill_key
             ORDER BY SUM(o.combines) DESC, MIN(o.product), o.product_key, o.skill_key",
            gate = self.recipe_gate().on("o")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut out = stmt
            .query_map(&params![arg], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(3)?,
                    ObservedView {
                        product: r.get(0)?,
                        skill: r.get(2)?,
                        skill_ups: r.get::<_, i64>(11)?.max(0) as u64,
                        basis: r.get(4)?,
                        combines: r.get::<_, i64>(5)? as u64,
                        costed: r.get::<_, i64>(6)? as u64,
                        successes: r.get::<_, i64>(7)? as u64,
                        failures: r.get::<_, i64>(8)? as u64,
                        unpriced: split_zones(&r.get::<_, String>(9)?),
                        contributors: r.get::<_, i64>(10)? as u64,
                        trivial: r.get::<_, Option<i64>>(12)?.map(|v| v.max(0) as u32),
                        components_stated: false,
                        components: Vec::new(),
                    },
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Two statements for the whole list, not two per product
        // (EQLDB-324). Keyed by product and skill, joined with control
        // characters no key contains.
        let pairs: Vec<String> = out
            .iter()
            .map(|(pk, sk, _)| format!("{pk}\u{1f}{sk}"))
            .collect();
        let joined = pairs.join("\u{1e}");
        type Comps = std::collections::HashMap<(String, String), Vec<ObservedComponentView>>;
        let mut stated: Comps = Default::default();
        let mut seen: Comps = Default::default();
        if !pairs.is_empty() {
            // A stated recipe first, where there is one. See
            // `components_stated`: the log's list is a floor and this is what
            // the combine actually takes.
            let mut said = self.conn.prepare(
                "SELECT b.product_key, b.skill_key, c.item, c.qty
                   FROM recipe_components c
                   JOIN recipes b ON b.id = c.recipe_id
                  WHERE (b.product_key || chr(31) || b.skill_key)
                        = ANY(string_to_array($1, chr(30)))
                    -- One recipe only, for the reason the trivial gives: two
                    -- alternates' components mashed into one list would state
                    -- a recipe nobody has.
                    AND (SELECT COUNT(*) FROM recipes x
                          WHERE x.product_key = b.product_key
                            AND x.skill_key = b.skill_key) = 1
                  ORDER BY b.product_key, b.skill_key, c.qty DESC, c.item",
            )?;
            for row in said.query_map(&params![joined.clone()], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    ObservedComponentView {
                        item: r.get(2)?,
                        per_combine: r.get::<_, i64>(3)? as f64,
                        seen_in: 0,
                    },
                ))
            })? {
                let (k, v) = row?;
                stated.entry(k).or_default().push(v);
            }
            let mut stmt = self.conn.prepare(
                "SELECT product_key, skill_key, MIN(item), AVG(per_combine), MAX(seen_in)
                   FROM observed_components
                  WHERE (product_key || chr(31) || skill_key)
                        = ANY(string_to_array($1, chr(30)))
                  GROUP BY product_key, skill_key, item_key
                  ORDER BY product_key, skill_key, AVG(per_combine) DESC, MIN(item), item_key",
            )?;
            for row in stmt.query_map(&params![joined], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    ObservedComponentView {
                        item: r.get(2)?,
                        per_combine: r.get(3)?,
                        // MAX, not SUM: two contributors who each watched this
                        // component go in are two counts of the same question,
                        // not two halves of one. The larger is the better
                        // evidence and neither is a share of the other.
                        seen_in: r.get::<_, i64>(4)?.max(0) as u64,
                    },
                ))
            })? {
                let (k, v) = row?;
                seen.entry(k).or_default().push(v);
            }
        }
        for (pk, sk, view) in &mut out {
            let k = (pk.clone(), sk.clone());
            if let Some(list) = stated.remove(&k) {
                view.components_stated = true;
                view.components = list;
            } else {
                view.components = seen.remove(&k).unwrap_or_default();
            }
        }
        Ok(out.into_iter().map(|(_, _, v)| v).collect())
    }

    /// Every released combine the logs have seen, across all tradeskills.
    ///
    /// The other half of `/api/recipes`: a product watched being made says
    /// which skill makes it even where nobody has written the recipe down,
    /// and that is the parser's whole question. `o.product_key <> ''` holds
    /// for every row, for the reason [`Self::recipes`] gives.
    pub fn observed_recipes(&self) -> Result<Vec<ObservedView>> {
        self.observed_where("o.product_key <> $1", "")
    }

    pub fn observed_making(&self, item: &str) -> Result<Vec<ObservedView>> {
        self.observed_where("o.base_key = $1", &base_key(item))
    }

    pub fn observed_using(&self, item: &str) -> Result<Vec<ObservedView>> {
        self.observed_where(
            "EXISTS (SELECT 1 FROM observed_components c
                      WHERE c.product_key = o.product_key
                        AND c.skill_key = o.skill_key AND c.base_key = $1)",
            &base_key(item),
        )
    }

    pub fn observed_for_skill(&self, skill: &str) -> Result<Vec<ObservedView>> {
        self.observed_where("o.skill_key = $1", &key(skill))
    }
}
