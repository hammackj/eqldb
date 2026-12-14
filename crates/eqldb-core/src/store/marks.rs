//! Editors' marks: recipes and quests, and the quest builder's drafts.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Every recipe the site knows of, with its marks — the review worklist.
    ///
    /// Both sources in one list, because a reviewer is deciding about a row
    /// on a tradeskill page and that row is a stated recipe, its combines, or
    /// both folded together. Splitting them here would ask about a thing the
    /// site does not show.
    ///
    /// Ungated deliberately: this is the list of what is *waiting*, so the
    /// release condition cannot be applied to it or a held-back recipe would
    /// be missing from the page whose job is to release it.
    pub fn recipe_marks(&self) -> Result<Vec<RecipeMarks>> {
        let mut stmt = self.conn.prepare(
            "SELECT k.pk || '/' || k.sk, MIN(k.product), MIN(k.skill),
                    MAX(k.stated), COALESCE(CAST(SUM(k.combines) AS BIGINT), 0),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'recipe' AND p.key = k.pk || '/' || k.sk),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'recipe-verified' AND p.key = k.pk || '/' || k.sk),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'recipe-draft' AND p.key = k.pk || '/' || k.sk)
               FROM (
                    SELECT product_key AS pk, skill_key AS sk, product, skill,
                           1 AS stated, 0 AS combines
                      FROM recipes
                    UNION ALL
                    SELECT product_key, skill_key, product, skill, 0, combines
                      FROM observed_recipes WHERE skill_key <> ''
               ) k
              GROUP BY k.pk, k.sk
              ORDER BY MIN(k.skill), MIN(k.product), k.pk, k.sk",
        )?;
        let v = stmt
            .query_map(&[], |r| {
                Ok(RecipeMarks {
                    key: r.get(0)?,
                    product: r.get(1)?,
                    skill: r.get(2)?,
                    stated: r.get::<_, i64>(3)? != 0,
                    combines: r.get::<_, i64>(4)?.max(0) as u64,
                    published: r.get::<_, i64>(5)? != 0,
                    verified: r.get::<_, i64>(6)? != 0,
                    draft: r.get::<_, i64>(7)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// One recipe's marks, or `None` when nothing on file makes that pair.
    ///
    /// Looked up rather than trusted: a mark on a product-and-skill nobody
    /// has ever stated or watched would be a row in `published` pointing at
    /// nothing, which is how a typo becomes a permanent invisible record.
    pub fn recipe_mark(&self, product: &str, skill: &str) -> Result<Option<RecipeMarks>> {
        let k = keys::recipe_mark_key(product, skill);
        Ok(self.recipe_marks()?.into_iter().find(|m| m.key == k))
    }

    /// Release a recipe, check it, or mark it a draft -- and the reverses.
    ///
    /// One function for all three because they are one table and differ only
    /// in the kind, and three near-identical copies is how two of them end up
    /// with different behaviour. `kind` is not caller-supplied text: it comes
    /// from [`RecipeMark`], so no caller can invent a fourth kind that
    /// nothing gates on and that therefore does nothing, silently.
    pub fn mark_recipe(
        &self,
        product: &str,
        skill: &str,
        mark: RecipeMark,
        yes: bool,
    ) -> Result<bool> {
        let k = keys::recipe_mark_key(product, skill);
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

    /// Mark a quest as checked by hand, or take the mark back.
    ///
    /// Editorial, like publication, and kept in the same table for the same
    /// reason: it survives re-ingest. A bundle carries what a contributor
    /// asserts and is replaced wholesale every time they export, so a mark
    /// that lived there would be rewritten by the next refresh.
    ///
    /// It is not derived, and one attempt to derive it is worth recording:
    /// the Sky chain's completions were used for a while, on the argument
    /// that the parser watching you hand the runes over is stronger evidence
    /// than a typed claim. It is stronger evidence of *completing the quest*
    /// and says nothing about whether the walkthrough on the page is right,
    /// which is what the mark means.
    /// Every quest's marks, in one query.
    ///
    /// The list page wants these for every row, and asking per row is 108
    /// round trips to answer one question. Keyed by `name_key`, which is what
    /// the marks hang on and what a `QuestView` can be folded to.
    pub fn all_quest_marks(&self) -> Result<std::collections::HashMap<String, QuestMarks>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT q.name_key,
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'quest' AND p.key = q.name_key),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'quest-verified' AND p.key = q.name_key),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'quest-draft' AND p.key = q.name_key)
               FROM quests q GROUP BY q.name_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                let key: String = r.get(0)?;
                Ok((
                    key.clone(),
                    QuestMarks {
                        key,
                        published: r.get::<_, i64>(1)? == 1,
                        verified: r.get::<_, i64>(2)? == 1,
                        draft: r.get::<_, i64>(3)? == 1,
                    },
                ))
            })?
            .collect::<db::Result<std::collections::HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// The three marks a quest can carry, and the key they hang on.
    ///
    /// Release needs both `quest` and `quest-verified`; `quest-draft` says
    /// somebody wrote it from a log and has not walked it. They are stored
    /// apart from the quest so re-sending the bundle it came in does not
    /// change them, which also means nothing on the quest itself can report
    /// them and this has to ask.
    pub fn quest_marks(&self, name: &str) -> Result<Option<QuestMarks>> {
        let Some(key) = self.resolve_quest(name)? else {
            return Ok(None);
        };
        let has = |kind: &str| -> Result<bool> {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM published WHERE kind = $1 AND key = $2",
                &params![kind, &key],
                |r| r.get(0),
            )?;
            Ok(n > 0)
        };
        Ok(Some(QuestMarks {
            published: has("quest")?,
            verified: has("quest-verified")?,
            draft: has("quest-draft")?,
            key,
        }))
    }

    /// The `name_key` of the quest this string names, if it names one.
    ///
    /// # Why marking cannot just normalise the string
    ///
    /// It did, and the marks landed on nothing. `key()` lowercases and trims
    /// but keeps whatever separators it is given, so a quest whose `name_key`
    /// is `druid test of wolf` was marked as `druid_test_of_wolf` when the
    /// name came off a URL -- which is exactly where an operator gets one,
    /// because the way you decide a quest is ready is to read its page.
    ///
    /// Nothing failed. `INSERT OR IGNORE` inserted a row, the tool printed
    /// "published", and the quest stayed invisible because the gate joins on
    /// `quests.name_key`. On a dev server with `EQLDB_SHOW_UNPUBLISHED=1` --
    /// which is how the page was being read in the first place -- it looked
    /// completely correct.
    ///
    /// So a mark now has to name something. Three spellings are accepted
    /// because all three are things a person legitimately has to hand: the
    /// key, the quest's own name, and the slug out of its URL.
    pub fn resolve_quest(&self, name: &str) -> Result<Option<String>> {
        let given = name.trim();
        // The slug the router builds, so a pasted URL resolves. Compared
        // rather than reversed: underscores are not recoverable as spaces
        // (`Nagafen's Lair` and `Nagafen s Lair` slug alike), so the only
        // sound direction is to slug each candidate and look for a match.
        let wanted_slug = crate::slug::slug(given);
        let wanted_key = key(given);
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT name_key, MIN(name) FROM quests GROUP BY name_key")?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        for (name_key, quest_name) in rows {
            if name_key == wanted_key
                || name_key == given
                || crate::slug::slug(&name_key) == wanted_slug
                || crate::slug::slug(&quest_name) == wanted_slug
            {
                return Ok(Some(name_key));
            }
        }
        Ok(None)
    }

    /// The key to mark, or an error naming what was not found.
    ///
    /// Refusing is the whole point: a mark on a key no quest has is a silent
    /// no-op, and the operator is told it worked.
    pub(crate) fn quest_to_mark(&self, name: &str) -> Result<String> {
        self.resolve_quest(name)?.ok_or_else(|| {
            anyhow::anyhow!(
                "no quest here is called {name:?}. Nothing was marked -- a mark \
                 on a name no quest has is a row that never matches anything \
                 and never says so. Try `eqldb-ingest --releases` for the list."
            )
        })
    }

    /// How many quests nobody has written a walkthrough for.
    ///
    /// The number the quest builder exists to reduce: 600 of the 622 on file
    /// have an empty `steps`, because a log can say a quest was completed and
    /// what came back and cannot say what you do in between.
    ///
    /// Counted per quest and not per row. A quest has a row per contributor
    /// and the reader merges them, so a quest is unwritten only when *no*
    /// contributor has said anything -- counting rows would report a quest
    /// with a walkthrough as unwritten the moment a second log mentioned it.
    ///
    /// Both spellings of empty, because they mean the same thing and both
    /// occur: `[]` from anything that serialised a list, `''` from a row that
    /// predates the column.
    pub fn quests_without_steps(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM (
                     SELECT name_key FROM quests GROUP BY name_key
                      HAVING MAX(CASE WHEN steps <> '[]' AND steps <> ''
                                      THEN 1 ELSE 0 END) = 0
                 ) t",
                &[],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    pub fn verify_quest(&self, name: &str, yes: bool) -> Result<bool> {
        let name = &self.quest_to_mark(name)?;
        let n = if yes {
            self.conn.execute(
                "INSERT INTO published (kind, key, marked)
                 VALUES ('quest-verified', $1, $2)
                 ON CONFLICT (kind, key) DO NOTHING",
                &params![
                    key(name),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                ],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM published WHERE kind = 'quest-verified' AND key = $1",
                &params![key(name)],
            )?
        };
        Ok(n > 0)
    }

    /// Mark a quest as a draft, or take the mark back.
    ///
    /// Three states, not two. A quest nobody has checked is the ordinary
    /// case and says nothing; `verified` means somebody sat down with the
    /// page and the game; `draft` is the one in between and is a warning —
    /// this was written from a log or a transcript and has not been walked
    /// through, so trust it the way you would trust notes.
    ///
    /// Kept beside the other two marks, in the same table, for the same
    /// reason: a bundle is replaced wholesale on every export.
    pub fn draft_quest(&self, name: &str, yes: bool) -> Result<bool> {
        let name = &self.quest_to_mark(name)?;
        let n = if yes {
            self.conn.execute(
                "INSERT INTO published (kind, key, marked)
                 VALUES ('quest-draft', $1, $2)
                 ON CONFLICT (kind, key) DO NOTHING",
                &params![
                    key(name),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                ],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM published WHERE kind = 'quest-draft' AND key = $1",
                &params![key(name)],
            )?
        };
        Ok(n > 0)
    }

    /// Release a quest, or take it back. Returns whether anything changed.
    pub fn publish_quest(&self, name: &str, yes: bool) -> Result<bool> {
        let name = &self.quest_to_mark(name)?;
        let n = if yes {
            self.conn.execute(
                "INSERT INTO published (kind, key, marked)
                 VALUES ('quest', $1, $2)
                 ON CONFLICT (kind, key) DO NOTHING",
                &params![
                    key(name),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                ],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM published
                 WHERE kind = 'quest' AND key = $1",
                &params![key(name)],
            )?
        };
        Ok(n > 0)
    }

    /// Every quest in a game and whether it has been released, for a tool
    /// that has to show what is waiting.
    pub fn quest_release_list(&self) -> Result<Vec<(String, bool)>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(q.name), EXISTS (
                 SELECT 1 FROM published p
                 WHERE p.kind = 'quest' AND p.key = q.name_key)
             FROM quests q
             GROUP BY q.name_key ORDER BY MIN(q.name), q.name_key",
        )?;
        let v = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? == 1)))?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }
}
