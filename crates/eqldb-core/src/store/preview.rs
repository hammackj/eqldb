//! What a stored bundle would do, computed without the importer's credential.
//!
//! # Why this is not `Store::ingest_dry`
//!
//! `ingest_dry` is the honest answer and the site cannot ask it. It runs the
//! whole ingest in a rolled-back transaction, which needs `INSERT` on
//! thirty-odd tables; `eqldb-web` connects as `eqldb_web`, which reads `game`
//! and writes eight named tables in it, and `postgres-setup.sh` says why in
//! as many words --- *what a bundle says is the importer's to write, and a
//! form on a page must not be able to reach it.*
//!
//! So this counts, with `SELECT`, what the document holds against what the
//! database holds. Two independent answers to the same question, which is a
//! property worth having rather than a duplication to apologise for: when the
//! page says +1,673 drops and the ingest says something else, one of them is
//! wrong and the operator finds out before the write instead of after.
//!
//! # What it does not answer
//!
//! What a complete bundle would *remove*. That comparison is per table on the
//! primary key, and the ingest does it inside the transaction that already
//! holds the rows --- see `SHRINK_SHARE`. Doing it here would be a second
//! implementation of the part that matters most, in the role least able to
//! check itself. The page says the ingest checks it, and the ingest refuses.

use super::*;

/// One section of the document, and what it lands on.
#[derive(Debug, Clone, Serialize)]
pub struct Section {
    /// What a reader calls it.
    pub label: &'static str,
    /// The table it lands in, so the page can be checked against the schema.
    pub table: &'static str,
    /// Rows in the document.
    pub carried: usize,
    /// Rows this contributor already holds there.
    pub held: usize,
}

/// A bundle, read and counted against the site.
#[derive(Debug, Clone, Serialize)]
pub struct BundlePreview {
    pub contributor: String,
    pub generator: String,
    pub generated_at: i64,
    /// Whether the ingest will replace this contributor's rows or merge.
    ///
    /// The single most important thing on the page, because it is the whole
    /// of the contract: true and their rows are re-laid from this document,
    /// false and nothing is removed.
    pub complete: bool,
    /// Everything the document carries, in one order, including the empty
    /// sections --- an empty section in a *complete* bundle is a statement
    /// that the table is empty, and hiding it would hide exactly that.
    pub sections: Vec<Section>,
    /// Item keys nothing on this site has ever mentioned, from anybody.
    pub new_items: Vec<String>,
    /// Creature keys likewise.
    pub new_creatures: Vec<String>,
    /// Zone keys likewise.
    pub new_zones: Vec<String>,
    /// What the bundle's zone roster would do to the site's, when it carries
    /// one. The roster is one list for the whole site, and an ingest replaces
    /// it wholesale (EQLDB-292), so these are site-wide, not per sender.
    pub roster: Option<RosterChange>,
    /// Logs in this document that somebody *else* already holds.
    ///
    /// The one thing on this page that is about a person rather than about
    /// the data, and the only signal that catches the failure `EQLDB-215`
    /// describes: one person, two machines, one name each, and the same logs
    /// on both. The site sums `looted` across contributors, so the same log
    /// arriving twice under two names doubles every count it produced --- and
    /// it does that whether the replace scope is the contributor or a
    /// contributor-and-install pair, because both machines really did state
    /// the same evidence.
    ///
    /// Empty is the ordinary case and is worth nothing to report. A row here
    /// is not proof of anything by itself: two people can play together and
    /// hold each other's logs is *not* a thing that happens --- a log is one
    /// client's own file --- but a shared upload key, a restored backup or a
    /// contributor renamed halfway through all produce it honestly. It is a
    /// question for the reviewer, not a refusal.
    pub shared_logs: Vec<SharedLog>,
}

/// Zones a roster adds and removes, by name, sorted.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RosterChange {
    pub carried: usize,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// One log two contributors both claim.
#[derive(Debug, Clone, Serialize)]
pub struct SharedLog {
    /// The prefix fingerprint. Two files with this id are the same log.
    pub id: String,
    pub character: String,
    pub server: String,
    /// Who else holds it, other than the sender.
    pub held_by: Vec<String>,
}

impl BundlePreview {
    pub fn carried(&self) -> usize {
        self.sections.iter().map(|s| s.carried).sum()
    }
    pub fn held(&self) -> usize {
        self.sections.iter().map(|s| s.held).sum()
    }
    /// The sections with something in them, for a page that has to be read.
    pub fn filled(&self) -> impl Iterator<Item = &Section> {
        self.sections.iter().filter(|s| s.carried > 0 || s.held > 0)
    }
}

/// Section, table, and how many rows the document carries in it.
///
/// A free function rather than a step inside `preview_bundle`, because two
/// callers need the same list and neither may compute its own. The inspector
/// reads it against what the site holds; the endpoint that receives a bundle
/// records it, holding no credential that could read `game` at all. A second
/// list would be a second answer to "what did this bundle carry", and the
/// page's own footnote --- *if these and the ingest disagree, one of them is
/// wrong and this is where it shows* --- would then be comparing two numbers
/// that were never meant to be the same one.
///
/// Every section appears whatever it carries, zero included: a section that
/// stops arriving is as much a finding as one that grows, and it can only be
/// seen if the zero is written down.
/// The reader's name for a table, from the same list the sections come from.
///
/// The queue knows a table name and nothing else --- what it holds is the
/// census, and a census is keyed on the table because the label is
/// presentation and has been reworded twice. This turns one back into the
/// other without a second list to keep in step.
pub fn label_for(table: &str) -> Option<&'static str> {
    carried_by(&Bundle::new("", 0))
        .into_iter()
        .find(|(_, t, _)| *t == table)
        .map(|(label, _, _)| label)
}

pub fn carried_by(b: &Bundle) -> Vec<(&'static str, &'static str, usize)> {
    // Section, table, and how many the document carries. The pairing is
    // the point: a reader who does not know the schema gets the label,
    // and a reader checking this against `INGEST_CLEARS` gets the table.
    let carried: &[(&'static str, &'static str, usize)] = &[
        ("logs", "logs", b.logs.len()),
        ("drops", "drops", b.drops.len()),
        (
            "drop places",
            "drop_places",
            b.drops.iter().map(|d| d.places.len()).sum(),
        ),
        ("kill tallies", "kills", b.kills.len()),
        ("vendor prices", "vendors", b.vendors.len()),
        ("creatures", "creatures", b.creatures.len()),
        // Melee is counted where it lives, on the creature profiles, and
        // it is the largest section of a log-derived bundle by a wide
        // margin -- 14,957 rows of the 40,449 in the first field bundle
        // this page was shown. Left out, the total under-reported that
        // document by 42%, which is worse than saying nothing: a reader
        // checking a suspicious bundle against the exporter's own count
        // finds two numbers and no reason for the gap.
        (
            "melee against creatures",
            "creature_melee",
            b.creatures.iter().map(|c| c.melee.len()).sum(),
        ),
        (
            "spells creatures cast",
            "creature_casts",
            b.creatures.iter().map(|c| c.casts.len()).sum(),
        ),
        ("recipes", "recipes", b.recipes.len()),
        (
            "observed combines",
            "observed_recipes",
            b.observed_recipes.len(),
        ),
        ("quests", "quests", b.quests.len()),
        ("achievements", "achievements", b.achievements.len()),
        ("AAs", "aa", b.aa.len()),
        ("AA observations", "aa_observed", b.aa_observed.len()),
        ("granted spells", "spell_grants", b.spell_grants.len()),
        ("skills", "skills_seen", b.skills.len()),
        ("abilities", "abilities", b.abilities.len()),
        ("tooltip readings", "item_facts", b.item_facts.len()),
        ("faction pairs", "faction_hits", b.faction_hits.len()),
        ("turn-ins", "turnins", b.turnins.len()),
        ("considered", "considers", b.considers.len()),
        // Per zone, not per item: the row count an ingest writes also
        // includes each zone's failure row, and the panel counts what the
        // ingest writes.
        ("foraged zones", "forage", b.forage.len()),
        ("spawn rules", "spawn_rules", b.spawn_rules.len()),
        ("item icons", "item_icons", b.item_icons.len()),
        ("map markers", "markers", b.markers.len()),
        ("creature spots", "creature_spots", b.spots.len()),
        ("books", "books", b.books.len()),
        (
            "book pages",
            "book_pages",
            b.books.iter().map(|k| k.pages.len()).sum(),
        ),
        ("raids", "raids", b.raids.len()),
        ("item ids", "item_ids", b.item_ids.len()),
        (
            "zone shortnames",
            "zone_shortnames",
            b.zone_shortnames.len(),
        ),
    ];
    carried.to_vec()
}

impl Store {
    /// Count a bundle against what the site holds.
    ///
    /// Read-only by construction: every statement here is a `SELECT`, so a
    /// page can call it under the web credential. See the module docs for
    /// what that costs.
    pub fn preview_bundle(&self, b: &Bundle) -> Result<BundlePreview> {
        let who = b.contributor.trim();
        anyhow::ensure!(
            !who.is_empty(),
            "a bundle with no contributor cannot be previewed"
        );

        let carried = carried_by(b);
        let mut sections = Vec::with_capacity(carried.len());
        for (label, table, n) in carried.iter().copied() {
            let held: i64 = self.conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE contributor = $1"),
                &params![who],
                |r| r.get(0),
            )?;
            sections.push(Section {
                label,
                table,
                carried: n,
                held: held.max(0) as usize,
            });
        }

        Ok(BundlePreview {
            contributor: who.to_string(),
            generator: b.generator.clone(),
            generated_at: b.generated_at,
            complete: b.complete,
            new_items: self.unknown_items(b)?,
            new_creatures: self.unknown_creatures(b)?,
            new_zones: self.unknown_zones(b)?,
            roster: self.roster_change(b)?,
            shared_logs: self.logs_somebody_else_holds(b, who)?,
            sections,
        })
    }

    /// The roster the bundle carries against the site's, or `None` when it
    /// carries none and the ingest leaves the roster alone.
    fn roster_change(&self, b: &Bundle) -> Result<Option<RosterChange>> {
        if b.zone_roster.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT zone_key, zone FROM zone_roster")?;
        let held: Vec<(String, String)> = stmt
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<_>>()?;
        let held_keys: std::collections::HashSet<&str> =
            held.iter().map(|(k, _)| k.as_str()).collect();
        let carried: std::collections::HashSet<String> = b
            .zone_roster
            .iter()
            .map(|z| crate::store::key(&z.zone))
            .collect();
        let mut added: Vec<String> = b
            .zone_roster
            .iter()
            .filter(|z| !held_keys.contains(crate::store::key(&z.zone).as_str()))
            .map(|z| z.zone.clone())
            .collect();
        let mut removed: Vec<String> = held
            .into_iter()
            .filter(|(k, _)| !carried.contains(k))
            .map(|(_, z)| z)
            .collect();
        added.sort();
        added.dedup();
        removed.sort();
        Ok(Some(RosterChange {
            carried: carried.len(),
            added,
            removed,
        }))
    }

    /// Logs in the document that another contributor already holds.
    ///
    /// The whole `logs` table is read rather than filtered by the bundle's
    /// ids: it is one row per log per contributor --- eight rows on the test
    /// box, tens on a busy site --- so a `WHERE id IN (...)` would build a
    /// parameter list to seek a table that fits in a page. The narrowing rule
    /// applies where the index is large and this one is not.
    fn logs_somebody_else_holds(&self, b: &Bundle, who: &str) -> Result<Vec<SharedLog>> {
        if b.logs.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare("SELECT id, contributor FROM logs")?;
        let held = stmt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<crate::store::db::Result<Vec<_>>>()?;

        let mut out = Vec::new();
        for l in &b.logs {
            let mut others: Vec<String> = held
                .iter()
                .filter(|(id, c)| id == &l.id && c != who)
                .map(|(_, c)| c.clone())
                .collect();
            if others.is_empty() {
                continue;
            }
            others.sort();
            others.dedup();
            out.push(SharedLog {
                id: l.id.clone(),
                character: l.character.clone(),
                server: l.server.clone(),
                held_by: others,
            });
        }
        Ok(out)
    }

    /// Item keys in the bundle that nothing on this site mentions.
    ///
    /// Against `ITEM_KEYS`, which is the site's own answer to *do we know
    /// this item* and is already the gate every item page uses. Comparing
    /// against `item_facts` alone would call an item new because nobody has
    /// photographed it, which is a different question and a much longer list.
    ///
    /// Keys, not names, so `Backpack*` and `Backpack` do not read as two
    /// items and an item split does not read as an arrival.
    fn unknown_items(&self, b: &Bundle) -> Result<Vec<String>> {
        let mut want: Vec<String> = Vec::new();
        want.extend(b.drops.iter().map(|d| crate::store::base_key(&d.item)));
        want.extend(b.vendors.iter().map(|v| crate::store::base_key(&v.item)));
        want.extend(b.item_facts.iter().map(|f| crate::store::base_key(&f.item)));
        self.unknown(want, ITEM_KEYS)
    }

    /// Creature keys in the bundle that nothing on this site mentions.
    ///
    /// Keyed the way the ingest keys them --- `creature_key`, which strips the
    /// leading article, and `identity()` for a profile, which prefers the
    /// key the parser already settled. Using `key` here instead reported
    /// every creature as new, because `a decaying skeleton` and
    /// `decaying skeleton` are the same creature and only one of them is
    /// what the table holds. Caught by the cross-engine test, which is the
    /// only one that ingests and then previews the same document.
    fn unknown_creatures(&self, b: &Bundle) -> Result<Vec<String>> {
        let mut want: Vec<String> = Vec::new();
        want.extend(
            b.creatures
                .iter()
                .map(|c| crate::store::creature_key(&c.identity())),
        );
        want.extend(b.drops.iter().map(|d| crate::store::creature_key(&d.npc)));
        want.extend(b.kills.iter().map(|k| crate::store::creature_key(&k.npc)));
        // Every kind of evidence that a creature exists, not just a profile.
        // A creature that has dropped something and never been considered has
        // no `creatures` row, and calling it new every time a bundle arrives
        // would make the number meaningless --- the same argument `ITEM_KEYS`
        // makes for a combine and a hand-in counting as proof of an item.
        self.unknown(
            want,
            "SELECT name_key FROM creatures
                            UNION SELECT npc_key FROM drops
                            UNION SELECT npc_key FROM kills
                            UNION SELECT creature_key FROM considers",
        )
    }

    /// Zone keys in the bundle that nothing on this site mentions.
    ///
    /// Only the places that become a `zone_key` row. `drops.zones` is a
    /// joined string on the drop itself rather than a place breakdown, and
    /// `not_a_zone` is applied for the same reason the ingest applies it ---
    /// "an area where the ground is scorched" is a log line, not a zone, and
    /// every bundle would report a handful of them as newly discovered.
    fn unknown_zones(&self, b: &Bundle) -> Result<Vec<String>> {
        let mut want: Vec<String> = Vec::new();
        for d in &b.drops {
            want.extend(
                d.places
                    .iter()
                    .filter(|p| !crate::store::not_a_zone(&p.zone))
                    .map(|p| crate::store::key(&p.zone)),
            );
        }
        want.extend(
            b.creatures
                .iter()
                .filter(|c| !crate::store::not_a_zone(&c.zone))
                .map(|c| crate::store::key(&c.zone)),
        );
        // The roster is the site's list of zones that exist; the other three
        // are zones something has actually been observed in. A zone new to
        // all four is one nobody has walked into.
        self.unknown(
            want,
            "SELECT zone_key FROM zone_roster
                            UNION SELECT zone_key FROM drop_places
                            UNION SELECT zone_key FROM creature_spots
                            UNION SELECT zone_key FROM zone_shortnames",
        )
    }

    /// The wanted keys the query does not return, sorted and deduplicated.
    ///
    /// The whole known set is read once rather than asked key by key: a
    /// bundle carrying 1,673 new drops would otherwise be 1,673 round trips,
    /// which on PostgreSQL is the difference between a page and a timeout.
    fn unknown(&self, want: Vec<String>, known: &str) -> Result<Vec<String>> {
        let mut want: Vec<String> = want.into_iter().filter(|k| !k.trim().is_empty()).collect();
        want.sort();
        want.dedup();
        if want.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(known)?;
        let have: std::collections::HashSet<String> = stmt
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<_>>()?;
        Ok(want.into_iter().filter(|k| !have.contains(k)).collect())
    }
}
