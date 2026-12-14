//! What the site wants photographed: items short of facts or an icon.
//! Moved out of store/items.rs by EQLDB-204.

use super::*;

/// The three-letter form the tooltips use, given the spell file's spelling.
pub fn abbrev_class(class: &str) -> &'static str {
    match class {
        "Warrior" => "WAR",
        "Cleric" => "CLR",
        "Paladin" => "PAL",
        "Ranger" => "RNG",
        "Shadowknight" => "SHD",
        "Druid" => "DRU",
        "Monk" => "MNK",
        "Bard" => "BRD",
        "Rogue" => "ROG",
        "Shaman" => "SHM",
        "Necromancer" => "NEC",
        "Wizard" => "WIZ",
        "Magician" => "MAG",
        "Enchanter" => "ENC",
        "Beastlord" => "BST",
        "Berserker" => "BER",
        _ => "unknown",
    }
}

/// One item a capture pass has a reason to photograph.
///
/// The reason is on the row rather than implied by which list it came in,
/// because the two gaps are independent and a caller cares which: an item can
/// have a photographed tooltip and no icon picked from it, and that is a
/// different job from going and finding the thing.
#[derive(Debug, Clone, serde::Serialize)]
pub struct WantedItem {
    pub name: String,
    /// The site's own slug, so a caller can open the page it belongs to.
    pub slug: String,
    /// `tooltip`, `base`, `icon`, `lore`, or a combination. Never empty — a
    /// row that needed nothing would not be here.
    ///
    /// `lore` is the narrowest of the four and the only one that can be asked
    /// for at all: it needs somebody to have *recorded* that the item has a
    /// Lore tab. Until a reading carries `has_lore_tab`, an item with no lore
    /// is indistinguishable from an item that has none to give, and this list
    /// says nothing about it rather than guessing.
    ///
    /// `base` is the gap the zone cards on the board call "have +3, need
    /// base": the item is on file, but only at a grade. That is not the same
    /// as never having been photographed and it is not nothing, because a
    /// graded reading carries an unknown amount of within-grade progress —
    /// the base rung is the only one that does not. It was invisible here
    /// until 3 September, since `facts` counts readings at any grade, and 92
    /// items had it.
    pub needs: Vec<&'static str>,
    /// How many have been looted. The whole reason this list is ordered:
    /// something seen two hundred times is worth a detour and something seen
    /// once is worth noting, and a capture pass with an hour to spend wants
    /// to know which is which.
    pub seen: u64,
    /// Where it has been seen, most-looted first. Empty for an item known
    /// only from a recipe or an inventory dump, which is a real answer —
    /// nothing on file says where to find it.
    pub zones: Vec<String>,
    /// What drops it, or who sells it. Same order, same caveat.
    pub sources: Vec<String>,
    /// The subset of `sources` that are merchants rather than mobs.
    ///
    /// A separate list rather than a flag per source, because the caller's
    /// question is "is there a shop for this" and answering it should not
    /// mean walking a list and testing each entry.
    ///
    /// Worth telling apart at all because the two are different errands. A
    /// mob is a fight in a place, and what you get is what it happens to
    /// drop; a merchant has the item on the counter, at a known spot, and
    /// will still have it tomorrow. For a capture pass that wants pictures
    /// rather than loot, a merchant is strictly the better trip -- and until
    /// this list existed the two arrived merged into one array of names with
    /// nothing to tell a reader which was which.
    pub sold_by: Vec<String>,
    /// Where an item that needs an icon stands: `none` (nothing ranked),
    /// `ranked` (a ranking clear of the bar, waiting in the review queue) or
    /// `below_bar` (ranked, but not clearly, also in the queue). Absent when
    /// the item needs no icon. Set by the web handler, which holds the site
    /// database the rankings live in; `None` from here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_state: Option<&'static str>,
    /// The item's base key, for joining. Not part of the answer.
    #[serde(skip)]
    pub key: String,
}

/// An item with no icon, and what is known about how it might get one.
///
/// The working list behind `/admin/item-icons`. `items_wanted` already
/// reports the same gap as one line of a capture plan --- go and photograph
/// these --- but that is the wrong errand for an icon: the sprite is sitting
/// in `assets/items/` already and what is missing is somebody saying which
/// one. This row carries the two things that decide whether it is worth
/// saying by hand.
#[derive(Debug, Clone, Serialize)]
pub struct IconWantRow {
    pub item: String,
    pub base_key: String,
    /// How many have been looted, which is the order. Same reason as
    /// [`WantedItem::seen`]: something looted two hundred times is worth a
    /// minute and something looted once is not.
    pub looted: u64,
    /// An item id somebody has on file for it, where there is one.
    ///
    /// Load-bearing rather than decorative. A loot filter *states* an icon
    /// per id, and that path already accounts for 1,283 of production's 2,077
    /// icons at a score of exactly 1.0 --- so a row with an id is one a
    /// future export may well fill in for nothing, and picking it by hand is
    /// work that a file was going to do. A row with no id has no such
    /// prospect and is the one worth the click.
    pub item_id: Option<i64>,
    /// Whether anybody has photographed a tooltip of it.
    ///
    /// Where nobody has, there is no crop, so the matcher has nothing to rank
    /// and the picker on the item page offers the number box and the sheet
    /// grid and no shortlist. That is not a fault in the picker; it is the
    /// reason the loot-filter column above matters.
    pub photographed: bool,
}

impl Store {
    /// Every item the site publishes that has no icon at all.
    ///
    /// The same gap `items_wanted` reports as `needs: ["icon"]`, asked on its
    /// own and answered with what an icon-picking pass needs rather than what
    /// a capture pass needs. Gated by `item_keys` for the reason
    /// [`Store::items_wanted`] gives: an item whose only evidence is an
    /// unpublished recipe is a draft, and giving one an icon would be
    /// decorating a claim the site does not make.
    pub fn items_wanting_an_icon(&self) -> Result<Vec<IconWantRow>> {
        let mut stmt = self.conn.prepare(&self.icon_worklist_sql())?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok(IconWantRow {
                    base_key: r.get::<_, String>(0)?,
                    item: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    looted: r.get::<_, i64>(2)?.max(0) as u64,
                    item_id: r.get::<_, Option<i64>>(3)?,
                    photographed: r.get::<_, i64>(4)? != 0,
                })
            })?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The worklist's SQL, separately, so it can be printed and run by hand.
    ///
    /// Editor-gated pages are invisible to every automated check against
    /// production --- the gate that hides them from a reader hides them from
    /// the link checker too, which is how `/recipe-builder` reached
    /// PostgreSQL 500ing and nothing noticed. A query nobody can reach
    /// without a session is one to run through `psql` before shipping it.
    pub(crate) fn icon_worklist_sql(&self) -> String {
        let item_keys = keys::item_keys(&self.recipe_gate());
        let icon_k = keys::icon_key_sql("k");
        format!(
            "WITH keys(k) AS ({item_keys})
             SELECT k, {ITEM_NAME} AS name,
                    COALESCE((SELECT CAST(SUM(looted) AS BIGINT) FROM drops d
                               WHERE d.base_key = k), 0) AS looted,
                    (SELECT MIN(d.item_id) FROM item_ids d WHERE d.base_key = k),
                    EXISTS (SELECT 1 FROM item_facts f WHERE f.base_key = k)
               FROM keys
              WHERE NOT EXISTS (SELECT 1 FROM item_icons i WHERE i.base_key = {icon_k})
              ORDER BY looted DESC, name ASC"
        )
    }

    /// Every item the site knows about that has no tooltip reading, no icon,
    /// or neither.
    ///
    /// For a capture pass, and for a parser that wants to notice while it is
    /// running that the thing it just saw drop has never been photographed.
    /// The per-item form of this question was already answerable —
    /// `/api/item?name=` returns `facts: []` for an item nobody has shot — but
    /// only one item at a time, which is a request per drop in a loot-heavy
    /// zone.
    ///
    /// Gated exactly as the item pages are, by `item_keys`: an item whose only
    /// evidence is an unpublished recipe is a draft, and a list that sent
    /// somebody to photograph one would be sending them after a claim the site
    /// does not make.
    pub fn items_wanted(&self) -> Result<Vec<WantedItem>> {
        let item_keys = keys::item_keys(&self.recipe_gate());
        let icon_k = keys::icon_key_sql("k");
        let sql = format!(
            // The counts are named in the WHERE, so they have to be a
            // subquery's columns rather than this one's output names --
            // PostgreSQL does not let a WHERE see an alias the same SELECT
            // defines, and reaching for one is a SQLite habit.
            "WITH keys(k) AS ({item_keys}),
                  wanted AS (
                SELECT k,
                       {ITEM_NAME} AS name,
                       (SELECT COUNT(*) FROM item_facts f WHERE f.base_key = k) AS facts,
                       -- Readings at the base rung specifically. `tier` is
                       -- the grade: 0 is the ungraded item, 3 is `+3`. An
                       -- item with facts and no tier-0 fact is the
                       -- need-base line the capture cards carry.
                       (SELECT COUNT(*) FROM item_facts f
                         WHERE f.base_key = k AND f.tier = 0) AS base_facts,
                       (SELECT COUNT(*) FROM item_icons i WHERE i.base_key = {icon_k}) AS icons,
                       -- A Lore tab somebody recorded seeing, with no lore
                       -- text on any reading of the item. Both halves are
                       -- needed and neither is the other: `lore` empty on its
                       -- own is the ordinary case -- most items have no Lore
                       -- tab and never will -- and asking for those would put
                       -- the whole catalogue on the list. `has_lore_tab` is
                       -- what turns `we have no lore` into `there is lore
                       -- here and nobody has photographed it`.
                       --
                       -- Deliberately `IS TRUE` and not `IS NOT FALSE`: the
                       -- column is three-valued, and NULL means nobody has
                       -- looked. An item nobody has looked at is not a known
                       -- gap, and counting it as one would fill this list with
                       -- 2,170 items whose tabs are simply unrecorded.
                       --
                       -- `IS TRUE` rather than `= 1` because this SQL runs on
                       -- both engines and the column is INTEGER on SQLite but
                       -- BOOLEAN on PostgreSQL, where `= 1` is a type error.
                       (SELECT COUNT(*) FROM item_facts f
                         WHERE f.base_key = k AND f.has_lore_tab IS TRUE) AS lore_tabs,
                       (SELECT COUNT(*) FROM item_facts f
                         WHERE f.base_key = k
                           AND f.lore IS NOT NULL AND f.lore <> '') AS lore_texts,
                       COALESCE((SELECT CAST(SUM(looted) AS BIGINT) FROM drops d
                                  WHERE d.base_key = k), 0) AS looted
                  FROM keys
             )
             SELECT k, name, facts, base_facts, icons, lore_tabs, lore_texts, looted
               FROM wanted
              WHERE facts = 0 OR base_facts = 0 OR icons = 0
                 OR (lore_tabs > 0 AND lore_texts = 0)
              ORDER BY looted DESC, name ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        // Where to go, in two more passes rather than two correlated
        // subqueries per row: this is a whole-table question and asking it
        // once is cheaper than asking it 1,600 times.
        let mut zones: std::collections::HashMap<String, Vec<String>> = Default::default();
        let mut sources: std::collections::HashMap<String, Vec<String>> = Default::default();
        let mut sold_by: std::collections::HashMap<String, Vec<String>> = Default::default();
        {
            let mut q = self.conn.prepare(
                // A DISTINCT subquery, not `drop_places` directly. This is a
                // JOIN rather than an EXISTS, and `drop_places` holds one row
                // per server, mode and tier of a place -- so joining it raw
                // would count the same pairing several times and inflate
                // SUM(d.looted). Projected onto the four key columns it is
                // exactly what `drop_zones` used to be: 19,913 rows either
                // way, and `zone` is single-valued within a pairing (measured:
                // 0 groups carry two spellings).
                //
                // `z.zone`, not the folded key. The key is lowercase, so
                // reading it gave the API two spellings of the same kind of
                // thing -- `east commonlands` from a drop beside `Innothule
                // Swamp` from a vendor. `zone` carries no instance marker
                // here (0 rows do), so it is already the base name, spelled
                // the way a reader spells it.
                "SELECT d.base_key, MIN(z.zone), MIN(d.npc), CAST(SUM(d.looted) AS BIGINT)
                   FROM drops d
                   JOIN (SELECT DISTINCT contributor, item_key, npc_key, zone_key, zone
                           FROM drop_places) z
                     ON z.contributor = d.contributor
                                    AND z.item_key = d.item_key
                                    AND z.npc_key = d.npc_key
                  WHERE z.zone <> ''
                  GROUP BY d.base_key, z.zone_key, d.npc_key
                  -- The group's own key after the count, so two pairings
                  -- looted the same number of times are still in one order.
                  -- This list is read by the parser; an array that reorders
                  -- for no reason is churn in whatever it diffs.
                  ORDER BY SUM(d.looted) DESC, d.base_key, z.zone_key, d.npc_key
                  -- The group's own key after the count, so two pairings
                  -- looted the same number of times are still in one order.
                  -- This list is read by the parser; an array that reorders
                  -- for no reason is churn in whatever it diffs.",
            )?;
            let mut rows = q.query(&[])?;
            while let Some(r) = rows.next()? {
                let k: String = r.get(0)?;
                let (z, npc): (String, String) = (r.get(1)?, r.get(2)?);
                let zs = zones.entry(k.clone()).or_default();
                if !z.is_empty() && !zs.contains(&z) {
                    zs.push(z);
                }
                let ss = sources.entry(k).or_default();
                if !npc.is_empty() && !ss.contains(&npc) {
                    ss.push(npc);
                }
            }
        }
        {
            // A vendor is a place to photograph one too, and for an item that
            // never drops it is the only one.
            let mut q = self.conn.prepare(
                "SELECT base_key, MIN(zone), MIN(merchant) FROM vendors
                  WHERE zone <> '' GROUP BY base_key, merchant_key
                  ORDER BY base_key, merchant_key",
            )?;
            let mut rows = q.query(&[])?;
            while let Some(r) = rows.next()? {
                let k: String = r.get(0)?;
                let (z, m): (String, String) = (r.get(1)?, r.get(2)?);
                let zs = zones.entry(k.clone()).or_default();
                if !z.is_empty() && !zs.contains(&z) {
                    zs.push(z);
                }
                let ss = sources.entry(k.clone()).or_default();
                if !m.is_empty() && !ss.contains(&m) {
                    ss.push(m.clone());
                }
                // And again under the name that says it is a shop. Both
                // lists, not one or the other: `sources` is what the row
                // already showed and a caller reading it must keep seeing
                // every place the item comes from.
                let vs = sold_by.entry(k).or_default();
                if !m.is_empty() && !vs.contains(&m) {
                    vs.push(m);
                }
            }
        }

        Ok(rows
            .into_iter()
            .filter(|(_, name, _, _, _, _, _, _)| !name.is_empty())
            .map(
                |(k, name, facts, base_facts, icons, lore_tabs, lore_texts, looted)| {
                    let mut needs = Vec::new();
                    if facts == 0 {
                        needs.push("tooltip");
                    } else if base_facts == 0 {
                        // Exclusive with `tooltip`: an item nobody has shot at
                        // all needs a photograph, not a photograph of a
                        // particular rung, and saying both would send a caller
                        // looking for a distinction that is not there.
                        needs.push("base");
                    }
                    if icons == 0 {
                        needs.push("icon");
                    }
                    // Not exclusive with the others: an item can want its base
                    // rung photographed *and* its Lore tab, and they are two
                    // presses of the same trip rather than one errand that covers
                    // both. The capture pass wants to know it has to open the tab.
                    if lore_tabs > 0 && lore_texts == 0 {
                        needs.push("lore");
                    }
                    WantedItem {
                        // The *base* name's slug, which is what the item's page
                        // is addressed by: the grade is not part of an item's
                        // address, so `Blessed Champion Arrows +7` lives at
                        // /item/blessed_champion_arrows. Slugging the display
                        // name gave those five rows `..._7`, a 404 -- and they
                        // are exactly the rows the `base` gap adds, where the
                        // only reading on file is graded so the display name is
                        // the graded one.
                        slug: crate::slug::slug(&keys::base_key(&name)),
                        needs,
                        seen: looted.max(0) as u64,
                        zones: zones.remove(&k).unwrap_or_default(),
                        sources: sources.remove(&k).unwrap_or_default(),
                        sold_by: sold_by.remove(&k).unwrap_or_default(),
                        icon_state: None,
                        key: k.clone(),
                        name,
                    }
                },
            )
            .collect())
    }
}
