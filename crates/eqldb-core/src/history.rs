//! Writing what a log said into the shape `eqldb-export` already reads.
//!
//! The export reads eight tables out of `~/.config/eqlparser/history.db`, and
//! that database exists only because a daemon wrote it. [`crate::logscan`] and
//! the collectors in `eqlparser-core` now produce the same facts from the log
//! directly — verified row by row against the daemon's own output — so the
//! last thing between eqldb and not running a daemon is somewhere to put them.
//!
//! # Why a history-shaped database rather than a bundle
//!
//! Because it makes the change provable. `eqldb-export` is the program that
//! decides what a fact means, and rewriting its input format at the same time
//! as changing where the facts come from would leave two changes and one
//! diff — a mismatch could be either. Writing the schema it already reads
//! means the export does not change at all, so a database built the new way
//! and one built the old way are comparable directly, which is what EQLDB-73
//! asks for.
//!
//! This is a transition, not the destination. Once the comparison is clean the
//! export can read the collectors and this goes away with the schema.
//!
//! # What is deliberately not written
//!
//! `sky`, `tradeskills` and `tasks` are not here. The daemon this replaced
//! never wrote them to the history either — they were served out of its memory
//! over HTTP — so they stay JSON files beside it, in the same shapes and under
//! the same per-log names.

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

/// One log's worth of identity, which every history row is keyed on.
///
/// Not inferable from a row and not optional. One machine plays both games and
/// the same creature names occur in each, so a fact filed under the wrong game
/// is worse than one not filed at all — the export learned that by shipping
/// EverQuest alternate advancement in a Legends bundle.
#[derive(Debug, Clone)]
pub struct LogIdentity {
    pub game: String,
    pub character: String,
    pub server: String,
    /// The log's path, which is what `source` means in every table here.
    pub source: String,
    pub bytes: u64,
    pub last_seen: i64,
}

/// Create the tables the export reads, in the shapes it expects.
///
/// The schema is the daemon's, restated. That is a duplication and it is the
/// point: the export must not be able to tell which program filled it.
pub fn create(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS item_drops (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, item TEXT NOT NULL, npc TEXT NOT NULL,
            zones TEXT NOT NULL DEFAULT '', looted INTEGER NOT NULL,
            quantity INTEGER NOT NULL, first_seen INTEGER NOT NULL,
            last_seen INTEGER NOT NULL,
            -- Which rolls the creature produced, as `grade:times` pairs. A
            -- column the daemon's schema does not have: it predates the fold
            -- that files a graded drop under the item's own name, so the
            -- export reads this only where it exists.
            grades TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (game, character, server, source, item, npc));
         -- Where each of those loots happened, and how many in each.
         --
         -- Beside `item_drops` rather than inside it: that table's key is the
         -- daemon's, six columns wide and matched by the export, and widening
         -- it would change the meaning of every existing row. This is
         -- additive, so a source with no rows here has simply never been
         -- rescanned -- which is a different thing from a drop with no place,
         -- and the two must not look alike.
         --
         -- `mode` and `difficulty` come from `Zone::parse`, the same reading
         -- `npc_profiles` keys creatures on, so a rate's numerator and
         -- denominator are grouped the same way.
         CREATE TABLE IF NOT EXISTS drop_places (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, item TEXT NOT NULL, npc TEXT NOT NULL,
            zone TEXT NOT NULL, mode TEXT NOT NULL, difficulty INTEGER NOT NULL,
            looted INTEGER NOT NULL, quantity INTEGER NOT NULL,
            PRIMARY KEY (game, character, server, source, item, npc,
                         zone, mode, difficulty));
         CREATE TABLE IF NOT EXISTS npc_kills (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, npc TEXT NOT NULL, kills INTEGER NOT NULL,
            PRIMARY KEY (game, character, server, source, npc));
         CREATE TABLE IF NOT EXISTS item_vendors (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, item TEXT NOT NULL, merchant TEXT NOT NULL,
            zone TEXT NOT NULL DEFAULT '', unit_copper INTEGER NOT NULL,
            bought INTEGER NOT NULL, last_bought INTEGER NOT NULL,
            quoted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (game, character, server, source, item, merchant));
         CREATE TABLE IF NOT EXISTS npc_profiles (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, zone TEXT NOT NULL, mode TEXT NOT NULL,
            difficulty INTEGER NOT NULL, npc TEXT NOT NULL,
            kills INTEGER NOT NULL, deaths_to_it INTEGER NOT NULL,
            max_hit INTEGER NOT NULL, first_seen INTEGER NOT NULL,
            last_seen INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT '',
            -- The name the client actually wrote, article and all. `npc` is
            -- the identity and stays the key, because the melee rows and the
            -- health samples are filed against it and a key that grew an
            -- article would match neither -- which is precisely how a
            -- creature's whole health spread came back as zero.
            spoken TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (game, character, server, source, zone, mode, difficulty, npc));
         CREATE TABLE IF NOT EXISTS npc_melee (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, zone TEXT NOT NULL, mode TEXT NOT NULL,
            difficulty INTEGER NOT NULL, npc TEXT NOT NULL, level INTEGER NOT NULL,
            stance TEXT NOT NULL, swings INTEGER NOT NULL, hits INTEGER NOT NULL,
            misses INTEGER NOT NULL, avoided INTEGER NOT NULL,
            damage INTEGER NOT NULL, max_hit INTEGER NOT NULL,
            PRIMARY KEY (game, character, server, source, zone, mode, difficulty,
                         npc, level, stance));
         -- What a creature was seen to cast, by spell: announced, landed and
         -- ticked, three counts that are never added (EQLDB-197). The
         -- daemon's columns, so the export reads either history alike.
         CREATE TABLE IF NOT EXISTS npc_casts (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, zone TEXT NOT NULL, mode TEXT NOT NULL,
            difficulty INTEGER NOT NULL, npc TEXT NOT NULL, spell TEXT NOT NULL,
            casts INTEGER NOT NULL, hits INTEGER NOT NULL,
            damage_total INTEGER NOT NULL, damage_min INTEGER NOT NULL,
            damage_max INTEGER NOT NULL, element TEXT NOT NULL DEFAULT '',
            ticks INTEGER NOT NULL, tick_damage INTEGER NOT NULL,
            PRIMARY KEY (game, character, server, source, zone, mode, difficulty,
                         npc, spell));
         CREATE TABLE IF NOT EXISTS npc_health_samples (
            game TEXT NOT NULL, character TEXT NOT NULL, server TEXT NOT NULL,
            source TEXT NOT NULL, zone TEXT NOT NULL, mode TEXT NOT NULL,
            difficulty INTEGER NOT NULL, npc TEXT NOT NULL, at INTEGER NOT NULL,
            hp INTEGER NOT NULL,
            PRIMARY KEY (game, character, server, source, zone, mode, difficulty,
                         npc, at, hp));
         CREATE TABLE IF NOT EXISTS aa_purchases (
            character TEXT NOT NULL, server TEXT NOT NULL, ability TEXT NOT NULL,
            rank INTEGER NOT NULL, spent INTEGER NOT NULL DEFAULT 0,
            at INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (character, server, ability, rank));
         CREATE TABLE IF NOT EXISTS spell_grants (
            character TEXT NOT NULL, server TEXT NOT NULL, spell TEXT NOT NULL,
            level INTEGER NOT NULL, at INTEGER NOT NULL DEFAULT 0,
            build TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (character, server, spell, level));
         CREATE TABLE IF NOT EXISTS sources (
            path TEXT PRIMARY KEY, last_seen INTEGER NOT NULL,
            bytes INTEGER NOT NULL DEFAULT 0);",
    )
    .context("creating the history tables")?;
    Ok(())
}

/// Everything one log produced, written under one identity.
///
/// Every statement is `INSERT OR REPLACE` keyed on the log, so re-reading a
/// log replaces its own rows and touches nobody else's. That is the property
/// the daemon's store has and the reason a rebuild is safe to repeat.
// One argument per report the log produced; grouping them would be a
// struct built at one call site.
#[allow(clippy::too_many_arguments)]
pub fn write(
    conn: &Connection,
    id: &LogIdentity,
    drops: &eqlparser_core::drops::DropReport,
    bestiary: &eqlparser_core::bestiary::BestiaryReport,
    health: &[eqlparser_core::bestiary::HealthSample],
    prices: &eqlparser_core::tradeskill::TradeskillReport,
    aa: &[eqlparser_core::collect::AaStep],
    // `grants`: spells the game handed over and the level it handed them at,
    // read by [`crate::logread`] rather than by a collector — it owns the
    // rule that a grant belongs to the level announced after it.
    //
    // `build`: the class loadout. The export does not read the column; it is
    // written because the column exists, and an empty one invites the
    // question of whether it failed.
    grants: &[(crate::logread::Grant, i64)],
    build: &str,
) -> Result<()> {
    let (g, c, s, src) = (&id.game, &id.character, &id.server, &id.source);

    for item in &drops.items {
        for sighting in &item.sources {
            conn.execute(
                "INSERT OR REPLACE INTO item_drops
                 (game, character, server, source, item, npc, zones, looted,
                  quantity, first_seen, last_seen, grades)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    g,
                    c,
                    s,
                    src,
                    item.item,
                    sighting.npc,
                    // Joined with a pipe, which is the contract: the export
                    // does group_concat(zones, chr(124)) across rows and then
                    // splits the lot on it. A comma would have folded every
                    // zone a drop was seen in into one zone with commas in
                    // its name — 449 rows in the reference log.
                    // Sorted so a rebuild does not produce a different string
                    // for the same set.
                    {
                        let mut z: Vec<&str> = sighting.zones.iter().map(String::as_str).collect();
                        z.sort_unstable();
                        z.join("|")
                    },
                    sighting.looted as i64,
                    sighting.quantity as i64,
                    sighting.first_seen,
                    sighting.last_seen,
                    // `grade:times`, lowest grade first, which is the order
                    // the tracker keeps them in. Flat text because the export
                    // reads it back with one split and no dependency.
                    sighting
                        .grades
                        .iter()
                        .map(|(g, n)| format!("{g}:{n}"))
                        .collect::<Vec<_>>()
                        .join(","),
                ],
            )?;

            // The same loots, split by where they happened. Written whether
            // or not the places account for every loot: a drop recorded with
            // no zone context has no place, and the sum being short is the
            // honest record of that rather than something to pad.
            for place in &sighting.places {
                conn.execute(
                    "INSERT OR REPLACE INTO drop_places
                     (game, character, server, source, item, npc,
                      zone, mode, difficulty, looted, quantity)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![
                        g,
                        c,
                        s,
                        src,
                        item.item,
                        sighting.npc,
                        place.zone,
                        place.mode,
                        place.difficulty as i64,
                        place.looted as i64,
                        place.quantity as i64,
                    ],
                )?;
            }
        }
    }

    for (npc, kills) in &drops.kills {
        conn.execute(
            "INSERT OR REPLACE INTO npc_kills
             (game, character, server, source, npc, kills) VALUES (?1,?2,?3,?4,?5,?6)",
            params![g, c, s, src, npc, *kills as i64],
        )?;
    }

    for p in &prices.prices {
        for v in &p.vendors {
            conn.execute(
                "INSERT OR REPLACE INTO item_vendors
                 (game, character, server, source, item, merchant, zone,
                  unit_copper, bought, last_bought, quoted)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    g,
                    c,
                    s,
                    src,
                    p.item,
                    v.merchant,
                    v.zone.clone().unwrap_or_default(),
                    v.unit_copper as i64,
                    v.bought as i64,
                    v.last_bought,
                    v.quoted as i64,
                ],
            )?;
        }
    }

    for p in &bestiary.npcs {
        conn.execute(
            "INSERT OR REPLACE INTO npc_profiles
             (game, character, server, source, zone, mode, difficulty, npc,
              kills, deaths_to_it, max_hit, first_seen, last_seen, kind, spoken)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                g,
                c,
                s,
                src,
                p.zone,
                p.mode.as_str(),
                p.difficulty,
                p.identity(),
                p.kills as i64,
                p.deaths_to_it as i64,
                p.max_hit as i64,
                p.first_seen,
                p.last_seen,
                p.kind.map(|k| k.as_str()).unwrap_or(""),
                p.name,
            ],
        )?;
        for m in &p.melee {
            conn.execute(
                "INSERT OR REPLACE INTO npc_melee
                 (game, character, server, source, zone, mode, difficulty, npc,
                  level, stance, swings, hits, misses, avoided, damage, max_hit)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
                params![
                    g,
                    // The pairing's own character rather than the log's: a
                    // merged report can carry rows from another log.
                    m.character,
                    s,
                    src,
                    p.zone,
                    p.mode.as_str(),
                    p.difficulty,
                    // The identity, matching `npc_profiles.npc`, which is
                    // what the export joins these back on.
                    p.identity(),
                    m.level as i64,
                    m.stance,
                    m.swings as i64,
                    m.hits as i64,
                    m.misses as i64,
                    m.avoided as i64,
                    m.damage as i64,
                    m.max_hit as i64,
                ],
            )?;
        }
        // Until 13 Nov 2026 only the daemon wrote these, so a refresh built
        // its history without them and every creature reached the site with
        // no casts, while the export's query for them found no table and
        // said nothing.
        for k in &p.casts {
            conn.execute(
                "INSERT OR REPLACE INTO npc_casts
                 (game, character, server, source, zone, mode, difficulty, npc,
                  spell, casts, hits, damage_total, damage_min, damage_max,
                  element, ticks, tick_damage)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![
                    g,
                    c,
                    s,
                    src,
                    p.zone,
                    p.mode.as_str(),
                    p.difficulty,
                    // The identity, as `npc_profiles.npc` and `npc_melee.npc`
                    // hold it, which is the key the export pools casts on.
                    p.identity(),
                    k.spell,
                    k.casts as i64,
                    k.hits as i64,
                    k.damage_total as i64,
                    k.damage_min as i64,
                    k.damage_max as i64,
                    k.element.as_deref().unwrap_or(""),
                    k.ticks as i64,
                    k.tick_damage as i64,
                ],
            )?;
        }
    }

    for h in health {
        conn.execute(
            "INSERT OR REPLACE INTO npc_health_samples
             (game, character, server, source, zone, mode, difficulty, npc, at, hp)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                g,
                c,
                s,
                src,
                h.zone,
                h.mode.as_str(),
                h.difficulty,
                h.name,
                h.at,
                h.hp as i64
            ],
        )?;
    }

    // One row per rung, not one per ability. The table is keyed on the rank
    // and the export counts the rows, so a fold to the final rank would
    // report an ability bought once however many times it was improved — and
    // it would lose what each rung cost, which is only visible as the
    // difference between two of them.
    //
    // `rank` holds the client's ladder position. The column is called rank and
    // the price list it is lined up against numbers a toggle's ladder the way
    // the client does — ten rungs for five ranks — so storing the real rank
    // would put every observation on the wrong one.
    for step in aa {
        conn.execute(
            "INSERT OR REPLACE INTO aa_purchases
             (character, server, ability, rank, spent, at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                c,
                s,
                step.ability,
                step.client_rank as i64,
                step.spent_so_far as i64,
                step.at
            ],
        )?;
    }

    for (g, at) in grants {
        conn.execute(
            "INSERT OR REPLACE INTO spell_grants
             (character, server, spell, level, at, build) VALUES (?1,?2,?3,?4,?5,?6)",
            params![c, s, g.spell, g.level, at, build],
        )?;
    }

    conn.execute(
        "INSERT OR REPLACE INTO sources (path, last_seen, bytes) VALUES (?1,?2,?3)",
        params![src, id.last_seen, id.bytes as i64],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schema has to be the one the export reads, column for column.
    ///
    /// Restating it is the price of not changing the export while the source
    /// of the facts changes underneath it, and a restatement that drifts is
    /// worse than no restatement at all — the export would read a column that
    /// is always empty and report a smaller world.
    #[test]
    fn the_tables_have_the_columns_the_export_asks_for() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let want: &[(&str, &[&str])] = &[
            (
                "item_drops",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "item",
                    "npc",
                    "zones",
                    "looted",
                    "quantity",
                    "first_seen",
                    "last_seen",
                    "grades",
                ],
            ),
            (
                "drop_places",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "item",
                    "npc",
                    "zone",
                    "mode",
                    "difficulty",
                    "looted",
                    "quantity",
                ],
            ),
            (
                "npc_kills",
                &["game", "character", "server", "source", "npc", "kills"],
            ),
            (
                "item_vendors",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "item",
                    "merchant",
                    "zone",
                    "unit_copper",
                    "bought",
                    "last_bought",
                    "quoted",
                ],
            ),
            (
                "npc_profiles",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "zone",
                    "mode",
                    "difficulty",
                    "npc",
                    "kills",
                    "deaths_to_it",
                    "max_hit",
                    "first_seen",
                    "last_seen",
                    "kind",
                    "spoken",
                ],
            ),
            (
                "npc_melee",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "zone",
                    "mode",
                    "difficulty",
                    "npc",
                    "level",
                    "stance",
                    "swings",
                    "hits",
                    "misses",
                    "avoided",
                    "damage",
                    "max_hit",
                ],
            ),
            (
                "npc_casts",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "zone",
                    "mode",
                    "difficulty",
                    "npc",
                    "spell",
                    "casts",
                    "hits",
                    "damage_total",
                    "damage_min",
                    "damage_max",
                    "element",
                    "ticks",
                    "tick_damage",
                ],
            ),
            (
                "npc_health_samples",
                &[
                    "game",
                    "character",
                    "server",
                    "source",
                    "zone",
                    "mode",
                    "difficulty",
                    "npc",
                    "at",
                    "hp",
                ],
            ),
            (
                "aa_purchases",
                &["character", "server", "ability", "rank", "spent", "at"],
            ),
            (
                "spell_grants",
                &["character", "server", "spell", "level", "at", "build"],
            ),
            ("sources", &["path", "last_seen", "bytes"]),
        ];
        for (table, cols) in want {
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap();
            let got: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(&got, cols, "{table}");
        }
    }

    /// What a creature cast reaches the history, under the identity its
    /// profile is filed under, with the three counts kept apart.
    #[test]
    fn a_creatures_casts_are_written_beside_its_profile() {
        use eqlparser_core::bestiary::{Bestiary, CastSeen};
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let mut b = Bestiary::new(eqlparser_core::game::Game::EverQuestLegends, "Corwin");
        b.on_zone("Nagafen's Lair");
        let fire = CastSeen::Landed {
            amount: 600,
            element: Some("fire"),
        };
        b.on_npc_cast(1, "Lord Nagafen", "Lava Breath", fire, true);
        b.on_npc_cast(2, "Lord Nagafen", "Lava Breath", CastSeen::Announced, true);
        b.on_npc_cast(
            3,
            "Lord Nagafen",
            "Scourge",
            CastSeen::Tick { amount: 125 },
            true,
        );
        let id = LogIdentity {
            game: "everquest-legends".into(),
            character: "Corwin".into(),
            server: "freeport".into(),
            source: "eqlog_Corwin_freeport.txt".into(),
            bytes: 1,
            last_seen: 3,
        };
        write(
            &conn,
            &id,
            &Default::default(),
            &b.report(),
            &[],
            &eqlparser_core::tradeskill::TradeskillTracker::new().report(),
            &[],
            &[],
            "",
        )
        .unwrap();
        let profile: String = conn
            .query_row("SELECT npc FROM npc_profiles", [], |r| r.get(0))
            .unwrap();
        // npc, spell, casts, hits, damage_total, element, ticks, tick_damage
        type CastRow = (String, String, i64, i64, i64, String, i64, i64);
        let got: Vec<CastRow> = conn
            .prepare(
                "SELECT npc, spell, casts, hits, damage_total, element, ticks, tick_damage
                   FROM npc_casts ORDER BY spell",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            got,
            vec![
                (
                    profile.clone(),
                    "Lava Breath".into(),
                    1,
                    1,
                    600,
                    "fire".into(),
                    0,
                    0
                ),
                (profile, "Scourge".into(), 0, 0, 0, "".into(), 1, 125),
            ]
        );
    }

    /// Re-reading a log replaces its own rows and nobody else's.
    ///
    /// A rebuild reads every log every time, so this runs constantly. Getting
    /// it wrong in one direction doubles every count; in the other it drops
    /// another character's facts on the floor.
    #[test]
    fn a_second_read_of_one_log_replaces_only_that_logs_rows() {
        let conn = Connection::open_in_memory().unwrap();
        create(&conn).unwrap();
        let row = |src: &str, npc: &str, kills: i64| {
            conn.execute(
                "INSERT OR REPLACE INTO npc_kills
                 (game, character, server, source, npc, kills) VALUES (?1,?2,?3,?4,?5,?6)",
                params!["eql", "Corwin", "freeport", src, npc, kills],
            )
            .unwrap();
        };
        row("a.txt", "orc pawn", 3);
        row("b.txt", "orc pawn", 5);
        row("a.txt", "orc pawn", 4); // the same log, read again
        let got: Vec<(String, i64)> = conn
            .prepare("SELECT source, kills FROM npc_kills ORDER BY source")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(got, vec![("a.txt".into(), 4), ("b.txt".into(), 5)]);
    }
}
