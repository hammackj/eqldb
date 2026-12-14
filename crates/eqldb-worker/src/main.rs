//! Ingest the bundles that arrived over `POST /api/bundle`.
//!
//! The endpoint files a bundle and stops: it runs as `eqldb_web`, which cannot
//! write `game`. This is the step that changes the live data, run by a person
//! through `deploy/worker.sh --bundles`, with the importer's credential and
//! behind the review gate in `site`.
//!
//! # It used to parse logs
//!
//! Until 12 Nov 2026 its main job was the other half of `POST /api/logs`:
//! parse every admitted upload with `eqldb-logscan --emit`, re-export that
//! contributor's whole bundle, and ingest it. The endpoint was removed rather
//! than fixed (EQLDB-259 to 265 -- a race on the temporary file, a gzip
//! reader that kept only the first member, an identity that moved as a short
//! log grew, a retry that un-admitted a log, and two logs of one name
//! overwriting each other here). How a contributor's log reaches the site
//! again is undecided; until it is, this reads only bundles.

use anyhow::{Context, Result};
use eqldb_core::store::Source;
use eqldb_core::uploads::UploadState;
use std::path::{Path, PathBuf};
use std::process::Command;

fn usage() -> ! {
    eprintln!(
        "\
usage: eqldb-worker --bundles [options]

  The site database is the postgresql:// URL in $EQLDB_DATABASE, with
  $EQLDB_PG_SCHEMA naming the schema. There is no --db: the URL carries a
  password and /proc/<pid>/cmdline is world-readable.
  --uploads PATH     where eqldb-web filed the bundles [or $EQLDB_UPLOADS]
  --ingest PATH      eqldb-ingest [default beside this binary]
  --contributor WHO  only this one
  --bundles          ingest the bundles that arrived over POST /api/bundle.
                     Required: it is the only mode since log uploads were
                     removed, and saying so keeps an old habit of running
                     this bare from doing something new
  --allow-shrink     let a complete bundle remove more than a tenth of what
                     its contributor holds in a table. Refused without it.
                     Rehearse with --dry-run first -- that prints what each
                     one would remove, by key
  --dry-run          say what each bundle would do, change nothing

Safe to run repeatedly: a bundle is ingested once and marked, and an ingest
replaces rather than adds."
    );
    std::process::exit(2)
}

struct Args {
    db: Source,
    /// The site schema's own credential, for `site.ingest_log` only.
    ///
    /// Separate from `db` because it is a different role: the importer is
    /// revoked from `site`, and this one can write there. Absent on a hand-run
    /// worker, which then says so rather than logging nothing quietly.
    site_db: Option<String>,
    uploads: PathBuf,
    ingest: PathBuf,
    only: Option<String>,
    /// Ingest bundles that arrived over `POST /api/bundle`. The only mode,
    /// and required anyway -- see the refusal in `run`.
    bundles: bool,
    /// Pass `--allow-shrink` to each `eqldb-ingest` this run starts.
    ///
    /// Per run and not per bundle, and deliberately absent unless typed: the
    /// bundles this folds in arrived over `POST /api/bundle` from somebody
    /// else's machine, which is exactly the case the guard exists for. An
    /// operator who has looked at the rehearsal and decided the removal is
    /// right says so here; nothing in a bundle can say it for them.
    allow_shrink: bool,
    dry: bool,
}

fn beside(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn parse_args() -> Result<Args> {
    let schema = std::env::var("EQLDB_PG_SCHEMA").unwrap_or_default();
    let mut db = std::env::var("EQLDB_DATABASE").unwrap_or_default();
    // Tracked separately from the value, because the refusal below is about
    // where it was written and not about what it says. The same URL is
    // correct in the environment and a leak on the command line.
    let mut db_on_argv = false;
    let mut a = Args {
        db: Source {
            url: String::new(),
            schema: String::new(),
        },
        site_db: std::env::var("EQLDB_WEB_DB").ok().filter(|s| !s.is_empty()),
        uploads: std::env::var("EQLDB_UPLOADS")
            .map(PathBuf::from)
            .unwrap_or_default(),
        ingest: beside("eqldb-ingest"),
        only: None,
        bundles: false,
        allow_shrink: false,
        dry: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--db" => {
                db = value();
                db_on_argv = true;
            }
            "--uploads" => a.uploads = PathBuf::from(value()),
            "--ingest" => a.ingest = PathBuf::from(value()),
            "--contributor" => a.only = Some(value()),
            // Not `--ingest`, which is already the path to the ingest binary.
            "--bundles" => a.bundles = true,
            "--allow-shrink" => a.allow_shrink = true,
            "--dry-run" => a.dry = true,
            "-h" | "--help" => usage(),
            _ => usage(),
        }
    }
    // The same refusal `eqldb-ingest` and `eqldb-web` make, for the same
    // reason and in the same words. This process shells out to the ingest, so
    // a URL reaching it on *this* command line would end up in two
    // world-readable `cmdline`s rather than one.
    anyhow::ensure!(
        !(db_on_argv && db.starts_with("postgres")),
        "refusing a postgresql:// URL on the command line: it carries a \
         password, and /proc/<pid>/cmdline is world-readable.\n\n  \
         Put it in the environment instead:\n\n    \
         export EQLDB_DATABASE='postgresql://USER:PASSWORD@HOST/DB'"
    );
    anyhow::ensure!(
        !db_on_argv,
        "--db {db}: there is no SQLite site database since EQLDB-179. The \
         database is the postgresql:// URL in $EQLDB_DATABASE."
    );
    a.db = Source::parse(&db, &schema)?;

    anyhow::ensure!(
        !a.uploads.as_os_str().is_empty(),
        "no upload directory: pass --uploads or set EQLDB_UPLOADS"
    );
    Ok(a)
}

fn main() {
    if let Err(e) = run() {
        eprintln!("eqldb-worker: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args = parse_args()?;
    // The upload records, which are not in the site database.
    //
    // They live in `state.sqlite` beside the logs, and deliberately: a data
    // deploy replaces the site database wholesale, so anything kept there
    // about who uploaded what would be destroyed by a routine update. This
    // opened the site database and asked it for uploads, which answered
    // "nothing to parse" for every contributor -- correctly, since that
    // database has never held an upload row.
    //
    // The site database is still where the facts go; the ingest this shells
    // out to is what writes it.
    let store = UploadState::open(&args.uploads)?;

    if !args.bundles {
        // It also parsed uploaded logs, until 12 Nov 2026. `POST /api/logs`
        // was removed rather than fixed (EQLDB-259 to 265), and with it the
        // only thing this mode ever read. Said rather than defaulted, so a
        // habit of running it bare does not quietly ingest bundles instead.
        anyhow::bail!(
            "log uploads were removed on 12 Nov 2026, so there are no logs to \
             parse. --bundles ingests what arrived over POST /api/bundle"
        );
    }
    ingest_stored_bundles(&args, &store)
}

fn ingest_stored_bundles(args: &Args, store: &UploadState) -> Result<()> {
    let mut waiting: Vec<(String, eqldb_core::store::UploadedBundle)> = Vec::new();
    for who in store.contributors_with_bundles()? {
        if args.only.as_deref().is_some_and(|only| only != who) {
            continue;
        }
        for b in store.uploaded_bundles(&who)? {
            if b.ingested_at == 0 {
                waiting.push((who.clone(), b));
            }
        }
    }
    if waiting.is_empty() {
        println!("no bundle is waiting to be ingested.");
        return Ok(());
    }
    // Oldest generated first, so each contributor's snapshots land in the
    // order they were made. The queue's own order is `received`, which a
    // retried upload moves forward: a stale snapshot then went in last and
    // replaced the newer one (EQLDB-274). The ingest now refuses that
    // outright; this order means a run holding both applies the older and
    // then the newer instead of refusing one. Ties go by id, so the order
    // never depends on the queue.
    waiting.sort_by(|(wa, a), (wb, b)| {
        (wa, a.generated_at, &a.bundle_id).cmp(&(wb, b.generated_at, &b.bundle_id))
    });
    println!("{} bundle(s) waiting:", waiting.len());
    for (who, b) in &waiting {
        println!(
            "  {who:<14} {} {:>8} KB  {}",
            b.bundle_id,
            b.bytes / 1024,
            b.generator
        );
    }

    // What an editor decided, from `site`. Refused rather than skipped when
    // it cannot be reached: every bundle goes through review, including the
    // operator's own, and a gate that quietly stops applying when a
    // credential is missing is not a gate. `deploy/worker.sh` passes it.
    let decided = decisions(args)?;
    let verdict = |who: &str, id: &str| -> Option<&eqldb_core::site::decisions::Decision> {
        decided
            .iter()
            .find(|d| d.contributor == who && d.bundle_id == id)
    };
    let (mut held, mut turned_away) = (0usize, 0usize);
    waiting.retain(|(who, b)| match verdict(who, &b.bundle_id) {
        Some(d) if d.accepted() => true,
        Some(d) => {
            println!("{who}: {} was rejected -- {}", b.bundle_id, d.why);
            turned_away += 1;
            false
        }
        None => {
            println!("{who}: {} has not been decided; leaving it", b.bundle_id);
            held += 1;
            false
        }
    });
    if held > 0 || turned_away > 0 {
        println!(
            "  {held} waiting for a decision, {turned_away} rejected. Decide them at /bundles."
        );
    }
    if waiting.is_empty() {
        println!("nothing accepted is waiting to be ingested.");
        return Ok(());
    }
    if args.dry {
        // Not a return. The list above says what is waiting; the question an
        // operator actually has is what folding it in would *change*, and an
        // ingest's most interesting effect is what it deletes. So a dry run
        // runs each one for real and rolls it back -- see
        // `Store::ingest_dry` -- and prints the replaced and kept counts.
        println!("--dry-run: each bundle is ingested and rolled back.\n");
    }

    // Held open for the run: each bundle's verdict is claimed on it right
    // before that bundle is ingested (EQLDB-299). `decisions` above said
    // what was accepted when the run began; this says what still is.
    let site = open_site(args)?;
    let mut done = 0usize;
    let mut failed = 0usize;
    // Ingested and not marked: the data is in, the queue still says waiting.
    let mut unmarked: Vec<String> = Vec::new();
    for (who, b) in &waiting {
        let path = args
            .uploads
            .join(who)
            .join("bundles")
            .join(format!("{}.json", b.bundle_id));
        // The record and the file can disagree -- somebody may have cleared
        // the directory. Said plainly rather than treated as an ingest
        // failure, because they need different fixes.
        if !path.exists() {
            eprintln!(
                "{who}: {} is recorded but not on disk at {}",
                b.bundle_id,
                path.display()
            );
            failed += 1;
            continue;
        }
        let claim = match site.claim_bundle(who, &b.bundle_id) {
            Ok(Some(c)) => c,
            Ok(None) => {
                println!(
                    "{who}: {} is no longer accepted -- decided again since this run \
                     began; leaving it",
                    b.bundle_id
                );
                continue;
            }
            Err(e) => {
                eprintln!("{who}: could not claim {}: {e:#}", b.bundle_id);
                failed += 1;
                continue;
            }
        };
        println!(
            "{who}: ingesting {} into {}",
            b.bundle_id,
            args.db.describe()
        );
        let mut cmd = Command::new(&args.ingest);
        cmd.arg(&path);
        if args.dry {
            cmd.arg("--dry-run");
        }
        if args.allow_shrink {
            cmd.arg("--allow-shrink");
        }
        // Through the environment, never argv. Same rule as the log path.
        let Source { url, schema } = &args.db;
        cmd.env("EQLDB_DATABASE", url)
            .env("EQLDB_PG_SCHEMA", schema);
        let status = cmd.status();
        // Released as soon as the ingest ends, so an editor's decision
        // waits for the ingest and not for the bookkeeping below.
        drop(claim);
        match status {
            Ok(ok) if ok.success() => {}
            Ok(_) => {
                eprintln!(
                    "{who}: the ingest of {} failed; it stays waiting",
                    b.bundle_id
                );
                failed += 1;
                continue;
            }
            Err(e) => {
                eprintln!("{who}: could not run {}: {e}", args.ingest.display());
                failed += 1;
                continue;
            }
        }
        // A rehearsal records nothing and marks nothing: the bundle is still
        // waiting, because nothing was folded in.
        if args.dry {
            done += 1;
            continue;
        }
        record_ingest(args, &path, who, "api");
        // Last, and only after the ingest actually succeeded.
        if let Err(e) = store.mark_bundle_ingested(
            who,
            &b.bundle_id,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        ) {
            eprintln!("{who}: {} was ingested and NOT marked: {e:#}", b.bundle_id);
            eprintln!("      the next run would ingest it again, which is a replace and harmless, but fix this");
            unmarked.push(format!("{who}/{}", b.bundle_id));
            continue;
        }
        done += 1;
    }
    if args.dry {
        println!("\n--dry-run: {done} bundle(s) rehearsed, {failed} failed. Nothing was written.");
    } else {
        println!("{done} bundle(s) folded in, {failed} left waiting");
    }
    // A failure is the run's failure. The exit code is what a person reads
    // when they run this from a script.
    anyhow::ensure!(failed == 0, "{failed} bundle(s) could not be ingested");
    // And so is an ingest the queue does not know about (EQLDB-315). It was
    // counted as done and the run exited 0, while the bundle stayed waiting
    // and every later run ingested it again.
    anyhow::ensure!(
        unmarked.is_empty(),
        "{} bundle(s) were ingested and not marked, so they still show as waiting: {}",
        unmarked.len(),
        unmarked.join(", ")
    );
    Ok(())
}

/// Record what was just ingested, where a rebuild cannot reach it.
///
/// `game.bundles` already gets a row from the ingest itself, but `game` is
/// what `deploy/rebuild.sh` replaces with a copy of the workstation's SQLite
/// -- so the row describing a server-side ingest is precisely the one that
/// copy does not have. Measured on eqldb-dev: `bundles 286 live, 285
/// incoming`, and the rebuild deleted it. `site` survives, because a rebuild
/// lays it back over `game` afterwards rather than the other way round.
///
/// Through the *site's* credential, not the importer's. `eqldb_ingest` is
/// revoked from `site` on purpose, so that an import cannot destroy what a
/// person wrote, and that is worth more than the convenience of letting it
/// append here. `deploy/worker.sh` passes `EQLDB_WEB_DB` for this one step,
/// the same arrangement a publish has always used to lay the overlay back.
///
/// # Why this cannot fail the run
///
/// The facts are already in the database by the time this is called. Refusing
/// the whole run because a log line could not be written would turn a
/// bookkeeping problem into a data problem, and re-running would re-parse a
/// 104 MB log to fix a missing row. So it reports and carries on -- loudly,
/// because a log that goes quiet is worse than one that is absent.
/// Every bundle decision an editor has recorded.
///
/// # Why this refuses rather than defaulting
///
/// `record_ingest` below is careful to carry on without `$EQLDB_WEB_DB`: it
/// writes a log after the fact and a log that can fail a run is one people
/// learn to route around. This is the opposite kind of record. It is read
/// *before* the write, its absence is meaningful, and carrying on without it
/// would mean the review gate silently stops applying the moment a credential
/// is missing --- which is the shape every default on this board has failed
/// in. `deploy/worker.sh` passes the credential; a hand-run worker is told to.
fn decisions(args: &Args) -> Result<Vec<eqldb_core::site::decisions::Decision>> {
    let Some(url) = &args.site_db else {
        anyhow::bail!(
            "--bundles needs $EQLDB_WEB_DB: every bundle goes through review, and the \
             decisions live in the `site` schema which the importer's own credential \
             cannot reach.\n  deploy/worker.sh passes it. A hand-run worker must set it."
        );
    };
    let site = eqldb_core::site::Site::open_pg(url)
        .context("opening the site schema to read what was decided")?;
    site.bundle_decisions()
}

fn open_site(args: &Args) -> Result<eqldb_core::site::Site> {
    let url = args
        .site_db
        .as_ref()
        .context("--bundles needs $EQLDB_WEB_DB to claim each bundle")?;
    eqldb_core::site::Site::open_pg(url).context("opening the site schema to claim bundles")
}

fn record_ingest(args: &Args, bundle: &Path, who: &str, arrived_by: &str) {
    let Some(url) = &args.site_db else {
        println!("{who}: no $EQLDB_WEB_DB, so this ingest is not in site.ingest_log");
        println!("      (deploy/worker.sh passes it; a hand-run worker need not)");
        return;
    };
    if let Err(e) = write_ingest_row(url, bundle, who, arrived_by) {
        // Not `?`. See above.
        eprintln!("{who}: the ingest succeeded and was NOT recorded: {e:#}");
    }
}

fn write_ingest_row(url: &str, bundle: &Path, who: &str, arrived_by: &str) -> Result<()> {
    let (doc, id) = eqldb_core::bundle::read_identified(bundle)
        .context("reading the bundle back to describe it")?;
    let site = eqldb_core::site::Site::open_pg(url)
        .context("opening the site schema to record the ingest")?;
    site.record_ingest(&eqldb_core::site::ingest::Ingested {
        // The same rule the ingest names it by, from the same function.
        bundle_id: id,
        contributor: doc.contributor.clone(),
        // Nothing sets this yet; a whole-contributor bundle has no scope.
        scope: String::new(),
        generator: doc.generator.clone(),
        generated_at: doc.generated_at,
        ingested_at: time::OffsetDateTime::now_utc().unix_timestamp(),
        // "worker" when this machine parsed the logs and built the bundle,
        // "api" when the contributor built it and posted it. The difference
        // is who did the parsing, which is the first thing to ask when a
        // number looks wrong.
        arrived_by: arrived_by.into(),
        summary: doc.summary(),
    })?;
    println!("{who}: recorded in site.ingest_log");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ingest the queue was not told about fails the run (EQLDB-315).
    /// Read from the source, as the test below is, because the loop shells
    /// out to eqldb-ingest against a real database.
    #[test]
    fn an_unmarked_ingest_is_not_counted_as_done() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs"),
        )
        .expect("this file");
        let src = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        let (_, after) = src
            .split_once("was ingested and NOT marked")
            .expect("the mark failure branch has moved");
        let branch = &after[..after.find("done += 1").expect("no success count after it")];
        assert!(
            branch.contains("unmarked.push(") && branch.contains("continue;"),
            "a bundle ingested and not marked is still counted as done"
        );
        assert!(
            src.contains("unmarked.is_empty()"),
            "the run exits 0 with unmarked bundles"
        );
    }

    /// The URL never reaches a command line -- not this one, and not the
    /// ingest's.
    ///
    /// This process is a middleman: it is handed the site database and shells
    /// out to `eqldb-ingest` with it. So there are two `cmdline`s to keep it
    /// out of, and `/proc/<pid>/cmdline` is 0444 to every account on the box
    /// while `/proc/<pid>/environ` is 0400 to the owner.
    ///
    /// Read out of the source because the alternative is running the thing
    /// against a real PostgreSQL to find out, and this has to hold on a
    /// machine that has none.
    #[test]
    fn the_database_url_travels_in_the_environment_and_not_in_argv() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs"),
        )
        .expect("this file");

        let (_, after) = src
            // The message, not `println!(` before it: rustfmt moves a long
            // format string onto its own line.
            .split_once("\"{who}: ingesting")
            .expect("the ingest step has been renamed; this test cannot find it");
        let step = &after[..after.find("the ingest failed").unwrap_or(after.len())];

        assert!(
            step.contains(r#".env("EQLDB_DATABASE", url)"#),
            "the ingest is not given the URL through its environment, so a \
             PostgreSQL site cannot be ingested into at all"
        );
        // And no `--db` anywhere in the step, which is where a URL would put
        // the password in argv.
        assert!(
            !step.contains("\"--db\""),
            "the PostgreSQL arm passes --db, which puts the password in argv \
             on both machines -- and eqldb-ingest refuses it there anyway"
        );
    }

    /// And this binary refuses one on its own command line, in the same words
    /// `eqldb-ingest` and `eqldb-web` use.
    ///
    /// A refusal is what makes the environment the only door. Without it the
    /// flag keeps working, the password is in argv, and nothing says so.
    #[test]
    fn a_url_on_this_command_line_is_refused() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs"),
        )
        .expect("this file");

        assert!(
            src.contains("db_on_argv && db.starts_with(\"postgres\")"),
            "eqldb-worker accepts a postgresql:// URL on --db. It is then a \
             path as far as SQLite is concerned, so it does not fail -- it \
             creates a file named after the URL and ingests into it."
        );
    }

    fn bare_args() -> Args {
        Args {
            db: Source {
                url: "postgresql://test@localhost/eqldb".into(),
                schema: "game".into(),
            },
            site_db: None,
            uploads: PathBuf::from("uploads"),
            ingest: PathBuf::from("eqldb-ingest"),
            only: None,
            bundles: true,
            allow_shrink: false,
            dry: false,
        }
    }

    /// No site credential means no ingest, rather than an ingest with no gate.
    ///
    /// This is the one that matters. Every other missing-credential path in
    /// this file degrades gracefully -- `record_ingest` prints that the run is
    /// not in the log and carries on, because a record written after the fact
    /// is not worth failing a run over. A decision is read *before* the write
    /// and its absence is the answer "no", so the same graceful degradation
    /// here would mean the review gate quietly stops applying on any server
    /// whose worker was started without `$EQLDB_WEB_DB`. Every data-loss
    /// incident on this board has that shape: a default that answered yes.
    #[test]
    fn without_the_site_credential_the_gate_refuses_rather_than_opens() {
        let err = decisions(&bare_args())
            .expect_err("the worker read a decision list without the credential that holds them");
        let said = format!("{err:#}");
        assert!(
            said.contains("EQLDB_WEB_DB"),
            "the refusal does not name what is missing: {said}"
        );
    }

    /// Undecided keeps a bundle out; only an acceptance lets it through.
    ///
    /// Derived from the source because the loop it guards runs `eqldb-ingest`
    /// as a child process against a real database, and what is being asserted
    /// is one `match` -- specifically that its `None` arm is `false`. An arm
    /// edited to `true` would make the queue page decorative, and nothing else
    /// in the suite would notice.
    #[test]
    fn an_undecided_bundle_is_left_where_it_is() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs"),
        )
        .expect("this file");
        let (_, rest) = src
            .split_once("waiting.retain(|(who, b)| match verdict(")
            .expect("the retain that applies the decisions");
        let arms = &rest[..rest.find("\n    });").expect("the end of the retain")];

        assert!(
            arms.contains("Some(d) if d.accepted() => true"),
            "an accepted bundle is no longer let through: {arms}"
        );
        // One `true` in the whole block: the accepted arm. A second would be
        // either the rejected or the undecided arm having been opened.
        assert_eq!(
            arms.matches("=> true").count(),
            1,
            "more than one arm of the decision match lets a bundle through: {arms}"
        );
        assert!(
            arms.contains("has not been decided"),
            "the undecided arm no longer says so, so a held bundle is invisible"
        );
    }
}
