//! Load a contribution bundle into the site database.
//!
//! Ingest is a substitution, not an addition: everything the bundle's
//! contributor previously asserted is removed and replaced by what the bundle
//! says. Running this twice on the same file is therefore free, and running
//! it on a fresher export from the same machine is the intended way to update
//! — see [`eqldb_core::store`] for why adding instead would double-count.
//!
//! ```text
//! EQLDB_DATABASE=postgresql://... eqldb-ingest bundle.json
//! ```
//!
//! `--spells` loads the game's own spell database instead of a bundle. It is
//! the same command because it writes to the same place, but it is not the
//! same kind of thing: a bundle is one person's observations and is keyed on
//! them, while the spell file ships with the client and is identical on every
//! machine. There is nobody to attribute it to and nothing to reconcile, so
//! it replaces the whole table rather than one contributor's part of it.

use anyhow::{Context, Result};
use eqldb_core::bundle::Bundle;
use eqldb_core::fmt;
use eqldb_core::store::Source;
use std::path::PathBuf;

fn main() {
    if let Err(e) = run() {
        eprintln!("eqldb-ingest: {e:#}");
        std::process::exit(1);
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: eqldb-ingest BUNDLE.json [--db PATH] [--dry-run] [--allow-shrink] [--allow-rollback]
       eqldb-ingest --read-log LOG.txt [--read-log ...] --contributor WHO [--db PATH]
       eqldb-ingest --spells SPELLS.json [--db PATH]
       eqldb-ingest --factions FACTIONS.json [--db PATH]
       eqldb-ingest --achievements ACHIEVEMENTS.json [--db PATH]
       eqldb-ingest --items ITEMS.json [--db PATH]
       eqldb-ingest --wiki-spells WIKI.json [--db PATH]
       eqldb-ingest --unobtainable SPELLS.json [--db PATH]
       eqldb-ingest --patches PATCHES.json [--db PATH]
       eqldb-ingest --aa AA.json --contributor WHO [--db PATH]
       eqldb-ingest --raid-kills KILLS.json [--db PATH]
       eqldb-ingest --profile PROFILE.json [--db PATH]
       eqldb-ingest --withdraw WHO [--dry-run] [--db PATH]
       eqldb-ingest --releases
       eqldb-ingest --publish QUEST [--publish QUEST ...]

  The site database is $EQLDB_DATABASE, a postgresql:// URL, and only
  that: it carries a password and /proc/<pid>/cmdline is world-readable,
  so there is no --db.

                       export EQLDB_DATABASE='postgresql://user:pw@host/db'

  --schema NAME    which PostgreSQL namespace to use; default game.
                   $EQLDB_PG_SCHEMA
  --pg-build NAME  create NAME and build the schema into it, replacing
                   anything already there. What an import fills before it is
                   promoted -- give it game_next, never game
  --grant-read ROLE
                   grant ROLE usage on the schema --pg-build creates, so the
                   site can read it the moment it is promoted. $EQLDB_PG_READER
  --pg-promote NAME
                   put NAME in --schema's place, in one transaction. A reader
                   sees one complete schema or the other and needs no
                   restart. The old one is kept as <schema>_old
  --pg-migrate     apply the schema steps --schema has not had, then compare
                   it with one built from schema.pg.sql: tables, columns,
                   indexes and --grant-read's grants. Commits only when they
                   agree; with --dry-run, never. Nothing pending is a drift
                   report. deploy/worker.sh --migrate runs it on a box
  --dry-run        read and validate the bundle, then change nothing
  --allow-shrink   let a complete bundle remove more than a tenth of what its
                   contributor holds in a table. Refused without it, because
                   the summary that used to report a deletion printed after it
                   had happened. Compared on keys, not counts: an export that
                   adds 1,673 drops and removes 3 grows the table, and nothing
                   watching sizes can see the three. Same spelling as
                   rebuild.sh. No field in a bundle can set it -- a document
                   must not authorise its own deletions
  --releases       list every quest and whether it is published
  --publish NAME   release one quest. Quests are held back until this is run
                   for them, so work can go in and be shown later. The mark
                   lives apart from the quest, so re-sending the bundle it
                   came in does not undo it.
  --unpublish NAME take one back
  --verify NAME    mark one quest as checked by hand against the game. Kept
                   beside the release mark and for the same reason: a bundle
                   is replaced wholesale on every export, so anything living
                   there is rewritten by the next refresh. Nothing derives
                   this — a Sky completion proves the quest was finished, not
                   that the walkthrough on the page is right.
  --unverify NAME  take that back
  --draft NAME     mark one quest as a draft: written from a log or a
                   transcript and not yet walked through -- the state between
                   nobody having checked it and somebody having done so.
  --undraft NAME   take that back
  --expires-in SPAN  make the issued token stop working after a span:
                     30m, 12h, 7d, 4w. Without it the token never expires,
                     which is right for one handed to a person and wrong
                     for one posted anywhere public.
  --issue-token WHO
                   issue a write token for a contributor and print it once
  --revoke-token WHO
                   withdraw it
  --tokens         list who has one, and when it was last used
  --uploads        list the logs each contributor has sent
  --forget-log WHO:KEY
                   take one back out: the row, the file, and the parser
                   history that still remembers it. Needs --uploads-dir
                   for the file and --work for the history; says what it
                   could not reach rather than pretending it is gone.
  --forget-bundle WHO:ID
                   take a stored bundle back out: the row and the file.
                   Not the facts -- an ingested bundle's rows are in the
                   site under its contributor's name, and only another
                   bundle of theirs replaces them. It says so when that
                   is the case rather than reporting a clean removal.
  --uploads-dir PATH  where eqldb-web writes them [or $EQLDB_UPLOADS]
  --work PATH      per-contributor parser state, as eqldb-worker uses
  --spells PATH    load the game's spell database from tools/import-spells.py
                   instead of a bundle; replaces the spell table wholesale
  --factions PATH  load the client's faction tables from
                   tools/import-faction-client.py; replaces the faction
                   tables wholesale
  --achievements PATH
                   load the client's achievement tables from
                   tools/import-achievements-client.py; replaces the
                   achievement tables wholesale
  --wiki-spells PATH
                   tag every spell eqlwiki lists as base-game content, from
                   tools/import-wiki-spells.py. Rerun after --spells: loading
                   the spell file replaces the table and takes these with it
  --raid-kills PATH
                   every raid boss kill on file, from the parser's
                   `/api/raid-kills`. Not a bundle either, and it is meant to
                   be published -- it is what the leaderboard
                   is built from. Replaces the kills of each character and
                   server the file declares it covers, and touches no other.
  --patches PATH   what each patch changed, as assets/patches.json. Additive:
                   a patch that happened stays happened, and re-reading the
                   file replaces only the patches it names.
  --aa PATH        the AA catalogue, as assets/aa.json, under --contributor.
                   Additive by ability: ranks and costs take what arrives,
                   and text the file is silent about is kept. Here so that
                   correcting the catalogue does not mean a full refresh --
                   which re-parses three logs and would take the history with
                   it. Must name the contributor the bundle uses, since an AA
                   row is keyed on it.
  --unobtainable PATH
                   hide the spells nobody can obtain, from
                   assets/unobtainable-spells.json. Their pages still answer;
                   they leave the lists and the search. Rerun after --spells
  --profile PATH   load one character's inventory snapshot, written by
                   tools/import-profile.py. Personal, not bundle data: it
                   names no contributor and nothing exports it again.
  --items PATH     load an item catalogue from
                   tools/import-item-catalogue.py as reference. Nothing in it
                   is published on its own: a row is shown only for an item
                   eqldb has met through a dump, a tooltip or a log

Each of the three loads a catalogue rather than a contribution: it is what
the client says exists, not what anybody saw, so it replaces what was there
rather than adding to it. Every one of them states which game it describes,
and one describing the other game is refused rather than loaded."
    );
    std::process::exit(2)
}

fn run() -> Result<()> {
    let mut path: Option<PathBuf> = None;
    let mut db = std::env::var("EQLDB_DATABASE").unwrap_or_default();
    // Which PostgreSQL namespace to write.
    let mut schema = std::env::var("EQLDB_PG_SCHEMA").unwrap_or_default();
    // Building a namespace to import into, and putting one in the live
    // one's place. The two halves of a PostgreSQL publish; see `eqldb_core::pg`.
    let mut pg_build: Option<String> = None;
    let mut pg_migrate = false;
    let mut pg_promote: Option<String> = None;
    // The role the site reads with. Granted USAGE on a namespace as it is
    // built, so a promote needs no follow-up grant.
    let mut grant_read = std::env::var("EQLDB_PG_READER").unwrap_or_default();
    let mut dry = false;
    let mut allow_shrink = false;
    let mut allow_rollback = false;
    let mut spells: Option<PathBuf> = None;
    let mut factions: Option<PathBuf> = None;
    let mut achievements: Option<PathBuf> = None;
    let mut read_logs: Vec<PathBuf> = Vec::new();
    let mut contributor = String::new();
    let mut items: Option<PathBuf> = None;
    let mut wiki_spells: Option<PathBuf> = None;
    let mut unobtainable: Option<PathBuf> = None;
    let mut patches: Option<PathBuf> = None;
    let mut aa: Option<PathBuf> = None;
    let mut raid_kills: Option<PathBuf> = None;
    let mut profile: Option<PathBuf> = None;
    let mut publish: Vec<(String, bool)> = Vec::new();
    let mut verify: Vec<(String, bool)> = Vec::new();
    let mut draft: Vec<(String, bool)> = Vec::new();
    let mut releases = false;
    let mut withdraw: Option<String> = None;
    let mut issue: Option<String> = None;
    let mut revoke: Option<String> = None;
    let mut expires_in: Option<String> = None;
    let mut forget: Option<String> = None;
    let mut forget_bundle: Option<String> = None;
    let mut list_uploads = false;
    let mut work: Option<PathBuf> = None;
    let mut uploads_dir: Option<PathBuf> = None;
    let mut list_tokens = false;

    // Whether somebody passed --db, which is refused below whatever it
    // named.
    let mut db_on_argv = false;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--db" => {
                db = it.next().unwrap_or_else(|| usage());
                db_on_argv = true;
            }
            "--schema" => schema = it.next().unwrap_or_else(|| usage()),
            "--pg-build" => pg_build = Some(it.next().unwrap_or_else(|| usage())),
            "--pg-promote" => pg_promote = Some(it.next().unwrap_or_else(|| usage())),
            "--pg-migrate" => pg_migrate = true,
            "--grant-read" => grant_read = it.next().unwrap_or_else(|| usage()),
            "--spells" => spells = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--factions" => factions = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--items" => items = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--wiki-spells" => {
                wiki_spells = Some(PathBuf::from(it.next().unwrap_or_else(|| usage())))
            }
            "--profile" => profile = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--unobtainable" => {
                unobtainable = Some(PathBuf::from(it.next().unwrap_or_else(|| usage())))
            }
            "--patches" => patches = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--aa" => aa = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--raid-kills" => {
                raid_kills = Some(PathBuf::from(it.next().unwrap_or_else(|| usage())))
            }
            "--achievements" => {
                achievements = Some(PathBuf::from(it.next().unwrap_or_else(|| usage())))
            }
            "--read-log" => read_logs.push(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--contributor" => contributor = it.next().unwrap_or_else(|| usage()),
            "--publish" => publish.push((it.next().unwrap_or_else(|| usage()), true)),
            "--verify" => verify.push((it.next().unwrap_or_else(|| usage()), true)),
            "--draft" => draft.push((it.next().unwrap_or_else(|| usage()), true)),
            "--undraft" => draft.push((it.next().unwrap_or_else(|| usage()), false)),
            "--unverify" => verify.push((it.next().unwrap_or_else(|| usage()), false)),
            "--unpublish" => publish.push((it.next().unwrap_or_else(|| usage()), false)),
            "--withdraw" => withdraw = Some(it.next().unwrap_or_else(|| usage())),
            "--releases" => releases = true,
            "--issue-token" => issue = Some(it.next().unwrap_or_else(|| usage())),
            "--revoke-token" => revoke = Some(it.next().unwrap_or_else(|| usage())),
            "--tokens" => list_tokens = true,
            "--expires-in" => expires_in = Some(it.next().unwrap_or_else(|| usage())),
            "--uploads" => list_uploads = true,
            "--forget-log" => forget = Some(it.next().unwrap_or_else(|| usage())),
            "--forget-bundle" => forget_bundle = Some(it.next().unwrap_or_else(|| usage())),
            "--uploads-dir" => {
                uploads_dir = Some(PathBuf::from(it.next().unwrap_or_else(|| usage())))
            }
            "--work" => work = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "--dry-run" => dry = true,
            "--allow-shrink" => allow_shrink = true,
            "--allow-rollback" => allow_rollback = true,
            "-h" | "--help" => usage(),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => usage(),
        }
    }
    // A dry run is only a dry run where the command rolls itself back, which
    // is three of them: a bundle, --pg-migrate and --withdraw. Every other
    // command that writes ignored the flag -- `--issue-token review
    // --dry-run` saved a token (EQLDB-282) -- so it is refused here, before
    // anything opens, rather than trusted.
    if dry {
        let writes = [
            ("--pg-build", pg_build.is_some()),
            ("--pg-promote", pg_promote.is_some()),
            ("--issue-token", issue.is_some()),
            ("--revoke-token", revoke.is_some()),
            ("--forget-log", forget.is_some()),
            ("--forget-bundle", forget_bundle.is_some()),
            ("--verify/--unverify", !verify.is_empty()),
            ("--draft/--undraft", !draft.is_empty()),
            ("--publish/--unpublish", !publish.is_empty()),
            ("--read-log", !read_logs.is_empty()),
            ("--items", items.is_some()),
            ("--factions", factions.is_some()),
            ("--achievements", achievements.is_some()),
            ("--spells", spells.is_some()),
            ("--wiki-spells", wiki_spells.is_some()),
            ("--profile", profile.is_some()),
            ("--patches", patches.is_some()),
            ("--aa", aa.is_some()),
            ("--raid-kills", raid_kills.is_some()),
            ("--unobtainable", unobtainable.is_some()),
        ];
        if let Some(refused) = dry_run_refusal(&writes) {
            anyhow::bail!(refused);
        }
    }
    // Where the site database is, once the flags have said. A path or a
    // A write credential does not go on the command line.
    //
    // `--db postgresql://eqldb_ingest:PASSWORD@...` puts that password in
    // `/proc/<pid>/cmdline`, which is mode 0444 -- readable by *every* local
    // process for as long as the import runs, and an import runs for
    // minutes. `/proc/<pid>/environ` is 0400, so the environment is the
    // difference between the password being visible to one account and
    // visible to all of them. On a box that also hosts an unrelated site
    // that is not a hypothetical distinction.
    //
    // Refused rather than warned: a warning scrolls past, and this is the
    // one credential that can write the site. A path was accepted here until
    // EQLDB-179 and names nothing now, so it is refused with the reason.
    if db_on_argv && db.starts_with("postgres") {
        anyhow::bail!(
            "refusing a postgresql:// URL on the command line: it carries a \
             password, and /proc/<pid>/cmdline is world-readable.\n\n  \
             Pass it in the environment instead:\n\n    \
             export EQLDB_DATABASE='{}'\n    \
             eqldb-ingest ...            # without --db",
            "postgresql://USER:PASSWORD@HOST/DB"
        );
    }
    if db_on_argv {
        anyhow::bail!(
            "--db {db}: there is no SQLite site database since EQLDB-179. The \
             database is the postgresql:// URL in $EQLDB_DATABASE."
        );
    }

    // Where the site database is; everything below opens through it.
    let db = Source::parse(&db, &schema)?;

    // The two halves of a publish, before anything opens a `Store`: neither
    // reads the site, and one of them is building the tables a `Store` would
    // expect to find.
    if let Some(name) = &pg_build {
        let mut c = eqldb_core::pg::connect(&db.url)?;
        eqldb_core::pg::make_schema(&mut c, name, &grant_read)?;
        println!("built schema {name}, empty and ready to import into");
        return Ok(());
    }
    if pg_migrate {
        let mut c = eqldb_core::pg::connect(&db.url)?;
        let m = eqldb_core::pg::migrate(&mut c, &db.schema, &grant_read, dry)?;
        let known = eqldb_core::pg::MIGRATIONS.len();
        let verb = if dry { "would apply" } else { "applied" };
        println!(
            "{}: {} of {known} step(s) pending",
            db.schema,
            m.applied.len()
        );
        for id in &m.applied {
            println!("    {verb} {id}");
        }
        if !m.drift.is_empty() {
            for d in &m.drift {
                eprintln!("  DRIFT {d}");
            }
            anyhow::bail!(
                "{} is not the shape this build makes: {} difference(s) above, after \
                 the steps. Nothing was committed. Either a step is missing from \
                 eqldb_core::pg::MIGRATIONS, or one is missing from schema.pg.sql",
                db.schema,
                m.drift.len()
            );
        }
        println!(
            "{} matches schema.pg.sql{}",
            db.schema,
            if grant_read.is_empty() {
                String::new()
            } else {
                format!(", and {grant_read}'s grants")
            }
        );
        if dry && !m.applied.is_empty() {
            println!("--dry-run: rolled back");
        }
        return Ok(());
    }
    if let Some(name) = &pg_promote {
        let (url, schema) = (&db.url, &db.schema);
        let mut c = eqldb_core::pg::connect(url)?;
        eqldb_core::pg::promote(&mut c, name, schema)?;
        println!("{name} is now {schema}; what was there is {schema}_old and can be renamed back");
        return Ok(());
    }
    if issue.is_some() || revoke.is_some() || list_tokens {
        // Tokens live with the uploads they permit, not in the site database:
        // a publish replaces that one with what this machine derived, so a
        // token issued on the server would vanish on the next publish and one
        // issued here would ship a digest to a public host. See
        // `uploads::state`.
        let dir = uploads_dir
            .clone()
            .or_else(|| std::env::var("EQLDB_UPLOADS").ok().map(PathBuf::from));
        let Some(dir) = dir else {
            anyhow::bail!("tokens live with the uploads: pass --uploads-dir, or set EQLDB_UPLOADS");
        };
        return eqldb_core::uploads::admin::tokens(
            &dir,
            issue.as_deref(),
            revoke.as_deref(),
            list_tokens,
            expires_in.as_deref(),
        );
    }
    if list_uploads || forget.is_some() || forget_bundle.is_some() {
        let dir = uploads_dir.or_else(|| std::env::var("EQLDB_UPLOADS").ok().map(PathBuf::from));
        return eqldb_core::uploads::admin::uploads(
            list_uploads,
            forget.as_deref(),
            forget_bundle.as_deref(),
            dir.as_deref(),
            work.as_deref(),
        );
    }
    if !verify.is_empty() || !draft.is_empty() {
        let store = db.open_writer()?;
        // The quest that was marked, not the string that was typed.
        for (name, yes) in &verify {
            let marked = store.resolve_quest(name)?.unwrap_or_else(|| name.clone());
            let changed = store.verify_quest(name, *yes)?;
            let word = if *yes { "verified" } else { "unverified" };
            println!("{}{word}: {marked}", if changed { "" } else { "already " });
        }
        for (name, yes) in &draft {
            let marked = store.resolve_quest(name)?.unwrap_or_else(|| name.clone());
            let changed = store.draft_quest(name, *yes)?;
            let word = if *yes { "draft" } else { "no longer draft" };
            println!("{}{word}: {marked}", if changed { "" } else { "already " });
        }
        if !releases && publish.is_empty() {
            return Ok(());
        }
    }
    if let Some(who) = withdraw {
        return withdraw_contributor(&db, &who, dry);
    }
    if releases || !publish.is_empty() {
        return release(&db, &publish, releases);
    }
    if !read_logs.is_empty() {
        return read_logs_into(&read_logs, &contributor, &db);
    }
    if let Some(p) = items {
        return load_item_catalogue(&p, &db);
    }
    if let Some(p) = factions {
        return load_factions(&p, &db);
    }
    if let Some(p) = achievements {
        return load_achievements(&p, &db);
    }
    if let Some(p) = spells {
        // With the tag files when they are given, in one transaction
        // (EQLDB-297). Alone it is the old replace, tags and marks gone.
        return load_spells(&p, wiki_spells.as_deref(), unobtainable.as_deref(), &db);
    }
    if let Some(p) = wiki_spells {
        return tag_wiki_spells(&p, &db);
    }
    if let Some(p) = profile {
        return load_profile(&p, &db);
    }
    if let Some(p) = patches {
        return ingest_patches(&p, &db);
    }
    if let Some(p) = aa {
        return ingest_aa(&p, &contributor, &db);
    }
    if let Some(p) = raid_kills {
        return ingest_raid_kills(&p, &db);
    }
    if let Some(p) = unobtainable {
        return mark_unobtainable(&p, &db);
    }
    let Some(path) = path else { usage() };

    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let bundle: Bundle = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a contribution bundle", path.display()))?;
    eqldb_core::check_bundle(&bundle)?;

    // The bundle's identity is its content, so re-ingesting a file that has
    // not changed is visibly the same bundle rather than a new one.
    // `eqldb-worker` names the same bundle the same way when it records the
    // ingest, which is why the rule lives in one place.
    let id = eqldb_core::bundle::bundle_id(&bytes);

    println!(
        "{} from {} ({}), generated {}",
        id,
        bundle.contributor,
        bundle.generator,
        fmt::datetime(bundle.generated_at)
    );
    println!("  {}", bundle.summary());

    let mut store = db.open_writer()?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    // A dry run does the whole ingest and rolls it back, so everything
    // printed below is measured rather than predicted. It used to say
    // `dry run: nothing written` and return before opening the store, which
    // answered the easy half of the question -- the half worth asking is
    // what it would *delete*, and that was the half it could not reach.
    let stats = match (dry, allow_shrink) {
        // An older complete bundle over a newer one, which the store refuses
        // otherwise (EQLDB-274). The operator's flag, rehearsable like the
        // rest; it says what it went back over below.
        _ if allow_rollback => {
            store.ingest_allowing_rollback(&bundle, &id, now, dry, allow_shrink || dry)?
        }
        // A rehearsal reports the shrink instead of refusing over it: *show
        // me what this would do* is less useful when the showing stops at the
        // first thing that would stop it.
        (true, _) => store.ingest_dry_allowing_shrink(&bundle, &id, now)?,
        (false, false) => store.ingest(&bundle, &id, now)?,
        (false, true) => store.ingest_allowing_shrink(&bundle, &id, now)?,
    };
    if dry {
        println!("  DRY RUN -- rolled back. What a real run would do:");
    }
    if let Some(newer) = &stats.rolled_back_from {
        println!("  ROLLED BACK over {newer}, which was generated later");
    }

    println!(
        "  {} {} existing rows from {}",
        if bundle.complete {
            "replaced"
        } else {
            "merged over"
        },
        stats.replaced,
        bundle.contributor
    );
    if stats.culled > 0 {
        println!(
            "  left out {} bestiary row(s) that are not creatures: summoned pets \
             nothing dropped or died to, and characters the logs belong to",
            stats.culled
        );
    }
    // Tables left standing because this bundle is not complete. Said out
    // loud: the reader is being told that part of what the database now holds
    // did not arrive in the bundle they just loaded, which is exactly the
    // fact that used to go unmentioned in the other direction when it was
    // deleted instead.
    if !stats.kept.is_empty() {
        println!(
            "  kept {} table(s): this bundle is not complete, so it empties nothing:",
            stats.kept.len()
        );
        for (table, held) in &stats.kept {
            println!("    {table}: {held} row(s) left as they were");
        }
        println!(
            "    Re-export with those sources to change them. An export that \
             cannot reach one is not a statement that it is empty."
        );
    }
    // Rows this bundle does not re-state. Printed whether it was permitted
    // or rehearsed, because a shrink that goes through under the threshold is
    // still the thing an operator wants to have been told about --- and
    // because the counts alone hide it: on 5 Sep a complete export removed 3
    // drops while adding 1,673, so the table grew and the rows went away
    // inside the growth.
    if !stats.shrank.is_empty() {
        println!(
            "  {} table(s) lost rows this bundle does not re-state:",
            stats.shrank.len()
        );
        for x in &stats.shrank {
            println!(
                "    {}: {} of {} ({:.1}%)",
                x.table,
                x.removed,
                x.held,
                x.share() * 100.0
            );
            for k in &x.sample {
                println!("      {k}");
            }
            if x.removed > x.sample.len() {
                println!("      ... and {} more", x.removed - x.sample.len());
            }
        }
    }
    println!(
        "  wrote {} drops, {} kill tallies, {} vendor prices, {} creatures, {} recipes, \
         {} quests, {} AAs, {} map markers",
        stats.drops,
        stats.kills,
        stats.vendors,
        stats.creatures,
        stats.recipes,
        stats.quests,
        stats.aa,
        stats.markers
    );
    // Books are named separately rather than added to the line above,
    // because a bundle of book pages carries none of what that line counts:
    // it would print eight zeroes and read as an ingest that did nothing.
    if stats.book_pages > 0 {
        println!(
            "  wrote {} book page(s) across {} book(s)",
            fmt::count(stats.book_pages as u64),
            fmt::count(bundle.books.len() as u64),
        );
    }
    // The bundle's count and the database's can differ legitimately — two
    // wiki rows for one ability merge into one — but silently is no way to
    // find out, so any shortfall is stated.
    let dropped = bundle.aa.len().saturating_sub(stats.aa);
    if dropped > 0 {
        println!(
            "  ({dropped} AA row(s) merged into an existing ability, \
             usually one shared by two classes)"
        );
    }

    if dry {
        println!("  Nothing was written. Re-run without --dry-run to apply the above.");
    }

    // What the observations and the granted-ability rule closed. Printed
    // because a cost that appeared without a transcriber writing it down is
    // worth being able to trace to the run that produced it.
    let f = stats.aa_filled;
    if f.filled > 0 || f.disagreed > 0 {
        println!(
            "  priced {} previously unknown AA rank(s) from observation",
            fmt::count(f.filled as u64)
        );
        if f.disagreed > 0 {
            println!(
                "  {} rank(s) where an observation contradicts the catalogue — kept \
                 the catalogue's figure; a granted ability seen costing points \
                 would mean the free-Unbound rule is wrong",
                f.disagreed
            );
        }
    }

    // What the grant log came to. The unmatched count is the one worth
    // printing: a spell the client granted that this database cannot find
    // means either the spell file is not loaded or the two disagree, and both
    // are worth knowing before the pages go out saying nothing is granted.
    if !bundle.spell_grants.is_empty() {
        let g = store.grant_census()?;
        println!(
            "  {} granted spell(s) across {} row(s)",
            fmt::count(g.spells as u64),
            fmt::count(g.rows as u64)
        );
        if g.unmatched > 0 {
            println!(
                "  {} grant(s) matched no spell here — a name the client's \
                 own file uses twice is refused rather than guessed at, and a name \
                 it does not use at all means the spell file is not loaded",
                g.unmatched
            );
        }
        // The site believes the game stops granting after level 20. That is a
        // player's account rather than a measurement, so anything that
        // disagrees with it is printed rather than absorbed.
        if g.above_ceiling > 0 {
            println!(
                "  {} grant(s) recorded above level {} — the site holds that the \
                 game stops granting there, and this says otherwise. Check \
                 GRANT_CEILING against the game",
                g.above_ceiling,
                eqldb_core::store::GRANT_CEILING
            );
        }
        if g.beyond_reach > 0 {
            println!(
                "  {} grant(s) carry no level and matched a spell nobody reaches \
                 by level {} — either that rule is wrong or those names matched \
                 the wrong spell",
                g.beyond_reach,
                eqldb_core::store::GRANT_CEILING
            );
        }
    }

    let c = store.census()?;
    println!(
        "site now holds {} items, {} creatures, {} zones, {} recipes from {} contributor(s)",
        c.items, c.creatures, c.zones, c.recipes, c.contributors
    );
    Ok(())
}

/// Remove everything one contributor asserted, and say what is left over.
///
/// The `site` half is not here and cannot be: `eqldb_ingest` has no rights on
/// that schema, on purpose, so this cannot see -- let alone stand down -- the
/// screenshot readings a person contributed and an editor accepted. Those
/// live in `site.content` and `--promote-content` writes them back into
/// `item_facts` under the contributor's own name.
///
/// So the message below is the whole of the second step, and it is printed
/// whether or not any item rows were removed: an operator who withdraws
/// somebody and then runs a promote would otherwise watch part of the
/// withdrawal quietly undo itself, with both commands reporting success.
fn withdraw_contributor(db: &Source, who: &str, dry: bool) -> Result<()> {
    let mut store = db.open_writer()?;
    let removed = store.withdraw(who, dry)?;
    let total: usize = removed.iter().map(|(_, n)| n).sum();

    if removed.is_empty() {
        println!("{who} has nothing on this site.");
        return Ok(());
    }
    println!(
        "{} {total} row(s) across {} table(s) from {who}:",
        if dry { "would remove" } else { "removed" },
        removed.len()
    );
    for (t, n) in &removed {
        println!("  {t:<22} {n:>8}");
    }
    // Said, because the line above reads as "rows from this contributor" and
    // this one is not: `item_expansion` has no contributor column, and what
    // goes is the arrival stamps of items nothing on the site asserts any
    // more. Left behind they are worse than useless -- the stamp is
    // write-once, so an item contributed again inherits the withdrawn date
    // and never appears in "recently added" or "recently photographed".
    if removed.iter().any(|(t, _)| t == "item_expansion") {
        println!(
            "\n  item_expansion is swept by orphaned key rather than by name: those are \n\
             \x20 the arrival stamps of items nothing on this site mentions any more. An \n\
             \x20 item contributed again is then new again, which is the point."
        );
    }
    if dry {
        println!("\nNothing was written. Run it again without --dry-run.");
        return Ok(());
    }
    println!(
        "\nIf {who} has screenshot readings an editor accepted, they are still \n\
         live in `site.content`, and the next --promote-content writes them back \n\
         into item_facts under this name -- measured, not guessed. This command \n\
         cannot reach that schema: the importer has no rights on it, deliberately.\n\
         \n    eqldb-web --stand-down {who}\n\
         \nRun that too, or the withdrawal undoes itself the next time anybody \n\
         promotes."
    );
    Ok(())
}

/// Release a quest, take one back, or show what is waiting.
///
/// Publishing is a decision rather than a report, so it is made here and
/// stored apart from the quest. Re-sending the bundle a quest came in does
/// not change it.
/// Why `--dry-run` cannot be honoured with these flags, or None when it can.
///
/// `writes` pairs each command that changes state without rolling back with
/// whether it was asked for. Kept apart from `main` so the list can be tested
/// without a database.
fn dry_run_refusal(writes: &[(&str, bool)]) -> Option<String> {
    let named: Vec<&str> = writes
        .iter()
        .filter(|(_, asked)| *asked)
        .map(|(flag, _)| *flag)
        .collect();
    if named.is_empty() {
        return None;
    }
    Some(format!(
        "--dry-run cannot be honoured with {}: it writes and does not roll back. \
         Only a bundle, --pg-migrate and --withdraw have a dry run. Nothing was done.",
        named.join(", ")
    ))
}

fn release(db: &Source, changes: &[(String, bool)], list: bool) -> Result<()> {
    let store = db.open_writer()?;
    for (name, yes) in changes {
        // The quest that was marked, not the string that was typed. Those
        // two differing is the whole of the bug this resolution exists for:
        // `--publish druid_test_of_wolf` marked `druid_test_of_wolf`, printed
        // it back, and left `druid test of wolf` unpublished.
        let marked = store.resolve_quest(name)?.unwrap_or_else(|| name.clone());
        let changed = store.publish_quest(name, *yes)?;
        let word = if *yes { "published" } else { "held back" };
        if changed {
            println!("{word}: {marked}");
        } else {
            println!("already {word}: {marked}");
        }
    }
    if list {
        let all = store.quest_release_list()?;
        let out = all.iter().filter(|(_, p)| *p).count();
        println!("{} of {} quests are published", out, all.len());
        for (name, published) in &all {
            println!("  [{}] {name}", if *published { "x" } else { " " });
        }
    }
    Ok(())
}

/// Tag the spells eqlwiki lists as base-game content.
///
/// Not a catalogue load: it changes a column on rows that are already there,
/// so it says how many it moved and how many of those had said something
/// else. Both numbers matter — the second is how much of the client's own
/// answer this replaced, and it should not be a surprise.
/// Load one character's inventory snapshot.
fn load_profile(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::ProfileFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a character profile", path.display()))?;

    let mut store = db.open_writer()?;
    let loaded = store.load_profile(&file)?;
    println!(
        "{} on {}: {} worn, {} carried{}",
        file.character,
        file.server,
        fmt::count(loaded.worn as u64),
        fmt::count(loaded.carried as u64),
        if loaded.replaced {
            " (replacing the snapshot already held for that moment)"
        } else {
            ""
        }
    );
    if file.build.is_empty() {
        println!(
            "  no class loadout: the parser history had nothing for that moment. \
             Re-run the importer with --build to state it"
        );
    } else if file.build_away > 0 {
        println!(
            "  loadout {} — from the nearest {}, {}s away rather than one \
             running at the time",
            file.build, file.build_from, file.build_away
        );
    } else {
        println!("  loadout {} ({})", file.build, file.build_from);
    }
    Ok(())
}

/// Hide the spells nobody can obtain.
/// The shape `tools/import-aa.py` writes, which is `assets/aa.json`.
#[derive(serde::Deserialize)]
struct AaBook {
    #[serde(default)]
    abilities: Vec<eqldb_core::bundle::AaAbility>,
}

/// Load the AA catalogue on its own.
///
/// The catalogue is what the wiki and the client say the game holds, not what
/// anybody saw, so it has no business being coupled to a log re-parse. It was
/// anyway: `assets/aa.json` reaches the site only inside a bundle, and the
/// only thing that builds one is `tools/refresh.sh`, which rebuilds history
/// from three logs while eqlparserd holds more. So a corrected catalogue had
/// nowhere to go, and Symphonic Aura sat right in the asset and wrong on the
/// site.
///
/// The contributor is required rather than defaulted because an AA row is
/// keyed on it: named wrongly, this writes a second catalogue beside the real
/// one rather than correcting it, and the site would keep showing the old.
fn ingest_aa(path: &std::path::Path, who: &str, db: &Source) -> Result<()> {
    if who.is_empty() {
        anyhow::bail!(
            "--aa needs --contributor: an AA row is keyed on it, and the \
             wrong name writes a second catalogue rather than correcting \
             the one the site reads."
        );
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let book: AaBook = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as an AA catalogue", path.display()))?;
    if book.abilities.is_empty() {
        anyhow::bail!("{} lists no abilities", path.display());
    }
    let read = book.abilities.len();
    let mut store = db.open_writer()?;
    let held = store.ingest_aa(who, &book.abilities)?;
    println!("read {read} abilit(ies); {who} now holds {held}");
    Ok(())
}

fn ingest_patches(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::PatchFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a patch history", path.display()))?;
    let mut store = db.open_writer()?;
    let (patches, changes) = store.ingest_patches(&file)?;
    println!("recorded {patches} patch(es), {changes} spell change(s)");
    Ok(())
}

fn read_unobtainable(path: &std::path::Path) -> Result<eqldb_core::store::UnobtainableFile> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as an unobtainable spell list", path.display()))
}

fn mark_unobtainable(path: &std::path::Path, db: &Source) -> Result<()> {
    let file = read_unobtainable(path)?;
    let mut store = db.open_writer()?;
    let (marked, absent) = store.mark_unobtainable(&file)?;
    say_unobtainable(&file, marked, absent);
    Ok(())
}

fn say_unobtainable(file: &eqldb_core::store::UnobtainableFile, marked: usize, absent: usize) {
    println!(
        "hid {} spell(s) nobody can obtain, of {} listed",
        fmt::count(marked as u64),
        fmt::count(file.spells.len() as u64)
    );
    if absent > 0 {
        println!(
            "  {absent} listed id(s) are not in this database — a list kept \
             against a different client, or spells not loaded yet"
        );
    }
    println!("  their pages still answer; they are out of the lists and the search");
}

fn read_wiki_spells(path: &std::path::Path) -> Result<eqldb_core::store::WikiSpellFile> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a wiki spell list", path.display()))
}

fn tag_wiki_spells(path: &std::path::Path, db: &Source) -> Result<()> {
    let file = read_wiki_spells(path)?;
    let mut store = db.open_writer()?;
    let t = store.tag_wiki_spells(&file)?;
    say_wiki_tags(&file, &t);
    Ok(())
}

fn say_wiki_tags(file: &eqldb_core::store::WikiSpellFile, t: &eqldb_core::store::WikiTagged) {
    println!(
        "matched {} of {} wiki names to a castable spell",
        fmt::count(t.matched as u64),
        fmt::count(t.names as u64)
    );
    if t.loosely > 0 {
        println!("  {} needed a punctuation-insensitive match", t.loosely);
    }
    if t.ambiguous > 0 {
        println!(
            "  {} were refused: the loose name covers more than one spell, and \
             a wrong link is worse than none",
            t.ambiguous
        );
    }
    println!(
        "retagged {} spell(s) as base-game content",
        fmt::count(t.retagged as u64)
    );
    if t.overwritten > 0 {
        println!(
            "  {} of those had an expansion from the client's own file, which \
             this replaced. Source: {}",
            fmt::count(t.overwritten as u64),
            if file.source.is_empty() {
                "not stated"
            } else {
                &file.source
            }
        );
    }
    let unmatched = t.names - t.matched;
    if unmatched > 0 {
        println!(
            "  {} wiki page(s) matched no castable spell — pets, NPCs and the \
             occasional scratch page are in the category too",
            fmt::count(unmatched as u64)
        );
    }
}

fn load_item_catalogue(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::ItemCatalogueFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as an item catalogue", path.display()))?;
    anyhow::ensure!(
        !file.items.is_empty(),
        "{} holds no items; refusing to replace the catalogue with nothing",
        path.display()
    );

    let mut store = db.open_writer()?;
    let n = store.load_item_catalogue(&file)?;
    let (shown, total) = store.catalogue_census()?;
    println!("loaded {} catalogue items", fmt::count(n as u64));
    println!("  source: {}", file.source);
    println!(
        "  {} of {} are visible — the rest wait for eqldb to meet the item \
         in a dump, a tooltip or a log",
        fmt::count(shown.max(0) as u64),
        fmt::count(total.max(0) as u64)
    );
    Ok(())
}

/// Load the client's faction tables.
fn load_factions(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::FactionFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a faction catalogue", path.display()))?;
    anyhow::ensure!(
        !file.factions.is_empty(),
        "{} holds no factions; refusing to replace the ones already loaded with nothing",
        path.display()
    );

    let mut store = db.open_writer()?;
    let n = store.load_factions(&file)?;
    let named = file.factions.iter().filter(|f| !f.name.is_empty()).count();
    let edges: usize = file.factions.iter().map(|f| f.starting.len()).sum();
    println!("loaded {} factions", fmt::count(n as u64));
    println!(
        "  {} named, {} starting-standing modifier(s) by race, class and deity",
        fmt::count(named as u64),
        fmt::count(edges as u64)
    );
    Ok(())
}

/// Load the client's achievement tables.
fn load_achievements(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::AchievementFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as an achievement catalogue", path.display()))?;
    anyhow::ensure!(
        !file.achievements.is_empty(),
        "{} holds no achievements; refusing to replace the ones already loaded with nothing",
        path.display()
    );

    let mut store = db.open_writer()?;
    let n = store.load_achievements(&file)?;
    let steps: usize = file.achievements.iter().map(|a| a.components.len()).sum();
    let points: i64 = file.achievements.iter().map(|a| a.points).sum();
    println!("loaded {} achievements", fmt::count(n as u64));
    println!(
        "  {} component(s), {} points in all",
        fmt::count(steps as u64),
        fmt::count(points.max(0) as u64)
    );
    Ok(())
}

/// Load the client's spell database.
fn load_spells(
    path: &std::path::Path,
    wiki: Option<&std::path::Path>,
    unobtainable: Option<&std::path::Path>,
    db: &Source,
) -> Result<()> {
    // Every file read and parsed before the database is opened, so a bad
    // tag file stops the release before the spell table is touched.
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::SpellFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a spell file", path.display()))?;
    anyhow::ensure!(
        !file.spells.is_empty(),
        "{} holds no spells; refusing to replace the ones already loaded with nothing",
        path.display()
    );
    let wiki = wiki.map(read_wiki_spells).transpose()?;
    let unobtainable = unobtainable.map(read_unobtainable).transpose()?;

    let mut store = db.open_writer()?;
    let eqldb_core::store::SpellRelease {
        loaded: n,
        tagged,
        marked,
    } = store.load_spell_release(&file, wiki.as_ref(), unobtainable.as_ref())?;
    let castable = file.spells.iter().filter(|s| !s.classes.is_empty()).count();
    let described = file
        .spells
        .iter()
        .filter(|s| !s.description.is_empty())
        .count();
    println!("loaded {} spells", fmt::count(n as u64));
    println!(
        "  {} castable by a player class, {} with the game's own description",
        fmt::count(castable as u64),
        fmt::count(described as u64)
    );
    if let (Some(f), Some(t)) = (&wiki, &tagged) {
        say_wiki_tags(f, t);
    }
    if let (Some(f), Some((m, a))) = (&unobtainable, marked) {
        say_unobtainable(f, m, a);
    }
    // Loading the spell file alone replaces the table, which takes the wiki's
    // expansion tags with it. That is silent — the pages still render, they
    // just quietly go back to reporting the client's own expansion — so it is
    // said here rather than left to be noticed.
    if tagged.is_none() || marked.is_none() {
        println!(
            "  the wiki's expansion tags and the unobtainable marks went with the \
             old table; pass --wiki-spells and --unobtainable with --spells to \
             keep them in the same transaction"
        );
    }
    Ok(())
}

/// Read logs off this machine's disk straight into the database.
///
/// The first phase of taking the ingestion off eqlparserd: no daemon, no
/// history database, no HTTP. What is new since the last read is worked out
/// by `eqldb_core::uploads`, which identifies a log by its opening 64 KiB and
/// checks a claimed append against a stored digest rather than believing it.
fn read_logs_into(paths: &[PathBuf], who: &str, db: &Source) -> Result<()> {
    anyhow::ensure!(
        !who.trim().is_empty(),
        "--read-log needs --contributor: these rows are somebody's observations \
         and the database keys them on who is asserting them"
    );
    let mut store = db.open_writer()?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    for path in paths {
        let r = store
            .read_log(path, who.trim(), now)
            .with_context(|| format!("reading {}", path.display()))?;
        if r.read == 0 {
            println!("{}: nothing new", r.name);
            continue;
        }
        println!(
            "{}: {} new byte(s), {} grant(s), level {}",
            r.name,
            fmt::count(r.read as u64),
            r.grants,
            r.level
        );
        // Said only when it happens, and it is not a problem: the span ended
        // between a grant and the level line that explains it, so the tail is
        // left for the next run rather than filed as "level unknown" for ever.
        if r.settled < r.read {
            println!(
                "  held back the last {} byte(s) — a level-up was still being \
                 announced. They will be read again next time.",
                fmt::count((r.read - r.settled) as u64)
            );
        }
    }
    Ok(())
}

/// Store every raid kill an export covers.
///
/// It names any boss the site does not know. A kill of `Innoruuk` where
/// `assets/raids.json` says `Innoruuk, the Prince of Hate` is stored -- the
/// kill happened -- but it joins to no raid, so the leaderboard shows it
/// adrift at the end of the grid. Silence there would be the worst outcome:
/// the row is present, the page renders, and the boss is simply in the wrong
/// place forever.
fn ingest_raid_kills(path: &std::path::Path, db: &Source) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let file: eqldb_core::store::RaidKillFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing {} as a raid-kill export", path.display()))?;
    let covers = file
        .covers
        .iter()
        .map(|c| format!("{} on {}", c.character, c.server))
        .collect::<Vec<_>>();
    let mut store = db.open_writer()?;
    let saved = store.put_raid_kills(&file)?;
    println!(
        "{} raid kill(s) stored{}",
        saved.stored,
        if covers.is_empty() {
            // Worth saying rather than leaving blank. An export that declares
            // no scope adds without replacing, which is right for a hand-made
            // file and wrong for a full export -- and the two look identical
            // from here.
            ", replacing nothing (the file declares no scope)".to_string()
        } else {
            format!(
                ", replacing {} row(s) for {}",
                saved.replaced,
                covers.join(", ")
            )
        }
    );
    if !saved.unknown_bosses.is_empty() {
        println!(
            "  {} boss name(s) match no raid on file: {}",
            saved.unknown_bosses.len(),
            saved.unknown_bosses.join(", ")
        );
        println!("  they are stored, but the grid cannot place them. Check assets/raids.json.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::dry_run_refusal;

    /// EQLDB-282: a command that cannot roll back refuses --dry-run, and
    /// names itself; with none asked for, a dry run goes ahead.
    #[test]
    fn a_dry_run_is_refused_for_a_command_that_writes() {
        let refused = dry_run_refusal(&[("--issue-token", true), ("--spells", false)])
            .expect("--issue-token writes, so --dry-run must be refused");
        assert!(refused.contains("--issue-token"), "{refused}");
        assert!(!refused.contains("--spells"), "{refused}");
        assert_eq!(dry_run_refusal(&[("--issue-token", false)]), None);
    }
}
