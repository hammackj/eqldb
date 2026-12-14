//! Read a log the way eqldb wants to read it, with no daemon involved.
//!
//! This is where the parse eqldb owns is driven from. `tools/refresh.sh`
//! used to start `eqlparserd` over each log, wait for it, interview four
//! HTTP endpoints and then reads the history database it wrote; every one of
//! those steps is a thing that can be running, stale, on the wrong port or
//! about a different game. Replacing them means owning the dispatch, and the
//! dispatch is all the daemon's engine actually is — every tracker it feeds
//! already lives in `eqlparser-core`.
//!
//! It starts as a census because coverage is not something to guess at. See
//! [`eqldb_core::logscan`] for the argument.
//!
//! Usage:
//!     eqldb-logscan --census LOG [LOG ...] [--keep N] [--json]
//!
//! The player name is taken from the filename, which is how the client names
//! logs — `eqlog_Corwin_freeport.txt` — and is what the parser needs to tell
//! "you" from everybody else.

use anyhow::{Context, Result};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use eqldb_core::logscan;
use eqlparser_core::collect::{
    AaCollector, CombatCollector, ConsiderCollector, FactionCause, FactionCollector,
    ForageCollector, MarkerCollector, PlayerCollector, QuestCollector, SkillCollector,
    SpotCollector, TradeCollector,
};
use eqlparser_core::feed::{Feed, Observer};
use eqlparser_core::game::Game;
use eqlparser_core::Parser;

fn usage() -> ! {
    eprintln!(
        "usage: eqldb-logscan --census LOG [LOG ...] [--keep N] [--json]

  --emit DIR     read every log once and write what the export consumes:
                 a history-shaped `history.db` in DIR, and sky/tradeskills/
                 tasks JSON per log, one file per log and kind.
  --aa LOG       alternate advancement purchases and what they cost.
  --quests LOG   the Plane of Sky chain and the task list — the two the
                 daemon only ever held in memory.
  --trades LOG   vendor prices and tradeskill combines.
  --combat LOG   drops, kill tallies and the bestiary — what the parser's
                 history database was for.
  --markers LOG  map markers written down at the spot, and the zone-name to
                 shortname pairs /who states alongside them.
  --players LOG  the roster of player characters /who has named.
  --skills LOG   the highest value seen for each skill.
  --faction LOG  attribute faction adjustments to the kill or hand-in that
                 caused them, as tools/import-faction.py does.
  --consider LOG collect levels and rare markers from consider lines, and
                 print them as JSON. The same shape tools/import-consider.py
                 writes, so the two can be diffed.
  --census LOG   count what a log contains: how many lines the grammar
                 recognises, which events they become, and what falls
                 through. Records nothing.
  --keep N       how many kinds of unrecognised line to remember
                 [default 50000; a 151 MB log has 25,225]
  --json         print the census as JSON instead of a report
  --game G       with --emit: which game the logs are (eql or eq);
                 default eql
  --tag NAME     with --emit and one log: name its per-log reports NAME
                 rather than the log's stem, so two same-named logs differ
  --player NAME  override the player name taken from the filename
  --recipes FILE a recipe book (tools/import-recipes.py writes one), so a
                 combine with no skill-up beside it still has a tradeskill
  There is no --db: nothing here reads the site database, and a URL carries
  a password while argv is world-readable"
    );
    std::process::exit(2)
}

/// The character a log belongs to.
///
/// `eqlparser-core` reads this off the filename already, and it is not a
/// guess: the client names the file after the character and the server. A log
/// renamed by hand has no character in it to find, and the parser's idea of
/// "you" would silently become nobody — so that case asks rather than
/// carrying on.
fn player_of(path: &Path) -> Option<String> {
    Parser::player_from_filename(&path.to_string_lossy())
}

fn main() -> Result<()> {
    let mut logs: Vec<PathBuf> = Vec::new();
    let mut keep = 50_000usize;
    let mut as_json = false;
    let mut player: Option<String> = None;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.into_iter();
    let mut mode_census = false;
    let mut mode_consider = false;
    let mut mode_faction = false;
    let mut mode_players = false;
    let mut mode_skills = false;
    let mut mode_markers = false;
    let mut mode_combat = false;
    let mut mode_trades = false;
    let mut mode_quests = false;
    let mut mode_aa = false;
    let mut emit: Option<String> = None;
    let mut tag: Option<String> = None;
    let mut game: Option<Game> = None;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--census" => mode_census = true,
            "--consider" => mode_consider = true,
            "--faction" => mode_faction = true,
            "--players" => mode_players = true,
            "--skills" => mode_skills = true,
            "--markers" => mode_markers = true,
            "--combat" => mode_combat = true,
            "--db" => {
                let given = it.next().unwrap_or_else(|| usage());
                if given.starts_with("postgres") {
                    anyhow::bail!(
                        "refusing a postgresql:// URL on the command line: it carries a \
                         password, and /proc/<pid>/cmdline is world-readable. Put it \
                         in $EQLDB_DATABASE instead."
                    );
                }
                anyhow::bail!(
                    "--db {given}: there is no SQLite site database since EQLDB-179. \
                     The database is the postgresql:// URL in $EQLDB_DATABASE."
                );
            }
            "--trades" => mode_trades = true,
            "--quests" => mode_quests = true,
            "--aa" => mode_aa = true,
            "--emit" => emit = it.next(),
            // What `--emit` names one log's reports, in place of its stem
            // (EQLDB-283). Two archives the client named alike, from two
            // folders, wrote the same files and the second read replaced the
            // first. The refresh passes a name unique to the path.
            "--tag" => tag = Some(it.next().unwrap_or_else(|| usage())),
            // Which game the log is (EQLDB-279). Every read here assumed
            // Legends, so an EverQuest log's kills were written into history
            // as Legends and reached a Legends bundle. The refresh passes the
            // game each configured log names.
            "--game" => {
                let g = it.next().unwrap_or_else(|| usage());
                game = Some(
                    Game::parse(&g)
                        .filter(|g| *g != Game::Unknown)
                        .ok_or_else(|| anyhow::anyhow!("--game {g:?} is not a game this reads"))?,
                );
            }
            // The parser stopped shipping EQTraders' book in 8993725, so the
            // embedded one is only the tools a combine hands back. Without a
            // book a combine that never skills you up has no tradeskill, and
            // a refresh re-filed three of hammackj's observed recipes under
            // an empty one. Read before the first `RecipeBook::embedded()`,
            // which is the only time it is looked at.
            "--recipes" => {
                let book = PathBuf::from(it.next().unwrap_or_else(|| usage()));
                if !book.is_file() {
                    anyhow::bail!(
                        "--recipes {}: no such file. A configured book that is \
                         not there would read every unattributed combine as \
                         having no tradeskill, and say nothing.",
                        book.display()
                    );
                }
                eqlparser_core::recipe::RecipeBook::use_file(book);
            }
            "--keep" => {
                keep = it
                    .next()
                    .unwrap_or_else(|| usage())
                    .parse()
                    .unwrap_or(50_000)
            }
            "--player" => player = it.next(),
            "--json" => as_json = true,
            "-h" | "--help" => usage(),
            other if other.starts_with('-') => usage(),
            other => logs.push(PathBuf::from(other)),
        }
    }
    if (!mode_census
        && !mode_consider
        && !mode_faction
        && !mode_players
        && !mode_skills
        && !mode_markers
        && !mode_combat
        && !mode_trades
        && !mode_quests
        && !mode_aa
        // Every mode is named twice -- once here, so the tool knows one was
        // asked for, and once below, where it runs. Adding it only below
        // prints the usage text and exits 2, which reads exactly like a
        // mistyped flag.
        && emit.is_none())
        || logs.is_empty()
    {
        usage();
    }
    if mode_consider {
        return consider(&logs, player.as_deref());
    }
    if mode_faction {
        return faction(&logs, player.as_deref());
    }
    if mode_players {
        return roster(&logs, player.as_deref());
    }
    if mode_skills {
        return skills(&logs, player.as_deref());
    }
    if mode_markers {
        return markers(&logs, player.as_deref());
    }
    if mode_combat {
        return combat(&logs, player.as_deref());
    }
    if mode_trades {
        return trades(&logs, player.as_deref());
    }
    if mode_quests {
        return quests(&logs, player.as_deref());
    }
    if mode_aa {
        return aa(&logs, player.as_deref());
    }
    if let Some(dir) = emit {
        return emit_all(
            &logs,
            std::path::Path::new(&dir),
            tag.as_deref(),
            game.unwrap_or(Game::EverQuestLegends),
        );
    }

    let mut all = serde_json::Map::new();
    for path in &logs {
        let who = match player.clone().or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!(
                "cannot tell whose log {} is. The client names a log after its \
                 character — eqlog_Corwin_freeport.txt — and the parser needs \
                 that to tell you from everybody else. Pass --player.",
                path.display()
            ),
        };
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let c = logscan::census(BufReader::new(file), &who, keep)?;
        if as_json {
            all.insert(
                path.display().to_string(),
                serde_json::json!({
                    "player": who,
                    "lines": c.lines,
                    "parsed": c.parsed,
                    "events": c.events,
                    "unrecognised": c.unrecognised,
                }),
            );
        } else {
            report(path, &who, &c);
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&all)?);
    }
    Ok(())
}

/// Rows of the unrecognised table to print. Everything else is summed into
/// one line rather than left off, so the report cannot imply it is the whole
/// of what the log contains.
const SHOW: usize = 30;

fn report(path: &Path, who: &str, c: &logscan::Census) {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    println!("{name}  ({who})");
    let pct = |n: u64| {
        if c.lines == 0 {
            0.0
        } else {
            n as f64 * 100.0 / c.lines as f64
        }
    };
    println!(
        "  {} line(s), {} parsed ({:.1}%)",
        c.lines,
        c.parsed,
        pct(c.parsed)
    );
    let unknown = c.unknown();
    println!(
        "  {unknown} became Unknown ({:.1}%) — the grammar saying it does not \
         model these, not that they are dull",
        pct(unknown)
    );

    // Most frequent first: what a log is mostly made of is the thing worth
    // seeing, and alphabetical order buries it.
    let mut rows: Vec<_> = c.events.iter().filter(|(k, _)| *k != "Unknown").collect();
    rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    println!("\n  events");
    for (k, n) in rows {
        println!("    {n:>9}  {k}");
    }

    if !c.unrecognised.is_empty() {
        let mut rows: Vec<_> = c.unrecognised.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let held = rows.len();
        println!(
            "\n  kinds of line nothing models — {held} kinds, {} line(s) \
             between them, commonest {SHOW} shown",
            rows.iter().map(|(_, n)| **n).sum::<u64>()
        );
        for (k, n) in rows.iter().take(SHOW) {
            let k: String = k.chars().take(96).collect();
            println!("    {n:>9}  {k}");
        }
        // What the table is not. Said in full because a list sorted by count
        // reads as the top of the log, and it is the top of what fitted.
        if held > SHOW {
            let rest: u64 = rows.iter().skip(SHOW).map(|(_, n)| **n).sum();
            println!("    {rest:>9}  in {} further kinds, not shown", held - SHOW);
        }
        if c.lines_dropped > 0 {
            println!(
                "    {:>9}  in kinds the --keep cap refused before they were \
                 counted — raise it to see them",
                c.lines_dropped
            );
        }
    }
    println!();
}

/// Collect consider lines through the feed, and print what the Python does.
///
/// Deliberately the same JSON as `tools/import-consider.py` writes, because
/// the only way to retire that script honestly is to show the two agree on a
/// real log rather than to argue that they should.
fn consider(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let mut c = ConsiderCollector::new();
    let mut source = String::new();
    for path in logs {
        let who = match player.map(str::to_string).or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!("cannot tell whose log {} is", path.display()),
        };
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut feed = Feed::new(who, Game::EverQuestLegends);
        let mut subs: Vec<&mut dyn Observer> = vec![&mut c];
        feed.read(BufReader::new(file), &mut subs)?;
        source = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
    }
    let rows: Vec<serde_json::Value> = c
        .seen()
        .values()
        .map(|r| {
            serde_json::json!({
                "creature": r.name,
                "levels": r.levels.iter()
                    .map(|(lv, n)| serde_json::json!({"level": lv, "times": n}))
                    .collect::<Vec<_>>(),
                "rare": r.rare,
                "raid": r.raid,
                "considers": r.considers(),
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "source": source,
            "orphan_raid_lines": c.orphan_raid_lines,
            "considers": rows,
        }))?
    );
    Ok(())
}

/// Attribute faction through the feed, in the shape the Python writes.
fn faction(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let mut c = FactionCollector::new();
    for path in logs {
        let who = match player.map(str::to_string).or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!("cannot tell whose log {} is", path.display()),
        };
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut feed = Feed::new(who, Game::EverQuestLegends);
        let mut subs: Vec<&mut dyn Observer> = vec![&mut c];
        feed.read(BufReader::new(file), &mut subs)?;
    }
    let (mut hits, mut turnins) = (Vec::new(), Vec::new());
    for ((cause, faction), moves) in c.moves() {
        let amounts: Vec<_> = moves
            .amounts
            .iter()
            .map(|(a, n)| serde_json::json!({"amount": a, "times": n}))
            .collect();
        match cause {
            FactionCause::Kill { creature, zone } => hits.push(serde_json::json!({
                "creature": creature, "zone": zone, "faction": faction,
                "adjustments": amounts, "kills": moves.times(),
            })),
            FactionCause::TurnIn { npc, item } => turnins.push(serde_json::json!({
                "npc": npc, "item": item, "faction": faction,
                "adjustments": amounts, "times": moves.times(),
            })),
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "bursts": c.bursts,
            "attributed_to_kill": c.to_kill,
            "attributed_to_turnin": c.to_turnin,
            "unattributed": c.unattributed,
            "faction_hits": hits,
            "turnins": turnins,
        }))?
    );
    Ok(())
}

/// Read a log with one collector subscribed, and hand it back.
///
/// Every mode below is the same three lines around a different collector, and
/// writing them out four times is how two of them end up disagreeing about
/// which logs they read.
fn with<C: Observer>(logs: &[PathBuf], player: Option<&str>, mut c: C) -> Result<C> {
    for path in logs {
        let who = match player.map(str::to_string).or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!("cannot tell whose log {} is", path.display()),
        };
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut feed = Feed::new(who, Game::EverQuestLegends);
        let mut subs: Vec<&mut dyn Observer> = vec![&mut c];
        feed.read(BufReader::new(file), &mut subs)?;
    }
    Ok(c)
}

fn roster(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let c = with(logs, player, PlayerCollector::new())?;
    let rows: Vec<_> = c
        .seen()
        .values()
        .map(|p| {
            serde_json::json!({
                "name": p.name, "level": p.level,
                "classes": p.classes, "race": p.race,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "rows": c.rows,
            "anonymous_rows": c.anonymous_rows,
            "players": rows,
        }))?
    );
    Ok(())
}

fn skills(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let c = with(logs, player, SkillCollector::new())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "rises": c.rises,
            "skills": c.best(),
        }))?
    );
    Ok(())
}

fn markers(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let c = with(logs, player, MarkerCollector::new())?;
    // The same fold tools/import-cartographer.py applies, so the two can be
    // compared: one row per name and spawn point, 15 units apart.
    let rows: Vec<_> = c
        .spawn_points(15.0)
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "name": m.name,
                "kind": m.kind.word(),
                "role": m.role, "zone": m.zone, "zone_short": m.zone_short,
                "x": m.x, "y": m.y, "z": m.z, "level": m.level,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "blocks_without_a_position": c.blocks_without_a_position,
            "zones": c.zones(),
            "markers": rows,
        }))?
    );
    Ok(())
}

/// Drops and kill tallies, as the history database holds them.
fn combat(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    // `with` builds its own collector per call and CombatCollector needs the
    // player up front, so this drives the feed directly.
    let mut c: Option<CombatCollector> = None;
    for path in logs {
        let who = match player.map(str::to_string).or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!("cannot tell whose log {} is", path.display()),
        };
        let coll = c.get_or_insert_with(|| CombatCollector::new(&who, Game::EverQuestLegends));
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut feed = Feed::new(who, Game::EverQuestLegends);
        let mut subs: Vec<&mut dyn Observer> = vec![coll];
        feed.read(BufReader::new(file), &mut subs)?;
    }
    let Some(c) = c else { return Ok(()) };
    let r = c.drops();
    let items: Vec<_> = r
        .items
        .iter()
        .flat_map(|i| {
            i.sources.iter().map(move |s| {
                serde_json::json!({
                    "item": i.item, "npc": s.npc, "looted": s.looted,
                    "quantity": s.quantity, "zones": s.zones,
                })
            })
        })
        .collect();
    let kills: Vec<_> = r
        .kills
        .iter()
        .map(|(npc, n)| serde_json::json!({"npc": npc, "kills": n}))
        .collect();
    let b = c.bestiary().report();
    let creatures: Vec<_> = b
        .npcs
        .iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name, "zone": p.zone, "difficulty": p.difficulty,
                "kills": p.kills, "deaths_to_it": p.deaths_to_it,
                "health_samples": p.health_samples,
                "health_min": p.health_min, "health_max": p.health_max,
                "max_hit": p.max_hit,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "drops": items,
            "kills": kills,
            "creatures": creatures,
        }))?
    );
    Ok(())
}

/// Vendor prices and combines, as the daemon serves them.
fn trades(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let book = eqlparser_core::recipe::RecipeBook::embedded();
    let c = with(
        logs,
        player,
        TradeCollector::with_book(Game::EverQuestLegends, book),
    )?;
    println!("{}", serde_json::to_string_pretty(&c.report())?);
    Ok(())
}

/// The Sky chain and the task list, as the daemon's two endpoints serve them.
///
/// The classes to report against are read off the log's own `/who` rows: the
/// Sky chain is per class, and a report for nobody in particular says nothing.
fn quests(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let mut q = QuestCollector::new();
    let mut roster = PlayerCollector::new();
    let mut who_am_i = String::new();
    for path in logs {
        let who = match player.map(str::to_string).or_else(|| player_of(path)) {
            Some(w) => w,
            None => anyhow::bail!("cannot tell whose log {} is", path.display()),
        };
        who_am_i = who.clone();
        let file =
            std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut feed = Feed::new(who, Game::EverQuestLegends);
        let mut subs: Vec<&mut dyn Observer> = vec![&mut q, &mut roster];
        feed.read(BufReader::new(file), &mut subs)?;
    }
    let classes: Vec<String> = roster
        .seen()
        .get(&who_am_i)
        .map(|p| p.classes.clone())
        .unwrap_or_default();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "classes": classes,
            "sky": q.sky(&classes, &classes),
            "tasks": q.tasks(),
        }))?
    );
    Ok(())
}

/// Alternate advancement purchases, as the history database holds them.
fn aa(logs: &[PathBuf], player: Option<&str>) -> Result<()> {
    let c = with(logs, player, AaCollector::new())?;
    let rows: Vec<_> = c
        .purchases()
        .iter()
        .map(|p| {
            serde_json::json!({
                "ability": p.ability,
                // Both, and never one silently standing for the other: a
                // toggle reaches client rank 10 at five real ranks. The
                // history database stores `client_rank` in its `rank` column,
                // because the price list it is lined up against numbers a
                // ladder the way the client does.
                "rank": p.rank,
                "client_rank": p.client_rank,
                "spent": p.spent,
                "last_seen": p.last_seen,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "earned": c.earned(),
            "unspent": c.unspent(),
            "purchases": rows,
        }))?
    );
    Ok(())
}

/// Read every log once and write everything the export consumes.
///
/// One pass per log with every collector subscribed, which is the point of a
/// feed: the daemon had to be started, polled and stopped for the four
/// reports, and the history was a second pass on top of that.
///
/// The JSON files keep the names the daemon's own fetch script gave them —
/// `sky.<tag>.json` — because the tag is what stops the last log parsed from
/// erasing the others. That cost the Plane of Sky its entire record once: 58
/// completions and 95 giver transcripts, because halas is listed after
/// freeport and has never been there.
/// The classes `/who` saw this character playing, which is the only place a
/// log states them.
fn classes_of(roster: &PlayerCollector, who: &str) -> Vec<String> {
    roster
        .seen()
        .get(who)
        .map(|p| p.classes.clone())
        .unwrap_or_default()
}

fn emit_all(logs: &[PathBuf], dir: &Path, tag: Option<&str>, game: Game) -> Result<()> {
    // The short form the sidecar files have always carried for Legends, and
    // its counterpart; the export reads either through `Game::parse`.
    let token = match game {
        Game::EverQuestLegends => "eql",
        Game::EverQuest => "eq",
        Game::Unknown => "unknown",
    };
    anyhow::ensure!(
        tag.is_none() || logs.len() == 1,
        "--tag names one log's reports, and {} logs were given",
        logs.len()
    );
    if let Some(t) = tag {
        anyhow::ensure!(
            !t.is_empty() && !t.contains(['/', '\\']),
            "--tag {t:?} is not a file-name part"
        );
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let db = dir.join("history.db");
    let conn =
        rusqlite::Connection::open(&db).with_context(|| format!("opening {}", db.display()))?;
    eqldb_core::history::create(&conn)?;

    // A skill ceiling is the highest anybody has reached, so it is one answer
    // across every log rather than one per log — which is what
    // tools/import-skills.py does by taking every log at once.
    let mut skills = SkillCollector::new();

    for path in logs {
        let name = path.to_string_lossy().to_string();
        let Some((character, server)) = Parser::identity_from_filename(&name) else {
            anyhow::bail!(
                "cannot tell whose log {} is, or which server. The client names \
                 a log eqlog_<Character>_<server>.txt and nothing inside it \
                 states either, so history keyed on both cannot be written.",
                path.display()
            )
        };
        let meta =
            std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;

        let mut combat = CombatCollector::new(&character, game);
        let book = eqlparser_core::recipe::RecipeBook::embedded();
        let mut trade = TradeCollector::with_book(game, book);
        let mut aa_c = AaCollector::new();
        let mut quest = QuestCollector::new();
        let mut roster = PlayerCollector::new();
        // The five the Python scrapers used to read. They ride the same pass
        // rather than opening the log five more times — which is the whole
        // point of a feed, and was five reads of a 161 MB file.
        let mut faction = FactionCollector::new();
        let mut consider = ConsiderCollector::new();
        let mut markers = MarkerCollector::new();
        let mut spots = SpotCollector::new();
        // Forage rode only the daemon until 22 Sep 2026, so every log parsed
        // on the server lost its `You have scrounged up` lines -- 594 MB of
        // them on 11 Sep -- and the export printed `0 foraged zones` as
        // though it had looked. EQLDB-250.
        let mut forage = ForageCollector::new();
        {
            let file =
                std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
            let mut feed = Feed::new(character.clone(), game);
            let mut subs: Vec<&mut dyn Observer> = vec![
                &mut combat,
                &mut trade,
                &mut aa_c,
                &mut quest,
                &mut roster,
                &mut faction,
                &mut consider,
                &mut markers,
                &mut spots,
                &mut forage,
                &mut skills,
            ];
            feed.read(BufReader::new(file), &mut subs)?;
        }

        let id = eqldb_core::history::LogIdentity {
            game: game.slug().into(),
            character: character.clone(),
            server: server.clone(),
            source: name.clone(),
            bytes: meta.len(),
            last_seen: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        };
        // Grants are read by eqldb's own `logread` rather than by a
        // collector, and that is deliberate: it owns the rule that a grant
        // belongs to the level announced *after* it, with a measured
        // eight-line window, and the evidence behind that window — thirty-one
        // login grants once filed under level 11 by a version without it.
        // Writing a second reader of the same lines is the mistake this whole
        // exercise exists to stop making. It costs a second pass over the
        // file, which is the cheaper half of the bargain.
        let text = std::fs::read(path)
            .with_context(|| format!("re-reading {} for spell grants", path.display()))?;
        let scan = eqldb_core::logread::scan(&text, 0);
        drop(text);

        let bestiary = combat.bestiary().report();
        eqldb_core::history::write(
            &conn,
            &id,
            &combat.drops(),
            &bestiary,
            &combat.bestiary().health_samples(),
            &trade.report(),
            aa_c.ladder(),
            &scan
                .grants
                .iter()
                .cloned()
                .map(|g| (g, 0))
                .collect::<Vec<_>>(),
            &classes_of(&roster, &character).join("/"),
        )?;

        // The tag is the log's stem, as it was when a script fetched these
        // off the daemon's API.
        let tag = match tag {
            Some(t) => t.to_string(),
            None => path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| character.clone()),
        };
        let classes = classes_of(&roster, &character);
        let out = |what: &str, v: &serde_json::Value| -> Result<()> {
            let p = dir.join(format!("{what}.{tag}.json"));
            std::fs::write(&p, serde_json::to_string_pretty(v)? + "\n")
                .with_context(|| format!("writing {}", p.display()))?;
            Ok(())
        };
        // The same names and shapes the Python wrote, so the merge below and
        // the export after it cannot tell which read the log.
        out(
            "players",
            &serde_json::json!({
                "note": "Player characters named by /who, read straight from the log.",
                "source": tag, "game": token,
                "players": roster.seen().values().map(|p| serde_json::json!({
                    "name": p.name, "level": p.level,
                    "classes": p.classes, "race": p.race,
                })).collect::<Vec<_>>(),
            }),
        )?;
        out(
            "consider",
            &serde_json::json!({
                "note": "Levels and rare markers read from consider lines.",
                "source": tag,
                "considers": consider.seen().values().map(|r| serde_json::json!({
                    "creature": r.name, "game": token,
                    "levels": r.levels.iter()
                        .map(|(lv, n)| serde_json::json!({"level": lv, "times": n}))
                        .collect::<Vec<_>>(),
                    "rare": r.rare, "raid": r.raid, "considers": r.considers(),
                })).collect::<Vec<_>>(),
            }),
        )?;
        {
            let (mut hits, mut turnins) = (Vec::new(), Vec::new());
            for ((cause, faction_name), moves) in faction.moves() {
                let adj: Vec<_> = moves
                    .amounts
                    .iter()
                    .map(|(a, n)| serde_json::json!({"amount": a, "times": n}))
                    .collect();
                match cause {
                    FactionCause::Kill { creature, zone } => hits.push(serde_json::json!({
                        "creature": faction.creature_display(creature).unwrap_or(creature),
                        "zone": faction.zone_display(zone).unwrap_or(zone),
                        "faction": faction_name, "adjustments": adj,
                        "kills": moves.times(), "game": token,
                    })),
                    FactionCause::TurnIn { npc, item } => turnins.push(serde_json::json!({
                        "npc": npc, "item": item, "faction": faction_name,
                        "adjustments": adj,
                        "offered": faction.offered.get(&(npc.clone(), item.clone())).copied()
                            .unwrap_or(0),
                        "handins": faction.handins.get(&(npc.clone(), item.clone())).copied()
                            .unwrap_or(0),
                        "game": token,
                    })),
                }
            }
            out(
                "faction",
                &serde_json::json!({
                    "note": "Which creatures and hand-ins move which factions.",
                    "source": tag,
                    "bursts_seen": faction.bursts,
                    "bursts_attributed": faction.to_kill,
                    "bursts_to_turnins": faction.to_turnin,
                    "hits": hits, "turnins": turnins,
                }),
            )?;
        }
        // Where a creature stood when it died, as against `carto`, which is
        // where somebody decided a pin belonged. Kept out of `carto` so the
        // two never blur: a marker is curated and these are not, and only
        // some of these will ever be drawn.
        out(
            "spots",
            &serde_json::json!({
                "note": "Creature positions from a /loc taken over its corpse. \
                         Many rows per creature is the shape: a creature with \
                         several spawn points produces several clusters, and \
                         nothing here averages them. `gap` is the seconds \
                         between the death and the reading, which is the whole \
                         reliability of the row.",
                "source": tag,
                "spots": spots.spots().iter().map(|s| serde_json::json!({
                    "name": s.name, "zone": s.zone, "zone_short": s.zone_short,
                    "x": s.x, "y": s.y, "z": s.z,
                    "at": s.at, "gap": s.gap, "game": token,
                })).collect::<Vec<_>>(),
            }),
        )?;
        // Written whether or not the log foraged, like every other kind here:
        // a file with no zones is "this log was read and holds no forage",
        // which a complete bundle may act on. No file would leave the export
        // unable to say it looked.
        //
        // Rows are the bundle's own `ZoneForaged`, so the export parses what
        // the daemon's bundle would have carried rather than a third shape.
        out(
            "forage",
            &serde_json::json!({
                "note": "What forage yielded, per zone, with the attempts that \
                         yielded nothing. A zone with no items is a zone that was \
                         foraged in and gave up none.",
                "source": tag,
                "unplaced": forage.homeless,
                "zones": forage.zones().iter().map(|(zone, z)| serde_json::json!({
                    "zone": zone,
                    "items": z.found.iter()
                        .map(|(item, times)| serde_json::json!({"item": item, "times": times}))
                        .collect::<Vec<_>>(),
                    "empty": z.empty,
                    "first_seen": z.first,
                    "last_seen": z.last,
                    "game": token,
                })).collect::<Vec<_>>(),
            }),
        )?;
        out(
            "carto",
            &serde_json::json!({
                "note": "Map markers written down at the spot, from the log.",
                "source": tag,
                "zones": markers.zones().iter().map(|(z, short)| serde_json::json!({
                    "zone": z, "zone_short": short, "game": token,
                })).collect::<Vec<_>>(),
                "markers": markers.spawn_points(15.0).into_iter().map(|m| serde_json::json!({
                    "name": m.name,
                    "kind": m.kind.word(),
                    "role": m.role, "zone": m.zone, "zone_short": m.zone_short,
                    "x": m.x, "y": m.y, "z": m.z, "level": m.level, "game": token,
                })).collect::<Vec<_>>(),
            }),
        )?;
        out("sky", &serde_json::to_value(quest.sky(&classes, &classes))?)?;
        out("tradeskills", &serde_json::to_value(trade.report())?)?;
        out("tasks", &serde_json::to_value(quest.tasks())?)?;
        // `quests` is the same report the daemon serves under both names.
        out("quests", &serde_json::to_value(quest.tasks())?)?;

        eprintln!(
            "eqldb-logscan: {tag} — {} drop row(s), {} kill tall(ies), {} creature(s)",
            combat
                .drops()
                .items
                .iter()
                .map(|i| i.sources.len())
                .sum::<usize>(),
            combat.drops().kills.len(),
            bestiary.npcs.len()
        );
    }
    // One file for every log, because a ceiling is the highest anybody has
    // reached rather than the highest in one sitting.
    //
    // Folded into whatever is already there, because the refresh calls this
    // once per log — so three processes write this file in turn, and the
    // first version simply overwrote, leaving the last log's eight skills
    // where sixty belonged. Taking the higher of the two is the same rule
    // the collector applies within a run: a skill only goes up, so a lower
    // reading is an older one.
    //
    // Safe to accumulate because a self run removes the file first; nothing
    // from a previous rebuild survives into this one.
    let path = dir.join("skills.json");
    // Keyed by game as well as skill (EQLDB-279): one file gathers every log,
    // and a ceiling reached in one game says nothing about the other.
    let best: std::collections::BTreeMap<(String, String), u32> = skills
        .best()
        .iter()
        .map(|(s, v)| ((token.to_string(), s.clone()), *v))
        .collect();
    merge_skills(&path, best)?;

    eprintln!("eqldb-logscan: wrote {}", db.display());
    Ok(())
}

/// Fold the skills already on file into `best` and write the result back.
///
/// Only a file that is not there yet counts as empty (EQLDB-317). Anything
/// else -- unreadable, not JSON, not the shape this writes -- stops the run
/// with the file untouched: it holds the highest value seen across every log
/// read before, and reading it as nothing replaced it with this run's alone.
/// Written beside the old one and renamed over it, so an interrupted write
/// cannot leave the next run a truncated file.
fn merge_skills(
    path: &std::path::Path,
    mut best: std::collections::BTreeMap<(String, String), u32>,
) -> Result<()> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let old: serde_json::Value = serde_json::from_str(&text)
                .with_context(|| format!("{} is not JSON; leaving it as it is", path.display()))?;
            let rows = old
                .get("skills")
                .and_then(|v| v.as_array())
                .with_context(|| format!("{} has no skills list", path.display()))?;
            for row in rows {
                let (Some(name), Some(v)) = (
                    row.get("skill").and_then(|v| v.as_str()),
                    row.get("at_least").and_then(|v| v.as_u64()),
                ) else {
                    anyhow::bail!("{} holds a row this did not write: {row}", path.display());
                };
                let v = u32::try_from(v).with_context(|| {
                    format!("{}: {name} at {v} is out of range", path.display())
                })?;
                let g = row.get("game").and_then(|v| v.as_str()).unwrap_or("eql");
                let e = best.entry((g.to_string(), name.to_string())).or_insert(0);
                *e = (*e).max(v);
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    }
    let text = serde_json::to_string_pretty(&serde_json::json!({
        "note": "The highest value seen for each skill, across every log read.",
        "source": "logs",
        "skills": best.iter()
            .map(|((g, s), v)| serde_json::json!({"skill": s, "at_least": v, "game": g}))
            .collect::<Vec<_>>(),
    }))? + "\n";
    let tmp = path.with_extension("json.partial");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::merge_skills;
    use std::collections::BTreeMap;

    fn one(skill: &str, v: u32) -> BTreeMap<(String, String), u32> {
        BTreeMap::from([(("eql".to_string(), skill.to_string()), v)])
    }

    /// A malformed accumulator stops the run and keeps its bytes; a missing
    /// one starts empty; a sound one merges (EQLDB-317).
    #[test]
    fn a_corrupt_skills_file_is_refused_not_replaced() {
        let d = std::env::temp_dir().join(format!("eqldb-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("skills.json");

        merge_skills(&path, one("Swimming", 40)).expect("a first run starts empty");
        merge_skills(&path, one("Fishing", 12)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("Swimming") && text.contains("Fishing"),
            "{text}"
        );

        for bad in [
            r#"{"skills": [{"skill": "Swim"#,
            r#"{"other": 1}"#,
            r#"{"skills": [{"skill": 3}]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(
                merge_skills(&path, one("Fishing", 99)).is_err(),
                "{bad} was accepted"
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                bad,
                "{bad} was replaced"
            );
        }
        std::fs::remove_dir_all(&d).ok();
    }
}
