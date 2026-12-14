//! The command line: what it takes, and the usage text it prints.
//! Moved out of main.rs by EQLDB-204.

use super::*;

#[derive(Default)]
pub(crate) struct Args {
    pub(crate) skills: Option<PathBuf>,
    pub(crate) abilities: Option<PathBuf>,
    pub(crate) history: PathBuf,
    pub(crate) recipes: Option<PathBuf>,
    /// Recipes for *this* game, stated rather than crawled. Added to the
    /// book after the game filter; see `assets/recipes.json`.
    pub(crate) game_recipes: Option<PathBuf>,
    pub(crate) raids: Option<PathBuf>,
    pub(crate) class_armor: Option<PathBuf>,
    pub(crate) contributor: String,
    pub(crate) note: String,
    pub(crate) out: PathBuf,
    pub(crate) aa: Option<PathBuf>,
    pub(crate) aa_dump: Option<PathBuf>,
    pub(crate) achievements: Option<PathBuf>,
    pub(crate) tradeskills: Option<PathBuf>,
    pub(crate) sky: Option<PathBuf>,
    pub(crate) tasks: Option<PathBuf>,
    pub(crate) quests: Option<PathBuf>,
    pub(crate) spawn_rules: Option<PathBuf>,
    pub(crate) item_icons: Option<PathBuf>,
    pub(crate) zone_roster: Option<PathBuf>,
    pub(crate) exclude_servers: Vec<String>,
    pub(crate) item_facts: Option<PathBuf>,
    pub(crate) faction: Option<PathBuf>,
    pub(crate) consider: Option<PathBuf>,
    /// The item-id record `eqlparserd` accumulates by watching the game
    /// folder. It replaced `--inventory`, which read one dump at a time from
    /// a list of paths kept by hand, and the three Python folds behind it.
    pub(crate) item_ids: Option<PathBuf>,
    pub(crate) labels: Option<PathBuf>,
    pub(crate) books: Option<PathBuf>,
    pub(crate) spots: Option<PathBuf>,
    /// What forage yielded, per zone, from the log scan's
    /// `forage.<log>.json`. Until 22 Sep 2026 only the daemon's bundle
    /// carried forage, so a log parsed on the server contributed none of it
    /// and the summary printed `0 foraged zones` as though it had looked.
    pub(crate) forage: Option<PathBuf>,
    pub(crate) players: Option<PathBuf>,
    pub(crate) servers: Option<PathBuf>,
    pub(crate) expansions: Option<PathBuf>,
}

pub(crate) fn usage() -> ! {
    eprintln!(
        "usage: eqldb-export --contributor NAME [options]

  --config PATH        read every option below from a JSON file. Flags given
                       on the command line still win over it
  --contributor NAME   who is asserting this data (required; the ingest key)
  --history PATH       the history database eqldb-logscan wrote
                       [default build/history.db]
  --recipes PATH       a recipe book to carry along; omit to use the copy
                       embedded in eqlparser-core
  --note TEXT          free text to travel with the bundle
  --tradeskills PATH   combines from the log scan, for recipes reconstructed
                       from what was watched being made
  --sky PATH           the Plane of Sky quest chain from the log scan
  --tasks PATH         /api/tasks from a running daemon, for tracked quests
                       and the achievements that have been seen
  --zone-roster PATH   every zone the game has, as assets/zone-roster.json,
                       taken from its own achievements
  --game-recipes PATH  recipes for this game, stated rather than crawled, as
                       assets/recipes.json. Added to the book after the game
                       filter has taken the other game's out
  --raids PATH         which creatures are raid encounters, stated rather
                       than derived, as assets/raids.json
  --class-armor PATH   which armour set belongs to which class, and how many
                       pieces a whole one is, as assets/class-armor.json. The
                       pieces themselves are found from the tooltip readings
  --item-icons PATH    which icon each item shows, as assets/item-icons.json,
                       read off the tooltips by tools/match-item-icons.py
  --spawn-rules PATH   how creatures come back, as assets/spawn-rules.json.
                       Transcribed: nothing in a log states a respawn timer
                       or an instance lockout
  --quests PATH        hand-written quest walkthroughs, as assets/quests.json.
                       Transcribed rather than parsed: no log states a quest's
                       giver, steps or reward
  --exclude-server S   leave a server's characters out entirely; repeatable.
                       Use for beta and test servers, whose costs and drops
                       are a different game from the live one
  --item-facts PATH    item tooltips transcribed from screenshots
  --faction PATH       creature/faction pairs from tools/import-faction.py
  --consider PATH      creature levels and rare markers from
                       tools/import-consider.py
  --skills PATH        skill ceilings from tools/import-skills.py
  --abilities PATH     the Actions window's abilities, read off their tooltips
  --item-ids PATH      the item-id record eqlparserd accumulates from the
                       client's inventory dumps and loot filters, normally
                       ~/.config/eqlparser/item-ids.json. Carries the ids and,
                       where the loot filter stated one, the icon — which
                       outranks any icon matched from a screenshot.
  --spots PATH         creature kill positions, merged from the log scan's
                       build/spots.<log>.json by tools/merge-imports.py
  --forage PATH        what forage yielded per zone, merged from the log
                       scan's build/forage.<log>.json by tools/merge-imports.py
  --books PATH         book pages from tools/import-books.py, which reads
                       the crops pipeline/scan_books.py cuts
  --labels PATH        map markers from tools/import-labels.py, which reads
                       the eqmaps label store
  --players PATH       player roster from tools/import-players.py, kept out
                       of the bestiary
  --servers PATH       assets/servers.json: which ruleset each server plays
                       by, used to pool loot and item flags
  --expansions PATH    assets/expansions.json: which expansion each zone
                       belongs to
  --aa PATH            AA catalogue from tools/import-aa.py
  --aa-dump PATH       the client's own AA listing from tools/import-aa-dump.py;
                       supplies ability ids, per-rank costs and per-rank text
  --achievements PATH  the achievement window from tools/import-achievements.py;
                       supplies categories and requirements, earned or not
  -o, --out PATH       where to write it [default eqldb-bundle.json]"
    );
    std::process::exit(2)
}

pub(crate) fn parse_args() -> Args {
    let mut a = Args {
        history: default_history(),
        recipes: None,
        game_recipes: None,
        raids: None,
        class_armor: None,
        contributor: String::new(),
        note: String::new(),
        out: PathBuf::from("eqldb-bundle.json"),
        aa: None,
        aa_dump: None,
        achievements: None,
        tradeskills: None,
        sky: None,
        tasks: None,
        quests: None,
        spawn_rules: None,
        item_icons: None,
        zone_roster: None,
        exclude_servers: Vec::new(),
        item_facts: None,
        faction: None,
        consider: None,
        item_ids: None,
        skills: None,
        abilities: None,
        labels: None,
        books: None,
        spots: None,
        forage: None,
        players: None,
        servers: None,
        expansions: None,
    };
    // The config is read first so the command line can override it.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = argv.iter().position(|x| x == "--config") {
        let Some(path) = argv.get(i + 1) else { usage() };
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Config>(&t).map_err(|e| e.to_string()))
        {
            Ok(cfg) => cfg.apply(&mut a),
            Err(e) => {
                eprintln!("eqldb-export: reading config {path}: {e}");
                std::process::exit(1);
            }
        }
    }

    let mut it = argv.into_iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--config" => {
                value();
            }
            "--contributor" => a.contributor = value(),
            "--history" => a.history = PathBuf::from(value()),
            "--recipes" => a.recipes = Some(PathBuf::from(value())),
            "--game-recipes" => a.game_recipes = Some(PathBuf::from(value())),
            "--raids" => a.raids = Some(PathBuf::from(value())),
            "--class-armor" => a.class_armor = Some(PathBuf::from(value())),
            "--note" => a.note = value(),
            "--aa" => a.aa = Some(PathBuf::from(value())),
            "--aa-dump" => a.aa_dump = Some(PathBuf::from(value())),
            "--achievements" => a.achievements = Some(PathBuf::from(value())),
            "--tradeskills" => a.tradeskills = Some(PathBuf::from(value())),
            "--sky" => a.sky = Some(PathBuf::from(value())),
            "--tasks" => a.tasks = Some(PathBuf::from(value())),
            "--quests" => a.quests = Some(PathBuf::from(value())),
            "--spawn-rules" => a.spawn_rules = Some(PathBuf::from(value())),
            "--item-icons" => a.item_icons = Some(PathBuf::from(value())),
            "--zone-roster" => a.zone_roster = Some(PathBuf::from(value())),
            "--exclude-server" => a.exclude_servers.push(value()),
            "--item-facts" => a.item_facts = Some(PathBuf::from(value())),
            "--faction" => a.faction = Some(PathBuf::from(value())),
            "--consider" => a.consider = Some(PathBuf::from(value())),
            "--skills" => a.skills = Some(PathBuf::from(value())),
            "--abilities" => a.abilities = Some(PathBuf::from(value())),
            "--item-ids" => a.item_ids = Some(PathBuf::from(value())),
            "--labels" => a.labels = Some(PathBuf::from(value())),
            "--books" => a.books = Some(PathBuf::from(value())),
            "--spots" => a.spots = Some(PathBuf::from(value())),
            "--forage" => a.forage = Some(PathBuf::from(value())),
            "--players" => a.players = Some(PathBuf::from(value())),
            "--servers" => a.servers = Some(PathBuf::from(value())),
            "--expansions" => a.expansions = Some(PathBuf::from(value())),
            "-o" | "--out" => a.out = PathBuf::from(value()),
            "-h" | "--help" => usage(),
            _ => usage(),
        }
    }
    if a.contributor.trim().is_empty() {
        eprintln!(
            "eqldb-export: --contributor is required: a bundle replaces everything its\n\
                   contributor previously asserted, so it has to say who that is.\n"
        );
        usage();
    }
    a
}

/// Where the history is when nobody says.
///
/// `tools/refresh.sh` always passes `--history`, at a path under its own work
/// directory, because the history is written fresh there on every run by the
/// log scan. This default is for somebody running the export by hand.
///
/// It used to be `~/.config/eqlparser/history.db` — the last line in this
/// repository that knew where another program keeps its data. Pointing at
/// eqldb's own `build/` is the whole of what retiring the daemon means: the
/// history is this project's now, built by this project, and there is nothing
/// left here that reaches into eqlparser's home.
pub(crate) fn default_history() -> PathBuf {
    PathBuf::from("build/history.db")
}
