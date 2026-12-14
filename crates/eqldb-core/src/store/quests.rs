//! Quests, and the turn-ins that feed them.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// What handing things to one NPC is worth.
    pub fn turnins_for_npc(&self, npc: &str) -> Result<Vec<TurnInRow>> {
        self.turnins_where("npc_key = $1", &key(npc))
    }

    /// What handing one item anywhere is worth.
    pub fn turnins_for_item(&self, item: &str) -> Result<Vec<TurnInRow>> {
        self.turnins_where("base_key = $1", &base_key(item))
    }

    /// Everything anybody has been seen to hand over for one faction.
    pub fn turnins_for_faction(&self, faction: &str) -> Result<Vec<TurnInRow>> {
        self.turnins_where("faction_key = $1", &key(faction))
    }

    pub(crate) fn turnins_where(&self, pred: &str, arg: &str) -> Result<Vec<TurnInRow>> {
        // Whether the item has a page. A hand-in is not a source of item
        // existence — nobody has to have seen the item drop, be sold one or
        // find a recipe for it to hand one over — so a turn-in can name an
        // item eqldb holds nothing else about, and linking those was two of
        // the site's dead links.
        let item_keys = keys::item_keys(&self.recipe_gate());
        let sql = format!(
            "SELECT MIN(npc), MIN(item), MIN(faction), MIN(adjustments),
                    CAST(SUM(offered) AS BIGINT), CAST(SUM(handins) AS BIGINT),
                    EXISTS (SELECT 1 FROM ({item_keys}) k
                             WHERE k.base_key = turnins.base_key)
             FROM turnins WHERE {pred}
             GROUP BY npc_key, base_key, faction_key"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut v = stmt
            .query_map(&params![arg], |r| {
                Ok(TurnInRow {
                    npc: r.get(0)?,
                    item: r.get(1)?,
                    faction: r.get(2)?,
                    adjustments: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    offered: r.get::<_, i64>(4)?.max(0) as u64,
                    handins: r.get::<_, i64>(5)?.max(0) as u64,
                    known: r.get::<_, i64>(6)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        // Item first, then biggest mover: the comparison a reader came for is
        // between two items, so the items must not be interleaved.
        v.sort_by(|a, b| {
            a.item
                .cmp(&b.item)
                .then(b.peak().abs().cmp(&a.peak().abs()))
                .then(a.faction.cmp(&b.faction))
        });
        Ok(v)
    }
}

impl Store {
    pub fn quests(&self) -> Result<Vec<QuestView>> {
        // Every predicate here has to bind `$2`, since the caller always
        // supplies one. No quest has an empty name, so this selects all of
        // them while keeping the parameter count honest.
        self.quests_where("q.name_key <> $1", "")
    }

    pub fn quest(&self, name: &str) -> Result<Option<QuestView>> {
        Ok(self
            .quests_where("q.name_key = $1", &key(name))?
            .into_iter()
            .next())
    }

    /// Quests that ask for a given item, keyed on the item's base name so a
    /// graded copy still answers "what wants this".
    pub fn quests_for_item(&self, item: &str) -> Result<Vec<QuestView>> {
        self.quests_where(
            "q.name_key IN (SELECT name_key FROM quest_items
                             WHERE base_key = $1)",
            &base_key(item),
        )
    }

    /// Quests that hand this item over.
    ///
    /// The reward is a plain sentence on the quest, because plenty of them
    /// are not items at all — "Unlocks the Iksar race" — so this matches the
    /// whole of it against the item's key and lets the prose ones fall
    /// through. 76 of the 97 named rewards are items with a page, and until
    /// now the traffic went one way: a quest linked to what it gives, and the
    /// item said nothing about where it comes from.
    /// Quests that give this item.
    ///
    /// A reward can name more than one — "Windhowl, Spirit Render" is a
    /// choice of two weapons — so a piece of the list counts as well as the
    /// whole of it. Matching the whole string alone meant both those pages
    /// said nothing about where the weapon comes from.
    ///
    /// The caller only ever asks about an item that has a page, which is what
    /// keeps this from splitting a name that merely contains a comma:
    /// "Aldryn, Blade of the Ocean" is one sword and neither half of it is an
    /// item here, so neither half can ask.
    pub fn quests_rewarding(&self, item: &str) -> Result<Vec<QuestView>> {
        self.quests_where(
            "(lower(trim(q.reward)) = $1
              OR ',' || replace(lower(trim(q.reward)), ', ', ',') || ','
                 LIKE '%,' || $1 || ',%')",
            &base_key(item),
        )
    }

    /// Quests that claim to complete a given achievement.
    ///
    /// The other half of the link a quest page already draws. An achievement
    /// is where somebody lands from the list or from a creature's "counts
    /// toward", and until now it could not say that a walkthrough for it
    /// exists two clicks away.
    pub fn quests_completing(&self, achievement: &str) -> Result<Vec<QuestView>> {
        self.quests_where(
            &format!("{} = $1", sql_key("q.achievement")),
            &key(achievement),
        )
    }

    pub fn quests_in_zone(&self, zone: &str) -> Result<Vec<QuestView>> {
        self.quests_where("q.zone_key = $1", &key(zone))
    }

    pub(crate) fn quests_where(&self, pred: &str, arg: &str) -> Result<Vec<QuestView>> {
        /// The lowest value any contributor actually gave for a text column.
        ///
        /// `NULLIF` turns "" into NULL and an aggregate skips NULLs, so a row
        /// that says nothing no longer outranks one that does. Back to "" when
        /// every row was silent, because the caller reads a `String`.
        fn said(col: &str) -> String {
            format!("COALESCE(MIN(NULLIF({col}, '')), '')")
        }
        /// The same, for a column holding a JSON list.
        ///
        /// Empty is `[]` here, not "", and it happened to sort *after* a
        /// filled list -- every JSON array's second byte is `"` and `"` is
        /// below `]` -- so these were right by luck. Said out loud they stay
        /// right for a reason.
        fn listed(col: &str) -> String {
            format!("COALESCE(MIN(NULLIF({col}, '[]')), '[]')")
        }

        let sql = format!(
            // `said` and `listed` rather than a bare MIN, because in SQLite
            // the empty string sorts before every other, so a contributor who
            // said nothing about a field erased what another had said about
            // it. Five of the six `Potential of the Void` weeklies lost their
            // giver, their zone and their reward that way -- each had a
            // hand-written row naming all three, and two or three parsed task
            // rows that could not know any of them, and the blank won every
            // time. The sixth looked right only because nobody else had
            // logged it.
            //
            // Silence is not a claim. What is left is still "pick one" where
            // two contributors say different things, which is the behaviour
            // this always had; the change is only that a contributor has to
            // have said something to be picked.
            "SELECT MIN(name), {g}, {z}, {c}, {sta},
                    {st}, {it}, {rw}, {nt}, {dl},
                    MIN(source), MAX(updated), COUNT(DISTINCT contributor),
                    MAX(task), MAX(weekly), {ach}, {coin}, {oneof},
                    -- The editorial mark, not the bundle's column. A
                    -- contributor's own claim is what the column held and it
                    -- is not what this means: the mark says somebody sat down
                    -- with the page and the game and found it right.
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'quest-verified' AND p.key = q.name_key),
                    EXISTS (SELECT 1 FROM published p
                             WHERE p.kind = 'quest-draft' AND p.key = q.name_key)
             FROM quests q WHERE {pred}{gate}
             GROUP BY q.name_key ORDER BY MIN(name), q.name_key",
            gate = self.published_only(),
            g = said("giver"),
            z = said("zone"),
            c = said("classes"),
            sta = said("start"),
            rw = said("reward"),
            nt = said("notes"),
            ach = said("achievement"),
            coin = said("reward_coin"),
            oneof = said("reward_one_of"),
            st = listed("steps"),
            it = listed("items"),
            dl = listed("dialogue"),
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut v = stmt
            .query_map(&params![arg], |r| {
                let json =
                    |s: String| -> Vec<String> { serde_json::from_str(&s).unwrap_or_default() };
                fn obj<T: serde::de::DeserializeOwned>(s: Option<String>) -> Option<T> {
                    let s = s?;
                    if s.trim().is_empty() {
                        return None;
                    }
                    serde_json::from_str(&s).ok()
                }
                Ok(QuestView {
                    name: r.get(0)?,
                    giver: r.get(1)?,
                    zone: r.get(2)?,
                    classes: split_zones(&r.get::<_, String>(3)?),
                    start: r.get(4)?,
                    steps: json(r.get(5)?),
                    items: json(r.get(6)?),
                    reward: r.get(7)?,
                    notes: r.get(8)?,
                    dialogue: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
                    source: r.get(10)?,
                    updated: r.get(11)?,
                    contributors: r.get::<_, i64>(12)? as u64,
                    task: r.get::<_, i64>(13)? != 0,
                    weekly: r.get::<_, i64>(14)? != 0,
                    achievement: r.get::<_, Option<String>>(15)?.unwrap_or_default(),
                    // Unreadable JSON reads as nothing said rather than as a
                    // panic: the column is written by the ingest and could
                    // hold anything an older bundle put there.
                    reward_coin: obj(r.get::<_, Option<String>>(16)?),
                    reward_one_of: json(r.get::<_, Option<String>>(17)?.unwrap_or_default()),
                    verified: r.get::<_, i64>(18)? != 0,
                    draft: r.get::<_, i64>(19)? != 0,
                    achievement_points: 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // A claimed achievement is only shown when the client's own table has
        // exactly one by that name. A typo, or a name shared by two, reads as
        // no link rather than as a link to the wrong thing — the same rule the
        // spell and item lookups use, for the same reason.
        for q in &mut v {
            if q.achievement.is_empty() {
                continue;
            }
            let found: Option<(String, i64, i64)> = self
                .conn
                .query_row(
                    "SELECT MIN(name), MIN(points), COUNT(*)
                     FROM achievement_catalogue WHERE name = $1",
                    &params![q.achievement],
                    |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                            r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                            r.get(2)?,
                        ))
                    },
                )
                .optional()?;
            match found {
                Some((name, points, 1)) => {
                    q.achievement = name;
                    q.achievement_points = points;
                }
                _ => q.achievement.clear(),
            }
        }
        Ok(v)
    }
}
