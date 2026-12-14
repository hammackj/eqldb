//! Raid kills, and the leaderboard built out of them.
//!
//! # What this is, and what it deliberately is not
//!
//! A raid kill is one boss killed once: when, at what difficulty, on which
//! build, how long it took and what you did in it. It arrives from the
//! parser's durable history — `boss_kills` in `~/.config/eqlparser/history.db`
//! — which is the only place the whole record survives. The log a kill was
//! read out of is usually gone: `eqlog_Corwin_freeport.txt` on this machine
//! begins on 28 July and the kills begin on 31 May, so a third of them can
//! never be re-derived from a file.
//!
//! A raid kill is a record kept in order to be published: it names the
//! character who made it and nobody else. The per-event detail of the
//! encounter behind it -- who else was there, what each of them did -- is not
//! carried. The fight feature that stored that was removed on 13 Nov 2026
//! (EQLDB-192); hammackj: *"I do not plan to support uploading that stuff
//! now"*.
//!
//! # Why a kill is ranked within (boss, difficulty, solo) and never across
//!
//! Because the instance tier changes the fight, not the reward. Lady Vox reads
//! 31,753 health at solo tier 0 and 445,426 at group tier 4 — fourteen times —
//! so one "best time" column over all five tiers is a column that ranks the
//! easiest version first and calls it a record. Every ordering here groups on
//! the tier before it sorts, and `solo` is in the grouping for the same
//! reason: a group kill and a solo kill are not the same attempt. Every row on
//! file today is solo, which is precisely why the column is carried rather
//! than assumed — the first group kill must not quietly join the ranking.

use anyhow::Result;

use super::db::{self, DbRow, Optional as _, Val};
use super::Store;
use crate::db_params as params;
use serde::{Deserialize, Serialize};

/// One kill as the export writes it.
///
/// Deserialised here rather than in the CLI: a raid kill is a thing the
/// database holds, and two definitions of the same shape drift apart.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RaidKillDoc {
    pub character: String,
    pub server: String,
    pub at: i64,
    /// The bestiary's spelling, resolved by the exporter. `Innoruuk, the
    /// Prince of Hate`, never `Innoruuk` — see [`RaidKillFile`].
    pub boss: String,
    #[serde(default)]
    pub difficulty: i64,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub build: String,
    /// The finished encounter's length. See the `duration` column comment in
    /// `store/schema.rs`: this is deliberately not the parser's own figure.
    #[serde(default)]
    pub duration: i64,
    /// What the parser claimed, kept so the disagreement stays inspectable.
    #[serde(default)]
    pub parser_seconds: i64,
    #[serde(default)]
    pub your_damage: i64,
    #[serde(default)]
    pub your_dps: f64,
    #[serde(default)]
    pub enc_start: i64,
    #[serde(default)]
    pub enc_end: i64,
    #[serde(default)]
    pub enc_title: String,
    #[serde(default)]
    pub total_damage: i64,
    #[serde(default)]
    pub enc_kills: i64,
    #[serde(default)]
    pub deaths: i64,
}

/// The document `eqldb-ingest --raid-kills` reads.
///
/// The whole record every time, not a delta. The parser's history is the
/// source of truth and it is small — 197 rows after four months — so an
/// export states what there is and the ingest replaces what it covers. A
/// delta would need a watermark, and a watermark is a thing that can be wrong.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RaidKillFile {
    /// Which character and server the export covered, so the ingest can
    /// replace exactly that and leave another character's kills alone.
    ///
    /// Stated by the exporter rather than inferred from the rows, because
    /// "this export found no kills for Corwin" and "this export was not about
    /// Corwin" are different facts and only the first one should delete
    /// anything. An empty list means: replace nothing, add what is here.
    #[serde(default)]
    pub covers: Vec<RaidKillScope>,
    #[serde(default)]
    pub kills: Vec<RaidKillDoc>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct RaidKillScope {
    pub character: String,
    pub server: String,
}

/// What the parser calls a boss, and what the bestiary calls it.
///
/// # Why this is stated and not matched
///
/// Because a fuzzy match here is a wrong row that nobody ever sees. The
/// parser's `TRACKED_BOSSES` names `Innoruuk`; `assets/raids.json` names
/// `Innoruuk, the Prince of Hate`, and says in its own note exactly why —
/// so the loot, the kills and the health on the page come from a join that
/// cannot silently miss. A prefix match would reconcile those two and would
/// also cheerfully reconcile `Phinigel Autropos` with `Phinigel Autropos pet`,
/// which is a different creature and a kill that does not count.
///
/// Six entries because there are six raid bosses. A seventh arriving is a
/// line here, not a cleverer rule: [`SavedRaidKills::unknown_bosses`] names
/// anything that falls through, and the ingest prints it.
///
/// The left-hand side is the parser's spelling; the right is the bestiary's.
/// Where they agree the row is still listed, so that the list is the whole
/// answer rather than the exceptions to an unwritten one.
pub const BOSS_NAMES: &[(&str, &str)] = &[
    ("Innoruuk", "Innoruuk, the Prince of Hate"),
    ("Cazic-Thule", "Cazic-Thule"),
    ("Lord Nagafen", "Lord Nagafen"),
    ("Lady Vox", "Lady Vox"),
    ("Master Yael", "Master Yael"),
    ("Phinigel Autropos", "Phinigel Autropos"),
];

/// The bestiary's spelling for a boss the parser named, or the name unchanged.
///
/// Unchanged rather than `None`: a kill of a boss nobody has listed still
/// happened, and dropping it would be the one outcome worse than filing it
/// under an unjoinable name. The ingest reports it instead.
pub fn bestiary_name(parser_name: &str) -> &str {
    BOSS_NAMES
        .iter()
        .find(|(from, _)| from.eq_ignore_ascii_case(parser_name.trim()))
        .map(|(_, to)| *to)
        .unwrap_or(parser_name)
}

/// What an ingest did, for the line it prints.
#[derive(Debug, Clone, Default)]
pub struct SavedRaidKills {
    pub stored: usize,
    pub replaced: usize,
    /// Kills whose boss is in no raid on file, by name. Stored anyway — the
    /// kill happened — but worth saying, because it almost always means
    /// `assets/raids.json` and the exporter's map have drifted apart.
    pub unknown_bosses: Vec<String>,
}

impl Store {
    /// Store an export of raid kills, replacing what it covers.
    ///
    /// # Why this replaces rather than merges
    ///
    /// Because the parser's history is the whole record and this database is a
    /// copy of it. A merge would leave a kill here that the parser has since
    /// corrected — the build label improves on a re-parse, which is exactly
    /// what `put_kills` over there is written to allow — and there would be no
    /// way to tell the stale row from a good one.
    ///
    /// It replaces only within `covers`. An export of Corwin on freeport must
    /// not empty Merrick's kills, and an export that names no scope deletes
    /// nothing at all: an empty declared source is a delete, and that is a
    /// mistake this codebase has made before.
    ///
    /// A file that names the test server anywhere is refused whole, for the
    /// reason [`super::ingest::UNPLAYED_SERVERS`] gives: what was played there
    /// may never ship.
    pub fn put_raid_kills(&mut self, file: &RaidKillFile) -> Result<SavedRaidKills> {
        let unplayed = |server: &str| {
            super::ingest::UNPLAYED_SERVERS.contains(&server.trim().to_lowercase().as_str())
        };
        let named = file.covers.iter().map(|c| &c.server);
        let mut named = named.chain(file.kills.iter().map(|k| &k.server));
        if let Some(server) = named.find(|s| unplayed(s)) {
            anyhow::bail!(
                "this file names the {server} server, and nothing played there \
                 reaches the site. Nothing was stored."
            );
        }
        for k in &file.kills {
            if k.character.trim().is_empty() || k.server.trim().is_empty() {
                anyhow::bail!(
                    "a kill of {} names no character or no server. The key is \
                     built from both, so it has nowhere to live.",
                    if k.boss.is_empty() {
                        "(no boss)"
                    } else {
                        &k.boss
                    }
                );
            }
            if k.boss.trim().is_empty() {
                anyhow::bail!(
                    "a kill at {} on {} names no boss. A kill of nothing is not \
                     a row this table can hold.",
                    k.at,
                    k.server
                );
            }
        }

        // Which bosses the site actually knows, so the ingest can say when the
        // exporter's map and `assets/raids.json` have drifted. Read before the
        // transaction because it is a question about existing data, and the
        // answer does not change under the write.
        let known: std::collections::HashSet<String> = self
            .conn
            .prepare("SELECT DISTINCT creature_key FROM raid_encounters")?
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<db::Result<Vec<_>>>()?
            .into_iter()
            .collect();

        let mut unknown_bosses: Vec<String> = Vec::new();
        let mut replaced = 0usize;

        let tx = self.conn.transaction()?;
        for scope in &file.covers {
            replaced += tx.execute(
                "DELETE FROM raid_kills WHERE character = $1 AND server = $2",
                &params![scope.character, scope.server],
            )?;
        }
        for k in &file.kills {
            // Reconciled here, on the way in, and once. The alternative was a
            // page that joins on a name and quietly shows an empty raid.
            let boss = bestiary_name(&k.boss).to_string();
            // Read from the zone line rather than taken from the export's
            // `solo` flag, for the reason the `mode` column comments give.
            //
            // An empty zone stays empty rather than parsing. `Zone::parse("")`
            // is `Mode::Open` -- correct for a name with no marker, since the
            // open world is what an unmarked zone *is* -- but an absent zone
            // line is not an unmarked zone name, and two kills on file have
            // one. Filing those as open world would be the same mistake in
            // miniature: a positive claim read out of a missing field.
            let mode = if k.zone.trim().is_empty() {
                ""
            } else {
                eqlparser_core::zone::Zone::parse(&k.zone).mode.as_str()
            };
            let boss_key = crate::store::key(&boss);
            if !known.contains(&boss_key) && !unknown_bosses.contains(&boss) {
                unknown_bosses.push(boss.clone());
            }
            // `ON CONFLICT` rather than SQLite's `INSERT OR REPLACE`, which
            // PostgreSQL does not have. Every other upsert in this store is
            // written this way for the same reason; see `store/ingest.rs`.
            //
            // Reachable even after the DELETE above: a hand-made export can
            // name the same kill twice, and the second one should correct the
            // first rather than abort the whole ingest.
            tx.execute(
                "INSERT INTO raid_kills
                 (character, server, at, boss, boss_key, difficulty, solo, mode,
                  zone, build, duration, parser_seconds, your_damage, your_dps,
                  enc_start, enc_end, enc_title, total_damage, enc_kills,
                  deaths)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)
                 ON CONFLICT (character, server, at, boss_key) DO UPDATE SET
                     boss = excluded.boss,
                     difficulty = excluded.difficulty,
                     solo = excluded.solo,
                     mode = excluded.mode,
                     zone = excluded.zone,
                     build = excluded.build,
                     duration = excluded.duration,
                     parser_seconds = excluded.parser_seconds,
                     your_damage = excluded.your_damage,
                     your_dps = excluded.your_dps,
                     enc_start = excluded.enc_start,
                     enc_end = excluded.enc_end,
                     enc_title = excluded.enc_title,
                     total_damage = excluded.total_damage,
                     enc_kills = excluded.enc_kills,
                     deaths = excluded.deaths",
                &params![
                    k.character,
                    k.server,
                    k.at,
                    boss,
                    boss_key,
                    k.difficulty,
                    k.solo as i64,
                    mode,
                    k.zone,
                    k.build,
                    k.duration,
                    k.parser_seconds,
                    k.your_damage,
                    k.your_dps,
                    k.enc_start,
                    k.enc_end,
                    k.enc_title,
                    k.total_damage,
                    k.enc_kills,
                    k.deaths
                ],
            )?;
        }
        tx.commit()?;
        Ok(SavedRaidKills {
            stored: file.kills.len(),
            replaced,
            unknown_bosses,
        })
    }
}

/// One attempt, as a page shows it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RaidKill {
    pub character: String,
    pub server: String,
    pub at: i64,
    pub boss: String,
    pub boss_key: String,
    pub difficulty: i64,
    /// What the parser's `is_solo_zone` said. Provenance only — [`Self::mode`]
    /// is what anything on a page should group or filter by.
    pub solo: bool,
    /// `open`, `solo`, `group` or `instance`, through `Zone::parse`.
    ///
    /// `instance` means the client stated a tier and not a mode, which is a
    /// third answer and not a synonym for `group`. Nothing ranks an `instance`
    /// kill against a `solo` one, and no page calls it a group kill.
    pub mode: String,
    /// The instance as the client wrote it: `Nagafen's Lair - Solo 4 (Refined)`.
    pub zone: String,
    /// The same place with the instance marker taken off, through
    /// [`Zone::parse`](eqlparser_core::zone::Zone::parse) — the one
    /// implementation of that rule, shared with every other zone-aware page.
    ///
    /// Derived here rather than stored, and both are kept rather than one: the
    /// tier is part of the row's identity and belongs in `zone`, while a
    /// heading over five tiers of kills needs the place without it. A heading
    /// carrying one kill's tier would label the whole table with it.
    pub zone_base: String,
    pub build: String,
    pub duration: i64,
    pub parser_seconds: i64,
    pub your_damage: i64,
    pub your_dps: f64,
    pub enc_start: i64,
    pub enc_end: i64,
    pub enc_title: String,
    pub total_damage: i64,
    pub enc_kills: i64,
    pub deaths: i64,
    /// Where this attempt sits among your kills of the same boss at the same
    /// difficulty: 1 is your best. Filled by the queries that rank.
    pub rank: usize,
    /// How many attempts it was ranked against. A first place out of one is
    /// not the same claim as a first place out of twelve, and a page that
    /// prints "best" without this is making the louder of the two.
    pub of: usize,
}

impl RaidKill {
    /// How long the boss took, in seconds: engage to death.
    ///
    /// # Why this and not `duration`
    ///
    /// Three numbers describe this fight and none of them is obviously the
    /// one. `parser_seconds` is what the parser recorded, and it is often a
    /// snapshot taken while the fight was still running -- 23 of 152 kills on
    /// freeport, and the shortest figure for every single boss. `duration` is
    /// the finished encounter, which is honest but includes whatever was still
    /// being killed after the boss fell. This is the span from the fight
    /// starting to the boss dying, which is the question a leaderboard is
    /// actually asking.
    ///
    /// # Why there is no fallback
    ///
    /// It returns 0 — unmeasured — rather than falling back to `duration` or
    /// `parser_seconds` when there is no real span behind the row, and the
    /// rankers read 0 as "cannot be placed" rather than "instant".
    ///
    /// The row that made the case is a Cazic-Thule kill on 22 August. The
    /// parser matched it to a placeholder titled `Unknown encounter` spanning
    /// one second, with no damage recorded on either side, and both `duration`
    /// and `parser_seconds` came out as 1. Either fallback would have put a
    /// one-second Cazic-Thule at the top of that tier — which is the exact
    /// artefact this whole measurement was changed to avoid, arriving by the
    /// back door. A kill nothing can time is worth showing and is not worth
    /// ranking.
    pub fn seconds(&self) -> i64 {
        if self.enc_start > 0 && self.at > self.enc_start {
            self.at - self.enc_start
        } else {
            0
        }
    }

    /// Whether this attempt is eligible to set a record.
    ///
    /// Two ways to fail, and they are the same kind of failure: the record
    /// does not support the claim. A kill with no measurable span cannot be
    /// timed (see [`Self::seconds`]), and a kill whose zone line never said
    /// which mode it was cannot be compared with one that did — `instance`
    /// means the client stated a tier and not a mode, and reading that as
    /// solo would be inventing the fact that makes the comparison legal.
    ///
    /// Three of the 152 kills on file are `instance`. They still appear, they
    /// are still counted, and they are still ranked within their own mode;
    /// what they may not do is take a cell's best time away from a kill that
    /// is known to be comparable.
    pub fn ranks(&self) -> bool {
        self.seconds() > 0 && (self.mode == "solo" || self.mode == "group" || self.mode == "open")
    }

    /// Whether the parser's own figure disagrees with the fight it names.
    ///
    /// Not a rounding difference: the threshold is a full ten seconds, which
    /// is far outside the one-second resolution the log has. A page showing
    /// this is saying "the recorded figure was captured mid-fight", which is a
    /// fact about the record rather than about the fight.
    pub fn parser_disagrees(&self) -> bool {
        self.parser_seconds > 0 && (self.seconds() - self.parser_seconds).abs() >= 10
    }
}

/// One cell of the leaderboard: a build's record against a boss at a tier.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RaidRecord {
    pub boss: String,
    pub boss_key: String,
    pub difficulty: i64,
    pub build: String,
    pub kills: usize,
    /// The fastest kill, in seconds, and when it happened — so the cell can
    /// link to the attempt rather than just asserting a number.
    ///
    /// Zero where nothing in the cell may set a record.
    pub best_seconds: i64,
    /// What that attempt actually took, whether or not it may set a record.
    ///
    /// The two differ exactly when the fastest attempt is one the ranking
    /// will not have — a kill whose zone line never said solo or group. The
    /// cell needs both: `best_seconds` decides whether a record stands, and
    /// this decides whether the cell may print a dash. A measured 2m 17s
    /// shown as "—" is the page claiming it does not know something it does.
    pub best_measured: i64,
    pub best_at: i64,
    pub median_seconds: i64,
    /// Attempts in this cell that may not set a record: untimed, or of a mode
    /// the client never stated. Counted so the page can say why a cell holds
    /// four kills and no time.
    pub unranked: usize,
    /// How many of those have no clock at all, as opposed to a clock and no
    /// cohort. Both are "unranked" and they are not the same fact, and a cell
    /// that says only the first number has to describe the reason with an
    /// "either ... or". Both are real in the data on file: a Cazic-Thule kill
    /// matched only an `Unknown encounter` placeholder and has no time, while
    /// the T4 Innoruuk kill has 2m 17s and a zone line that never said solo.
    pub untimed: usize,
    pub best_dps: f64,
    pub first_at: i64,
    pub last_at: i64,
}

/// The whole grid, and what it is a grid of.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Leaderboard {
    /// Bosses in the order `raids.json` states, not alphabetically.
    pub bosses: Vec<String>,
    /// The difficulties actually on file, ascending. Not `0..=4` hard-coded:
    /// a tier nobody has fought is a column of dashes pretending to be data.
    pub difficulties: Vec<i64>,
    /// Builds, most kills first.
    pub builds: Vec<String>,
    pub records: Vec<RaidRecord>,
    /// Kills the scope excluded, and the builds that went with them. The page
    /// says this out loud: `exclude_servers` in `eqldb.json` holds `test`, and
    /// four of the nine builds on file have never fought anywhere else.
    pub excluded_kills: usize,
    pub excluded_builds: Vec<String>,
    pub total: usize,
}

impl Store {
    /// Every kill the site may show, newest first.
    ///
    /// `servers` empty means every server. Otherwise only those — which is how
    /// `exclude_servers` reaches this: the caller resolves the config into the
    /// list of servers that are allowed, because a store that read the config
    /// itself would be a store that could not be tested against a different
    /// one.
    pub fn raid_kills(&self, servers: &[String]) -> Result<Vec<RaidKill>> {
        let (clause, args) = server_filter(servers);
        let sql = format!(
            "SELECT k.character, k.server, k.at, k.boss, k.boss_key, k.difficulty,
                    k.solo, k.mode, k.zone, k.build, k.duration, k.parser_seconds,
                    k.your_damage, k.your_dps, k.enc_start, k.enc_end, k.enc_title,
                    k.total_damage, k.enc_kills, k.deaths
               FROM raid_kills k{clause}
              ORDER BY k.at DESC"
        );
        let rows = self
            .conn
            .prepare(&sql)?
            .query_map(&args, read_kill)?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rank_within_tier(rows))
    }

    /// One boss's kills, newest first, ranked within each tier.
    pub fn raid_kills_of(&self, boss_key: &str, servers: &[String]) -> Result<Vec<RaidKill>> {
        let (clause, mut args) = server_filter(servers);
        let joiner = if clause.is_empty() { " WHERE" } else { " AND" };
        args.push(Val::from(boss_key));
        let sql = format!(
            "SELECT k.character, k.server, k.at, k.boss, k.boss_key, k.difficulty,
                    k.solo, k.mode, k.zone, k.build, k.duration, k.parser_seconds,
                    k.your_damage, k.your_dps, k.enc_start, k.enc_end, k.enc_title,
                    k.total_damage, k.enc_kills, k.deaths
               FROM raid_kills k{clause}{joiner} k.boss_key = ${n}
              ORDER BY k.at DESC",
            n = args.len(),
        );
        let rows = self
            .conn
            .prepare(&sql)?
            .query_map(&args, read_kill)?
            .collect::<db::Result<Vec<_>>>()?;
        Ok(rank_within_tier(rows))
    }

    /// One attempt, by its address.
    ///
    /// Keyed on character, server and the moment of the kill, because that
    /// survives a rebuild of the database, so a link written down anywhere
    /// keeps working.
    pub fn raid_kill(&self, server: &str, character: &str, at: i64) -> Result<Option<RaidKill>> {
        let one = self
            .conn
            .query_row(
                "SELECT k.character, k.server, k.at, k.boss, k.boss_key, k.difficulty,
                        k.solo, k.mode, k.zone, k.build, k.duration, k.parser_seconds,
                        k.your_damage, k.your_dps, k.enc_start, k.enc_end,
                        k.enc_title, k.total_damage, k.enc_kills, k.deaths
                   FROM raid_kills k
                  WHERE k.server = $1 AND k.character = $2 AND k.at = $3",
                &params![server, character, at],
                read_kill,
            )
            .optional()?;
        let Some(mut k) = one else { return Ok(None) };

        // The rank is a fact about the cohort, not about the row, so it is
        // asked of the cohort. Same server scope as the row itself: ranking a
        // freeport kill against a test-server one would compare attempts the
        // leaderboard never shows side by side.
        let cohort = self.raid_kills_of(&k.boss_key, &[k.server.clone()])?;
        if let Some(found) = cohort
            .iter()
            .find(|c| c.at == k.at && c.character == k.character)
        {
            k.rank = found.rank;
            k.of = found.of;
        }
        Ok(Some(k))
    }

    /// The leaderboard grid.
    ///
    /// Built in Rust from the rows rather than in SQL, deliberately. The cell
    /// is "best time, and the attempt it came from, and how many attempts
    /// stood behind it" — which in SQL is a window function per column and a
    /// self-join to recover the row the MIN came from, against 200 rows. The
    /// whole table fits in memory many times over, and when it does not, the
    /// honest fix is a different feature rather than a cleverer query.
    pub fn leaderboard(&self, servers: &[String]) -> Result<Leaderboard> {
        let shown = self.raid_kills(servers)?;
        let all = self.raid_kills(&[])?;

        // The stated order, so Classic comes before Kunark and Innoruuk sits
        // where `raids.json` put it. A boss with kills but no raid on file
        // still appears — at the end, and the ingest will have said so.
        let ordered: Vec<(String, String)> = self
            .conn
            .prepare(
                "SELECT e.creature, e.creature_key
                   FROM raid_encounters e JOIN raids r ON r.raid_key = e.raid_key
                  ORDER BY r.sort_order, r.raid, e.seq",
            )?
            .query_map(&[], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<db::Result<Vec<_>>>()?;

        let mut bosses: Vec<String> = Vec::new();
        for (name, key) in &ordered {
            if shown.iter().any(|k| &k.boss_key == key) && !bosses.contains(name) {
                bosses.push(name.clone());
            }
        }
        for k in &shown {
            if !bosses.contains(&k.boss) {
                bosses.push(k.boss.clone());
            }
        }

        let mut difficulties: Vec<i64> = shown.iter().map(|k| k.difficulty).collect();
        difficulties.sort_unstable();
        difficulties.dedup();

        // Builds by how much they have actually done, so the widest column is
        // the one worth reading first.
        let mut by_build: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for k in &shown {
            *by_build.entry(k.build.as_str()).or_default() += 1;
        }
        let mut builds: Vec<String> = by_build.keys().map(|s| s.to_string()).collect();
        builds.sort_by(|a, b| {
            by_build[b.as_str()]
                .cmp(&by_build[a.as_str()])
                .then_with(|| a.cmp(b))
        });

        let mut records: Vec<RaidRecord> = Vec::new();
        for boss in &bosses {
            for &difficulty in &difficulties {
                for build in &builds {
                    let mut cell: Vec<&RaidKill> = shown
                        .iter()
                        .filter(|k| {
                            &k.boss == boss && k.difficulty == difficulty && &k.build == build
                        })
                        .collect();
                    if cell.is_empty() {
                        continue;
                    }
                    // Unrankable attempts last, not first. A kill nothing can
                    // time, or one whose mode the client never wrote down,
                    // sorts to the end rather than crowning the cell -- see
                    // `RaidKill::ranks`. Sorting either to the front would put
                    // the row that knows the least about itself on top.
                    cell.sort_by_key(|k| if k.ranks() { k.seconds() } else { i64::MAX });
                    let best = cell[0];
                    let ranked = cell.iter().filter(|k| k.ranks()).count();
                    // The median rather than the mean, because one attempt
                    // that went badly wrong drags a mean of five a long way
                    // and the median says what a run of it usually costs.
                    // Over the rankable ones only, for the same reason the
                    // best is.
                    let timed: Vec<i64> = {
                        let mut v: Vec<i64> = cell
                            .iter()
                            .filter(|k| k.ranks())
                            .map(|k| k.seconds())
                            .collect();
                        v.sort_unstable();
                        v
                    };
                    let median = timed.get(timed.len() / 2).copied().unwrap_or(0);
                    records.push(RaidRecord {
                        boss: boss.clone(),
                        boss_key: best.boss_key.clone(),
                        difficulty,
                        build: build.clone(),
                        kills: cell.len(),
                        // Zero where nothing in the cell may set a record, so
                        // the page shows a dash rather than a time it cannot
                        // stand behind.
                        best_seconds: if best.ranks() { best.seconds() } else { 0 },
                        best_measured: best.seconds(),
                        unranked: cell.len() - ranked,
                        untimed: cell.iter().filter(|k| k.seconds() <= 0).count(),
                        best_at: best.at,
                        median_seconds: median,
                        best_dps: cell.iter().map(|k| k.your_dps).fold(0.0, f64::max),
                        first_at: cell.iter().map(|k| k.at).min().unwrap_or(0),
                        last_at: cell.iter().map(|k| k.at).max().unwrap_or(0),
                    });
                }
            }
        }

        let shown_builds: std::collections::HashSet<&str> =
            shown.iter().map(|k| k.build.as_str()).collect();
        let mut excluded_builds: Vec<String> = all
            .iter()
            .filter(|k| !shown_builds.contains(k.build.as_str()))
            .map(|k| k.build.clone())
            .collect();
        excluded_builds.sort();
        excluded_builds.dedup();

        Ok(Leaderboard {
            bosses,
            difficulties,
            builds,
            records,
            excluded_kills: all.len() - shown.len(),
            excluded_builds,
            total: shown.len(),
        })
    }
}

/// `WHERE server IN (...)`, or nothing at all when the list is empty.
///
/// Empty means no filter rather than no rows, and the difference matters: a
/// site configured to exclude nothing must show everything, and an `IN ()` is
/// a syntax error in one dialect and an always-false in the other.
fn server_filter(servers: &[String]) -> (String, Vec<Val>) {
    if servers.is_empty() {
        return (String::new(), Vec::new());
    }
    let holes: Vec<String> = (1..=servers.len()).map(|n| format!("${n}")).collect();
    (
        format!(" WHERE k.server IN ({})", holes.join(", ")),
        servers.iter().map(Val::from).collect(),
    )
}

fn read_kill(r: &DbRow<'_>) -> db::Result<RaidKill> {
    let mut k = read_row(r)?;
    // Filled after the row is read rather than inside the literal, so the
    // parse happens once and reads as the derivation it is.
    k.zone_base = if k.zone.trim().is_empty() {
        String::new()
    } else {
        eqlparser_core::zone::Zone::parse(&k.zone).name
    };
    Ok(k)
}

fn read_row(r: &DbRow<'_>) -> db::Result<RaidKill> {
    Ok(RaidKill {
        character: r.get(0)?,
        server: r.get(1)?,
        at: r.get(2)?,
        boss: r.get(3)?,
        boss_key: r.get(4)?,
        difficulty: r.get(5)?,
        solo: r.get::<_, i64>(6)? != 0,
        mode: r.get(7)?,
        zone: r.get(8)?,
        zone_base: String::new(),
        build: r.get(9)?,
        duration: r.get(10)?,
        parser_seconds: r.get(11)?,
        your_damage: r.get(12)?,
        your_dps: r.get(13)?,
        enc_start: r.get(14)?,
        enc_end: r.get(15)?,
        enc_title: r.get(16)?,
        total_damage: r.get(17)?,
        enc_kills: r.get(18)?,
        deaths: r.get(19)?,
        rank: 0,
        of: 0,
    })
}

/// Number each kill against the others of its boss *and tier*.
///
/// The tier is in the key for the reason the module note gives. A kill of
/// Lady Vox at tier 0 ranked against one at tier 4 would make the easy version
/// the record holder, permanently, and no amount of labelling further down the
/// page undoes a number that says "1st".
fn rank_within_tier(mut kills: Vec<RaidKill>) -> Vec<RaidKill> {
    let mut cohorts: std::collections::HashMap<(String, i64, String), Vec<(usize, i64)>> =
        std::collections::HashMap::new();
    for (i, k) in kills.iter().enumerate() {
        // The seconds a ranking may use, which is not the same as the seconds
        // the kill took. `ranks()` is false where the zone line never said
        // solo or group, and grouping those together would build a cohort of
        // "kills whose mode nobody knows" and then order it -- so the fastest
        // T4 Innoruuk on file came out 1st of 1, on a page whose grid
        // deliberately declines to rank it at all. One notion of ranked, read
        // from one place.
        cohorts
            .entry((k.boss_key.clone(), k.difficulty, k.mode.clone()))
            .or_default()
            .push((i, if k.ranks() { k.seconds() } else { 0 }));
    }
    for group in cohorts.values() {
        let mut sorted = group.clone();
        // A kill with no duration is unranked rather than instant. `duration`
        // is 0 when the parser could not match the kill to an encounter, and
        // sorting that to the front would crown the row that knows the least.
        sorted.sort_by_key(|(_, d)| if *d <= 0 { i64::MAX } else { *d });
        let ranked = sorted.iter().filter(|(_, d)| *d > 0).count();
        for (place, (i, d)) in sorted.iter().enumerate() {
            kills[*i].of = ranked;
            kills[*i].rank = if *d > 0 { place + 1 } else { 0 };
        }
    }
    kills
}
