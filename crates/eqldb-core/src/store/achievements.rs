//! Achievements, in the order the client's window puts them.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Where the achievement window puts each category, by category key.
    ///
    /// From the window dump and nowhere else. See the sort in `achievements`
    /// for why nothing else will do.
    pub fn window_order(&self) -> Result<BTreeMap<String, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, MIN(window_order) FROM achievements
              WHERE category <> '' AND window_order >= 0
              GROUP BY category",
        )?;
        let mut out = BTreeMap::new();
        for row in stmt.query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, order) = row?;
            out.insert(key(&name), order);
        }
        Ok(out)
    }

    /// Whether an achievement's root names an expansion this server does not
    /// run.
    ///
    /// The client files an achievement under a two-deep path whose root is
    /// either an expansion — `Ruins of Kunark` — or a standing group like
    /// `General`, `Slayer` or `Tradeskill`. Only the first kind can be out of
    /// era, and nothing in the achievement tables says which kind a root is.
    ///
    /// The client's own spell file does. It carries an expansion per spell,
    /// and a root it uses is an expansion by the client's own account:
    /// `EverQuest`, `Ruins of Kunark` and `Scars of Velious` appear there
    /// against 1,638, 50 and 20 spells; `General`, `Slayer`, `Tradeskill` and
    /// `Untapped Potential` appear against none and are groups. So the test
    /// is asked of the data rather than written as a list of four names that
    /// the next expansion would make wrong.
    pub(crate) fn out_of_era_roots(
        &self,
        live: &[&str],
    ) -> Result<std::collections::HashSet<String>> {
        // Two plain queries and an intersection, not one correlated EXISTS.
        //
        // `EXISTS (SELECT 1 FROM spells WHERE expansion = json_extract(...))`
        // measured **51 ms**, and an index on `spells(expansion)` -- which
        // already existed -- did not move it: the planner evaluates the
        // `json_extract` against each of 73,971 spell rows rather than once
        // per catalogue row. Asking the two questions separately is 3.8 ms
        // for the same three roots.
        //
        // It matters more than it did. This ran on `/achievements` and now
        // runs in the nav's census on every page, which is how it was
        // noticed at all.
        let mut q = self.conn.prepare_cached(
            "SELECT DISTINCT root FROM achievement_catalogue
              WHERE root <> ''",
        )?;
        let named = q
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        drop(q);
        // Which of those the client's own spell table calls an expansion.
        // `General`, `Tradeskill`, `Slayer` and `Untapped Potential` are
        // achievement categories and not expansions, and must not be shut.
        //
        // Asked about the roots in hand rather than about the whole table.
        // The answer is the same set either way -- this is the intersection
        // that was being computed in Rust two lines below, moved into the
        // index -- and it is the difference between reading 73,975 rows and
        // reading seven:
        //
        //     WHERE expansion <> ''      16.8 ms, 80 buffers, 33 rows back
        //     WHERE expansion IN (...)    0.7 ms, 12 buffers,  3 rows back
        //
        // `spells_expansion` was already there and the old form could not use
        // it as a condition: `<> ''` excludes nothing an index can seek past,
        // so it scanned every entry to hand back 33 values that were then
        // narrowed to the 3 the caller wanted. This runs once on every page
        // of the site, so it was ~13 ms of every request eqldb served.
        //
        // No `expansion <> ''` any more: `named` comes from `root <> ''`, so
        // an empty string is not in the list to match.
        if named.is_empty() {
            return Ok(Default::default());
        }
        let holes = keys::holes(1, named.len());
        let mut q = self.conn.prepare(&format!(
            "SELECT DISTINCT expansion FROM spells WHERE expansion IN ({holes})"
        ))?;
        let args: Vec<db::Val> = named.iter().map(|r| db::Val::from(r.as_str())).collect();
        let expansions = q
            .query_map(&args, |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<std::collections::HashSet<String>, _>>()?;
        let roots: Vec<String> = named
            .into_iter()
            .filter(|r| expansions.contains(r))
            .collect();
        Ok(roots
            .into_iter()
            .filter(|r| !live.iter().any(|l| l.eq_ignore_ascii_case(r)))
            .collect())
    }

    /// One achievement, by name — or several, where the game reuses one.
    ///
    /// A name is not a key here. Sixteen classes share "An Epic Retelling"
    /// and each is a different achievement with its own five steps, so this
    /// returns every one that answers to the name and the page shows them
    /// together. Collapsing to the first would publish one class's epic as
    /// though it were everybody's.
    ///
    /// Narrowed to what the achievement window names, exactly as the list is
    /// — see [`Store::achievements`].
    /// Achievements the game used to list and no longer does.
    ///
    /// Read from `patch_achievements`, not inferred from absence. The
    /// inference worked for exactly as long as somebody's window dump still
    /// remembered them: a fresh dump on 1 Sep 2026 stopped listing the four
    /// that patch withdrew, and they went from "observed but not catalogued"
    /// to not present anywhere — the section describing them emptied out on
    /// the same day it was built.
    ///
    /// A patch row is the durable form. It says which, and when, and survives
    /// every later rebuild.
    ///
    /// One that came back is not withdrawn: the catalogue is checked, so an
    /// achievement removed in one patch and restored in another drops off
    /// this list rather than sitting on it forever.
    pub fn withdrawn_achievements(&self) -> Result<Vec<(String, i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(pa.name), MAX(CAST(pa.was AS INTEGER)), MAX(p.date)
               FROM patch_achievements pa
               JOIN patches p ON p.label = pa.label
              WHERE pa.kind = 'removed' AND pa.name <> ''
                AND NOT EXISTS (SELECT 1 FROM achievement_catalogue c
                                 WHERE c.id = pa.achievement_id)
              GROUP BY pa.achievement_id
              ORDER BY MAX(p.date) DESC, MIN(pa.name), pa.achievement_id",
        )?;
        let v = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn achievement(&self, name: &str, live: &[&str]) -> Result<Vec<AchievementView>> {
        let k = key(name);
        Ok(self
            .achievements(live)?
            .into_iter()
            .filter(|a| key(&a.name) == k)
            .collect())
    }

    /// The achievements this game gives, with the client's words for them.
    ///
    /// Two tables and both are needed. `achievement_catalogue` comes from the
    /// client's resource files and holds the description, the points and the
    /// steps; `achievements` comes from the achievement *window* and is the
    /// list of what this game actually gives.
    ///
    /// The catalogue alone is 865 rows and 373 of them are EverQuest's:
    /// Firiona Vie Traveler, Hunter of Eastern Wastes, Reach Level 85,
    /// Tailoring (350), 22500 Alternate Advancement Points. The client ships
    /// both games' tables, the same way it ships both games' maps and both
    /// games' item catalogue — and this is the third time that has had to be
    /// noticed. The window is the one that describes Legends: 492
    /// achievements worth 5,845 points, against the catalogue's 8,450.
    ///
    /// So the window says *which*, the catalogue says *what*, and an
    /// achievement the window does not name is not published.
    /// Whether an achievement reaches a reader at all.
    ///
    /// Two reasons it does not: it belongs to an expansion this server does
    /// not run, so it names zones nobody can reach; or it is the Traveler or
    /// Explorer of a zone group the zone list hides, so following it leads
    /// to a zone that has no page.
    ///
    /// A method rather than two `continue`s inside the list, because the
    /// front page's card has to apply the same rule and did not. It promised
    /// 498 achievements and opened onto 477 -- exactly what the card's own
    /// comment warns about, written there when the spell count was fixed the
    /// same way and the achievement count was left as it was.
    pub(crate) fn achievement_is_shown(
        &self,
        root: Option<&String>,
        name: &str,
        shut: &std::collections::HashSet<String>,
        hidden: &std::collections::BTreeSet<String>,
    ) -> bool {
        !root.is_some_and(|r| shut.contains(r)) && !hidden.contains(&key(name))
    }

    /// How many achievements the list will show, without building it.
    ///
    /// The same two sources and the same filter, over the two columns the
    /// filter reads. The list's own query carries a `json_group_array` of
    /// every step and a correlated lookup into `factions`, and the front page
    /// needs neither.
    pub fn achievement_census(&self, live: &[&str]) -> Result<i64> {
        let shut = self.out_of_era_roots(live)?;
        let hidden = self.hidden_zone_achievements()?;
        let mut seen: BTreeMap<String, ()> = BTreeMap::new();
        let mut n = 0i64;

        let mut stmt = self.conn.prepare_cached(
            "SELECT a.name, a.root FROM achievement_catalogue a
              WHERE a.name_key IN (SELECT name_key FROM achievements)",
        )?;
        for row in stmt.query_map(&[], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })? {
            let (name, root) = row?;
            // Before the test, as in `achievements`: withheld is still handled.
            seen.insert(key(&name), ());
            if !self.achievement_is_shown(root.as_ref(), &name, &shut, &hidden) {
                continue;
            }
            n += 1;
        }

        let mut stmt = self
            .conn
            .prepare_cached("SELECT MIN(name), name_key FROM achievements GROUP BY name_key")?;
        for row in stmt.query_map(&[], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (_name, k) = row?;
            if seen.contains_key(&k) || hidden.contains(&k) {
                continue;
            }
            n += 1;
        }
        Ok(n)
    }

    pub fn achievements(&self, live: &[&str]) -> Result<Vec<AchievementView>> {
        let shut = self.out_of_era_roots(live)?;
        // The Travelers and Explorers of the groups the zone list hides. A
        // guild hall the site does not list should not leave a "Guild Hall
        // (Palatial) Traveler" behind on the achievement page, which is a
        // zone achievement for a zone the reader cannot look up.
        //
        // Read from the roster rather than written out again, so hiding a
        // group takes one edit and the two lists cannot disagree about which
        // groups those are.
        let hidden = self.hidden_zone_achievements()?;
        // The catalogue is keyed on its own id, not on the name. Sixteen
        // classes have an achievement called "Epic 1.0" and they are sixteen
        // achievements with sixteen sets of requirements; keying on the name
        // collapsed 209 of them into whichever was read last.
        let mut out: Vec<AchievementView> = Vec::new();
        let mut seen_names: BTreeMap<String, ()> = BTreeMap::new();

        // The last column is the faction a standing achievement belongs to.
        // Matched on the description and not on the name, because the
        // description is the game stating the pairing outright — 83 of them
        // read "reaching maximum faction standing with" and then the faction.
        //
        // Both routes agree on 82 of the 83. The exception is the game
        // contradicting itself: the achievement is called New Sebilis
        // Expedition and the faction table says New Sebilisian Expedition.
        //
        // That was left unpaired for a while, on the grounds that folding it
        // by similarity is the call `ZONE_FOLD` declines to make for North
        // Ro. It is paired now, and by neither route: `FACTION_ALSO_CALLED`
        // states the two names as one faction, which is what
        // `SKILL_ALSO_CALLED` does for Jewelcrafting and Jewelry Making. A
        // stated pairing is not a fold — similarity would also join factions
        // that merely share a prefix, and somebody has to know.
        // The steps, as rows, in one pass -- rather than assembled into JSON
        // by the database and taken apart again here.
        //
        // That round trip is what made every achievement on the site read
        // "No steps recorded" for a while: SQLite has no boolean, so
        // `optional` arrived in the JSON as 0 or 1, serde refused it as a
        // bool, and the parse fell back to returning nothing -- silently,
        // which is the only reason it lasted. Building the Vec here cannot
        // fail that way, because there is no text in between to disagree
        // about. It also happens to be the last `json_object` in the store.
        let mut steps: std::collections::HashMap<i64, Vec<AchievementRequirement>> =
            Default::default();
        {
            let mut q = self.conn.prepare(
                "SELECT achievement, text, optional FROM achievement_steps
                  ORDER BY achievement, seq",
            )?;
            let mut rows = q.query(&[])?;
            while let Some(r) = rows.next()? {
                steps
                    .entry(r.get(0)?)
                    .or_default()
                    .push(AchievementRequirement {
                        text: r.get(1)?,
                        optional: r.get::<_, i64>(2)? != 0,
                    });
            }
        }

        // The faction an achievement pairs with, read out of the sentence the
        // game writes for it.
        //
        // Guarded by the shape of that sentence, because the join underneath
        // is `description = <prefix> || f.name || '.'` --- an equality
        // against a value built from the other table, which no index can
        // seek, so every catalogue row scanned the whole faction list. The
        // guard cannot change an answer: the subquery is non-null only where
        // the description begins with the prefix, which is exactly what the
        // `LIKE` asks. It costs 39.5ms against 7.9ms on eqldb-dev.
        //
        // SQLite's `LIKE` is case-insensitive over ASCII and PostgreSQL's is
        // not, so SQLite lets a few more rows through to the subquery --- and
        // the subquery, which is case-sensitive on both, still decides. The
        // guard may only ever be wider than the thing it guards.
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.name, a.name_key, a.description, a.points,
                    a.category, a.path,
                    CASE WHEN a.description LIKE
                              'This achievement is completed by reaching maximum '
                              || 'faction standing with %'
                    THEN (SELECT f.name FROM factions f
                           WHERE a.description =
                                 'This achievement is completed by reaching maximum '
                                 || 'faction standing with ' || f.name || '.')
                    END
             FROM achievement_catalogue a
              WHERE a.name_key IN (SELECT name_key FROM achievements)",
        )?;
        for row in stmt.query_map(&[], |r| {
            Ok(AchievementView {
                id: r.get(0)?,
                name: r.get(1)?,
                category: r.get(5)?,
                description: r.get(3)?,
                points: r.get(4)?,
                path: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
                requirements: steps.get(&r.get::<_, i64>(0)?).cloned().unwrap_or_default(),
                faction: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                in_catalogue: true,
            })
        })? {
            let mut a = row?;
            // The one the description cannot pair on its own. Resolved from
            // the name the description gives rather than from the
            // achievement's own, because the description is where the game
            // states the pairing -- the same source the SQL above uses.
            if a.faction.is_empty() {
                if let Some(named) = a
                    .description
                    .strip_prefix(
                        "This achievement is completed by reaching maximum \
                         faction standing with ",
                    )
                    .and_then(|t| t.strip_suffix('.'))
                {
                    if let Some(real) = Self::faction_also_called(named) {
                        a.faction = real.to_string();
                    }
                }
            }
            // An expansion this server does not run. Its achievements name
            // zones nobody can reach and would read as content somebody had
            // simply not got to yet.
            // Handled either way, before the test: the window's loop below adds
            // what the catalogue did not list, and a catalogue entry withheld
            // here is listed, so the window must not put it back as a bare
            // row with no description. It did, for any out-of-era achievement
            // the window also names.
            seen_names.insert(key(&a.name), ());
            if !self.achievement_is_shown(a.path.first(), &a.name, &shut, &hidden) {
                continue;
            }
            out.push(a);
        }

        let mut stmt = self.conn.prepare(
            "SELECT MIN(name), name_key, MAX(category), MAX(requirements)
             FROM achievements GROUP BY name_key",
        )?;
        for row in stmt.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            let (name, k, category, requirements) = row?;
            // Only what the catalogue does not already list. A name that
            // matches one of its entries is that entry being reported by a
            // log, not a second achievement.
            if seen_names.contains_key(&k) || hidden.contains(&k) {
                continue;
            }
            out.push(AchievementView {
                id: 0,
                name,
                category,
                description: String::new(),
                points: 0,
                path: Vec::new(),
                requirements: AchievementRequirement::parse(&requirements),
                faction: String::new(),
                in_catalogue: false,
            });
        }

        // Roots are expansion names, so they sort by release. Anything the
        // client has no expansion for — General, Slayer, The Hero's Journey
        // — follows, alphabetically.
        // The order the window shows, which the dump is the only record of.
        //
        // This used to sort by expansion release and then alphabetically,
        // which put Tradeskill: Baking at the top and Untapped Potential at
        // the bottom — an order no player would recognise, and one that only
        // ever made sense for EverQuest, where a root names an expansion.
        // Legends has no expansions, so every root but one scored the same
        // and fell back to the alphabet.
        //
        // The window runs Untapped Potential, General, Tradeskill, Slayer,
        // EverQuest, and is not alphabetical inside a root either: Tradeskill
        // ends on Special after Tailoring. Nothing derives it — the client's
        // own category ids disagree, numbering General 10 before Untapped
        // Potential 20 — so it is read from the dump and carried.
        // Two spellings of the same category, because the two sources write
        // it differently: the catalogue holds "Level" with a path of
        // ["General", "Level"], and the dump holds the whole thing as
        // "General: Level". The path is tried first and is what every
        // catalogued achievement has; the bare category is the fallback for
        // one that came from a log.
        let order = self.window_order()?;
        // And each root, at its earliest category. The list groups by the
        // root of the catalogue's path, so a category the window does not
        // name would otherwise score i64::MAX and sort past every other root
        // — printing a second heading for its own root at the foot of the
        // page to hold it. That is what "General › Keys" did.
        let mut roots: BTreeMap<String, i64> = BTreeMap::new();
        for (cat, pos) in &order {
            if let Some((root, _)) = cat.split_once(':') {
                let at = roots.entry(key(root)).or_insert(*pos);
                *at = (*at).min(*pos);
            }
        }
        let rank = |a: &AchievementView| {
            let by_path = (!a.path.is_empty())
                .then(|| order.get(&key(&a.path.join(": "))).copied())
                .flatten();
            by_path
                .or_else(|| order.get(&key(&a.category)).copied())
                .or_else(|| a.path.first().and_then(|r| roots.get(&key(r)).copied()))
                // Anything the window does not place goes last rather than
                // first: a log line naming an achievement knows no category,
                // and it should not open the list.
                .unwrap_or(i64::MAX)
        };
        out.sort_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.category.cmp(&b.category))
                // The tier lives inside the name, so plain text order gave
                // Baking (50) after (300) and Level 5 after Level 45.
                .then_with(|| natural_cmp(&a.name, &b.name))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }
}
