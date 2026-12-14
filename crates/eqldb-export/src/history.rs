//! Reading the parser's history database: logs, drops, kills, vendors and
//! creatures, with the filters that keep test-server and other-game rows out.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Open the history without being able to disturb it.
///
/// The daemon is usually running and holding the same file in WAL mode, which
/// is fine — SQLite is built for that — but a reader that cannot write is one
/// less way for an export to damage a season of parsing. A read-only open can
/// fail when the WAL index needs creating, so the fallback is a normal open
/// rather than an error the caller can do nothing about.
pub(crate) fn open_read_only(path: &Path) -> Result<Connection> {
    if !path.exists() {
        anyhow::bail!(
            "no history database at {} — run the parser first, or pass --history",
            path.display()
        );
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .or_else(|_| Connection::open(path))
        .with_context(|| format!("opening {}", path.display()))
}

/// `open_read_only`, inside one read transaction for the whole export
/// (EQLDB-328).
///
/// The export asks the history a dozen separate questions -- logs, drop
/// totals, then where those drops happened, kills, creatures -- while the
/// parser may be writing to it. Each in its own implicit transaction, a
/// commit between two of them gave a bundle whose place breakdown disagreed
/// with its totals. The history is in WAL mode, so one read transaction sees
/// one instant throughout and the parser's writes are not held up by it.
///
/// Pinned with a read here rather than at the first real query: a
/// `BEGIN DEFERRED` takes its snapshot at the first read, and the excluded-
/// server tables are written to `temp` before any history table is read.
/// Never committed; the connection is dropped at the end of the run.
pub(crate) fn open_snapshot(path: &Path) -> Result<Connection> {
    let conn = open_read_only(path)?;
    conn.execute_batch("BEGIN DEFERRED")?;
    conn.query_row("SELECT COUNT(*) FROM main.sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .context("taking the history's snapshot")?;
    Ok(conn)
}

/// Put the excluded servers somewhere every query can join against.
///
/// A beta server is a different game from the one the site describes: costs,
/// drops and tuning all move before release, so pooling a test character's
/// observations with a live one's produces disagreements that look like
/// discoveries and are really just two different games being averaged. The
/// exclusion is by server rather than by character because that is the thing
/// that actually distinguishes them.
///
/// A temporary table rather than an interpolated `IN` list: the main database
/// is open read-only, but SQLite keeps temp tables in their own database, and
/// this way the names stay bound parameters.
pub(crate) fn note_excluded(conn: &Connection, servers: &[String]) -> Result<()> {
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS excluded_servers (name TEXT PRIMARY KEY)")?;
    for s in servers {
        conn.execute(
            "INSERT OR IGNORE INTO excluded_servers (name) VALUES (?1)",
            params![s.trim().to_lowercase()],
        )?;
    }
    Ok(())
}

/// The `WHERE` fragment every per-character query appends.
pub(crate) const NOT_EXCLUDED: &str = "lower(server) NOT IN (SELECT name FROM excluded_servers)";

/// The other one, and the more important of the two.
///
/// A parser history is not single-game. It follows whichever install it was
/// pointed at, and one machine can play both — so `item_drops` can hold a
/// classic EverQuest row and a Legends row side by side, distinguishable only
/// by this column.
///
/// The export used to carry that column through and let the site sort it out.
/// It cannot any more: a bundle names its game once, at the top, so a row from
/// the wrong game reaching this far would be written into a Legends bundle
/// with nothing left on it to say otherwise. **The boundary moved from the
/// site to here**, which is the one thing about this refactor that is not
/// merely mechanical.
///
/// Filtering rather than failing, because a mixed history is normal and not an
/// error. What is *not* acceptable is filtering quietly, so
/// [`report_other_games`] says what was left behind.
pub(crate) const THIS_GAME: &str = "game = 'everquest-legends'";

/// The fixture rule of [`is_fixture_path`], for the fact tables (EQLDB-280).
///
/// `logs()` left a fixture out of the source list while every fact query
/// summed its rows anyway, so a /tmp log's kills reached the bundle with no
/// log behind them, and the ingest cannot take them back out: the grouping
/// has already erased which source each came from. Every table that carries
/// `source` is filtered by this before it is grouped. GLOB, not LIKE, because
/// LIKE folds case and `is_fixture_path` does not.
///
/// `aa_purchases` and `spell_grants` record no source, so a fixture's rows
/// there cannot be told apart here at all.
pub(crate) const PLAYED: &str = "NOT (source GLOB '/tmp/*' OR source GLOB '*/scratchpad/*')";

/// The same boundary, for the tables that cannot draw it themselves.
///
/// `aa_purchases` and `spell_grants` record a character and a server and no
/// game. They are per-character facts the parser writes without reference to
/// which install produced them, so [`THIS_GAME`] has no column to test and
/// they were filtered by the beta-server exclusion alone — which is a list of
/// servers somebody remembered to write down, not a statement about the game.
///
/// The result was EverQuest alternate advancement in a Legends bundle:
/// Throne of Heroes and Summon Clockwork Banker among sixteen abilities this
/// game does not have, and thirty-two more names held by characters in both
/// games at once, where the export's own grouping presented two games'
/// costs as two contributors disagreeing.
///
/// So the game is established the only way it can be: from the tables that
/// *do* carry it. A character who produced a Legends drop was playing
/// Legends, and one with nothing on file either way is taken at its word.
/// See [`note_other_games_characters`].
pub(crate) const THIS_GAMES_CHARACTER: &str =
    "((character, server) NOT IN (SELECT character, server FROM other_game_characters)
       OR (character, server) IN (SELECT character, server FROM this_game_characters))";

/// Work out which characters play *another* game, from the rows that say so.
///
/// Note the direction, which is the whole of the thinking here. The first
/// version collected the characters who had produced a row stamped with
/// *this* game and kept only those, so a character with nothing stamped at
/// all was dropped. That is exactly backwards for the case most worth getting
/// right: a brand new character who has logged in, run `/alt list` and killed
/// nothing has no stamped rows anywhere — and their listing is the most
/// valuable one there is, because owning no ranks is what makes a listing
/// possible to place on the ladder at all.
///
/// So a character is excluded only where the history positively says they
/// were playing something else. Merrick of mischief and Halden of teek have
/// EverQuest drops on file and go; a character with no evidence either way is
/// kept, and named, because being taken on trust is worth printing.
///
/// A character who has played both keeps their rows: they do play this game,
/// and these tables cannot say which session a row came from.
pub(crate) fn note_other_games_characters(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS other_game_characters
             (character TEXT, server TEXT, PRIMARY KEY (character, server));
         CREATE TEMP TABLE IF NOT EXISTS this_game_characters
             (character TEXT, server TEXT, PRIMARY KEY (character, server));",
    )?;
    // A union rather than one table, because a character who only ever sold
    // things has no kills and one who only ever killed has no vendor rows,
    // and either is enough to place them.
    for table in ["item_drops", "npc_kills", "item_vendors", "npc_profiles"] {
        if !has_table(conn, table)? {
            continue;
        }
        for (into, test) in [
            ("other_game_characters", format!("NOT ({THIS_GAME})")),
            ("this_game_characters", THIS_GAME.to_string()),
        ] {
            conn.execute(
                &format!(
                    "INSERT OR IGNORE INTO {into} (character, server)
                     SELECT DISTINCT character, server FROM {table} WHERE {test}"
                ),
                [],
            )?;
        }
    }
    Ok(())
}

/// Say which characters were left out, and which were taken on trust.
pub(crate) fn report_unplaced_characters(conn: &Connection) -> Result<()> {
    if !has_table(conn, "aa_purchases")? {
        return Ok(());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT character, server, COUNT(*) FROM aa_purchases
          WHERE {NOT_EXCLUDED} AND NOT {THIS_GAMES_CHARACTER}
          GROUP BY character, server ORDER BY COUNT(*) DESC"
    ))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (character, server, n) in rows {
        eprintln!(
            "eqldb-export: left out {n} alternate advancement row(s) for {character} \
             of {server}, who has this history's other game on file and not this one"
        );
    }

    // Kept without evidence. A new character with a listing and no kills is
    // the reason the filter works this way round, and is worth naming so that
    // "nothing placed them" never passes silently for "they were checked".
    let mut stmt = conn.prepare(&format!(
        "SELECT character, server, COUNT(*) FROM aa_purchases
          WHERE {NOT_EXCLUDED}
            AND (character, server) NOT IN (SELECT character, server FROM other_game_characters)
            AND (character, server) NOT IN (SELECT character, server FROM this_game_characters)
          GROUP BY character, server"
    ))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (character, server, n) in rows {
        eprintln!(
            "eqldb-export: kept {n} alternate advancement row(s) for {character} of \
             {server} on trust — nothing on file places them in either game, which is \
             what a character who has run /alt list and killed nothing looks like"
        );
    }
    Ok(())
}

/// Whether a table exists. The history schema grows over time, and a database
/// written before the bestiary landed simply has no creature tables — that is
/// an older parser, not a broken one.
/// Whether a table carries a column. Used the same way `has_table` is: the
/// parser adds columns as it learns to read new things, and an export built
/// before a history database was migrated must keep working rather than fail
/// on a `SELECT` of something that is not there yet.
pub(crate) fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let n: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1"),
        params![column],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Say what [`THIS_GAME`] is about to leave behind.
///
/// A history holding both games is normal — one machine, two installs — and
/// filtering it is the correct thing to do. Doing so without a word is not.
/// Every other narrowing this program performs announces itself: the servers
/// it fell back on, the creatures it shed, the readings it could not place. A
/// filter that silently halves an export would be the one place a person could
/// lose data and have no way of noticing.
///
/// It is also the check on the filter itself. If a history is entirely
/// EverQuest and this prints so, an export that then reports zero drops has
/// explained itself; without it, the same run looks like a broken database.
pub(crate) fn report_other_games(conn: &Connection) -> Result<()> {
    let mut found: Vec<(String, i64)> = Vec::new();
    for table in ["item_drops", "npc_kills", "item_vendors", "npc_profiles"] {
        if !has_table(conn, table)? {
            continue;
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT game, COUNT(*) FROM {table} WHERE NOT ({THIS_GAME}) GROUP BY game"
        ))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (game, n) in rows {
            match found.iter_mut().find(|(g, _)| *g == game) {
                Some(seen) => seen.1 += n,
                None => found.push((game, n)),
            }
        }
    }
    for (game, n) in found {
        let named = if game.trim().is_empty() {
            "no game"
        } else {
            &game
        };
        eprintln!(
            "eqldb-export: left out {n} row(s) tagged {named}. This bundle \
             describes {} and says so once, at the top, so a row from another \
             game has nowhere left to be filed.",
            eqldb_core::bundle::SITE_GAME.label(),
        );
    }
    Ok(())
}

pub(crate) fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        params![name],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// A stable id for a log that does not disclose where it lives.
/// The identity of a log, from what is in it rather than from where it is.
///
/// This was `sha256(path)` until 9 Sep 2026, and `LogSource::id`'s docstring
/// still describes that honestly: *"Stable hash of the path. Two exports from
/// the same machine agree on it."* Two exports from the same machine. Nobody
/// read it that narrowly, including me on nox card EQLDB-215, where I built a
/// recommendation on it being a content fingerprint.
///
/// What a path hash costs, measured on production the day the contributor
/// uploads were ingested: three logs, six rows.
///
/// ```text
///  Aldren  fe2c299daa9a7060  rivervale  140784365
///  Aldren  eb746b0adff76f67  rivervale  140784365
/// ```
///
/// Byte-for-byte the same file, two ids, because the workstation parsed
/// `~/…/eqlog_Aldren_rivervale.txt` and the droplet parsed
/// `/srv/eqldb/uploads/Aldren/<digest>.log.gz` after `--attribute` admitted
/// it. `logs` is a manifest, so the facts were unharmed --- drops key on
/// `(contributor, server, item_key, npc_key)` and the re-parse upserted ---
/// but the site said Aldren had two logs totalling 281 MB for one file of
/// 140 MB.
///
/// It also meant the inspector's *"logs somebody else already holds"* warning
/// could only ever see two names claiming one file **at one path**, which is
/// the case it was proved against and not the case it exists for: a desktop
/// and a laptop are two paths, so two ids, and the site sums `looted` across
/// contributors.
///
/// So: the first 64 KiB of the log's own content, decompressed if it arrived
/// that way. `held_prefix_digest` is what makes the two sides agree --- the
/// workstation holds a plain `.txt` and the server a `.log.gz`, and the bytes
/// that decide are the same bytes either way.
///
/// The prefix rather than the whole file, for the reason `uploads::fingerprint`
/// gives: a log grows, and an identity that changed every time somebody played
/// would not be an identity. It is deliberately *not* equal to
/// `uploaded_logs.log_key`, which hashes the stored file without expanding it;
/// they answer different questions and joining them would be wrong.
///
/// Falls back to the path when the file cannot be read. A log that has been
/// rotated away since it was parsed still has facts in the history and still
/// deserves a row, and a row with a weaker id is better than no row --- the
/// case this replaced is the case it degrades to.
pub(crate) fn source_id(path: &str) -> String {
    match eqldb_core::uploads::held_prefix_digest(
        std::path::Path::new(path),
        eqldb_core::uploads::KEY_PREFIX as u64,
    ) {
        Ok(d) => d[..16].to_string(),
        Err(_) => eqldb_core::hex(&Sha256::digest(path.as_bytes()))[..16].to_string(),
    }
}

/// Whether a log was read out of a place nobody plays from.
///
/// `/tmp` and a scratch directory are where test fixtures get written, and a
/// parser following its history will happily read them. The ingest used to
/// catch these by the id, which was the path; since `2d3185a` the id is the
/// content, so the path is only known here and this is the only place the
/// rule can still be applied.
pub(crate) fn is_fixture_path(path: &str) -> bool {
    path.starts_with("/tmp/") || path.contains("/scratchpad/")
}

/// The logs this bundle read, as a manifest.
///
/// A log is listed unless the history positively says it belongs elsewhere:
/// every fact it produced is from another game ([`THIS_GAME`]) or an excluded
/// server, or it was read out of a fixture directory. A log that produced no
/// facts at all is kept, with no character, on the same terms as
/// [`THIS_GAMES_CHARACTER`] takes a character with nothing on file at their
/// word.
///
/// The manifest is not inert. The ingest culls every character it names from
/// the contributor's bestiary, and the inspector compares its ids across
/// contributors --- so a classic EverQuest log listed here put `Halden` and
/// `Hamrok` into a Legends cull, and a test-server log said it had been read
/// (EQLDB-254).
pub(crate) fn logs(conn: &Connection) -> Result<Vec<LogSource>> {
    if !has_table(conn, "sources")? {
        return Ok(Vec::new());
    }

    // Which character a log belongs to is recorded on the fact rows, not on
    // the source row, so it has to be looked up. `who` holds the logs a kept
    // fact came from; `any` every log that produced a fact of any kind, so
    // the difference is the logs whose facts were all left out.
    let mut who: HashMap<String, (String, String)> = HashMap::new();
    let mut any: HashSet<String> = HashSet::new();
    for table in ["item_drops", "npc_kills", "item_vendors", "npc_profiles"] {
        if !has_table(conn, table)? {
            continue;
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT DISTINCT source, character, server,
                    coalesce(({NOT_EXCLUDED}) AND ({THIS_GAME}), 0)
               FROM {table}"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?;
        for row in rows {
            let (src, c, s, kept) = row?;
            if kept {
                who.entry(src.clone()).or_insert((c, s));
            }
            any.insert(src);
        }
    }

    let mut stmt = conn.prepare("SELECT path, bytes, last_seen FROM sources ORDER BY last_seen")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    let (mut fixtures, mut elsewhere) = (0usize, 0usize);
    for row in rows {
        let (path, bytes, last_seen) = row?;
        if is_fixture_path(&path) {
            fixtures += 1;
            continue;
        }
        let (character, server) = match who.get(&path) {
            Some(w) => w.clone(),
            None if any.contains(&path) => {
                elsewhere += 1;
                continue;
            }
            None => Default::default(),
        };
        out.push(LogSource {
            id: source_id(&path),
            character,
            server,
            bytes: bytes.max(0) as u64,
            last_seen,
        });
    }
    if fixtures > 0 {
        eprintln!(
            "eqldb-export: left out {fixtures} log(s) read from /tmp or a scratchpad. \
             Those are test fixtures, not somebody playing."
        );
    }
    if elsewhere > 0 {
        eprintln!(
            "eqldb-export: left out {elsewhere} log(s) whose every fact is from another \
             game or an excluded server, so the bundle does not claim to have read them."
        );
    }
    Ok(out)
}

pub(crate) fn drops(conn: &Connection) -> Result<Vec<DropRow>> {
    if !has_table(conn, "item_drops")? {
        return Ok(Vec::new());
    }
    // Per game, per SERVER, per item, per creature. The server used to be
    // summed away here, which quietly asserted that every server drops the
    // same things — false the moment a Mischief log arrives, where the loot
    // tables are shuffled outright. Pooling still happens, but it happens in
    // the site's queries where it can be pooling by *ruleset*, and it can be
    // reconsidered without re-collecting anything.
    // The grades a creature rolled. A column only a history written by
    // eqldb-logscan has — the daemon's schema predates the fold — so it is
    // asked for only where it exists and comes back empty otherwise.
    let grades_col = if has_column(conn, "item_drops", "grades")? {
        "group_concat(grades, ',')"
    } else {
        "''"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT lower(server), item, npc, group_concat(zones, '|'),
                SUM(looted), SUM(quantity), MIN(first_seen), MAX(last_seen),
                {grades_col}
         FROM item_drops WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
         GROUP BY lower(server), lower(item), lower(npc)"
    ))?;
    let rows = stmt.query_map([], |r| {
        let item: String = r.get(1)?;
        let npc: String = r.get(2)?;
        // The history's own spelling, kept beside the row because
        // `split_name` may be about to replace it and `drop_places` is keyed
        // on what the history holds. See the attach loop below.
        let history_item = item.clone();
        Ok((
            history_item,
            DropRow {
                server: r.get(0)?,
                // Filled once the registry is loaded; the query has no business
                // knowing what a ruleset is.
                ruleset: String::new(),
                item: eqldb_core::store::split_name(&item, &npc),
                npc,
                zones: dedup_split(&r.get::<_, Option<String>>(3)?.unwrap_or_default()),
                looted: r.get::<_, i64>(4)?.max(0) as u64,
                quantity: r.get::<_, i64>(5)?.max(0) as u64,
                first_seen: r.get(6)?,
                last_seen: r.get(7)?,
                grades: fold_grades(&r.get::<_, Option<String>>(8)?.unwrap_or_default()),
                // Filled below, from `drop_places`. Not joined into this query:
                // it groups by server-item-npc and a place breakdown is one row
                // per place, so it would multiply every drop by its places and
                // then need summing back out.
                places: Vec::new(),
            },
        ))
    })?;
    let mut out = rows.collect::<rusqlite::Result<Vec<(String, DropRow)>>>()?;

    // The places, attached by the same key the query grouped on. Read only
    // where the table exists: a history written before this did not have it,
    // and every such drop keeps an empty breakdown rather than a made-up one.
    if has_table(conn, "drop_places")? {
        let mut stmt = conn.prepare(&format!(
            "SELECT lower(server), lower(item), lower(npc), zone, mode, difficulty,
                    SUM(looted), SUM(quantity)
               FROM drop_places WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
              GROUP BY lower(server), lower(item), lower(npc), zone, mode, difficulty"
        ))?;
        let mut by: std::collections::HashMap<(String, String, String), Vec<DropPlaceRow>> =
            Default::default();
        for row in stmt.query_map([], |r| {
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ),
                DropPlaceRow {
                    zone: r.get(3)?,
                    mode: r.get(4)?,
                    difficulty: r.get::<_, i64>(5)?.clamp(0, 255) as u8,
                    looted: r.get::<_, i64>(6)?.max(0) as u64,
                    quantity: r.get::<_, i64>(7)?.max(0) as u64,
                },
            ))
        })? {
            let (k, p) = row?;
            by.entry(k).or_default().push(p);
        }
        for (history_item, d) in &mut out {
            let k = (
                d.server.to_lowercase(),
                // `d.item` has been through `split_name`, which can rename a
                // drop; the key here is the name the history holds, so the
                // original is what matches. `npc` is untouched.
                //
                // This read `d.item` until 2026-08-29, which meant a split
                // item looked itself up under a name `drop_places` has never
                // heard of and silently got no breakdown at all. Both split
                // items — `Bixie Stinger (Sky)` and `Illegible Scroll
                // (Oracle)` — had an empty `places` for every contributor,
                // and the comment above described the fix while the code did
                // the opposite. The one case the rename exists to serve was
                // the one case it broke.
                history_item.to_lowercase(),
                d.npc.to_lowercase(),
            );
            if let Some(p) = by.remove(&k) {
                d.places = p;
            }
        }
    }
    Ok(out.into_iter().map(|(_, d)| d).collect())
}

/// `grade:times` pairs from several rows, summed and ordered.
///
/// The rows are grouped per server and item, so one item's grades arrive as
/// several strings concatenated — a creature met on two evenings has two.
/// Summing rather than taking one is the whole point: the counts have to
/// still add up to `looted`.
pub(crate) fn fold_grades(joined: &str) -> Vec<(u32, u64)> {
    let mut by: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
    for part in joined.split(',') {
        let Some((g, n)) = part.trim().split_once(':') else {
            continue;
        };
        let (Ok(g), Ok(n)) = (g.trim().parse::<u32>(), n.trim().parse::<u64>()) else {
            continue;
        };
        *by.entry(g).or_default() += n;
    }
    by.into_iter().collect()
}

pub(crate) fn kills(conn: &Connection) -> Result<Vec<KillRow>> {
    if !has_table(conn, "npc_kills")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT MAX(npc), SUM(kills) FROM npc_kills
                  WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
                  GROUP BY lower(npc)"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok(KillRow {
            npc: r.get(0)?,
            kills: r.get::<_, i64>(1)?.max(0) as u64,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Drop creatures nothing was ever seen to kill. Returns how many went.
///
/// A melee line is enough to file a creature profile, and a melee line does
/// not know what it is looking at. Stand in a dungeon with a group and the
/// bestiary fills up with the other players, their pets, and anything that
/// swung at somebody: `Grevan`, `Rathyl pet`, `Shootyhoops`. In one log that
/// was 343 of 875 creatures, and every one of them a page saying nothing.
///
/// A kill is the evidence that separates them. Nobody kills a groupmate, and
/// anything the game calls a creature dies eventually — so no kills, after a
/// log's worth of fighting, means it was never a monster.
///
/// Two exceptions, both for things that are plainly real without ever dying:
///
/// * **A merchant.** Standing in a shop is what they do. If we have prices
///   from them, they exist.
/// * **Something that killed you.** A player will not, and a creature that
///   has is as attested as one you killed. Nothing in the log that prompted
///   this rule fell into this case, but dropping a mob that has killed
///   somebody would be a worse bug than the one being fixed.
///
/// Rows are judged per creature, not per row: a zone where you fought it
/// without finishing it is still that creature's zone, so a name with a kill
/// anywhere keeps all of its rows.
pub(crate) fn drop_unkilled(
    creatures: &mut Vec<NpcProfile>,
    kills: &mut Vec<KillRow>,
    vendors: &[VendorRow],
    logs: &[LogSource],
    players: &[String],
) -> (usize, usize) {
    use std::collections::HashSet;
    let fold = |s: &str| s.trim().to_lowercase();
    let merchants: HashSet<String> = vendors.iter().map(|v| fold(&v.merchant)).collect();

    // Names /who called player characters. This outranks every other rule
    // here, including the merchant exception, because it is the only one that
    // is evidence rather than inference: the game was asked who these people
    // were and answered. It is what catches the case counting cannot — a
    // groupmate who dies leaves exactly the record a creature does.
    let people: HashSet<String> = players.iter().map(|p| fold(p)).collect();
    let before_people = creatures.len();
    creatures.retain(|c| !people.contains(&fold(&c.name)));
    let named = before_people - creatures.len();

    // The characters whose logs these are. They die like anything else, and a
    // death is what files a creature — so the contributor ends up in their own
    // bestiary with one kill against them. No amount of kill-counting catches
    // that one, because it is a real death of a real thing; it is simply not a
    // creature. The log filenames say who they are, so this is a fact rather
    // than a guess about capitalised names.
    let mine: HashSet<String> = logs.iter().map(|l| fold(&l.character)).collect();

    let mut keep: HashSet<String> = HashSet::new();
    for c in creatures.iter() {
        let name = fold(&c.name);
        if mine.contains(&name) {
            continue;
        }
        if c.kills > 0 || c.deaths_to_it > 0 || merchants.contains(&name) {
            keep.insert(name);
        }
    }
    let before = creatures.len();
    creatures.retain(|c| keep.contains(&fold(&c.name)));

    // The kill tallies get the people rules and not the kill rule.
    //
    // A creature page is built from `creatures UNION kills`, so a name struck
    // from the profiles keeps its page while a tally survives. That is how
    // `Corwin` -- the contributor's own character, already excluded above by
    // the `mine` rule the comment there describes -- still answered at
    // /npc/Corwin with one kill against them.
    //
    // Only the two people rules apply. The kill test cannot: a tally has
    // nothing but a name and a count, so "no kills" is not a state it can be
    // in, and judging it by its own count would delete every creature in the
    // list.
    kills.retain(|k| {
        let n = fold(&k.npc);
        !people.contains(&n) && !mine.contains(&n)
    });
    (before - creatures.len(), named)
}

/// Drop summoned pets. Returns how many went.
///
/// The rule above is "no kills means it was never a monster", and its own
/// docstring names `Rathyl pet` as the kind of thing it exists to remove. It
/// does not remove them: a pet that somebody killed passes the kill test and
/// keeps its page. 70 of 588 creatures were pets — an eighth of the bestiary,
/// and pages for `shadowknight pet`, `King Tranix pet`, `necro neophyte pet`.
///
/// A pet is not a bestiary entry because it cannot be found. It exists while
/// its owner does and never on its own, so "where do I meet this" has no
/// answer, which is the question the rest of the page is built to settle.
///
/// # The two that are not pets
///
/// A name is only a suspicion, so it is not allowed to be the whole rule.
/// `fragile pet` and `rambunctious pet` both end in the word and are real
/// creatures: they drop **Fragile Pet's Skull** and **Rambunctious Pet's
/// Skull**, 8 for 8 and 12 for 12. A blanket name match would have deleted
/// two farmable mobs and their only drop records.
///
/// So the exceptions are the same two the rule above uses, for the same
/// reason — evidence beats inference:
///
/// * **Something was looted from it.** A summoned pet leaves no corpse worth
///   looting; a thing that has produced an item is a thing you can farm.
/// * **It killed somebody.** Kept for consistency with `drop_unkilled`
///   rather than because it is certain — `dracoliche pet` is the only one,
///   and it is likelier a hostile NPC's pet than a mob. Erring towards
///   keeping a page is the cheaper mistake.
///
/// Both tables, because a page needs only one of them to exist.
///
/// A creature page is built from `creatures UNION kills`, so removing a pet's
/// profile and leaving its kill tally still serves the page — with less on it
/// than before. The first attempt at this did exactly that: 107 profile rows
/// went, the count did not move, and `/npc/shadowknight pet` still answered.
pub(crate) fn drop_pets(
    creatures: &mut Vec<NpcProfile>,
    kills: &mut Vec<KillRow>,
    drops: &[DropRow],
) -> usize {
    use std::collections::HashSet;
    let looted: HashSet<String> = drops.iter().map(|d| d.npc.trim().to_lowercase()).collect();

    // Anything that killed somebody is kept, and that is a property of the
    // profile — so the names to keep are settled before either list is cut,
    // or the kill tally would be judged without knowing it.
    let spared: HashSet<String> = creatures
        .iter()
        .filter(|c| c.deaths_to_it > 0)
        .map(|c| c.name.trim().to_lowercase())
        .collect();
    let doomed = |name: &str| {
        let n = name.trim().to_lowercase();
        !spared.contains(&n) && is_summoned_pet(name, &looted, 0)
    };

    let before = creatures.len() + kills.len();
    creatures.retain(|c| !doomed(&c.name));
    kills.retain(|k| !doomed(&k.npc));
    before - creatures.len() - kills.len()
}

/// Whether one name is a pet with nothing to say it is a creature.
///
/// Split out from [`drop_pets`] so the decision can be tested on its own:
/// `NpcProfile` belongs to eqlparser-core and building one takes twenty
/// fields, none of which this rule reads.
///
/// The suffix has to be the whole last word. `contains("pet")` would take
/// Trumpet, Parapet and Serpent, and the point of the rule is to remove
/// things nobody would look up, not to invent that problem elsewhere.
pub(crate) fn is_summoned_pet(
    name: &str,
    looted: &std::collections::HashSet<String>,
    deaths_to_it: u64,
) -> bool {
    let name = name.trim().to_lowercase();
    name.ends_with(" pet") && !looted.contains(&name) && deaths_to_it == 0
}

pub(crate) fn vendors(conn: &Connection) -> Result<Vec<VendorRow>> {
    if !has_table(conn, "item_vendors")? {
        return Ok(Vec::new());
    }
    // Bare columns beside MAX() come from the row that produced the maximum,
    // so the price carried is the one paid most recently rather than an
    // average of prices that were never all true at once.
    let mut stmt = conn.prepare(&format!(
        "SELECT item, merchant, zone, unit_copper, SUM(bought),
                COALESCE(SUM(quoted), 0), MAX(last_bought)
         FROM item_vendors WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
         GROUP BY lower(item), lower(merchant)"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok(VendorRow {
            item: r.get(0)?,
            merchant: r.get(1)?,
            zone: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            unit_copper: r.get::<_, i64>(3)?.max(0) as u64,
            bought: r.get::<_, i64>(4)?.max(0) as u64,
            quoted: r.get::<_, i64>(5)?.max(0) as u64,
            last_bought: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Creature profiles, pooled across logs.
///
/// Health samples are *not* carried. The parser keeps them per log so it can
/// recompute a spread over all of them at once, but a median cannot be merged
/// with another median, so shipping per-log medians and adding them up would
/// invent a statistic. What travels is the range and the sample count, which
/// do combine, and the site says plainly when a median is unavailable because
/// more than one contributor supplied the samples.
pub(crate) fn creatures(conn: &Connection) -> Result<Vec<NpcProfile>> {
    if !has_table(conn, "npc_profiles")? {
        return Ok(Vec::new());
    }

    // (lower(zone), mode, difficulty, lower(npc)), produced by SQLite's own
    // lower() in every query below (EQLDB-275). Each query used to group by
    // lower() and select whichever spelling SQLite kept, and the maps joined
    // those spellings exactly: `a rat` and `A Rat` summed their kills and
    // then lost the other spelling's health samples, casts and melee. One
    // rule, applied where the grouping is, cannot disagree with itself; what
    // a page shows comes from MAX(zone) and MAX(npc), separately, so it does
    // not depend on which row was written first.
    type Key = (String, String, u8, String);
    let mut melee: HashMap<Key, Vec<MeleeAgainst>> = HashMap::new();
    if has_table(conn, "npc_melee")? {
        let mut stmt = conn.prepare(&format!(
            "SELECT lower(zone), mode, difficulty, lower(npc), character, level, stance,
                    SUM(swings), SUM(hits), SUM(misses), SUM(avoided), SUM(damage),
                    MAX(max_hit)
             FROM npc_melee WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
             GROUP BY lower(zone), mode, difficulty, lower(npc), character, level, stance"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u8>(2)?,
                    r.get::<_, String>(3)?,
                ),
                MeleeAgainst {
                    character: r.get(4)?,
                    level: r.get::<_, i64>(5)?.max(0) as u32,
                    stance: r.get(6)?,
                    swings: r.get::<_, i64>(7)?.max(0) as u64,
                    hits: r.get::<_, i64>(8)?.max(0) as u64,
                    misses: r.get::<_, i64>(9)?.max(0) as u64,
                    avoided: r.get::<_, i64>(10)?.max(0) as u64,
                    damage: r.get::<_, i64>(11)?.max(0) as u64,
                    max_hit: r.get::<_, i64>(12)?.max(0) as u64,
                },
            ))
        })?;
        for row in rows {
            let (k, m) = row?;
            melee.entry(k).or_default().push(m);
        }
    }

    // What each creature cast, per spell (EQLDB-197). Three counts that are
    // never added together -- announced casts, direct hits, ticks -- because
    // they are different events: a dragon's breath is never announced and
    // Scourge only ever ticks. Pooled across characters the way melee is.
    //
    // The damage floor is taken over rows that saw a hit, since a row with
    // none states 0 and would drag every floor to it.
    let mut casts: HashMap<Key, Vec<eqlparser_core::bestiary::NpcCast>> = HashMap::new();
    if has_table(conn, "npc_casts")? {
        let mut stmt = conn.prepare(&format!(
            "SELECT lower(zone), mode, difficulty, lower(npc), spell,
                    SUM(casts), SUM(hits), SUM(damage_total),
                    COALESCE(MIN(CASE WHEN hits > 0 THEN damage_min END), 0),
                    MAX(damage_max), MAX(element), SUM(ticks), SUM(tick_damage)
             FROM npc_casts WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
             GROUP BY lower(zone), mode, difficulty, lower(npc), spell"
        ))?;
        let rows = stmt.query_map([], |r| {
            let n = |i: usize| -> rusqlite::Result<u64> { Ok(r.get::<_, i64>(i)?.max(0) as u64) };
            let element: Option<String> = r.get(10)?;
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u8>(2)?,
                    r.get::<_, String>(3)?,
                ),
                eqlparser_core::bestiary::NpcCast {
                    spell: r.get(4)?,
                    casts: n(5)?,
                    hits: n(6)?,
                    damage_total: n(7)?,
                    damage_min: n(8)?,
                    damage_max: n(9)?,
                    element: element.filter(|e| !e.is_empty()),
                    ticks: n(11)?,
                    tick_damage: n(12)?,
                },
            ))
        })?;
        for row in rows {
            let (k, c) = row?;
            casts.entry(k).or_default().push(c);
        }
    }

    // The spread is recomputed from the raw samples where they survive,
    // because that is the only place a median can honestly come from.
    let samples_table = has_table(conn, "npc_health_samples")?;
    let mut spread: HashMap<Key, (u64, u64, u64, u64)> = HashMap::new();
    if samples_table {
        let mut stmt = conn.prepare(&format!(
            "SELECT lower(zone), mode, difficulty, lower(npc), hp FROM npc_health_samples
                      WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}"
        ))?;
        let mut buckets: HashMap<Key, Vec<u64>> = HashMap::new();
        let rows = stmt.query_map([], |r| {
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u8>(2)?,
                    r.get::<_, String>(3)?,
                ),
                r.get::<_, i64>(4)?.max(0) as u64,
            ))
        })?;
        for row in rows {
            let (k, hp) = row?;
            buckets.entry(k).or_default().push(hp);
        }
        for (k, mut hps) in buckets {
            hps.sort_unstable();
            let n = hps.len();
            spread.insert(k, (n as u64, hps[0], hps[n / 2], hps[n - 1]));
        }
    }

    // The body type the parser proved from a spell landing, where the history
    // database is new enough to hold one. MAX() over the group because a kind
    // proved in one zone holds in every zone: the empty string sorts below
    // every real value, so a single proof wins over any number of silences.
    let kind_col = if has_column(conn, "npc_profiles", "kind")? {
        "MAX(kind)"
    } else {
        "''"
    };
    // `spoken` is only in a history table written since the parser started
    // keeping articles. Selected conditionally rather than assumed, the same
    // way `kind` is, so a rebuild against an older table still runs.
    let spoken_col = if has_column(conn, "npc_profiles", "spoken")? {
        // MAX rather than MIN: the empty string sorts below every name, so a
        // creature seen once with its article and once without would lose the
        // article. The same trap `said()` is named for in the store.
        "MAX(spoken)"
    } else {
        "''"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT lower(zone), mode, difficulty, lower(npc), SUM(kills), SUM(deaths_to_it),
                MAX(max_hit), MIN(first_seen), MAX(last_seen), {kind_col}, {spoken_col},
                MAX(zone), MAX(npc)
         FROM npc_profiles WHERE {NOT_EXCLUDED} AND {THIS_GAME} AND {PLAYED}
         GROUP BY lower(zone), mode, difficulty, lower(npc)"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            (
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u8>(2)?,
                r.get::<_, String>(3)?,
            ),
            r.get::<_, i64>(4)?.max(0) as u64,
            r.get::<_, i64>(5)?.max(0) as u64,
            r.get::<_, i64>(6)?.max(0) as u64,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, String>(10)?,
            (r.get::<_, String>(11)?, r.get::<_, String>(12)?),
        ))
    })?;

    let mut out = Vec::new();
    for row in rows {
        let (k, kills, deaths, max_hit, first, last, kind, spoken, (zone, npc)) = row?;
        let (samples, hmin, hmed, hmax) = spread.get(&k).copied().unwrap_or((0, 0, 0, 0));
        let (_, mode, difficulty, _) = k.clone();
        out.push(NpcProfile {
            // `npc` is the identity — it is what the melee rows and health
            // samples are keyed on — and `spoken` is what the client wrote.
            // A history table built before `spoken` existed has none, and
            // then the identity is the best name there is.
            name: if spoken.is_empty() {
                npc.clone()
            } else {
                spoken
            },
            key: npc,
            zone,
            // A mode nobody recognises is left at the default rather than
            // guessed at: the identity every drop is keyed on runs through it.
            mode: Mode::parse(&mode).unwrap_or_default(),
            difficulty,
            // `NpcProfile` is the parser's type, used here rather than
            // restated — which is the point of depending on it — so it keeps
            // the game field the bundle's own rows have shed. Set from the
            // constant rather than from the row, because the query above has
            // already filtered to this game: reading it back off the row
            // would be asking a question whose answer is now fixed.
            game: eqldb_core::bundle::SITE_GAME,
            kills,
            deaths_to_it: deaths,
            health_samples: samples,
            health_min: hmin,
            health_median: hmed,
            health_max: hmax,
            max_hit,
            kind: eqlparser_core::bestiary::CreatureKind::parse(&kind),
            melee: melee.get(&k).cloned().unwrap_or_default(),
            casts: casts.get(&k).cloned().unwrap_or_default(),
            // Levels and rarity reach the site through `considers`, which
            // the export already carries; the profile's copy stays empty.
            considered: Vec::new(),
            rare: false,
            first_seen: first,
            last_seen: last,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod snapshot_tests {
    /// A parser commit made while an export runs is not seen half-way
    /// through it (EQLDB-328): the export's reads all come from the instant
    /// it opened the history.
    #[test]
    fn an_export_reads_one_instant_of_the_history() {
        let d = std::env::temp_dir().join(format!("eqldb-export-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("history.db");
        let parser = rusqlite::Connection::open(&path).unwrap();
        parser
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE drops (n INTEGER);
                 INSERT INTO drops VALUES (1);",
            )
            .unwrap();

        let export = super::open_snapshot(&path).unwrap();
        // The parser commits between the export's totals and its detail.
        parser.execute("INSERT INTO drops VALUES (2)", []).unwrap();
        let seen: i64 = export
            .query_row("SELECT COUNT(*) FROM drops", [], |r| r.get(0))
            .unwrap();
        drop(export);
        std::fs::remove_dir_all(&d).ok();
        assert_eq!(seen, 1, "the export saw a commit made after it began");
    }
}
