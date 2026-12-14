//! The census, the sections that are open, contributors and bundles.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// The census, taking from a `Sections` every figure it already holds.
    ///
    /// Six of the eleven fields are counts `sections()` has just computed
    /// with character-for-character the same SQL: items, creatures, zones and
    /// recipes here, and achievements and factions which this leaves blank
    /// for the caller anyway. Three of those four are the most expensive
    /// statements on every page of the site --- 16ms, 17ms and 15ms of a
    /// 223ms `/about` on eqldb-dev --- and that page was paying for them
    /// twice to print one number each.
    ///
    /// This is not a new claim that the two agree. That claim is already
    /// made, in the field comments below and by
    /// `every_count_of_an_item_is_the_same_count`; taking the value rather
    /// than re-deriving it makes it the mechanism instead of an invariant
    /// two queries have to keep in step by hand.
    ///
    /// `census()` stays for callers with no nav to draw --- the ingest's
    /// summary and the `--census` probe --- which have no `Sections` and
    /// would otherwise have to build one.
    pub fn census_beside(&self, s: &Sections) -> Result<Census> {
        Ok(Census {
            items: s.items,
            creatures: s.creatures,
            zones: s.zones,
            recipes: s.recipes,
            ..self.census_rest()?
        })
    }

    pub fn census(&self) -> Result<Census> {
        let one = |sql: &str| -> Result<i64> { Ok(self.conn.query_row(sql, &[], |r| r.get(0))?) };
        Ok(Census {
            // Counted per base item, not per grade: eleven grades of one
            // dagger are one item the database knows about, not eleven.
            items: one(&format!(
                "SELECT COUNT(*) FROM ({})",
                keys::item_keys(&self.recipe_gate())
            ))?,
            // The set the router serves, not the three tables this counted.
            // There were three definitions of "a creature" — here, in
            // `sections`, and in `npc_page_keys` — which is the item bug
            // again: `/api/census` told a consumer 571 while 899 pages
            // answered.
            creatures: self.npc_page_keys()?.len() as i64,
            zones: one(&zone_keys_count())?,
            // The same figure the sections carry, so `/api/census` and the
            // front page agree with the tradeskill pages.
            recipes: one(&crate::store::keys::recipe_rows(&self.recipe_gate()))?,
            ..self.census_rest()?
        })
    }

    /// The census fields that are not also `Sections` fields.
    ///
    /// Split out so the four expensive ones above have exactly two callers
    /// --- this file's `census()` and `sections()` --- rather than a third
    /// copy for every caller that happens to have both.
    pub(crate) fn census_rest(&self) -> Result<Census> {
        let one = |sql: &str| -> Result<i64> { Ok(self.conn.query_row(sql, &[], |r| r.get(0))?) };
        Ok(Census {
            // The four `Sections` also carries, left to whichever of the two
            // callers above fills them, exactly as `achievements` and
            // `factions` below are left to theirs.
            items: 0,
            creatures: 0,
            zones: 0,
            recipes: 0,
            drop_sightings: one("SELECT COALESCE(CAST(SUM(looted) AS BIGINT), 0) FROM drops")?,
            kills: one("SELECT COALESCE(CAST(SUM(kills) AS BIGINT), 0) FROM kills")?,
            // Counted through the same gate as the pages, or a total says
            // 97 while the list shows 3.
            quests: one(&format!(
                "SELECT COUNT(*) FROM (SELECT DISTINCT q.name_key
                 FROM quests q WHERE 1=1{})",
                self.published_only()
            ))?,
            contributors: one("SELECT COUNT(DISTINCT contributor) FROM bundles")?,
            logs: one("SELECT COUNT(*) FROM logs")?,
            // Left to the caller; see the fields' own note.
            achievements: 0,
            factions: 0,
        })
    }

    /// Which sections have anything in them --- the question the nav asks.
    ///
    /// `sections()` counts. Every consumer of those counts asks whether the
    /// number is above zero, and only the front page's cards and `/about`'s
    /// census print one. Three of the counts are the most expensive
    /// statements the site issues and they run on every page:
    ///
    /// | | counted | asked |
    /// |---|---|---|
    /// | zones | 22.3ms | 0.8ms |
    /// | creatures | 17.6ms | 0.8ms |
    /// | items | 27.9ms | 1.8ms |
    ///
    /// So those three are asked as `EXISTS` over the same sources ---
    /// `keys::any_of` is a rewrite of the very constants `sections()` uses,
    /// not a second list of them --- and everything else keeps the count it
    /// already had, because none of the rest was expensive enough to be worth
    /// a second definition of.
    ///
    /// The result is a [`Present`], which cannot be printed as a figure. The
    /// numbers inside it are truthful for every field but those three, and
    /// nothing can read them anyway.
    pub fn present(&self, cap: i64, live: &[&str]) -> Result<Present> {
        let any = |sql: &str| -> Result<i64> {
            // `EXISTS` comes back as a boolean on PostgreSQL and an integer
            // on SQLite, and `Sections` wants a count-shaped number either
            // way, so it is read as the engine's own type and normalised
            // here rather than cast in the SQL.
            Ok(self
                .conn
                .query_row(&keys::any_of(sql), &[], |r| r.get::<_, bool>(0))? as i64)
        };
        Ok(Sections {
            items: any(&keys::item_keys(&self.recipe_gate()))?,
            // `npc_page_keys` is `npc_keys` plus a `Hunter of %` arm read out
            // of the achievements. Only the first is asked here: the second
            // can add creatures and cannot take any away, so with the first
            // non-empty the answer is settled, and a site with the second and
            // not the first has never existed --- a Hunter achievement names
            // creatures somebody has killed.
            creatures: any(&keys::npc_keys())?,
            zones: any(&keys::zone_keys())?,
            ..self.sections_cheap(cap, live)?
        }
        .present())
    }

    /// What each section holds, counted the way its own page counts.
    ///
    /// `cap` is the level the server stops at, and the spell count honours it
    /// for the same reason the achievement count unions both halves: a card is
    /// a doorway, and a doorway that promises 73,963 spells and opens onto
    /// 1,448 has misled somebody. The number a card shows has to be the number
    /// the page behind it shows.
    pub fn sections(&self, cap: i64, live: &[&str]) -> Result<Sections> {
        let one = |sql: &str| -> Result<i64> { Ok(self.conn.query_row(sql, &[], |r| r.get(0))?) };
        Ok(Sections {
            items: one(&format!(
                "SELECT COUNT(*) FROM ({})",
                keys::item_keys(&self.recipe_gate())
            ))?,
            // Every creature with a page, which is `NPC_KEYS` plus the
            // Hunter arm and not the two tables this used to count. The card
            // said 571 while 899 pages answered — the same shape as the item
            // count that `every_count_of_an_item_is_the_same_count` exists to
            // prevent, and it only showed up when creatures got a list page
            // for the card to link to.
            creatures: self.npc_page_keys()?.len() as i64,
            zones: one(&zone_keys_count())?,
            ..self.sections_cheap(cap, live)?
        })
    }

    /// Everything `sections()` counts except the three that are expensive.
    ///
    /// Split out so `present()` can ask those three as existence questions
    /// and take the rest unchanged, rather than a second copy of eleven
    /// counts drifting from this one. The three left out are the three the
    /// profile named: items, creatures and zones, at 27.9ms, 17.6ms and
    /// 22.3ms of every page.
    pub(crate) fn sections_cheap(&self, cap: i64, live: &[&str]) -> Result<Sections> {
        let one = |sql: &str| -> Result<i64> { Ok(self.conn.query_row(sql, &[], |r| r.get(0))?) };
        Ok(Sections {
            // The three above, left to whichever caller fills them.
            items: 0,
            creatures: 0,
            zones: 0,
            servers: one("SELECT COUNT(*) FROM servers")?,
            // Counted the way the list is built: a skill something is filed
            // under. A page with only its own name on it is what these were
            // on the wiki and the reason for moving them.
            skills: self.skills(live)?.len() as i64,
            patches: one("SELECT COUNT(*) FROM patches")?,
            // Through the release gate, so a stated-but-unreleased raid does
            // not put a link in the bar to a page that shows nothing.
            raids: {
                let gate = self.raid_gate();
                one(&format!(
                    "SELECT COUNT(*) FROM (SELECT raid_key FROM raids r
                      WHERE 1=1{gate} GROUP BY raid_key)"
                ))?
            },
            characters: one(
                "SELECT COUNT(*) FROM (SELECT DISTINCT character_key, server_key
                                         FROM character_snapshots)",
            )?,
            // The table is empty and stays empty: this game has one
            // expansion and `expansions()` derives it from the zone roster
            // rather than from a catalogue. Counting the table hid the
            // section from the nav while its page rendered perfectly well.
            // How many, not which. `expansions()` derives the single
            // expansion's zone counts from the roster -- a correlated EXISTS
            // over creatures for every zone, with the fold applied to both
            // sides so no index helps -- and this threw all of that away to
            // call `.len()` on a vector of one.
            //
            // It cost 22.6ms of a 32ms `sections()`, and `sections()` runs on
            // every page of the site, so it was the largest single thing in
            // every request eqldb served. The count is 1 whenever the
            // catalogue is empty, which is the state this game is in and stays
            // in, and the row count otherwise.
            expansions: if self.one_expansion()? {
                1
            } else {
                one("SELECT COUNT(*) FROM expansions")?
            },
            // Rows on a tradeskill page: every stated recipe, plus every
            // observed product no stated recipe covers.
            //
            // Summing the two sources said 17 where the pages show 12,
            // because a product with a stated recipe and an observation is
            // one row and was counted twice. The same defect as the item,
            // creature and tradeskill-list counts, in a fourth place.
            recipes: one(&crate::store::keys::recipe_rows(&self.recipe_gate()))?,
            quests: one(&format!(
                "SELECT COUNT(DISTINCT q.name_key) FROM quests q WHERE 1=1{}",
                self.published_only()
            ))?,
            aa: one("SELECT COUNT(*) FROM (
                    SELECT name_key FROM aa
                    UNION SELECT name_key FROM aa_observed)")?,
            // Both halves, the way aa already counts both. These counted
            // only what was observed, so EverQuest's nav offered no
            // Achievements link while its page held 6,574 of them: the
            // catalogue was loaded and the menu had never heard of it.
            // The catalogue counted by its own id, plus whatever was seen
            // and is not in it. Unioning on the name instead undercounts by
            // exactly the duplicates — sixteen classes' "Epic 1.0" is one
            // name and sixteen achievements — so the card said 6,365 where
            // the page it linked to said 6,574.
            // Counted the way the page counts them: the catalogue narrowed
            // to what the achievement window names, plus anything the window
            // knows that the catalogue does not. See `Store::achievements` —
            // the catalogue carries 373 of EverQuest's.
            // Counted through the same gate as the page, for the reason
            // the comment above this function gives: the card said 498 and
            // /achievements listed 477, the 21 being an expansion this
            // server does not run and the zone groups the zone list hides.
            achievements: self.achievement_census(live)?,
            factions: one("SELECT (SELECT COUNT(*) FROM factions)
                      + (SELECT COUNT(*) FROM (
                            SELECT faction_key FROM faction_hits
                            UNION SELECT faction_key FROM turnins
                            EXCEPT SELECT name_key FROM factions))")?,
            // Castable, and within the cap — which is exactly what
            // /spells lists by default. Counting every row instead offered
            // 73,963 and delivered 1,448, most of the difference being
            // content this server does not have.
            spells: self.spell_era_census(cap, live)?.in_era,
        })
    }

    /// Every game that has any data, so the UI never offers an empty one.
    /// Who has contributed, one row each — and only where something of
    /// theirs is still here.
    ///
    /// The About page used to list every bundle: 118 rows, 115 of them one
    /// person's, each with a hash and two timestamps. That is an audit log
    /// rather than a credit, and a reader wanting to know where the data came
    /// from had to count.
    ///
    /// Rolling it up per contributor then credited two names that hold
    /// nothing: `sk-prototype` and `hammackj-eq-inventory` are bundle
    /// receipts for runs whose data has since been replaced — a bundle
    /// replaces everything its contributor asserted, so a superseded one
    /// leaves its row in `bundles` and not a single fact anywhere else. The
    /// page said four people stand behind this site when two do.
    ///
    /// `CLIENT` is included and marked: it is the reserved name for text read
    /// out of the game's own files rather than a person, and leaving it out
    /// would credit a person for the client's own strings.
    pub fn contributors(&self) -> Result<Vec<ContributorRecord>> {
        // The tables a contributor's work actually lands in. Asked as
        // EXISTS rather than counted: the question is whether anything of
        // theirs survives, and the count would be a sum of unlike things.
        const HOLDS: &str = "SELECT 1 FROM drops       WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM kills       WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM creatures   WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM vendors     WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM item_facts  WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM item_ids    WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM item_icons  WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM quests      WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM aa          WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM abilities   WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM achievements WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM recipes     WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM markers     WHERE contributor = b.contributor
            UNION ALL SELECT 1 FROM skills_seen WHERE contributor = b.contributor";
        // Rolled up before the question is asked, not after.
        //
        // Written the other way round, `EXISTS` sat beside `GROUP BY` and so
        // ran once per *bundle* to produce one answer per *contributor*: 118
        // rows on eqldb-dev for four names, each evaluation a walk of
        // fourteen tables, none of which is indexed on `contributor`. It was
        // 118ms of a 193ms `/about`, the most expensive statement on the
        // site. Grouping first makes it four evaluations.
        //
        // `EXISTS` over `UNION ALL` stops at the first arm that answers, so
        // what this costs is the contributors who hold *nothing* --- which is
        // precisely the case the question exists to find, and one more of
        // them arrives every time a bundle is superseded.
        //
        // The CTE is named `b` so that `HOLDS`, which spells the correlation
        // `b.contributor` in all fourteen arms, needs no rewriting.
        let mut stmt = self.conn.prepare(&format!(
            "WITH b AS (
                 SELECT contributor,
                        COUNT(*) AS bundles,
                        MIN(ingested_at) AS first_at,
                        MAX(ingested_at) AS last_at
                   FROM bundles
                  GROUP BY contributor
             )
             SELECT b.contributor, b.bundles, b.first_at, b.last_at
               FROM b
              WHERE EXISTS ({HOLDS})
              ORDER BY b.last_at DESC, b.contributor"
        ))?;
        let v = stmt
            .query_map(&[], |r| {
                let who: String = r.get(0)?;
                Ok(ContributorRecord {
                    is_client: who == CLIENT,
                    contributor: who,
                    bundles: r.get::<_, i64>(1)?.max(0) as u64,
                    first_at: r.get(2)?,
                    last_at: r.get(3)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn bundles(&self) -> Result<Vec<BundleRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, contributor, generator, generated_at, ingested_at, note
             FROM bundles ORDER BY ingested_at DESC",
        )?;
        let v = stmt
            .query_map(&[], |r| {
                Ok(BundleRecord {
                    id: r.get(0)?,
                    contributor: r.get(1)?,
                    generator: r.get(2)?,
                    generated_at: r.get(3)?,
                    ingested_at: r.get(4)?,
                    note: r.get(5)?,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Name search across everything that has a page.
    /// Everything by that name, across every kind the site publishes.
    ///
    /// `cap` is the level the server stops at, and spells above it are left
    /// out for the same reason the spell list leaves them out: nothing
    /// establishes that they will ever exist here, so offering one as a
    /// search result would be answering a question about content this game
    /// does not have.
    /// How to ask whether a spell's name contains a needle, and what to bind.
    ///
    /// `schema.pg.sql` has a GIN index on `name_key` using `gin_trgm_ops`,
    /// which a plain `LIKE '%...%'` takes as a Bitmap Index Scan. That is
    /// substring matching over one column, not full-text search. It was an
    /// FTS5 trigram table on SQLite, queried with MATCH -- the one query
    /// whose shape differed by engine -- until EQLDB-179.
    ///
    /// Returns the predicate and the value to bind, because they go together.
    pub(crate) fn spell_name_like(&self, needle: &str, n: usize) -> (String, String) {
        (format!("s.name_key LIKE ${n}"), format!("%{needle}%"))
    }
}
