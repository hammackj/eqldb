//! Read a machine's accumulated parse history and write a contribution
//! bundle.
//!
//! This reads `eqlparser`'s history database directly rather than asking the
//! parser to grow an export command. The two repositories stay independent
//! that way — eqldb owns both ends of its own contract, and the parser is not
//! made to know that a website exists. What it does *not* re-declare is the
//! domain model: recipes and creature profiles are `eqlparser-core` types,
//! deserialised as such, so only the handful of SQL column names below are
//! duplicated knowledge.
//!
//! The history database is the right thing to publish precisely because it
//! already outlives individual logs: it is keyed per source log, sums across
//! every character on file, and a re-parse replaces its own rows rather than
//! adding to them.
//!
//! ```text
//! eqldb-export --contributor hammackj -o bundle.json
//! ```

use anyhow::{Context, Result};
use eqldb_core::bundle::{
    AaAbility, AaObserved, Achievement, Augment, Book, Bundle, Consider, CreatureSpotRow,
    DropPlaceRow, DropRow, Expansion, ExpansionZone, FactionHit, ItemFacts, ItemIcon, ItemId,
    KillRow, LogSource, ObservedComponent, ObservedRecipe, Quest, QuestLine, Ruleset, ServerRules,
    SpawnKind, SpawnRule, SpellGrant, TurnIn, VendorRow, ZoneMarker, ZoneShortname,
};
use eqlparser_core::bestiary::{MeleeAgainst, NpcProfile};
use eqlparser_core::recipe::RecipeBook;
use eqlparser_core::skyquest::SkyReport;
use eqlparser_core::task::TaskReport;
use eqlparser_core::tradeskill::TradeskillReport;
use eqlparser_core::zone::Mode;
use rusqlite::{params, Connection, OpenFlags};
use sha2::{Digest, Sha256};

// Split out of this file by EQLDB-204, and glob-imported so `run` and the
// tests name everything as before.
mod args;
mod history;
mod quests;
mod shapes;
mod sources;

use args::*;
use history::*;
use quests::*;
use shapes::*;
use sources::*;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Rows of the Actions window that are not abilities.
///
/// The window lists them under "Basic" beside Backstab and Feign Death, and
/// the binary names them, so they arrive looking exactly like the real ones.
/// They are the client's own commands: ways of operating the game rather than
/// things a character can do, with no reuse, no class list and nothing to
/// rank or compare. A reader looking up what a Rogue can do does not want
/// `Sit`.
///
/// Filtered here rather than in `assets/abilities.json`, which `refresh.sh`
/// overwrites from an intake file outside this repository.
const NOT_AN_ABILITY: &[&str] = &[
    "Camp", "Disband", "Find", "Invite", "Sit", "Walk", "Who", "Yell",
];

fn main() {
    if let Err(e) = run() {
        eprintln!("eqldb-export: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args = parse_args();
    // Taken before anything moves out of `args`; see `inputs`.
    let declared = inputs(&args);
    let conn = open_snapshot(&args.history)?;
    note_excluded(&conn, &args.exclude_servers)?;
    // Which characters belong to this game, for the per-character tables that
    // carry no game column of their own.
    note_other_games_characters(&conn)?;
    report_unplaced_characters(&conn)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();

    let mut bundle = Bundle::new(args.contributor.trim(), now)
        .generated_by(concat!("eqldb-export ", env!("CARGO_PKG_VERSION")));
    bundle.note = args.note;

    report_other_games(&conn)?;
    bundle.logs = logs(&conn)?;
    bundle.drops = drops(&conn)?;
    bundle.kills = kills(&conn)?;
    bundle.vendors = vendors(&conn)?;
    bundle.creatures = creatures(&conn)?;
    // Who /who said is a person. Read before the cull so the roster can be
    // applied as evidence rather than as another guess.
    let mut roster: Vec<String> = Vec::new();
    if let Some(p) = &args.players {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: PlayerFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as a player roster", p.display()))?;
        roster = file.players.into_iter().map(|r| r.name).collect();
    }
    let (shed, named) = drop_unkilled(
        &mut bundle.creatures,
        &mut bundle.kills,
        &bundle.vendors,
        &bundle.logs,
        &roster,
    );
    if shed > 0 {
        eprintln!(
            "eqldb-export: left out {shed} creature(s) nothing was ever seen to kill \
             — mostly other players and their pets"
        );
    }
    if named > 0 {
        eprintln!(
            "eqldb-export: left out {named} creature(s) /who named as player \
             characters"
        );
    }
    let pets = drop_pets(&mut bundle.creatures, &mut bundle.kills, &bundle.drops);
    if pets > 0 {
        eprintln!(
            "eqldb-export: left out {pets} summoned pet row(s) across the bestiary \
             and the kill tallies. A pet exists only while its owner does, so \
             \"where do I meet this\" has no answer. Kept any that dropped \
             something or killed somebody"
        );
    }
    // Quests come from three places and are one list. A hand-written
    // walkthrough, a Sky chain entry and a tracked task are all descriptions
    // of the same kind of thing, so they are merged by name rather than filed
    // as three sections that would each be missing what the others know.
    // A file eqldb owns, not a table inside the parser's database. Absent is
    // simply no walkthroughs, the same as every other transcribed source here.
    bundle.quests = match &args.quests {
        Some(p) => quests(p)?,
        None => Vec::new(),
    };
    if let Some(p) = &args.item_icons {
        bundle.item_icons = item_icons(p)?;
    }
    if let Some(p) = &args.zone_roster {
        #[derive(serde::Deserialize)]
        struct File {
            #[serde(default)]
            zones: Vec<eqldb_core::bundle::RosterZone>,
        }
        if p.exists() {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            let file: File =
                serde_json::from_str(&text).with_context(|| format!("parsing {}", p.display()))?;
            bundle.zone_roster = file.zones;
        } else {
            eprintln!(
                "eqldb-export: no zone roster at {} — the site cannot say \
                       how many zones the game has",
                p.display()
            );
        }
    }
    if let Some(p) = &args.spawn_rules {
        let (default_seconds, rules) = spawn_rules(p)?;
        bundle.spawn_default_seconds = default_seconds;
        bundle.spawn_rules = rules;
    }
    if let Some(p) = &args.sky {
        merge_quests(&mut bundle.quests, sky_quests(p)?);
    }
    if let Some(p) = &args.tasks {
        merge_quests(&mut bundle.quests, task_quests(p)?);
        bundle.achievements = achievements(p)?;
    }
    // Every quest's dialogue, once all three sources have contributed it.
    let ours = our_characters(&bundle);
    keep_the_givers_words(&mut bundle.quests);
    anonymise_quest_dialogue(&mut bundle.quests, &ours);
    if let Some(p) = &args.item_facts {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: ItemFactsFile = serde_json::from_str(&text)
            .map_err(|e| blame_reading(&text, e))
            .with_context(|| format!("parsing {} as item tooltips", p.display()))?;
        // What the client itself calls each item, from the log.
        //
        // The game writes both kinds of apostrophe and it is not consistent
        // between items: one inventory dump holds `Barbarian Spiritist`s
        // Hammer +1` and `Brell's Girdle +5` side by side. So there is no
        // rule to apply, and converting everything to either form would
        // corrupt the names that already match.
        //
        // A transcriber, reading a screenshot, reasonably types the ordinary
        // apostrophe for both. Where that happens the tooltip stops joining
        // its own drop row — `key()` folds nothing — and one item becomes
        // two, one with stats and one with a source.
        //
        // The log is the client's own output and never writes one item two
        // ways, so where it knows a name it settles the question. This is not
        // tidying the client's words; it is preferring them to a reading of
        // them.
        let mut client_spelling: HashMap<String, String> = HashMap::new();
        for name in bundle
            .drops
            .iter()
            .map(|d| &d.item)
            .chain(bundle.vendors.iter().map(|v| &v.item))
        {
            client_spelling
                .entry(name.replace('`', "'").to_lowercase())
                .or_insert_with(|| name.clone());
        }
        let mut respelled = 0usize;
        let mut unsourced = 0usize;
        bundle.item_facts = only_ours(file.items, "tooltip reading(s)")
            .into_iter()
            .map(|mut f| {
                if let Some(theirs) = client_spelling.get(&f.item.replace('`', "'").to_lowercase())
                {
                    if *theirs != f.item {
                        f.item = theirs.clone();
                        respelled += 1;
                    }
                }
                // A reading that names no server is left naming none.
                //
                // This filled an empty server from the file's own top-level
                // one, which made a per-reading absence impossible to
                // express: every reading came out of the export naming a
                // server, and 345 of them named one because the file said so
                // rather than because anybody read it off a screenshot. A
                // defaulted server and an observed server were then the same
                // string, and nothing downstream could tell them apart.
                //
                // Nothing is lost by leaving it empty. The ruleset pass below
                // already counts these, files them under the default ruleset
                // and says how many there were -- and `freeport` is not in the
                // server registry either, so it resolved to that same default.
                // The only thing that changes is that the site stops saying
                // where a reading was taken when it does not know.
                // A reading that does not say how it was established does not
                // get told.
                //
                // This filled an empty `source` with "screenshot", which is
                // true of every reading on file and would have been an
                // invention the moment one arrived from anywhere else. It is
                // safe today only because the transcription pass sets the
                // field unconditionally — a guarantee that lives in another
                // repository and is asserted nowhere, which is worse than a
                // plain default because the reason it holds is not visible
                // from here.
                //
                // Empty now means unknown, which is what it is. Counted and
                // reported below, so a batch that stops stating it is noticed
                // rather than quietly relabelled.
                if f.source.is_empty() {
                    unsourced += 1;
                }
                // The grade lives in the name; trust it over a stated tier
                // only when no tier was given, so a base reading of a graded
                // item can still say so explicitly.
                if f.tier == 0 {
                    f.tier = eqldb_core::store::split_variant(&f.item).1;
                }
                // "Click Exaltation: Golem Metal Wand (Exaltation)" is a
                // socket and its contents, not an effect. Splitting it out
                // here keeps the distinction the tooltip blurs: the effect
                // belongs to whatever is slotted, and that can be moved.
                let (aug, rest): (Vec<_>, Vec<_>) = f
                    .effects
                    .iter()
                    .partition(|e| SOCKET.iter().any(|s| e.starts_with(s)));
                for line in aug {
                    let Some((head, what)) = line.split_once(':') else {
                        continue;
                    };
                    let what = what.trim();
                    // An empty socket is a socket, not an augment.
                    if what.eq_ignore_ascii_case("empty") {
                        continue;
                    }
                    f.augments.push(Augment {
                        slot: head.trim().trim_end_matches(" Exaltation").to_string(),
                        item: what.to_string(),
                    });
                }
                f.effects = rest.into_iter().cloned().collect();
                f
            })
            .collect();
        // What the batch carried that ItemFacts has no field for.
        //
        // Said every run rather than checked once. These are dropped, which
        // is correct — but a name here is a name that could later be added to
        // the struct meaning something else, and would then absorb this data
        // silently. Printing the set is what makes that collision visible
        // before somebody adds the field rather than after.
        let mut unknown: std::collections::BTreeSet<&str> = Default::default();
        for f in &bundle.item_facts {
            unknown.extend(f.extra.keys().map(String::as_str));
        }
        if !unknown.is_empty() {
            eprintln!(
                "eqldb-export: {} field(s) in the tooltip batch have no home in \
                 ItemFacts and were not carried: {}. Adding a field with one of \
                 these names would start taking its data — check the meaning \
                 matches before doing so.",
                unknown.len(),
                unknown.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
        if unsourced > 0 {
            eprintln!(
                "eqldb-export: {unsourced} tooltip reading(s) do not say how they \
                 were established. Carried with an empty source rather than \
                 assumed to be screenshots."
            );
        }
        if respelled > 0 {
            eprintln!(
                "eqldb-export: took the log's spelling for {respelled} tooltip \
                 reading(s) whose name differed only in the apostrophe. The \
                 client writes both kinds and is not consistent between items, \
                 so its own output settles each one."
            );
        }

        // Refuse a bad reading here rather than at ingest, so the person who
        // took the screenshot is the one who sees the complaint.
        for f in &bundle.item_facts {
            let problems = eqldb_core::items::check(f);
            if !problems.is_empty() {
                anyhow::bail!(
                    "{}: {:?} — {}",
                    p.display(),
                    f.item,
                    problems
                        .iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join("; ")
                );
            }
        }
    }
    if let Some(p) = &args.faction {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: FactionFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as faction data", p.display()))?;
        bundle.turnins = only_ours(file.turnins, "turn-in(s)");
        bundle.faction_hits = only_ours(file.hits, "faction hit(s)");
    }
    if let Some(p) = &args.consider {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: ConsiderFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as consider data", p.display()))?;
        bundle.considers = only_ours(file.considers, "consider line(s)");
        // A consider line does not know what it is looking at, any more than
        // a melee line does. Considering a groupmate files them as a
        // creature, and considering yourself files your own level — which is
        // progress, and this project leaves progress behind everywhere else.
        //
        // The same two lists `drop_unkilled` uses, for the same reason: /who
        // is evidence rather than inference, and the log filenames say who
        // the contributor is.
        {
            use std::collections::HashSet;
            let fold = |s: &str| s.trim().to_lowercase();
            let people: HashSet<String> = roster
                .iter()
                .map(|p| fold(p))
                .chain(bundle.logs.iter().map(|l| fold(&l.character)))
                .collect();
            let before = bundle.considers.len();
            bundle
                .considers
                .retain(|c| !people.contains(&fold(&c.creature)));
            let gone = before - bundle.considers.len();
            if gone > 0 {
                eprintln!(
                    "eqldb-export: left out {gone} consider(s) of a player — \
                     a groupmate is not a creature, and your own level is not \
                     a fact about the game"
                );
            }
        }
    }
    if let Some(p) = &args.abilities {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: AbilityFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as ability data", p.display()))?;
        // No per-row game tag on these — the file carries one for the whole
        // capture, which is what a window dump is.
        let before = file.abilities.len();
        bundle.abilities = file
            .abilities
            .into_iter()
            .filter(|a| {
                !NOT_AN_ABILITY
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&a.name))
            })
            .collect();
        let dropped = before - bundle.abilities.len();
        if dropped > 0 {
            eprintln!(
                "eqldb-export: left out {dropped} row(s) of the Actions window that are \
                 commands rather than abilities. They are in the window and they are not \
                 things a character can do better."
            );
        }
    }
    if let Some(p) = &args.skills {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: SkillFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as skill data", p.display()))?;
        bundle.skills = only_ours(file.skills, "skill ceiling(s)");
    }
    // After `--item-icons`, which it outranks: the client writing a number in
    // its own file beats one matched against the icon sheets from a
    // screenshot, and a match is an inference from pixels that has collapsed
    // three items onto one icon before now.
    if let Some(p) = &args.item_ids {
        read_item_ids(p, &mut bundle)?;
    }
    if let Some(p) = &args.labels {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: LabelFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as map markers", p.display()))?;
        bundle.markers = only_ours(file.markers, "map marker(s)");
        bundle.zone_shortnames = only_ours(file.zones, "zone shortname(s)");
    }
    if let Some(p) = &args.books {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: BookFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as books", p.display()))?;
        bundle.books = only_ours(file.books, "book(s)");
    }
    if let Some(p) = &args.spots {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: SpotFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as creature spots", p.display()))?;
        bundle.spots = only_ours(file.spots, "creature spot(s)");
    }
    if let Some(p) = &args.forage {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: ForageFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as forage", p.display()))?;
        bundle.forage = fold_forage(only_ours(file.zones, "foraged zone(s)"));
    }
    if let Some(p) = &args.tradeskills {
        bundle.observed_recipes = observed_recipes(p)?;
    }
    bundle.aa_observed = aa_observed(&conn)?;
    bundle.spell_grants = spell_grants(&conn)?;
    if let Some(p) = &args.aa {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let book: AaBook = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as an AA catalogue", p.display()))?;
        bundle.aa_note = book.note;
        bundle.aa_source = book.source;
        bundle.aa = book.abilities;
    }

    if let Some(p) = &args.achievements {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: AchievementFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as an achievement dump", p.display()))?;
        // The window lists everything, including what nobody has earned, so
        // it supersedes the names scraped from log lines rather than adding
        // to them. Names it does not mention are kept: an achievement earned
        // on a character whose window was never dumped is still real.
        //
        // Filtered before the supersede, not after: an EverQuest window must
        // not knock this game's achievement of the same name off the list and
        // then decline to replace it.
        let theirs = only_ours(file.achievements, "achievement(s)");
        let named: std::collections::HashSet<String> =
            theirs.iter().map(|a| a.name.to_lowercase()).collect();
        bundle
            .achievements
            .retain(|a| !named.contains(&a.name.to_lowercase()));
        bundle.achievements.extend(theirs);
    }
    if let Some(p) = &args.aa_dump {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let dump: AaDumpFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as an AA dump", p.display()))?;
        let skipped = merge_aa_dump(&mut bundle.aa, dump);
        if skipped > 0 {
            eprintln!(
                "eqldb-export: {skipped} AA listing(s) in the dump name another \
                 game and were left out. Forty-four abilities share a name \
                 across the two games at different prices, so merging them \
                 would have published one game's cost as the other's."
            );
        }
    }

    // After the dump, so a listing the dump anchored is what a purchase is
    // checked against.
    let prices = aa_rank_prices(&conn)?;
    let m = merge_aa_prices(&mut bundle.aa, &prices);
    eprintln!(
        "eqldb-export: AA purchases placed {} rank price(s): {} filled, {} agreed, \
         {} differed and kept the catalogue's; {} disputed between characters; \
         {} abilities numbered past their ladder were left alone.",
        prices.prices.len(),
        m.filled,
        m.agreed,
        m.differed,
        prices.disputed,
        m.past_the_ladder
    );

    let book = match &args.recipes {
        Some(p) => {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            RecipeBook::parse(&text).with_context(|| format!("parsing {}", p.display()))?
        }
        None => RecipeBook::embedded().clone(),
    };
    bundle.recipe_note = book.note.clone();
    bundle.recipe_tools = book.tools.clone();
    // The recipe book is mostly the other game's, and this is where that stops
    // mattering to the site.
    //
    // `RecipeBook::embedded()` is EQTraders' crawl, which documents classic
    // EverQuest: 535 recipes of which one is a Legends recipe. Each carries
    // its own game — `Recipe` is the parser's type and keeps the field the
    // bundle's own rows have shed — and the site used to read that tag and
    // filter on it. With one game in the database there is nothing left to
    // filter with, so an unfiltered book would publish 534 EverQuest recipes
    // as Legends' own. Measured, not assumed: ingesting the unfiltered bundle
    // took the site from 1 recipe to 535.
    let before = book.recipes.len();
    bundle.recipes = this_games_recipes(book.recipes);
    // Recipes for this game, stated by hand. The book above is EQTraders'
    // crawl of the other one and the filter has just taken 534 of its 535
    // entries away, so without this the tradeskill section is a heading with
    // one recipe under it. Nothing on this machine holds a Legends
    // ingredient list — the client has no readable recipe window, and a
    // combine announces only what came out of a depot — so somebody writing
    // it down is the only source there is.
    //
    // Appended after the filter, not merged into the book: they are already
    // tagged as this game and the filter would only pass them through again.
    // Which creatures are raid encounters, stated. Read straight into the
    // bundle: unlike the recipes there is no crawled book to merge with, and
    // nothing else on this machine has an opinion about what a raid is.
    if let Some(p) = &args.raids {
        #[derive(serde::Deserialize)]
        struct Doc {
            raids: Vec<eqldb_core::bundle::RaidRow>,
        }
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let doc: Doc = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as raids", p.display()))?;
        let encounters: usize = doc.raids.iter().map(|r| r.encounters.len()).sum();
        eprintln!(
            "  {} raid(s), {encounters} encounter(s) stated",
            doc.raids.len()
        );
        bundle.raids = doc.raids;
    }

    // Which armour set belongs to which class, and what a whole set is.
    //
    // The pieces are deliberately not in the file. A tooltip reading names
    // the slot and the class, so the pieces can be found from the readings --
    // and a piece nobody has photographed then shows as a gap rather than
    // being absent from a list that claims to be the set. Listing them by
    // hand would make the page as complete as the list, which is a different
    // and much less useful claim.
    //
    // The slot list is the exception, and it is the reason this file exists
    // at all. It is the denominator: "5 of 7" is a fact, "5 of 5" counted
    // from the pieces on file is a tautology dressed as one.
    if let Some(p) = &args.class_armor {
        #[derive(serde::Deserialize)]
        struct Doc {
            #[serde(default)]
            slots: Vec<String>,
            #[serde(default)]
            sets: Vec<eqldb_core::bundle::ClassArmorRow>,
        }
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let doc: Doc = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as class armour", p.display()))?;
        if doc.slots.is_empty() && !doc.sets.is_empty() {
            anyhow::bail!(
                "{} states {} armour set(s) and no slots. Without the slot \
                 list there is no denominator, and every set would read as \
                 complete.",
                p.display(),
                doc.sets.len()
            );
        }
        eprintln!(
            "  {} class armour set(s) stated, {} slot(s) to a whole one",
            doc.sets.len(),
            doc.slots.len()
        );
        // A set worn by several classes is stated once and stored per class,
        // which keeps the table's shape and lets the page regroup on the set
        // name. Stating it once is the point: eight rows repeating "Midnight
        // Clad" would make a typo in one of them look like a ninth set.
        //
        // The stated order is scaled up so a shared set's classes can be
        // ranked within it: set 17 becomes 1700, and its eight classes
        // 1700..1707. Without that every row of a set sorts equal and the
        // page falls back to alphabetical, printing "BST DRU ENC MAG MNK NEC
        // ROG WIZ" for a set whose tooltips read DRU MNK ROG NEC WIZ MAG ENC
        // BST. The order a set was stated in is a fact about it.
        let mut rows = Vec::with_capacity(doc.sets.len());
        for r in doc.sets {
            if r.classes.is_empty() {
                rows.push(eqldb_core::bundle::ClassArmorRow {
                    order: r.order * 100,
                    ..r
                });
                continue;
            }
            for (i, c) in r.classes.iter().enumerate() {
                rows.push(eqldb_core::bundle::ClassArmorRow {
                    class: c.clone(),
                    classes: Vec::new(),
                    order: r.order * 100 + i as i64,
                    ..r.clone()
                });
            }
        }
        bundle.class_armor = rows;
        bundle.class_armor_slots = doc.slots;
    }

    if let Some(p) = &args.game_recipes {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let stated = RecipeBook::parse(&text)
            .with_context(|| format!("parsing {} as recipes", p.display()))?;
        let wrong: Vec<&str> = stated
            .recipes
            .iter()
            .filter(|r| r.game != eqldb_core::bundle::SITE_GAME)
            .map(|r| r.product.as_str())
            .collect();
        if !wrong.is_empty() {
            anyhow::bail!(
                "{}: {} recipe(s) are tagged for another game and this file is \
                 this game's: {}",
                p.display(),
                wrong.len(),
                wrong.join(", ")
            );
        }
        eprintln!(
            "eqldb-export: {} stated recipe(s) from {}",
            stated.recipes.len(),
            p.display()
        );
        bundle.recipes.extend(stated.recipes);
        // A combine hands its tools back rather than consuming them, so a
        // tool in a component list means something different from the rest of
        // it. The embedded book names EverQuest's; this names this game's.
        for t in stated.tools {
            if !bundle
                .recipe_tools
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&t))
            {
                bundle.recipe_tools.push(t);
            }
        }
    }

    let dropped = before - bundle.recipes.len();
    if dropped > 0 {
        eprintln!(
            "eqldb-export: left out {dropped} of {before} recipe(s) describing another \
             game. The recipe book documents EverQuest; eqdb is where it belongs."
        );
    }

    if let Some(p) = &args.expansions {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: ExpansionFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as expansions", p.display()))?;
        // This one has to say which game it is, and be this one.
        //
        // An expansion catalogue is a zone list, and the two games do not
        // share theirs. The file used to be stamped `everquest` on the way
        // through, precisely so it could not be filed under Legends — and a
        // bundle that names its game once has nowhere left to put that stamp.
        // The committed `assets/expansions.json` is EverQuest's and belongs
        // with eqdb; refusing it here is the same judgement the stamp was
        // making, arriving one step earlier and out loud.
        eqldb_core::store::check_file_game(&file.game, "the expansion catalogue")?;
        bundle.expansions = file.expansions;
        bundle.expansion_zones = file.zones;
    }

    // Which rules each observed server plays by. Done after the rows are read
    // so it can report on the servers actually present rather than on the
    // whole registry, most of which is about servers this contributor has
    // never played.
    if let Some(p) = &args.servers {
        let text =
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        let file: ServerFile = serde_json::from_str(&text)
            .with_context(|| format!("parsing {} as a server registry", p.display()))?;
        // Kept apart on purpose. `elsewhere` is how a reading taken on the
        // other game's server is recognised as such; folding the two together
        // would make that case indistinguishable from a server nobody has
        // listed, which is a different problem with a different remedy.
        let mut by_name: HashMap<String, ServerRules> = HashMap::new();
        let mut elsewhere: HashMap<String, String> = HashMap::new();
        for sv in file.servers {
            let key = sv.rules.server.trim().to_lowercase();
            if sv.is_ours() {
                by_name.insert(key, sv.rules);
            } else {
                elsewhere.insert(key, sv.game);
            }
        }
        let mut unlisted: Vec<String> = Vec::new();
        let mut foreign: Vec<(String, String)> = Vec::new();
        let mut present: HashMap<String, ServerRules> = HashMap::new();

        // Every server a log came from, before looking at any evidence. A
        // server is somewhere you played, not somewhere you happened to loot:
        // seeding from drops alone hid Teek, where four things were killed and
        // nothing dropped, so it never reached the registry and the picker
        // never offered it. The logs are the definitive list.
        for l in &bundle.logs {
            let key = l.server.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            match by_name.get(&key) {
                Some(sv) => {
                    present.insert(key, sv.clone());
                }
                None => {
                    // The registry may already know this server belongs to
                    // the other game. `elsewhere` was built to hold exactly
                    // that, and this is the place it was meant to be asked:
                    // without the question a Bertoxxulous log looks like a
                    // server nobody has classified, takes the standard
                    // ruleset, and gets a row. Every fact from it is filtered
                    // out further up, so the server row would be the only
                    // thing left in the database claiming this game has one.
                    if let Some(other) = elsewhere.get(&key) {
                        if !foreign.iter().any(|(k, _)| k == &key) {
                            foreign.push((key.clone(), other.clone()));
                        }
                        continue;
                    }
                    if !unlisted.contains(&key) {
                        unlisted.push(key.clone());
                    }
                    present.entry(key.clone()).or_insert(ServerRules {
                        server: l.server.clone(),
                        display: l.server.clone(),
                        ruleset: DEFAULT_RULESET.to_string(),
                        observed: true,
                        ..Default::default()
                    });
                }
            }
        }

        for d in &mut bundle.drops {
            let key = d.server.trim().to_lowercase();
            match by_name.get(&key) {
                Some(sv) => {
                    d.ruleset = sv.ruleset.clone();
                    present.insert(key, sv.clone());
                }
                None => {
                    d.ruleset = DEFAULT_RULESET.to_string();
                    if !key.is_empty() && !unlisted.contains(&key) {
                        unlisted.push(key.clone());
                    }
                    present.entry(key.clone()).or_insert(ServerRules {
                        server: d.server.clone(),
                        display: d.server.clone(),
                        ruleset: DEFAULT_RULESET.to_string(),
                        observed: true,
                        ..Default::default()
                    });
                }
            }
        }
        // A tooltip is read on a server too, and its flags are the part that
        // differs most between rulesets.
        let mut placeless = 0usize;
        let mut wrong_game: Vec<String> = Vec::new();
        // What ruleset a reading that names no server belongs under.
        //
        // Not a guess at which server it was, which is genuinely unknown and
        // stays unknown. The ruleset is a different question, and where every
        // server this game has shares one, the answer does not vary across the
        // possibilities: whichever of them the reading came from, the ruleset
        // is the same. That is a derivation rather than a presumption.
        //
        // Derived rather than written down, so it cannot rot. The moment a
        // server of this game is listed with a different ruleset the premise
        // stops holding, this stops firing on its own, and those readings go
        // back to the default without anybody having to remember to revisit
        // it. A constant here would have to be noticed by a person instead.
        //
        // The alternative is worse than imprecise. DEFAULT_RULESET is the
        // bucket for a server nobody has classified, and no server resolves to
        // it -- so filing these there does not file them cautiously, it files
        // them alone, apart from every other reading of the same game. The
        // registry pools observations by ruleset precisely so that evidence is
        // not split; this would have split a fifth of the tooltip corpus off
        // from the rest of it.
        let shared_ruleset: Option<String> = {
            let mut it = by_name.values().map(|sv| &sv.ruleset);
            match it.next() {
                Some(first) if it.all(|r| r == first) => Some(first.clone()),
                _ => None,
            }
        };
        for f in &mut bundle.item_facts {
            let key = f.server.trim().to_lowercase();
            if key.is_empty() {
                placeless += 1;
            }
            // A reading can name more than one server.
            //
            // `import-item-facts.py` merges two readings that differ only in
            // where the picture was taken -- the field says where the camera
            // was, not what the window said -- and the merged reading carries
            // both names: "erudin, freeport". 14 readings are in that state.
            //
            // Read as one name it is a server nobody has heard of, so it took
            // the default ruleset while every server it actually names plays
            // by `legends`. That is the flags of 14 readings filed under the
            // wrong rules, and it announced itself as "2 server(s) are not in
            // the registry: erudin, freeport, freeport, halas" -- a count and
            // a list that disagree, because the names had commas in them.
            //
            // Resolved only where every server named agrees on a ruleset.
            // Where they disagree there is no single answer and the reading
            // falls through to the same reporting an unknown server gets: a
            // reading whose flags belong to two different rulesets is a
            // question, and picking one would answer it by coin toss.
            if let Some(r) = agreed_ruleset(&key, |n| by_name.get(n).map(|sv| sv.ruleset.clone())) {
                f.ruleset = r;
                continue;
            }
            match by_name.get(&key) {
                Some(sv) => {
                    f.ruleset = sv.ruleset.clone();
                }
                None if key.is_empty() => {
                    f.ruleset = shared_ruleset
                        .clone()
                        .unwrap_or_else(|| DEFAULT_RULESET.to_string());
                }
                None => {
                    f.ruleset = DEFAULT_RULESET.to_string();
                    // The registry knows which game a server belongs to, and
                    // this bundle describes one game, so a reading taken on
                    // the other game's server is a contradiction rather than a
                    // preference. Reported, not corrected: which of the two is
                    // wrong is not something this can know, and quietly
                    // picking one would bury a mis-filed transcription session
                    // under a plausible-looking answer.
                    if let Some(other) = elsewhere.get(&key) {
                        let msg = format!("{} on {key} ({key} is a {other} server)", f.item);
                        if !wrong_game.contains(&msg) {
                            wrong_game.push(msg);
                        }
                    } else if !key.is_empty() && !unlisted.contains(&key) {
                        unlisted.push(key.clone());
                    }
                }
            }
        }
        if placeless > 0 {
            match &shared_ruleset {
                Some(r) => eprintln!(
                    "eqldb-export: {placeless} tooltip reading(s) name no server. \
                     Every server of this game plays by '{r}', so their flags are \
                     filed there — the ruleset does not depend on which one it was."
                ),
                None => eprintln!(
                    "eqldb-export: {placeless} tooltip reading(s) name no server, and \
                     this game's servers do not share one ruleset, so their flags \
                     cannot be placed — they were filed as '{DEFAULT_RULESET}'."
                ),
            }
        }
        for msg in &wrong_game {
            eprintln!("eqldb-export: tooltip reading is filed under the wrong game: {msg}");
        }
        // The whole registry travels, not only the servers played on. A
        // servers page has to be able to list them all and say which have
        // anything behind them; the picker uses `observed` to offer only the
        // ones that do.
        let mut all: HashMap<String, ServerRules> = HashMap::new();
        for (key, sv) in by_name {
            all.insert(key, sv);
        }
        for (key, sv) in present {
            all.entry(key)
                .and_modify(|e| e.observed = true)
                .or_insert(ServerRules {
                    observed: true,
                    ..sv
                });
        }
        bundle.servers = all.into_values().collect();
        bundle.servers.sort_by(|a, b| a.display.cmp(&b.display));
        bundle.rulesets = file.rulesets;
        if !unlisted.is_empty() {
            eprintln!(
                "eqldb-export: {} server(s) are not in the registry and were \
                 treated as '{DEFAULT_RULESET}': {}. Add them to \
                 assets/servers.json if they play by different rules.",
                unlisted.len(),
                unlisted.join(", ")
            );
        }
        if !foreign.is_empty() {
            eprintln!(
                "eqldb-export: left out {} server(s) the registry files under \
                 another game: {}. Their logs' rows were already excluded; \
                 this keeps the server itself out too.",
                foreign.len(),
                foreign
                    .iter()
                    .map(|(k, g)| format!("{k} ({g})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }

    // What this export actually consulted, and therefore whether it is
    // complete.
    //
    // Read off the flags rather than off what came back, and the difference
    // matters. A source consulted and found empty is a statement — "there are
    // no map markers" — and an ingest should act on it. A source never
    // consulted says nothing at all, and clearing on the strength of it is
    // how 389 achievements were deleted by an export run with the parser
    // closed.
    //
    // Every entry true means this export read all of its inputs, so the
    // bundle is the whole of what this contributor knows and the ingest may
    // re-lay their rows from it. One entry false and it is a partial
    // statement that merges — which is what an export run without `--raids`
    // has always been, and used to be caught (or not) per table.
    //
    // The names are the ingest's, not the flags': see
    // [`eqldb_core::bundle::TABLE_SOURCES`], which is the one place the two
    // sides agree about what fills what.
    let inputs = declared.as_slice();
    for (name, consulted) in inputs {
        if *consulted {
            bundle
                .sources
                .get_or_insert_with(Vec::new)
                .push((*name).to_string());
        }
    }

    // The one question the ingest asks.
    bundle.complete = inputs.iter().all(|(_, consulted)| *consulted);

    let missed: Vec<&str> = inputs
        .iter()
        .filter(|(_, consulted)| !consulted)
        .map(|(name, _)| *name)
        .collect();
    if bundle.complete {
        eprintln!(
            "eqldb-export: every input was read, so this bundle is COMPLETE. \
             An ingest will replace this contributor's rows with it — including \
             emptying any table it carries nothing for."
        );
    } else {
        eprintln!(
            "eqldb-export: {} input(s) not read: {}. This bundle is therefore \
             not complete, so an ingest will merge it and will not empty \
             anything. Re-run with every flag to publish a complete bundle.",
            missed.len(),
            missed.join(", ")
        );
    }

    let json = serde_json::to_string_pretty(&bundle)?;
    std::fs::write(&args.out, &json).with_context(|| format!("writing {}", args.out.display()))?;

    println!("{}", bundle.summary());
    println!(
        "wrote {} ({} KiB) as {}",
        args.out.display(),
        json.len() / 1024,
        bundle.contributor
    );
    Ok(())
}

/// Which inputs this export read, named as the ingest names its sources.
///
/// A name missing from here is worse than a flag nobody passes. `complete` is
/// "every entry below is true", so a source left off the list is one the
/// bundle claims to cover without having looked -- and a complete bundle
/// clears what it carries nothing for. `forage` was missing until 22 Sep
/// 2026, and every complete export emptied its contributor's forage and
/// printed `0 foraged zones`. [`tests::every_ingest_source_is_declared`]
/// holds this list to [`eqldb_core::bundle::TABLE_SOURCES`].
fn inputs(args: &Args) -> Vec<(&'static str, bool)> {
    vec![
        // Always. `--history` is a `PathBuf`, not an `Option`, and line ~725
        // opens it before anything else runs -- an export that got this far
        // has read the parse history by definition.
        //
        // Declared anyway rather than left implicit, because the ingest can
        // no longer assume its bundle came from here: `POST /api/bundle`
        // takes one from anybody with a token, and a partial submitter that
        // never saw a log must not be read as saying the drops are gone.
        ("history", true),
        // Was missing entirely, so an export without `--raids` silently
        // emptied the contributor's raids.
        ("raids", args.raids.is_some()),
        ("quests", args.quests.is_some()),
        ("spawn_rules", args.spawn_rules.is_some()),
        (
            "item_icons",
            args.item_icons.is_some() || args.item_ids.is_some(),
        ),
        ("zone_roster", args.zone_roster.is_some()),
        ("sky", args.sky.is_some()),
        ("tasks", args.tasks.is_some()),
        ("achievements", args.achievements.is_some()),
        ("item_facts", args.item_facts.is_some()),
        ("faction", args.faction.is_some()),
        ("consider", args.consider.is_some()),
        ("abilities", args.abilities.is_some()),
        ("skills", args.skills.is_some()),
        ("inventory", args.item_ids.is_some()),
        ("labels", args.labels.is_some()),
        ("books", args.books.is_some()),
        ("spots", args.spots.is_some()),
        // Was missing, and that made every complete bundle a deletion.
        // `forage` is cleared by a complete ingest like any other table, so an
        // export that never looked at forage and still called itself complete
        // emptied its contributor's rows and printed `0 foraged zones`.
        ("forage", args.forage.is_some()),
        ("tradeskills", args.tradeskills.is_some()),
        // Either flag counts. `--recipes` replaces the book and
        // `--game-recipes` appends this game's stated recipes to it, and an
        // export given either one has genuinely looked at a recipe file.
        // Given neither, the book below is the embedded crawl and says
        // nothing about this game.
        (
            "recipes",
            args.recipes.is_some() || args.game_recipes.is_some(),
        ),
        ("aa", args.aa.is_some()),
        ("class_armor", args.class_armor.is_some()),
    ]
}

#[cfg(test)]
mod pet_tests {
    use super::*;
    use std::collections::HashSet;

    fn looted(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// The plain case, and the whole point of the rule: `drop_unkilled` keeps
    /// anything with a kill, so a pet somebody killed survived it and kept a
    /// page. 70 of 588 creatures were in this state.
    #[test]
    fn a_killed_pet_is_still_not_a_creature() {
        let none = looted(&[]);
        for n in ["shadowknight pet", "King Tranix pet", "necro neophyte pet"] {
            assert!(is_summoned_pet(n, &none, 0), "{n}");
        }
        assert!(!is_summoned_pet("a fungus king", &none, 0));
    }

    /// The case a name-only rule gets wrong, and the reason this is tested.
    ///
    /// `fragile pet` and `rambunctious pet` end in the word and are real:
    /// they drop Fragile Pet's Skull and Rambunctious Pet's Skull, 8 for 8
    /// and 12 for 12. Matching on the name alone would delete two farmable
    /// mobs and the only record of where those items come from.
    #[test]
    fn a_pet_that_drops_something_is_a_creature() {
        let l = looted(&["fragile pet", "rambunctious pet"]);
        assert!(!is_summoned_pet("fragile pet", &l, 0));
        assert!(!is_summoned_pet("rambunctious pet", &l, 0));
        assert!(is_summoned_pet("necro neophyte pet", &l, 0));
    }

    /// The same exception `drop_unkilled` makes, for the same reason.
    #[test]
    fn a_pet_that_killed_somebody_is_kept() {
        assert!(!is_summoned_pet("dracoliche pet", &looted(&[]), 1));
        assert!(is_summoned_pet("glare lord pet", &looted(&[]), 0));
    }

    /// The word has to be the whole last word. Nothing in the game is called
    /// these, which is why they belong in a test: the cheap `contains("pet")`
    /// takes all three.
    #[test]
    fn only_the_last_word_counts() {
        let none = looted(&[]);
        for n in ["a giant trumpet", "Serpent of Vindication", "carpet golem"] {
            assert!(!is_summoned_pet(n, &none, 0), "{n} is not a pet");
        }
    }

    /// Case and stray whitespace must not decide it either way.
    #[test]
    fn the_match_is_not_fooled_by_case() {
        let none = looted(&[]);
        assert!(is_summoned_pet("  Shadowknight PET ", &none, 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every source the ingest knows is one this export says whether it read.
    ///
    /// Otherwise `complete` can be true about a source nobody looked at, and a
    /// complete ingest clears it -- which is how `forage` was emptied by every
    /// complete export until 22 Sep 2026 (EQLDB-250). Falsified by taking
    /// `("forage", ..)` off the list: this names it.
    #[test]
    fn every_ingest_source_is_declared() {
        let declared: std::collections::BTreeSet<&str> = inputs(&Args::default())
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let known: std::collections::BTreeSet<&str> = eqldb_core::bundle::TABLE_SOURCES
            .iter()
            .flat_map(|(_, sources)| sources.iter().copied())
            .collect();
        let undeclared: Vec<&&str> = known.difference(&declared).collect();
        assert!(
            undeclared.is_empty(),
            "the ingest fills tables from {undeclared:?} and this export never says \
             whether it read them, so a complete bundle would clear them unread"
        );
        let unknown: Vec<&&str> = declared.difference(&known).collect();
        assert!(
            unknown.is_empty(),
            "declared but no table is filled from {unknown:?}"
        );
    }

    /// What a creature cast reaches the bundle from the parser's history,
    /// pooled across characters, three counts kept apart, and the damage
    /// floor taken only over rows that saw a hit (EQLDB-197).
    /// EQLDB-56: a purchase places a rank's price only where nothing can be
    /// missing from it, and fills only what the catalogue left unknown.
    #[test]
    fn a_purchase_places_a_rank_price_only_where_nothing_is_missing() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE aa_purchases (game TEXT, character TEXT, server TEXT,
                 ability TEXT, rank INTEGER, spent INTEGER, at INTEGER);
             INSERT INTO aa_purchases VALUES
               -- Corwin's log began after rank 1: 2 is a total, not a price,
               -- and only the steps after it are prices.
               ('everquest-legends','Corwin','freeport','Combat Fury',2,2,1),
               ('everquest-legends','Corwin','freeport','Combat Fury',3,5,2),
               ('everquest-legends','Corwin','freeport','Combat Fury',4,9,3),
               -- Delia bought rank 1 in the log, so 1 is its price; rank 3
               -- skips rank 2 and places nothing.
               ('everquest-legends','Delia','freeport','Combat Fury',1,1,1),
               ('everquest-legends','Delia','freeport','Combat Fury',3,6,2),
               -- Two characters disagree about rank 2.
               ('everquest-legends','Corwin','freeport','Mental Clarity',1,2,1),
               ('everquest-legends','Corwin','freeport','Mental Clarity',2,5,2),
               ('everquest-legends','Delia','freeport','Mental Clarity',1,2,1),
               ('everquest-legends','Delia','freeport','Mental Clarity',2,6,2),
               -- Numbered past its four-rank ladder: a toggle's halves.
               ('everquest-legends','Delia','freeport','Symphonic Aura',1,0,1),
               ('everquest-legends','Delia','freeport','Symphonic Aura',2,0,2),
               ('everquest-legends','Delia','freeport','Symphonic Aura',6,6,3),
               -- A beta server is another game.
               ('everquest-legends','Merrick','test','Combat Fury',1,99,1);",
        )
        .unwrap();
        crate::history::note_excluded(&conn, &["test".to_string()]).unwrap();
        crate::history::note_other_games_characters(&conn).unwrap();
        let prices = aa_rank_prices(&conn).unwrap();
        let got = |name: &str, rank: u32| {
            prices
                .prices
                .get(&(eqldb_core::aa::aa_key(name), rank))
                .copied()
        };
        assert_eq!(
            [1, 2, 3, 4].map(|r| got("Combat Fury", r)),
            [Some(1), None, Some(3), Some(4)]
        );
        assert_eq!(got("Mental Clarity", 1), Some(2));
        assert_eq!(got("Mental Clarity", 2), None, "disputed");
        assert_eq!(prices.disputed, 1);

        let mut catalogue = vec![
            AaAbility {
                name: "Combat Fury".into(),
                ranks: 4,
                costs: vec![Some(1), None, Some(7), None],
                ..Default::default()
            },
            AaAbility {
                name: "Symphonic Aura".into(),
                ranks: 4,
                costs: vec![Some(3), None, None, None],
                ..Default::default()
            },
        ];
        let m = merge_aa_prices(&mut catalogue, &prices);
        // Rank 3's stated 7 stands against the purchase's 3; rank 4 fills.
        assert_eq!(catalogue[0].costs, vec![Some(1), None, Some(7), Some(4)]);
        assert_eq!(catalogue[1].costs, vec![Some(3), None, None, None]);
        assert_eq!(
            m,
            AaPriceMerge {
                filled: 1,
                agreed: 1,
                differed: 1,
                past_the_ladder: 1
            }
        );
    }

    /// EQLDB-273: a history row's mode and kind go through the parser's
    /// `parse`, and a name it does not know is the default mode and no kind,
    /// never a guess.
    #[test]
    fn a_creatures_mode_and_kind_are_parsed_and_unknowns_fall_back() {
        use eqlparser_core::bestiary::CreatureKind;
        use eqlparser_core::zone::Mode;
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE npc_profiles (game TEXT, character TEXT, server TEXT, source TEXT,
                 zone TEXT, mode TEXT, difficulty INTEGER, npc TEXT, kills INTEGER,
                 deaths_to_it INTEGER, max_hit INTEGER, first_seen INTEGER, last_seen INTEGER,
                 kind TEXT NOT NULL DEFAULT '');
             INSERT INTO npc_profiles VALUES
               ('everquest-legends','Corwin','freeport','a','Befallen','solo',0,
                'a skeleton',1,0,10,1,2,'undead'),
               ('everquest-legends','Corwin','freeport','a','Befallen','sideways',0,
                'a gnoll',1,0,10,1,2,'mineral');",
        )
        .unwrap();
        crate::history::note_excluded(&conn, &[]).unwrap();
        let npcs = crate::history::creatures(&conn).unwrap();
        let by = |k: &str| npcs.iter().find(|n| n.key == k).unwrap();
        assert_eq!(by("a skeleton").mode, Mode::Solo);
        assert_eq!(by("a skeleton").kind, Some(CreatureKind::Undead));
        assert_eq!(
            by("a gnoll").mode,
            Mode::Open,
            "an unknown mode is the default"
        );
        assert_eq!(by("a gnoll").kind, None, "an unknown kind is no kind");
    }

    #[test]
    fn a_creatures_casts_come_out_of_the_history_pooled() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE npc_profiles (game TEXT, character TEXT, server TEXT, source TEXT,
                 zone TEXT, mode TEXT, difficulty INTEGER, npc TEXT, kills INTEGER,
                 deaths_to_it INTEGER, max_hit INTEGER, first_seen INTEGER, last_seen INTEGER);
             CREATE TABLE npc_casts (game TEXT, character TEXT, server TEXT, source TEXT,
                 zone TEXT, mode TEXT, difficulty INTEGER, npc TEXT, spell TEXT,
                 casts INTEGER, hits INTEGER, damage_total INTEGER, damage_min INTEGER,
                 damage_max INTEGER, element TEXT NOT NULL DEFAULT '', ticks INTEGER,
                 tick_damage INTEGER);
             INSERT INTO npc_profiles VALUES
               ('everquest-legends','Corwin','freeport','a','Nagafen''s Lair','normal',0,
                'Lord Nagafen',3,1,600,10,20);
             INSERT INTO npc_casts VALUES
               ('everquest-legends','Corwin','freeport','a','Nagafen''s Lair','normal',0,
                'Lord Nagafen','Lava Breath',0,2,1000,400,600,'fire',0,0),
               ('everquest-legends','Brannoc','freeport','b','Nagafen''s Lair','normal',0,
                'Lord Nagafen','Lava Breath',0,1,300,300,300,'fire',0,0),
               ('everquest-legends','Brannoc','freeport','b','Nagafen''s Lair','normal',0,
                'Lord Nagafen','Lava Breath',1,0,0,0,0,'',0,0),
               ('everquest','Corwin','live','c','Nagafen''s Lair','normal',0,
                'Lord Nagafen','Lava Breath',99,0,0,0,0,'',0,0);",
        )
        .unwrap();
        crate::history::note_excluded(&conn, &[]).unwrap();
        let npcs = crate::history::creatures(&conn).unwrap();
        assert_eq!(npcs.len(), 1);
        let c = &npcs[0].casts;
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].spell, "Lava Breath");
        assert_eq!(
            (c[0].casts, c[0].hits, c[0].ticks),
            (1, 3, 0),
            "another game leaked in"
        );
        assert_eq!((c[0].damage_min, c[0].damage_max), (300, 600));
        assert_eq!(c[0].damage_total, 1300);
        assert_eq!(c[0].element.as_deref(), Some("fire"));
    }

    /// Two logs foraging in one zone are one zone with both logs' attempts.
    #[test]
    fn forage_folds_one_zone_across_logs() {
        use eqldb_core::bundle::{ForagedItem, ZoneForaged};
        let a = ZoneForaged {
            zone: "New Sebilis Expedition".into(),
            items: vec![ForagedItem {
                item: "Pod of Water".into(),
                times: 2,
            }],
            empty: 10,
            first_seen: 200,
            last_seen: 300,
        };
        let b = ZoneForaged {
            zone: "New Sebilis Expedition".into(),
            items: vec![
                ForagedItem {
                    item: "Pod of Water".into(),
                    times: 1,
                },
                ForagedItem {
                    item: "Roots".into(),
                    times: 1,
                },
            ],
            empty: 1,
            first_seen: 100,
            last_seen: 150,
        };
        // A zone foraged only unsuccessfully, and one with no window at all.
        let c = ZoneForaged {
            zone: "Befallen".into(),
            empty: 4,
            ..Default::default()
        };
        let got = fold_forage(vec![a, b, c]);
        assert_eq!(got.len(), 2, "{got:?}");
        let sebilis = got
            .iter()
            .find(|z| z.zone == "New Sebilis Expedition")
            .unwrap();
        assert_eq!(sebilis.empty, 11);
        assert_eq!((sebilis.first_seen, sebilis.last_seen), (100, 300));
        assert_eq!(
            sebilis.items,
            vec![
                ForagedItem {
                    item: "Pod of Water".into(),
                    times: 3
                },
                ForagedItem {
                    item: "Roots".into(),
                    times: 1
                },
            ]
        );
        let befallen = got.iter().find(|z| z.zone == "Befallen").unwrap();
        assert!(befallen.items.is_empty());
        assert_eq!((befallen.empty, befallen.first_seen), (4, 0));
    }

    /// A partial listing cannot be filed under a rank, so it is not.
    ///
    /// The client lists only what you can still buy, and does not say how many
    /// you already own — so a listing shorter than the ability is floating.
    /// Merging it by position wrote correct wiki prices over with their
    /// successors'; aligning to the far end moved the same damage to the other
    /// end. Both are checked here by their symptoms.
    /// The client's own spelling wins over a reading of it.
    ///
    /// The game writes both apostrophes and is not consistent between items --
    /// one inventory dump holds `Barbarian Spiritist`s Hammer +1` and
    /// `Brell's Girdle +5` together -- so there is no rule to apply and a
    /// blanket conversion would corrupt whichever set already matched. What
    /// settles each name is the log, which is the client writing it down
    /// itself and never does so two ways for one item.
    /// A bad reading is named, not located by line number.
    ///
    /// Serde says "invalid type: sequence, expected u64 at line 4 column 99",
    /// which is precise and, in a batch of seven hundred, not the question
    /// anybody is asking. Which item is wrong is answerable and is what a
    /// person needs to go and fix.
    #[test]
    fn a_reading_that_cannot_be_read_says_which_one() {
        let text = r#"{"items":[
            {"item":"Good Item","value_copper":1200},
            {"item":"Bad Item","value_copper":[1200,1500]}
        ]}"#;
        let err = match serde_json::from_str::<ItemFactsFile>(text) {
            Ok(_) => panic!("this input is supposed to fail"),
            Err(e) => e,
        };
        let blamed = blame_reading(text, err).to_string();
        assert!(blamed.contains("Bad Item"), "{blamed}");
        assert!(blamed.contains("reading 2 of 2"), "{blamed}");
    }

    /// A file that is not a batch at all keeps serde's own message.
    ///
    /// The fallback must not make a worse error out of a different problem.
    #[test]
    fn a_file_that_is_not_a_batch_keeps_the_original_complaint() {
        let text = "not json at all";
        let err = match serde_json::from_str::<ItemFactsFile>(text) {
            Ok(_) => panic!("this input is supposed to fail"),
            Err(e) => e,
        };
        let blamed = blame_reading(text, err).to_string();
        assert!(!blamed.contains("reading"), "{blamed}");
    }

    #[test]
    fn a_tooltip_takes_the_log_spelling_of_a_name_it_shares() {
        let from_log = ["Kelin`s Seven Stringed Lute", "Brell's Girdle"];
        let mut spelling: HashMap<String, String> = HashMap::new();
        for n in from_log {
            spelling.insert(n.replace('`', "'").to_lowercase(), n.to_string());
        }
        let fix = |typed: &str| -> String {
            spelling
                .get(&typed.replace('`', "'").to_lowercase())
                .cloned()
                .unwrap_or_else(|| typed.to_string())
        };
        // Transcribed with the ordinary apostrophe; the client uses a backtick.
        assert_eq!(
            fix("Kelin's Seven Stringed Lute"),
            "Kelin`s Seven Stringed Lute"
        );
        // Already right, and must not be "corrected" to a backtick.
        assert_eq!(fix("Brell's Girdle"), "Brell's Girdle");
        // Not in the log at all: left exactly as transcribed rather than guessed.
        assert_eq!(fix("Djarn's Amethyst Ring"), "Djarn's Amethyst Ring");
    }

    #[test]
    fn a_partial_aa_listing_does_not_move_a_priced_rank() {
        let mut catalogue = vec![
            AaAbility {
                name: "Combat Fury".into(),
                ranks: 4,
                costs: vec![Some(1), Some(2), Some(3), Some(4)],
                ..Default::default()
            },
            AaAbility {
                name: "Adamant Will".into(),
                ranks: 4,
                costs: vec![Some(2), Some(4), Some(6), None],
                ..Default::default()
            },
        ];
        let dump: AaDumpFile = serde_json::from_value(serde_json::json!({
            "abilities": [
                // Three of four ranks: the character owns one, so these are
                // ranks two to four. By position they would overwrite one to
                // three with 2, 3, 4.
                {"ability_id": 1, "name": "Combat Fury", "ranks": [
                    {"rank": 1, "cost": 2, "description": "b"},
                    {"rank": 2, "cost": 3, "description": "c"},
                    {"rank": 3, "cost": 4, "description": "d"}]},
                // One of four: rank one. Aligned to the far end it would put
                // rank one's price of 2 onto rank four, whose real cost is 9.
                {"ability_id": 2, "name": "Adamant Will", "ranks": [
                    {"rank": 1, "cost": 2, "description": "a"}]}
            ]
        }))
        .unwrap();

        merge_aa_dump(&mut catalogue, dump);
        assert_eq!(catalogue[0].costs, vec![Some(1), Some(2), Some(3), Some(4)]);
        // The unknown rank four stays unknown rather than taking rank one's.
        assert_eq!(catalogue[1].costs, vec![Some(2), Some(4), Some(6), None]);
        // The id is not positional, so it lands either way.
        assert_eq!(catalogue[0].ability_id, Some(1));
    }

    /// A listing showing every rank is anchored at rank one, so it applies.
    #[test]
    fn a_complete_aa_listing_fills_what_the_wiki_left_unknown() {
        let mut catalogue = vec![AaAbility {
            name: "Unbound Clarity".into(),
            ranks: 2,
            costs: vec![Some(0), None],
            ..Default::default()
        }];
        let dump: AaDumpFile = serde_json::from_value(serde_json::json!({
            "abilities": [{"ability_id": 164, "name": "Unbound Clarity", "ranks": [
                {"rank": 1, "cost": 0, "description": "2 points"},
                {"rank": 2, "cost": 0, "description": "4 points"}]}]
        }))
        .unwrap();

        merge_aa_dump(&mut catalogue, dump);
        assert_eq!(catalogue[0].costs, vec![Some(0), Some(0)]);
    }

    /// A row tagged with the other game does not reach the bundle.
    ///
    /// The importers run per log and `tools/refresh.sh` runs them over every
    /// log in the config, which may be a mix of both games. This is the only
    /// thing standing between an EverQuest log's rows and a Legends bundle,
    /// now that the rows themselves have no tag to be filtered on later.
    #[test]
    fn a_row_from_the_other_game_never_reaches_the_bundle() {
        let file: ConsiderFile = serde_json::from_str(
            r#"{"considers": [
                 {"game": "eql",       "creature": "a kobold",  "rare": false, "considers": 1},
                 {"game": "everquest", "creature": "a gnoll",    "rare": false, "considers": 1},
                 {"game": "legends",   "creature": "a skeleton", "rare": false, "considers": 1},
                 {"creature": "an orc", "rare": false, "considers": 1}
               ]}"#,
        )
        .unwrap();
        let kept = only_ours(file.considers, "consider line(s)");
        let names: Vec<&str> = kept.iter().map(|c| c.creature.as_str()).collect();
        assert_eq!(
            names,
            ["a kobold", "a skeleton", "an orc"],
            "both spellings of this game are kept, the other game's is not, \
             and an untagged row is kept rather than thrown away"
        );
    }

    /// A book's other-game recipes are left behind and this game's kept.
    ///
    /// Against a book written here rather than the parser's embedded one,
    /// which since norrlog 8993725 holds no recipes at all -- the book moved
    /// to the config directory -- and this test then failed on `0 of 0`.
    #[test]
    fn the_recipe_book_is_filtered_to_this_game() {
        let book = eqlparser_core::recipe::RecipeBook::parse(
            r#"{"note": "", "tools": [],
            "recipes": [
              {"product": "Elixir of Greater Concentration", "skill": "Alchemy",
               "game": "everquest"},
              {"product": "Kilva's Skin of Flame", "skill": "Alchemy",
               "game": "everquest-legends"}
            ]}"#,
        )
        .unwrap();
        let kept: Vec<String> = super::this_games_recipes(book.recipes)
            .into_iter()
            .map(|r| r.product)
            .collect();
        assert_eq!(kept, ["Kilva's Skin of Flame"]);
    }

    /// The SQL fragment and the constant it is a copy of must agree.
    ///
    /// `THIS_GAME` spells the slug out because it reads better inside a query
    /// than a `format!` hole does, and a hand-copied constant is exactly the
    /// kind of thing that drifts. If [`SITE_GAME`](eqldb_core::bundle::SITE_GAME)
    /// ever changes, this fails rather than the export quietly selecting rows
    /// for a game the bundle no longer claims to describe.
    #[test]
    fn the_game_filter_matches_the_game_the_bundle_declares() {
        assert_eq!(
            THIS_GAME,
            format!("game = '{}'", eqldb_core::bundle::SITE_GAME.slug()),
        );
    }

    /// A combine with no components observed still travels.
    ///
    /// It used to be skipped. Brannoc's log holds 27 crafts and 2 costed
    /// products, so 25 were dropped -- every one of the sixteen Jewelcrafting
    /// products among them, 1,152 made and 94 failed. The client never states
    /// what went into a combine, so "no components" is the ordinary case for
    /// a log and not a gap in one.
    #[test]
    fn a_combine_with_nothing_seen_going_in_still_travels() {
        let dir = std::env::temp_dir().join(format!("eqldb-obs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tradeskills.json");
        std::fs::write(
            &path,
            r#"{
              "crafts": [
                {"item": "Tumpy Tonic", "skill": "Brewing",
                 "successes": 2256, "failures": 362, "skill_ups": 114, "last_attempt": 1},
                {"item": "Electrum Malachite Bracelet", "skill": "Jewelry Making",
                 "successes": 50, "failures": 22, "skill_ups": 54, "last_attempt": 2}
              ],
              "costs": [
                {"item": "Tumpy Tonic", "skill": "Brewing", "basis": "observed",
                 "combines": 2618, "costed": 1617, "unpriced": [],
                 "total_copper": 479094, "unit_copper": 183,
                 "components": [{"item": "Kiola Nut", "per_combine": 1.0,
                                 "seen_in": 1618, "copper": 173}]}
              ],
              "components": [], "prices": [], "recipes_learned": [],
              "segments": [], "skill_costs": [], "skills": [],
              "game": "everquest-legends",
              "total_failures": 384, "total_successes": 2306
            }"#,
        )
        .unwrap();

        let out = observed_recipes(&path).expect("the report parses");
        let by = |p: &str| out.iter().find(|r| r.product == p).cloned();

        let tonic = by("Tumpy Tonic").expect("the costed product");
        assert_eq!(tonic.components.len(), 1, "its components still travel");
        assert_eq!((tonic.successes, tonic.failures), (2256, 362));
        assert_eq!(tonic.skill_ups, 114, "the number that had nowhere to go");
        assert_eq!(
            tonic.combines, 2618,
            "the costed row's own count, not the crafts sum"
        );

        let bracelet = by("Electrum Malachite Bracelet")
            .expect("a craft nothing was seen going into is what this test is about");
        assert!(bracelet.components.is_empty());
        assert_eq!(bracelet.skill, "Jewelry Making");
        assert_eq!(bracelet.basis, "combines", "distinct from observed/recipe");
        assert_eq!(bracelet.costed, 0, "not one attempt revealed an input");
        assert_eq!(bracelet.combines, 72, "every attempt, made and failed");
        assert_eq!((bracelet.successes, bracelet.failures), (50, 22));
        assert_eq!(bracelet.skill_ups, 54);

        // And the costed product is not also emitted as a bare combines row.
        assert_eq!(out.len(), 2, "one row each: {out:#?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The shipped example config must be readable by the program that reads
    /// configs."""
    ///
    /// `deny_unknown_fields` is deliberate — a key nobody reads is usually a
    /// typo, and silently ignoring it means a setting that appears to be
    /// applied and is not. The cost is that refresh.sh and this program see
    /// the same file and must agree about every key in it, and they drifted:
    /// `inventory_dumps` was understood by the shell and rejected here, which
    /// killed a run after two hours of parsing, at the one step that comes
    /// after all of it.
    ///
    /// Reading the committed example is the cheapest thing that would have
    /// caught it, and it keeps catching it: any key added to the example, or
    /// to refresh.sh and then the example, has to be declared above.
    #[test]
    fn a_leading_tilde_in_the_config_is_expanded() {
        // The shell expands it before a flag arrives, so --history ~/x has
        // always worked and "history": "~/x" never had — and the example
        // ships exactly that.
        std::env::set_var("HOME", "/home/somebody");
        assert_eq!(
            expand_home(PathBuf::from("~/.config/eqlparser/history.db")),
            PathBuf::from("/home/somebody/.config/eqlparser/history.db")
        );
        // Only a leading one. A path that merely contains a tilde is a path.
        for untouched in ["/srv/eqldb/~odd/file", "build/x~1.json", "~notauser/x"] {
            assert_eq!(
                expand_home(PathBuf::from(untouched)),
                PathBuf::from(untouched)
            );
        }
    }

    #[test]
    fn the_example_config_parses() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../eqldb.example.json");
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
        if let Err(e) = serde_json::from_str::<Config>(&text) {
            panic!(
                "eqldb.example.json is not readable by eqldb-export: {e}\n\
                 A key refresh.sh reads has to be declared on Config too, \
                 even when this program ignores it."
            );
        }
    }

    fn rank(cost: i64, description: &str) -> AaDumpRank {
        AaDumpRank {
            cost,
            description: description.to_string(),
        }
    }

    /// Two games, one ability name, two different prices.
    ///
    /// This is the shape that went wrong: the merge keyed on the name alone,
    /// so an EverQuest listing found the Legends row and overwrote its cost.
    /// Innate Eminence reached the database at 7, EverQuest's price, against
    /// the 3 the Legends dump gave. Forty-four names collide this way.
    ///
    /// The remedy used to be a two-part key, which kept both rows and let the
    /// site filter. A bundle describes one game now, so there is no second row
    /// to keep and the other game's listing is dropped instead — and counted,
    /// so a dump that is mostly EverQuest says so rather than appearing to
    /// merge cleanly and change nothing.
    #[test]
    fn an_everquest_listing_never_reaches_a_legends_ability() {
        let mut catalogue = vec![AaAbility {
            name: "Innate Eminence".into(),
            category: "General".into(),
            class: String::new(),
            // The window's Category column, which holds an expansion name —
            // a different fact from `category` above. Empty here: these tests
            // are about the merge key, and the wiki does not supply one.
            expansion: String::new(),
            ranks: 1,
            costs: vec![Some(3)],
            description: "the wiki's sentence".into(),
            requirements: String::new(),
            ability_id: None,
            rank_descriptions: vec![],
        }];

        let dump = AaDumpFile {
            abilities: vec![AaDumpAbility {
                anchored: false,
                ability_id: 1234,
                name: "Innate Eminence".into(),
                game: Some("eq".into()),
                classes: vec!["Shadowknight".into()],
                category: String::new(),
                expansion: String::new(),
                // Zero is "no screenshot covered it", which is the honest state
                // for a fixture about merging rather than about rank counts.
                ranks_total: 0,
                ranks: vec![rank(7, "EverQuest's rank one")],
            }],
        };
        let skipped = merge_aa_dump(&mut catalogue, dump);

        assert_eq!(
            skipped, 1,
            "the EverQuest listing is counted, not swallowed"
        );
        assert_eq!(
            catalogue.len(),
            1,
            "and adds no ability to a Legends catalogue"
        );
        assert_eq!(
            catalogue[0].costs,
            vec![Some(3)],
            "Legends keeps its own price"
        );
        assert_eq!(
            catalogue[0].ability_id, None,
            "and does not inherit EverQuest's id"
        );
    }

    /// The same game still merges, which is the behaviour worth keeping: the
    /// client's listing fills what the wiki left unknown, and its id fills
    /// one the wiki lacks. It does not reprice a rank the wiki already stated:
    /// see `a_partial_aa_listing_does_not_move_a_priced_rank` for why.
    #[test]
    fn a_dump_fills_its_own_games_catalogue_without_repricing_it() {
        let mut catalogue = vec![AaAbility {
            name: "Mental Clarity".into(),
            category: "General".into(),
            class: String::new(),
            // The window's Category column, which holds an expansion name —
            // a different fact from `category` above. Empty here: these tests
            // are about the merge key, and the wiki does not supply one.
            expansion: String::new(),
            ranks: 2,
            costs: vec![Some(99), None],
            description: String::new(),
            requirements: String::new(),
            ability_id: None,
            rank_descriptions: vec![],
        }];
        let dump = AaDumpFile {
            abilities: vec![AaDumpAbility {
                anchored: false,
                ability_id: 119,
                name: "Mental Clarity".into(),
                game: Some("eql".into()),
                classes: vec!["Enchanter".into()],
                category: String::new(),
                expansion: String::new(),
                // Zero is "no screenshot covered it", which is the honest state
                // for a fixture about merging rather than about rank counts.
                ranks_total: 0,
                ranks: vec![rank(2, "one point"), rank(3, "two points")],
            }],
        };
        merge_aa_dump(&mut catalogue, dump);

        assert_eq!(catalogue.len(), 1, "one game, one row");
        // The listing covers both ranks, so it is anchored and applies. It
        // fills the unknown second rank and leaves the first alone: 99 is a
        // silly price and the client says 2, but a dump cannot say which rank
        // it is describing, so "the wiki is wrong here" and "this listing
        // starts above rank one" are indistinguishable from here. The
        // disagreement is counted and reported instead.
        assert_eq!(
            catalogue[0].costs,
            vec![Some(99), Some(3)],
            "fills, never reprices"
        );
        assert_eq!(catalogue[0].ability_id, Some(119));
    }

    /// A dump that does not name its game is taken as this one.
    ///
    /// The dumps predate the field, and a listing sitting on the machine that
    /// runs a Legends export is overwhelmingly a Legends listing. Erring the
    /// other way would silently drop every AA anybody collected before
    /// `tools/import-aa-dump.py` learned to write the tag.
    #[test]
    fn a_dump_without_a_game_is_taken_as_this_one() {
        let mut catalogue: Vec<AaAbility> = vec![];
        let dump = AaDumpFile {
            abilities: vec![AaDumpAbility {
                anchored: false,
                ability_id: 7,
                name: "Nameless".into(),
                game: None,
                classes: vec![],
                category: String::new(),
                expansion: String::new(),
                // Zero is "no screenshot covered it", which is the honest state
                // for a fixture about merging rather than about rank counts.
                ranks_total: 0,
                ranks: vec![rank(1, "only rank")],
            }],
        };
        let skipped = merge_aa_dump(&mut catalogue, dump);
        assert_eq!(skipped, 0, "an untagged listing is not dropped");
        assert_eq!(catalogue[0].name, "Nameless", "it lands in the catalogue");
    }
}

#[cfg(test)]
mod class_tests {
    use super::*;

    fn ability(id: u32, name: &str, classes: &[&str]) -> AaDumpAbility {
        AaDumpAbility {
            anchored: false,
            ability_id: id,
            name: name.into(),
            game: Some("eql".into()),
            classes: classes.iter().map(|c| c.to_string()).collect(),
            category: String::new(),
            expansion: String::new(),
            ranks_total: 0,
            ranks: vec![AaDumpRank {
                cost: 1,
                description: "rank one".into(),
            }],
        }
    }

    /// A listing cannot say which of a character's classes owns an ability.
    ///
    /// EverQuest Legends starts you with two classes and a listing shows what
    /// the set can buy, so a marker proves only "one of these" — never which.
    /// So a dump does not add a class to an ability the catalogue already
    /// knows: the wiki tables an ability once per class that can buy it,
    /// which is the fact the field wants, and a dump would only ever blur it.
    ///
    /// An ability the catalogue has never heard of is different. There is no
    /// wiki opinion to protect, and an empty class in this schema means "no
    /// class restriction" — so leaving it empty would say anyone can buy it,
    /// which is a larger error than naming the two classes that might.
    #[test]
    fn a_dump_does_not_reclass_an_ability_the_catalogue_knows() {
        let mut catalogue: Vec<AaAbility> = vec![];

        merge_aa_dump(
            &mut catalogue,
            AaDumpFile {
                abilities: vec![ability(15, "Innate Metabolism", &["Shadowknight"])],
            },
        );
        assert_eq!(catalogue[0].class, "Shadowknight");

        merge_aa_dump(
            &mut catalogue,
            AaDumpFile {
                abilities: vec![ability(15, "Innate Metabolism", &["Wizard"])],
            },
        );
        assert_eq!(catalogue.len(), 1, "still one ability");
        assert_eq!(
            catalogue[0].class, "Shadowknight",
            "a second listing does not widen the class of an ability already known"
        );

        // A repeat says nothing new and must not double the entry.
        merge_aa_dump(
            &mut catalogue,
            AaDumpFile {
                abilities: vec![ability(15, "Innate Metabolism", &["Wizard"])],
            },
        );
        assert_eq!(catalogue.len(), 1, "still one ability");
        assert_eq!(catalogue[0].class, "Shadowknight");
    }

    /// An unmarked dump must not erase what marked ones established.
    #[test]
    fn a_dump_without_a_marker_leaves_the_classes_alone() {
        let mut catalogue: Vec<AaAbility> = vec![];
        merge_aa_dump(
            &mut catalogue,
            AaDumpFile {
                abilities: vec![ability(15, "Innate Metabolism", &["Cleric"])],
            },
        );
        merge_aa_dump(
            &mut catalogue,
            AaDumpFile {
                abilities: vec![ability(15, "Innate Metabolism", &[])],
            },
        );
        assert_eq!(catalogue[0].class, "Cleric");
    }
}

#[cfg(test)]
mod multi_server_tests {
    use super::agreed_ruleset;

    fn known(n: &str) -> Option<String> {
        match n {
            "erudin" | "freeport" | "halas" => Some("legends".into()),
            "firiona" => Some("firiona vie".into()),
            _ => None,
        }
    }

    /// A reading can name two servers, and it still has one ruleset.
    ///
    /// `import-item-facts.py` merges two readings that differ only in where
    /// the picture was taken, and the merged reading carries both names.
    /// Read as a single name that is a server nobody has heard of, so 14
    /// readings took the default ruleset while every server they name plays
    /// by `legends` — their flags filed under rules that are not the ones
    /// they were observed under.
    #[test]
    fn servers_that_agree_settle_the_ruleset() {
        assert_eq!(
            agreed_ruleset("erudin, freeport", known),
            Some("legends".into())
        );
        assert_eq!(
            agreed_ruleset("freeport, halas", known),
            Some("legends".into())
        );
    }

    /// And where they do not agree, nothing is decided.
    ///
    /// Flags are not universal — the same item is No Trade on a standard
    /// server and tradeable on Firiona Vie — so a reading spanning two
    /// rulesets cannot be filed under either. It falls through to the
    /// caller's reporting instead of being assigned by coin toss.
    #[test]
    fn servers_that_disagree_decide_nothing() {
        assert_eq!(agreed_ruleset("freeport, firiona", known), None);
        assert_eq!(agreed_ruleset("freeport, nowhere", known), None);
        // One name is the ordinary case and not this function's business.
        assert_eq!(agreed_ruleset("freeport", known), None);
        assert_eq!(agreed_ruleset("", known), None);
    }
}

#[cfg(test)]
mod log_identity_tests {
    use super::source_id;
    use sha2::{Digest, Sha256};

    /// A directory that removes itself, named the way `uploads.rs` names its
    /// own so two suites running at once cannot collide. No `tempfile`
    /// dev-dependency: this crate has none, and one test is not a reason.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(what: &str) -> Self {
            let p = std::env::temp_dir().join(format!("eqldb-logid-{what}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One log at two paths, one plain and one gzipped, is one log.
    ///
    /// This is the whole of the 9 Sep finding, arranged so it can fail. The
    /// workstation parses `eqlog_Aldren_rivervale.txt`; the server parses
    /// `<digest>.log.gz` out of the uploads directory after `--attribute`
    /// admits it. Under the old `sha256(path)` those are two ids, and
    /// production grew six `logs` rows for three files.
    #[test]
    fn one_log_at_two_paths_has_one_id() {
        use std::io::Write;
        let dir = Scratch::new("two-paths");

        // Longer than KEY_PREFIX, so the prefix rule is exercised rather than
        // the whole file happening to fit in it.
        let body: String = (0..3000)
            .map(|i| format!("[Sat Aug 08 09:31:16 2026] line {i}\n"))
            .collect();
        assert!(body.len() > eqldb_core::uploads::KEY_PREFIX);

        let plain = dir.path().join("eqlog_Aldren_rivervale.txt");
        std::fs::write(&plain, &body).unwrap();

        let gz = dir.path().join("fbc50155ea946ed9.log.gz");
        {
            let f = std::fs::File::create(&gz).unwrap();
            let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            enc.write_all(body.as_bytes()).unwrap();
            enc.finish().unwrap();
        }

        let a = source_id(plain.to_str().unwrap());
        let b = source_id(gz.to_str().unwrap());
        assert_eq!(
            a, b,
            "the same log at two paths got two ids, which is how one file \
             became two rows on production"
        );
        assert_eq!(
            a.len(),
            16,
            "the id keeps the width the column already holds"
        );
    }

    /// A log that grew keeps the id it had.
    ///
    /// The property the prefix buys. An identity that moved every time
    /// somebody played would make every export a new set of logs, which is
    /// the failure this change would otherwise have swapped in for the old
    /// one. Brannoc's log is 20 MB longer on the server than the copy the
    /// workstation parsed, and it is the same log.
    #[test]
    fn a_log_that_grew_is_the_same_log() {
        let dir = Scratch::new("grew");
        let head: String = (0..3000)
            .map(|i| format!("[Sat Aug 08 09:31:16 2026] line {i}\n"))
            .collect();

        let short = dir.path().join("short.txt");
        std::fs::write(&short, &head).unwrap();

        let long = dir.path().join("long.txt");
        std::fs::write(
            &long,
            format!("{head}[Mon Aug 31 02:00:12 2026] and more\n"),
        )
        .unwrap();

        assert_eq!(
            source_id(short.to_str().unwrap()),
            source_id(long.to_str().unwrap()),
            "a log gained a line and became a different log"
        );
    }

    /// Two different logs are two logs.
    ///
    /// The other direction, which a prefix hash can get wrong if the client
    /// writes a long identical preamble. It does not --- the first line
    /// carries a timestamp --- but asserting it costs nothing and the day it
    /// stops being true is a day two contributors merge into one row.
    /// EQLDB-254: the manifest lists the logs this game was played in, and
    /// not the classic, test-server or fixture logs sharing the history.
    ///
    /// One log of each kind, because each is left out by a different rule
    /// and any one of them could be dropped without the others noticing.
    #[test]
    fn the_manifest_names_only_logs_of_this_game() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE sources (path TEXT, last_seen INTEGER, bytes INTEGER);
             CREATE TABLE item_drops (game TEXT, character TEXT, server TEXT, source TEXT);
             CREATE TABLE npc_kills (game TEXT, character TEXT, server TEXT, source TEXT);",
        )
        .unwrap();
        let l = "/games/EverQuest Legends/Logs";
        let c = "/games/EverQuest/Logs";
        let history = [
            // (path, facts as (table, game, character, server))
            (
                format!("{l}/eqlog_Corwin_freeport.txt"),
                vec![("item_drops", "everquest-legends", "Corwin", "freeport")],
            ),
            (
                format!("{c}/eqlog_Halden_teek.txt"),
                vec![("npc_kills", "everquest", "Halden", "teek")],
            ),
            (
                format!("{l}/eqlog_Merrick_test.txt"),
                vec![("item_drops", "everquest-legends", "Merrick", "test")],
            ),
            (
                "/home/u/scratchpad/eqlog_Capped_freeport.txt".into(),
                vec![("item_drops", "everquest-legends", "Capped", "freeport")],
            ),
            ("/tmp/x/eqlog_Paladin_freeport.txt".into(), vec![]),
            // Read, produced nothing: taken at its word.
            (format!("{l}/eqlog_Testchar_freeport.txt"), vec![]),
            // One kept fact is enough, whatever else the log holds.
            (
                format!("{l}/eqlog_Delia_freeport.txt"),
                vec![
                    ("npc_kills", "unknown", "Delia", "freeport"),
                    ("npc_kills", "everquest-legends", "Delia", "freeport"),
                ],
            ),
        ];
        for (i, (path, facts)) in history.iter().enumerate() {
            conn.execute(
                "INSERT INTO sources VALUES (?1, ?2, 10)",
                rusqlite::params![path, i as i64],
            )
            .unwrap();
            for (table, game, ch, sv) in facts {
                conn.execute(
                    &format!("INSERT INTO {table} VALUES (?1, ?2, ?3, ?4)"),
                    rusqlite::params![game, ch, sv, path],
                )
                .unwrap();
            }
        }
        super::note_excluded(&conn, &["test".to_string()]).unwrap();

        let got: Vec<(String, String)> = super::logs(&conn)
            .unwrap()
            .into_iter()
            .map(|s| (s.character, s.id))
            .collect();
        let want: Vec<(String, String)> = [
            ("Corwin", format!("{l}/eqlog_Corwin_freeport.txt")),
            ("", format!("{l}/eqlog_Testchar_freeport.txt")),
            ("Delia", format!("{l}/eqlog_Delia_freeport.txt")),
        ]
        .into_iter()
        .map(|(ch, p)| (ch.to_string(), source_id(&p)))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn two_logs_are_two_logs() {
        let dir = Scratch::new("two-logs");
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, "[Tue Jul 28 16:03:04 2026] Fennick begins.\n").unwrap();
        std::fs::write(&b, "[Sat Aug 08 12:30:56 2026] Brannoc begins.\n").unwrap();
        assert_ne!(
            source_id(a.to_str().unwrap()),
            source_id(b.to_str().unwrap())
        );
    }

    /// The two halves of the fix, joined: one log on two machines reaches the
    /// inspector as one id, and the inspector says so.
    ///
    /// Both halves were already tested and neither test could fail if the
    /// other half broke. `one_log_at_two_paths_has_one_id` proves `source_id`
    /// agrees across paths and never builds a bundle;
    /// `a_log_two_contributors_both_hold_is_named` proves the preview reports
    /// a shared id and *hands it the same id twice*, which is the assumption
    /// under test rather than a fact. Between them sat the thing `EQLDB-239`
    /// found: under `sha256(path)` the two machines produced two ids, the
    /// preview compared them, found nothing, and both tests stayed green.
    ///
    /// So this one runs the real `source_id` over the same log at two paths
    /// that look like two machines, puts the results in two bundles under two
    /// names, and asks the real store. The counterfactual is asserted too --
    /// the old rule would have given these two different ids -- because
    /// without it the test passes for a version of the code that never had
    /// the bug.
    #[test]
    fn one_log_on_two_machines_is_caught_by_the_inspector() {
        let dir = Scratch::new("two-machines");
        let body: String = (0..3000)
            .map(|i| format!("[Sat Aug 08 09:31:16 2026] line {i}\n"))
            .collect();

        // The same file, as each machine sees it. Different directories and
        // the same basename is what a laptop and a desktop actually look
        // like; the paths are what used to be hashed.
        let desktop = dir.path().join("desktop/Logs");
        let laptop = dir.path().join("laptop/EverQuest/Logs");
        std::fs::create_dir_all(&desktop).unwrap();
        std::fs::create_dir_all(&laptop).unwrap();
        let on_desktop = desktop.join("eqlog_Corwin_freeport.txt");
        let on_laptop = laptop.join("eqlog_Corwin_freeport.txt");
        std::fs::write(&on_desktop, &body).unwrap();
        std::fs::write(&on_laptop, &body).unwrap();

        let a = source_id(on_desktop.to_str().unwrap());
        let b = source_id(on_laptop.to_str().unwrap());
        assert_eq!(a, b, "two machines holding one log must agree on its id");

        // What the old rule would have made of them. If this ever stops
        // differing the test above has stopped being able to fail.
        let path_hash = |p: &std::path::Path| {
            eqldb_core::hex(&Sha256::digest(p.to_str().unwrap().as_bytes()))[..16].to_string()
        };
        assert_ne!(
            path_hash(&on_desktop),
            path_hash(&on_laptop),
            "the old path hash agreed, so this arrangement cannot show the bug"
        );

        let log = |id: &str| eqldb_core::LogSource {
            id: id.into(),
            character: "Corwin".into(),
            server: "freeport".into(),
            bytes: body.len() as u64,
            last_seen: 2,
        };
        let mut from_desktop = eqldb_core::Bundle::new("Corwin", 1_000);
        from_desktop.logs.push(log(&a));
        let mut store = eqldb_core::store::Store::scratch().unwrap();
        store.ingest(&from_desktop, "b1", 1_000).unwrap();

        // The second machine sends under its own name, because that is what a
        // second token gets you today.
        let mut from_laptop = eqldb_core::Bundle::new("Corwin-laptop", 1_001);
        from_laptop.logs.push(log(&b));
        let seen = store.preview_bundle(&from_laptop).unwrap();

        assert_eq!(
            seen.shared_logs.len(),
            1,
            "the inspector did not name the shared log: {:?}",
            seen.shared_logs
        );
        assert_eq!(seen.shared_logs[0].id, a);
        assert_eq!(seen.shared_logs[0].held_by, vec!["Corwin".to_string()]);
    }

    /// Print the id a real log on disk would be given.
    ///
    /// Not a test. It exists because reconciling `game.logs` by hand means
    /// knowing what id an export *would* write for a file somebody uploaded,
    /// and the alternative is reimplementing `held_prefix_digest` in a shell
    /// one-liner and trusting that the reimplementation is faithful. Run it
    /// against the file itself and there is nothing to trust:
    ///
    /// ```text
    /// EQL_LOG=/path/to/eqlog_X_server.txt cargo test -p eqldb-export \
    ///     -- --ignored --nocapture the_id_of_a_log_on_disk
    /// ```
    ///
    /// A gzipped copy answers the same, which is the property the whole
    /// change rests on --- so the head of an uploaded `.log.gz` can be handed
    /// to it directly.
    #[test]
    #[ignore = "needs EQL_LOG"]
    fn the_id_of_a_log_on_disk() {
        let path = std::env::var("EQL_LOG").expect("set EQL_LOG to a log file");
        println!("{}  {}", source_id(&path), path);
    }

    /// A log that is no longer on disk still gets a row.
    ///
    /// Rotated away since it was parsed, but its facts are in the history and
    /// the manifest should still say it existed. Degrades to the path hash,
    /// which is exactly what this replaced --- so the fallback is not a new
    /// risk, it is the old behaviour kept for the one case that needs it.
    #[test]
    fn a_log_that_is_gone_still_has_an_id() {
        let id = source_id("/no/such/eqlog_Ghost_freeport.txt");
        assert_eq!(id.len(), 16);
        assert_eq!(
            id,
            source_id("/no/such/eqlog_Ghost_freeport.txt"),
            "and a stable one"
        );
    }

    /// A history on the real schema, holding one creature written in two
    /// spellings by two logs, in the order given.
    fn rat_history(order: &[(&str, &str)]) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        eqldb_core::history::create(&conn).unwrap();
        for (i, (zone, npc)) in order.iter().enumerate() {
            let src = format!("/home/p/eqlog_Corwin_freeport_{i}.txt");
            let hp = 100 * (i as i64 + 1);
            let common =
                format!("'everquest-legends','Corwin','freeport','{src}','{zone}','solo',0,'{npc}'");
            conn.execute_batch(&format!(
                "INSERT INTO npc_profiles (game,character,server,source,zone,mode,difficulty,npc,
                    kills,deaths_to_it,max_hit,first_seen,last_seen)
                   VALUES ({common},1,0,10,1,2);
                 INSERT INTO npc_health_samples VALUES ({common},{i},{hp});
                 INSERT INTO npc_melee VALUES ({common},10,'',1,1,0,0,5,5);
                 INSERT INTO npc_casts VALUES ({common},'Bite',1,1,3,3,3,'',0,0);"
            ))
            .unwrap();
        }
        crate::history::note_excluded(&conn, &[]).unwrap();
        conn
    }

    /// EQLDB-275: one creature written `a rat` in one log and `A Rat` in
    /// another is one creature, whose every sample, cast and swing survives
    /// the join, whichever log was written first.
    #[test]
    fn a_creature_in_two_spellings_keeps_every_sample_cast_and_swing() {
        let orders: [&[(&str, &str)]; 3] = [
            &[("Befallen", "a rat"), ("befallen", "A Rat")],
            &[("befallen", "A Rat"), ("Befallen", "a rat")],
            &[("Befallen", "a rat"), ("Befallen", "a rat")],
        ];
        let mut seen = Vec::new();
        for order in orders {
            let npcs = crate::history::creatures(&rat_history(order)).unwrap();
            assert_eq!(npcs.len(), 1, "{order:?}: one creature");
            let n = &npcs[0];
            assert_eq!(n.kills, 2, "{order:?}");
            assert_eq!(
                (n.health_samples, n.health_min, n.health_max),
                (2, 100, 200),
                "{order:?}: both logs' health samples"
            );
            let swings: u64 = n.melee.iter().map(|m| m.swings).sum();
            let casts: u64 = n.casts.iter().map(|c| c.casts).sum();
            assert_eq!(
                (swings, casts),
                (2, 2),
                "{order:?}: both logs' melee and casts"
            );
            seen.push((n.key.clone(), n.zone.clone()));
        }
        assert_eq!(seen[0], seen[1], "the insertion order changed the export");
    }

    /// EQLDB-280: a /tmp fixture's kills do not reach the bundle beside the
    /// played log's, whether the creature is in both or only the fixture.
    #[test]
    fn a_fixtures_facts_are_left_out_before_they_are_grouped() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        eqldb_core::history::create(&conn).unwrap();
        for src in [
            "/home/p/eqlog_Corwin_freeport.txt",
            "/tmp/eqlog_Corwin_freeport.txt",
        ] {
            conn.execute_batch(&format!(
                "INSERT INTO npc_kills VALUES ('everquest-legends','Corwin','freeport','{src}','a rat',1);
                 INSERT INTO item_drops (game,character,server,source,item,npc,looted,quantity,first_seen,last_seen)
                   VALUES ('everquest-legends','Corwin','freeport','{src}','Rat Whiskers','a rat',1,1,1,2);
                 INSERT INTO sources (path, last_seen) VALUES ('{src}', 1);"
            ))
            .unwrap();
        }
        conn.execute_batch(
            "INSERT INTO npc_kills VALUES
               ('everquest-legends','Corwin','freeport','/tmp/x/scratchpad/f.txt','a fixture ghost',1);",
        )
        .unwrap();
        crate::history::note_excluded(&conn, &[]).unwrap();
        let kills = crate::history::kills(&conn).unwrap();
        let k = |n: &str| kills.iter().find(|r| r.npc == n).map(|r| r.kills);
        assert_eq!(k("a rat"), Some(1), "the fixture's kill was counted");
        assert_eq!(
            k("a fixture ghost"),
            None,
            "a fixture-only creature reached the bundle"
        );
        let drops = crate::history::drops(&conn).unwrap();
        assert_eq!(drops.iter().map(|d| d.looted).sum::<u64>(), 1, "{drops:?}");
    }
}
