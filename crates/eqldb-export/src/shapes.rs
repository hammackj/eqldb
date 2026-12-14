//! The shapes of the files the export reads: the parser's dumps, the client's
//! tables, the stated assets, and the config.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// The shape `assets/expansions.json` uses.
#[derive(Default, serde::Deserialize)]
pub(crate) struct ExpansionFile {
    /// Which game's expansions these are. Required: the two games do not share
    /// a zone list, and a catalogue that does not say is a catalogue that
    /// cannot be placed.
    #[serde(default)]
    pub(crate) game: String,
    #[serde(default)]
    pub(crate) expansions: Vec<Expansion>,
    #[serde(default)]
    pub(crate) zones: Vec<ExpansionZone>,
}

/// The shape `assets/servers.json` uses.
#[derive(Default, serde::Deserialize)]
pub(crate) struct ServerFile {
    #[serde(default)]
    pub(crate) rulesets: Vec<Ruleset>,
    #[serde(default)]
    pub(crate) servers: Vec<RegistryServer>,
}

/// One line of the server registry.
///
/// The registry is the one place a game tag survives outside the bundle
/// header, and it is not an oversight. `assets/servers.json` lists every
/// server both games have — Bertoxxulous is EverQuest's, and no amount of
/// Legends data will make it otherwise — so the tag here is a fact about the
/// server rather than a copy of the bundle's own.
///
/// It earns its keep twice. It filters the registry down to the servers this
/// bundle could possibly be describing, and it catches a reading filed against
/// the other game's server, which is a contradiction rather than a preference.
#[derive(Default, serde::Deserialize)]
pub(crate) struct RegistryServer {
    #[serde(default)]
    pub(crate) game: String,
    #[serde(flatten)]
    pub(crate) rules: ServerRules,
}

impl RegistryServer {
    /// Whether this server belongs to the game the bundle describes.
    ///
    /// An entry with no tag counts, because the registry predates the tag and
    /// a server nobody has classified should not vanish from the picker.
    pub(crate) fn is_ours(&self) -> bool {
        let tag = self.game.trim();
        tag.is_empty()
            || eqlparser_core::game::Game::parse(tag) == Some(eqldb_core::bundle::SITE_GAME)
    }
}

/// The default for a server nobody has written a line for.
///
/// Standard is right far more often than not — it is every classic server —
/// and being wrong here is visible rather than silent: the export names the
/// servers it fell back on, so a new Mischief-like server shows up in the run
/// output the first time a log from it is parsed.
pub(crate) const DEFAULT_RULESET: &str = "standard";

/// The shape `tools/import-players.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct PlayerFile {
    #[serde(default)]
    pub(crate) players: Vec<PlayerRow>,
}

#[derive(serde::Deserialize)]
pub(crate) struct PlayerRow {
    pub(crate) name: String,
}

/// A row from an importer, carrying the game tag the importer wrote.
///
/// The importers run per log, and `tools/refresh.sh` runs them over every log
/// in the config — which may be a mix of both games, since one machine can
/// play both. Each writes the game onto every row it produces, and the export
/// used to pass that straight through for the site to filter on.
///
/// It cannot any more. A bundle names its game once and the row types have no
/// tag left to carry, so an untagged EverQuest row would arrive in a Legends
/// bundle indistinguishable from a Legends one. Without this wrapper serde
/// would simply ignore the `game` key and the rows would flow silently — which
/// is not hypothetical: `assets/item-facts.json` holds a tooltip reading
/// tagged `everquest` today.
///
/// So the boundary moved here, alongside the history query's `THIS_GAME`.
#[derive(serde::Deserialize)]
pub(crate) struct Tagged<T> {
    #[serde(default)]
    pub(crate) game: String,
    #[serde(flatten)]
    pub(crate) row: T,
}

/// Keep the rows describing this game, and say how many were not.
///
/// A row with no tag is kept. The importers have not always written one, and
/// dropping a contributor's whole faction history because an older tool did
/// not stamp it would be a worse failure than the one this prevents.
pub(crate) fn only_ours<T>(rows: Vec<Tagged<T>>, what: &str) -> Vec<T> {
    let mut dropped = 0usize;
    let kept: Vec<T> = rows
        .into_iter()
        .filter_map(|t| {
            let tag = t.game.trim();
            let ours = tag.is_empty()
                || eqlparser_core::game::Game::parse(tag) == Some(eqldb_core::bundle::SITE_GAME);
            if ours {
                Some(t.row)
            } else {
                dropped += 1;
                None
            }
        })
        .collect();
    if dropped > 0 {
        eprintln!(
            "eqldb-export: left out {dropped} {what} from another game. This bundle \
             describes {} and says so once, at the top.",
            eqldb_core::bundle::SITE_GAME.label(),
        );
    }
    kept
}

/// The shape `tools/import-labels.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct LabelFile {
    #[serde(default)]
    pub(crate) zones: Vec<Tagged<ZoneShortname>>,
    #[serde(default)]
    pub(crate) markers: Vec<Tagged<ZoneMarker>>,
}

/// The shape `tools/import-books.py` writes.
///
/// The pages are nested inside their book, which is the bundle's own shape
/// and not a convenience here: a page's key is the book's, so a flat file
/// would have to spell the title on every row and could disagree with itself
/// halfway down a spread.
#[derive(serde::Deserialize)]
pub(crate) struct BookFile {
    #[serde(default)]
    pub(crate) books: Vec<Tagged<Book>>,
}

/// The shape the log scan writes to `build/spots.<log>.json`, merged.
#[derive(serde::Deserialize)]
pub(crate) struct SpotFile {
    #[serde(default)]
    pub(crate) spots: Vec<Tagged<CreatureSpotRow>>,
}

/// The shape the log scan writes to `build/forage.<log>.json`, merged.
///
/// One row per zone per log; several logs concatenated by
/// `tools/merge-imports.py` can name a zone more than once, and
/// [`fold_forage`] makes it one.
#[derive(serde::Deserialize)]
pub(crate) struct ForageFile {
    #[serde(default)]
    pub(crate) zones: Vec<Tagged<eqldb_core::bundle::ZoneForaged>>,
}

/// One row per zone, from however many logs foraged there.
///
/// Counts add, because each log's attempts are its own: two characters
/// foraging in one zone are two sets of attempts, not one seen twice. The
/// window is the widest the rows state, and a zero is "not stated" rather
/// than the epoch.
pub(crate) fn fold_forage(
    rows: Vec<eqldb_core::bundle::ZoneForaged>,
) -> Vec<eqldb_core::bundle::ZoneForaged> {
    use std::collections::BTreeMap;
    let mut by_zone: BTreeMap<String, (BTreeMap<String, u64>, eqldb_core::bundle::ZoneForaged)> =
        BTreeMap::new();
    for r in rows {
        let zone = r.zone.trim().to_string();
        if zone.is_empty() {
            continue;
        }
        let (items, acc) = by_zone.entry(zone.clone()).or_insert_with(|| {
            (
                BTreeMap::new(),
                eqldb_core::bundle::ZoneForaged {
                    zone,
                    ..Default::default()
                },
            )
        });
        for i in r.items {
            *items.entry(i.item.trim().to_string()).or_default() += i.times;
        }
        acc.empty += r.empty;
        if r.first_seen != 0 && (acc.first_seen == 0 || r.first_seen < acc.first_seen) {
            acc.first_seen = r.first_seen;
        }
        acc.last_seen = acc.last_seen.max(r.last_seen);
    }
    by_zone
        .into_values()
        .map(|(items, mut z)| {
            z.items = items
                .into_iter()
                .filter(|(item, _)| !item.is_empty())
                .map(|(item, times)| eqldb_core::bundle::ForagedItem { item, times })
                .collect();
            z
        })
        .collect()
}

/// The shape `tools/import-consider.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct ConsiderFile {
    #[serde(default)]
    pub(crate) considers: Vec<Tagged<Consider>>,
}

/// The shape `tools/import-achievements.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct AchievementFile {
    #[serde(default)]
    pub(crate) achievements: Vec<Tagged<Achievement>>,
}

/// The shape `tools/import-aa-dump.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct AaDumpFile {
    #[serde(default)]
    pub(crate) abilities: Vec<AaDumpAbility>,
}

#[derive(serde::Deserialize)]
pub(crate) struct AaDumpAbility {
    pub(crate) ability_id: u32,
    pub(crate) name: String,
    /// Which game this listing came from. `tools/import-aa-dump.py` has
    /// always written it and this has always ignored it, which is the whole
    /// of the bug it now fixes.
    #[serde(default)]
    pub(crate) game: Option<String>,
    /// The classes a dump actually showed buying this, from the `/say AA:`
    /// marker beside the listing. Empty means the dumps carried no marker,
    /// not that nothing can buy it.
    #[serde(default)]
    pub(crate) classes: Vec<String>,
    /// Whether position one of this listing is the ability's rank one —
    /// true only of a character who owned nothing when it was taken. See
    /// `tools/import-aa-dump.py --from-rank-one`.
    #[serde(default)]
    pub(crate) anchored: bool,
    /// The window's tab, which is what the catalogue calls a category.
    #[serde(default)]
    pub(crate) category: String,
    /// The window's own Category column, which holds an expansion name.
    #[serde(default)]
    pub(crate) expansion: String,
    /// The ability's real rank count, from the window's Cur/Max. Zero where
    /// no screenshot covered it.
    #[serde(default)]
    pub(crate) ranks_total: u32,
    #[serde(default)]
    pub(crate) ranks: Vec<AaDumpRank>,
}

#[derive(serde::Deserialize)]
pub(crate) struct AaDumpRank {
    pub(crate) cost: i64,
    #[serde(default)]
    pub(crate) description: String,
}

/// The shape `tools/import-faction.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct FactionFile {
    #[serde(default)]
    pub(crate) hits: Vec<Tagged<FactionHit>>,
    /// What was handed to whom, and what it moved. Same file because it is
    /// the same pass over the same log: a burst is a kill's or a hand-in's,
    /// and only one reader can decide which.
    #[serde(default)]
    pub(crate) turnins: Vec<Tagged<TurnIn>>,
}

/// Tooltip lines that name a socket rather than an effect.
pub(crate) const SOCKET: &[&str] = &[
    "Focus Exaltation:",
    "Click Exaltation:",
    "Worn Exaltation:",
    "Proc Exaltation:",
    "Ornamentation:",
];

/// Everything the export needs, in a file instead of on the command line.
///
/// The invocation had reached fifteen flags and was being retyped by hand
/// every run, which is a transcription error waiting to happen in a project
/// whose whole argument is that transcription errors matter. Every field is
/// optional; a flag given on the command line still wins, so the config is a
/// set of defaults rather than a cage.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    #[serde(default)]
    pub(crate) skills: Option<PathBuf>,
    #[serde(default)]
    pub(crate) abilities: Option<PathBuf>,
    pub(crate) contributor: Option<String>,
    pub(crate) note: Option<String>,
    pub(crate) out: Option<PathBuf>,
    pub(crate) exclude_servers: Option<Vec<String>>,
    pub(crate) recipes: Option<PathBuf>,
    pub(crate) game_recipes: Option<PathBuf>,
    pub(crate) raids: Option<PathBuf>,
    pub(crate) class_armor: Option<PathBuf>,
    pub(crate) aa: Option<PathBuf>,
    pub(crate) aa_dump: Option<PathBuf>,
    pub(crate) achievements: Option<PathBuf>,
    pub(crate) item_facts: Option<PathBuf>,
    pub(crate) faction: Option<PathBuf>,
    pub(crate) consider: Option<PathBuf>,
    pub(crate) item_ids: Option<PathBuf>,
    pub(crate) labels: Option<PathBuf>,
    pub(crate) books: Option<PathBuf>,
    pub(crate) spots: Option<PathBuf>,
    pub(crate) forage: Option<PathBuf>,
    pub(crate) players: Option<PathBuf>,
    pub(crate) servers: Option<PathBuf>,
    pub(crate) expansions: Option<PathBuf>,
    pub(crate) tradeskills: Option<PathBuf>,
    pub(crate) sky: Option<PathBuf>,
    pub(crate) tasks: Option<PathBuf>,
    pub(crate) quests: Option<PathBuf>,
    pub(crate) spawn_rules: Option<PathBuf>,
    pub(crate) item_icons: Option<PathBuf>,
    pub(crate) zone_roster: Option<PathBuf>,
    /// The default game for the logs below, read by tools/refresh.sh and
    /// passed to the *parser*, which follows both games and has to tag each
    /// log as it reads it.
    ///
    /// This program no longer reads it. The bundle it writes describes one
    /// game and names it once; what used to come from here now comes from
    /// [`SITE_GAME`](eqldb_core::bundle::SITE_GAME), and the history rows
    /// belonging to the other game are filtered out rather than relabelled.
    /// Still declared, because refresh.sh needs it and the two readers must
    /// not disagree about what may be in the file.
    #[allow(dead_code)]
    pub(crate) game: Option<String>,
    /// Read by tools/refresh.sh, not by this program. Declared so the config
    /// can hold the whole pipeline's inputs in one place without tripping
    /// deny_unknown_fields.
    #[allow(dead_code)]
    pub(crate) log: Option<PathBuf>,
    /// Several logs, each with the game it belongs to. Read by
    /// tools/refresh.sh; this program works off the history database the
    /// parser filled from them, which already knows which game each row came
    /// from, so it needs the list only to not reject the config.
    #[allow(dead_code)]
    pub(crate) logs: Option<Vec<serde_json::Value>>,
    /// Where each screenshot pass leaves its batch, by kind. Read by
    /// tools/refresh.sh, which folds them into `assets/` before this program
    /// runs — so by the time the export reads `item_facts` and `abilities`
    /// above, those assets already carry the batch. Declared here only to
    /// satisfy `deny_unknown_fields`.
    #[allow(dead_code)]
    pub(crate) intake: Option<serde_json::Value>,
    /// The vendored community item catalogue. Ingested directly rather than
    /// travelling in a bundle, the same as the client's spell database: it is
    /// a third-party file identical on every machine, so there is nobody to
    /// attribute it to. tools/refresh.sh reads this; the export does not.
    #[allow(dead_code)]
    pub(crate) item_catalogue: Option<PathBuf>,
    /// Vestigial, and deliberately still accepted. Nothing reads either of
    /// these now: `eqlparserd` finds the client's dumps by watching the game
    /// folder, so there is no list of paths to keep. They stay declared
    /// because `deny_unknown_fields` is on and a config written before the
    /// change would otherwise be rejected outright — at the export step,
    /// after the logs have been parsed.
    #[allow(dead_code)]
    pub(crate) inventory_dump: Option<PathBuf>,
    /// Several inventory dumps, each with the game it came from. Vestigial,
    /// like `inventory_dump` above.
    ///
    /// Declared for the same reason and learned the hard way: refresh.sh
    /// understood this key and the exporter did not, so a run parsed 335 MB
    /// of logs for two hours and then died at the export step on
    /// `unknown field inventory_dumps`. The two readers see one file and
    /// must not disagree about what may be in it — see the test below, which
    /// checks the shipped example against this struct.
    #[allow(dead_code)]
    pub(crate) inventory_dumps: Option<Vec<serde_json::Value>>,
    /// The eqmaps `labels/` directory that `tools/import-labels.py` reads.
    #[allow(dead_code)]
    pub(crate) label_store: Option<PathBuf>,
    /// Where eqmaps writes its web SVGs, copied into `assets/maps`.
    #[allow(dead_code)]
    pub(crate) site_maps: Option<PathBuf>,
    /// The deploy env of the box tools/refresh.sh ingests into.
    #[allow(dead_code)]
    pub(crate) build_env: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) work_dir: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) achievement_dump: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) spells: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) game_dir: Option<PathBuf>,
}

/// Expand a leading `~` against $HOME.
///
/// The shell does this before a flag ever reaches a program, so `--history
/// ~/x` has always worked and `"history": "~/x"` never has — and the config
/// this repository ships as its example writes exactly that. It failed with
/// "no history database at ~/.config/eqlparser/history.db", naming the path
/// it had not expanded, which reads like the file is missing rather than like
/// the tilde is the problem.
///
/// Only a leading `~/`. A path that merely contains one is a path.
pub(crate) fn expand_home(p: PathBuf) -> PathBuf {
    let Some(rest) = p.to_str().and_then(|s| s.strip_prefix("~/")) else {
        return p;
    };
    match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home).join(rest),
        None => p,
    }
}

impl Config {
    /// Fold the file's values into the defaults, before the command line runs.
    pub(crate) fn apply(self, a: &mut Args) {
        // Every path out of the file goes through `expand_home`.
        //
        // The shell expands a tilde it sees written down and never one that
        // arrives from a JSON file, so `"item_facts": "~/Pictures/..."` reached
        // this program as a literal `~` and failed as a missing file, naming
        // the path it had not expanded. `expand_home` was written for exactly
        // that, kept its tests, and was wired to nothing -- the compiler had
        // been reporting it as dead code, which is what it was.
        fn home(p: Option<PathBuf>) -> Option<PathBuf> {
            p.map(expand_home)
        }
        if let Some(v) = self.contributor {
            a.contributor = v
        }
        if let Some(v) = self.note {
            a.note = v
        }
        if let Some(v) = self.out {
            a.out = expand_home(v)
        }
        if let Some(v) = self.exclude_servers {
            a.exclude_servers = v
        }
        a.recipes = home(self.recipes).or(a.recipes.take());
        a.game_recipes = home(self.game_recipes).or(a.game_recipes.take());
        a.raids = home(self.raids).or(a.raids.take());
        a.class_armor = home(self.class_armor).or(a.class_armor.take());
        a.aa = home(self.aa).or(a.aa.take());
        a.quests = home(self.quests).or(a.quests.take());
        a.spawn_rules = home(self.spawn_rules).or(a.spawn_rules.take());
        a.item_icons = home(self.item_icons).or(a.item_icons.take());
        a.zone_roster = home(self.zone_roster).or(a.zone_roster.take());
        a.item_facts = home(self.item_facts).or(a.item_facts.take());
        a.aa_dump = home(self.aa_dump).or(a.aa_dump.take());
        a.achievements = home(self.achievements).or(a.achievements.take());
        a.faction = home(self.faction).or(a.faction.take());
        a.consider = home(self.consider).or(a.consider.take());
        a.item_ids = home(self.item_ids).or(a.item_ids.take());
        a.skills = home(self.skills).or(a.skills.take());
        a.abilities = home(self.abilities).or(a.abilities.take());
        a.labels = home(self.labels).or(a.labels.take());
        a.books = home(self.books).or(a.books.take());
        a.spots = home(self.spots).or(a.spots.take());
        a.forage = home(self.forage).or(a.forage.take());
        a.players = home(self.players).or(a.players.take());
        a.servers = home(self.servers).or(a.servers.take());
        a.expansions = home(self.expansions).or(a.expansions.take());
        a.tradeskills = home(self.tradeskills).or(a.tradeskills.take());
        a.sky = home(self.sky).or(a.sky.take());
        a.tasks = home(self.tasks).or(a.tasks.take());
    }
}

/// The shape the Actions-window capture writes.
#[derive(serde::Deserialize)]
pub(crate) struct AbilityFile {
    #[serde(default)]
    pub(crate) abilities: Vec<eqldb_core::bundle::Ability>,
}

/// The shape `tools/import-skills.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct SkillFile {
    #[serde(default)]
    pub(crate) skills: Vec<Tagged<eqldb_core::bundle::SkillObserved>>,
}

/// The shape `assets/item-facts.json` uses.
#[derive(serde::Deserialize)]
pub(crate) struct ItemFactsFile {
    // No top-level `server` is read any more.
    //
    // It was the file's default for every entry that named none, and the
    // argument for it was sound while one person transcribed their own
    // screenshots: one folder, one character, one server, and repeating it
    // per entry is 271 chances to mistype it. Contributed batches ended
    // that. A file can now hold readings from several servers and readings
    // from none, and a file-wide default cannot express the third case at
    // all -- it turns "nobody recorded this" into a confident answer.
    //
    // The field may still appear in the file; serde ignores what it is not
    // told to read, and this struct does not deny unknown fields.
    #[serde(default)]
    pub(crate) items: Vec<Tagged<ItemFacts>>,
}

/// The shape `tools/import-aa.py` writes.
#[derive(serde::Deserialize)]
pub(crate) struct AaBook {
    #[serde(default)]
    pub(crate) note: String,
    #[serde(default)]
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) abilities: Vec<AaAbility>,
}
