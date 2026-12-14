//! Running an upload service: tokens, and taking an upload back out.
//!
//! This lives in the library rather than in `eqldb-ingest` because two
//! binaries need it and only one of them may be on the server.
//!
//! The operations here all write `state.sqlite`, which sits in the upload
//! directory — so they have to run wherever that directory is, which for a
//! public site is the server. `eqldb-ingest` cannot go there: it is the
//! parser, and the standing rule for this service is that nothing parses
//! remotely. Uploaded logs are stored and compressed on the box and read
//! here, on a machine that already holds the game data.
//!
//! So `eqldb-web` grew the token flags, and rather than let a second
//! implementation of "what is a valid span" or "how is a token printed"
//! appear next to the first, the implementation moved down here and both
//! binaries call it. That fault — one rule written twice, drifting quietly —
//! is the one this project produces more than any other.

use anyhow::Result;

/// List uploaded logs, and take one back out.
///
/// # What "back out" has to mean
///
/// An upload leaves marks in three places and removing it from one is worse
/// than removing it from none, because the site then holds facts nothing
/// accounts for:
///
///   1. the `uploaded_logs` row, which is what the quota and the append check
///      read;
///   2. the file, which is the log;
///   3. **the contributor's parser history**, which is cumulative. This is the
///      one that gets forgotten. The history is a statement about every log
///      that contributor has ever sent, so deleting the file leaves its drops,
///      kills and bestiary rows sitting in the history, and the next export
///      carries them exactly as before. The log would be gone and its facts
///      would not.
///
/// Dropping the history is safe and is the mechanism, not a workaround:
/// `eqldb-worker` re-parses a contributor from the beginning when their
/// history is missing. So the next run rebuilds from the logs that remain,
/// re-exports that contributor's whole bundle, and the ingest replaces
/// everything they had asserted. The removed log's facts leave with it.
///
/// That only works because a bundle is one contributor's *complete*
/// statement. A pipeline that merged bundles instead of replacing them could
/// not do this at all.
///
/// # What it does when it cannot reach something
///
/// Says so, per thing, and carries on. A half-done removal is worth knowing
/// about precisely: "the row is gone, the file is not, and here is its path"
/// is actionable, and a single failure that rolls the whole thing back would
/// leave the operator where they started with no idea which part was the
/// problem.
pub fn uploads(
    list: bool,
    forget: Option<&str>,
    forget_bundle: Option<&str>,
    uploads_dir: Option<&std::path::Path>,
    work: Option<&std::path::Path>,
) -> Result<()> {
    let store = crate::uploads::UploadState::open(uploads_dir.ok_or_else(|| {
        anyhow::anyhow!("pass --uploads-dir, or set EQLDB_UPLOADS: the records live there")
    })?)?;

    if list {
        let mut who = store.contributors_with_uploads()?;
        for w in store.contributors_with_shots()? {
            if !who.contains(&w) {
                who.push(w);
            }
        }
        for w in store.contributors_with_bundles()? {
            if !who.contains(&w) {
                who.push(w);
            }
        }
        who.sort();
        if who.is_empty() {
            println!("no uploads");
        }
        for w in who {
            let logs = store.uploaded_logs(&w)?;
            let shots = store.uploaded_shots(&w)?;
            let bundles = store.uploaded_bundles(&w)?;
            let total: u64 = logs.iter().map(|l| l.bytes).sum::<u64>()
                + shots.iter().map(|x| x.bytes).sum::<u64>()
                + bundles.iter().map(|b| b.bytes).sum::<u64>();
            println!(
                "{w}  {} log(s), {} picture(s), {} bundle(s), {:.1} MB",
                logs.len(),
                shots.len(),
                bundles.len(),
                total as f64 / 1024.0 / 1024.0
            );
            // Who says they sent things, where anybody said. One key handed
            // to a channel means every upload arrives under one contributor,
            // so this is the only thing that distinguishes the people behind
            // it -- and it is what somebody typed, which is why it is printed
            // as a claim rather than as a fact.
            let mut names: Vec<&str> = logs
                .iter()
                .map(|l| l.sent_by.as_str())
                .chain(shots.iter().map(|x| x.sent_by.as_str()))
                .chain(bundles.iter().map(|b| b.sent_by.as_str()))
                .filter(|n| !n.is_empty())
                .collect();
            names.sort_unstable();
            names.dedup();
            if !names.is_empty() {
                println!("    sent by, they say: {}", names.join(", "));
            }
            for l in logs {
                println!(
                    "    log  {}  {:>9.1} MB  {}{}",
                    l.log_key,
                    l.bytes as f64 / 1024.0 / 1024.0,
                    l.name,
                    // Three states, not two. `(not parsed)` on its own read
                    // as a backlog the worker would get to, and for every
                    // log on the droplet that was wrong: they are waiting on
                    // a person, not on a machine. Saying so is the
                    // difference between a queue and a decision nobody made.
                    match (l.admitted_at, l.parsed_at) {
                        (0, _) => "  (not admitted)",
                        (_, 0) => "  (not parsed)",
                        _ => "",
                    },
                );
            }
            // Listed, not summarised, and unlike a log there is no
            // `(not admitted)` state: a bundle arrives already attributed,
            // because the endpoint refuses one whose contributor is not the
            // token's. The only question left is whether it has been folded
            // in, and until it has, the bundle has changed nothing.
            for b in &bundles {
                println!(
                    "    bundle  {}  {:>9.1} MB  {}{}",
                    b.bundle_id,
                    b.bytes as f64 / 1024.0 / 1024.0,
                    b.generator,
                    if b.ingested_at == 0 {
                        "  (not ingested)".to_string()
                    } else {
                        format!("  ingested {}", crate::fmt::date(b.ingested_at))
                    },
                );
            }
            // Summarised rather than listed. A photographing pass is fifty
            // pictures and a terminal full of hashes helps nobody; what an
            // operator wants is how many arrived and when.
            if !shots.is_empty() {
                let newest = shots.iter().map(|x| x.received).max().unwrap_or(0);
                let mut kinds: Vec<&str> = shots.iter().map(|x| x.format.as_str()).collect();
                kinds.sort_unstable();
                kinds.dedup();
                println!(
                    "    pictures  {} ({}), newest {}",
                    shots.len(),
                    kinds.join("/"),
                    crate::fmt::date(newest)
                );
            }
        }
    }

    // A bundle, before the log path below: they take the same WHO:KEY shape
    // and do different things, so they are two flags and two branches rather
    // than one that guesses from the length of a key.
    if let Some(spec) = forget_bundle {
        let Some((who, id)) = spec.split_once(':') else {
            anyhow::bail!("--forget-bundle takes WHO:ID, as `--uploads` prints them");
        };
        if !crate::uploads::name_is_a_safe_directory(who) {
            anyhow::bail!("{who:?} is not a name that can be a directory");
        }
        let Some(held) = store.forget_bundle(who, id)? else {
            anyhow::bail!("{who} holds no bundle {id}");
        };
        println!(
            "forgot bundle {id} ({}) for {who}",
            crate::fmt::bytes(held.bytes)
        );
        match uploads_dir {
            Some(dir) => {
                let p = dir.join(who).join("bundles").join(format!("{id}.json"));
                if p.exists() {
                    std::fs::remove_file(&p)?;
                    println!("  removed {}", p.display());
                } else {
                    println!("  no file found at {}", p.display());
                }
            }
            None => println!(
                "  the file is still there: pass --uploads-dir (or set EQLDB_UPLOADS) to remove it"
            ),
        }
        // The half that a removal cannot undo, said plainly. Unlike a log --
        // whose facts leave when the parser history is dropped and the
        // contributor is re-exported -- an ingested bundle's rows are already
        // in `game` under its contributor's name, and nothing here reaches
        // them. Only another bundle from the same contributor replaces them.
        if held.ingested_at != 0 {
            println!(
                "  NOTE: this bundle was ingested on {}, and its facts are still in the site.",
                crate::fmt::date(held.ingested_at)
            );
            println!(
                "        Removing the file does not remove them. Ingesting another \
                 complete bundle of theirs re-lays those rows;\n        \
                 `eqldb-ingest --withdraw {who}` takes them out."
            );
        }
        return Ok(());
    }

    let Some(spec) = forget else { return Ok(()) };
    let Some((who, log_key)) = spec.split_once(':') else {
        anyhow::bail!("--forget-log takes WHO:KEY, as `--uploads` prints them");
    };
    // Both paths below become directories, and one of them is removed
    // recursively. `--forget-log '../outside:k'` deleted a directory outside
    // the work tree before this was here.
    if !crate::uploads::name_is_a_safe_directory(who) {
        anyhow::bail!("{who:?} is not a name that can be a directory, and this removes two");
    }
    let Some(held) = store.forget_upload(who, log_key)? else {
        anyhow::bail!("{who} holds no log {log_key}");
    };
    println!(
        "forgot {} ({:.1} MB) for {who}",
        held.name,
        held.bytes as f64 / 1024.0 / 1024.0
    );

    // The file. Either extension: it is `.log.gz` when the upload arrived
    // plain and `.log` when it arrived compressed.
    match uploads_dir {
        Some(dir) => {
            let mut removed = false;
            for ext in ["log.gz", "log"] {
                let p = dir.join(who).join(format!("{log_key}.{ext}"));
                if p.exists() {
                    std::fs::remove_file(&p)?;
                    println!("  removed {}", p.display());
                    removed = true;
                }
            }
            if !removed {
                println!("  no file found under {}", dir.join(who).display());
            }
        }
        None => println!(
            "  the file is still there: pass --uploads-dir (or set EQLDB_UPLOADS) to remove it"
        ),
    }

    // The history. Without this the facts stay.
    match work {
        Some(w) => {
            let d = w.join(who);
            if d.exists() {
                std::fs::remove_dir_all(&d)?;
                println!("  dropped the parser history at {}", d.display());
                println!("  the next worker run re-parses {who} from their remaining logs");
            } else {
                println!("  no parser history at {} — nothing to drop", d.display());
            }
        }
        None => {
            // Named as a command rather than as "pass --work", because the
            // two callers do not have the same flags. `eqldb-web` runs on the
            // server, where there is no parser history to drop and no --work
            // to pass; an operator there who followed that advice would get
            // "unexpected argument" from the one binary that could not have
            // helped them anyway. The history is on whichever machine parses.
            println!("  THE FACTS ARE STILL IN THE SITE.");
            println!("  The parser history still holds this log's rows, so the next");
            println!("  export carries them. The history lives on whichever machine");
            println!("  parses, which need not be this one. Drop it there with:");
            println!();
            println!("    eqldb-ingest --forget-log WHO:KEY --work PATH");
            println!();
            println!("  Until then the removal is only of the file.");
        }
    }
    Ok(())
}

/// Take the upload records from another copy of the state database.
///
/// # The step that was missing
///
/// The server collects uploads. `eqldb-worker` reads them, and it reads them
/// *locally*: it hands each log to `eqldb-logscan`, which is the parser, and
/// the standing rule is that nothing parses on the server. So the files have
/// to come down, and coming down means two halves — the files themselves,
/// which `rsync` handles, and the records that say what they are, which live
/// in `state.sqlite` beside them.
///
/// Copying that file over the local one would be wrong twice over, which is
/// why this exists rather than a `cp`.
///
/// The first is the one this function is shaped by: the local copy is where
/// `parsed_at` is written, and the server has never heard of it. Overwriting
/// would reset every log to unparsed and the next run would re-read
/// everything already folded in.
///
/// The second is worse and was measured rather than reasoned about. A
/// `state.sqlite` copied on its own from a live server came back holding
/// **zero rows** -- every record was in the un-checkpointed WAL beside it. Not
/// a reset: an empty database that opens cleanly and reports that nobody has
/// ever uploaded anything. `deploy/fetch-uploads.sh` therefore fetches a
/// `VACUUM INTO` snapshot, which takes a read transaction and so is one
/// consistent instant, and hands that to this.
///
/// So rows are inserted and never updated. A log the local side already knows
/// about keeps whatever it knows, including whether it has been read; a log it
/// has never seen arrives with everything the server recorded about it.
///
/// The cost of being wrong in the other direction is small and worth naming:
/// if this ever *did* miss a row, the worker would not know the file existed
/// and would leave it alone. Nothing is lost, and the next fetch takes it.
pub fn take_records(into: &std::path::Path, from: &std::path::Path) -> Result<()> {
    let theirs = crate::uploads::UploadState::open(from)?;
    let mine = crate::uploads::UploadState::open(into)?;

    let (mut new_logs, mut known_logs, mut moved_logs) = (0usize, 0usize, 0usize);
    for who in theirs.contributors_with_uploads()? {
        for log in theirs.uploaded_logs(&who)? {
            if mine.uploaded_log(&who, &log.log_key)?.is_some() {
                known_logs += 1;
                continue;
            }
            // Held here under another name, which means somebody attributed
            // it. `--attribute` rewrites the record here and cannot rewrite
            // the one on the server, so the server goes on calling Brannoc's
            // log a `discord` upload forever. Taking that record again would
            // file a second copy of the same log under `discord` -- with no
            // file, because the file moved -- and the worker then refuses to
            // read anything that contributor ever sent, on the grounds that
            // the database and the directory disagree. Which they did.
            //
            // The key is the log. One log, one contributor, and the operator
            // already said which one.
            let elsewhere = mine.who_holds_log(&log.log_key)?;
            if !elsewhere.is_empty() {
                println!(
                    "  {} arrived as {who}'s and is held here as {}'s — left there",
                    log.name,
                    elsewhere.join("'s and ")
                );
                moved_logs += 1;
                continue;
            }
            // Taken as new work regardless of what the far side thinks. A
            // `parsed_at` from the server would be a claim about a parse that
            // happened somewhere else, and no parse has happened here.
            //
            // `admitted_at` is carried, and the asymmetry is the point.
            // Parsing is a machine-local fact and does not travel; admitting
            // is a person's decision about the data and does. It is the same
            // rule the editorial marks moved to in EQLDB-190 -- the decision
            // lives with the thing it is about, and every copy inherits it --
            // and it is what lets `--attribute` run on the server, where the
            // records are, instead of only here.
            let mut fresh = log.clone();
            fresh.parsed_at = 0;
            mine.record_upload(&who, &fresh)?;
            new_logs += 1;
        }
    }

    let (mut new_shots, mut known_shots) = (0usize, 0usize);
    for who in theirs.contributors_with_shots()? {
        for shot in theirs.uploaded_shots(&who)? {
            if mine.uploaded_shot(&who, &shot.shot_key)?.is_some() {
                known_shots += 1;
                continue;
            }
            mine.record_shot(&who, &shot)?;
            new_shots += 1;
        }
    }

    // Bundles, and `ingested_at` travels with them.
    //
    // The opposite of `parsed_at` above, for the same reason `admitted_at`
    // travels: a parse is a fact about one machine's work, while an ingest is
    // a change to the shared database. A bundle folded into the live site is
    // folded in from everywhere's point of view, and a copy here that called
    // it un-ingested would offer to do it again.
    //
    // These records are also what stops `deploy/fetch-uploads.sh` freeing a
    // bundle the server has not ingested yet. Without them the workstation
    // has the file, the server does not, and the record still says it is
    // waiting -- so `worker.sh --bundles` reports it missing and there is no
    // way to ingest it server-side, which is the whole point of the path.
    let (mut new_bundles, mut known_bundles) = (0usize, 0usize);
    for who in theirs.contributors_with_bundles()? {
        let held = mine.uploaded_bundles(&who)?;
        for b in theirs.uploaded_bundles(&who)? {
            if held.iter().any(|h| h.bundle_id == b.bundle_id) {
                known_bundles += 1;
                continue;
            }
            mine.record_bundle(&who, &b)?;
            // `record_bundle` deliberately leaves `ingested_at` alone on
            // conflict, so a fresh row needs it said explicitly.
            if b.ingested_at != 0 {
                mine.mark_bundle_ingested(&who, &b.bundle_id, b.ingested_at)?;
            }
            new_bundles += 1;
        }
    }

    println!(
        "took {new_logs} new log(s), {new_shots} new picture(s) and \
         {new_bundles} new bundle(s); {known_logs} log(s), {known_shots} \
         picture(s) and {known_bundles} bundle(s) were already known"
    );
    if moved_logs > 0 {
        println!(
            "{moved_logs} log(s) the server still files under the key they were \
             sent with are attributed differently here, and were left alone"
        );
    }
    if new_logs > 0 {
        println!("run eqldb-worker to read them");
    }
    Ok(())
}

/// Take one uploaded picture back out.
///
/// The row and the file, which for a picture is the whole of it: nothing
/// derives from a screenshot automatically. A stat read off one is
/// transcribed by a person, so removing the picture does not remove a reading
/// somebody already took from it -- and this says so, because the alternative
/// is an operator believing a retraction went further than it did.
pub fn forget_shot(uploads_dir: &std::path::Path, spec: &str) -> Result<()> {
    let store = crate::uploads::UploadState::open(uploads_dir)?;
    let Some((who, shot_key)) = spec.split_once(':') else {
        anyhow::bail!("--forget-shot takes WHO:KEY, as `--shots` prints them");
    };
    // This becomes a directory below. The same check the upload path applies,
    // here for the same reason it was needed there.
    if !crate::uploads::name_is_a_safe_directory(who) {
        anyhow::bail!("{who:?} is not a name that can be a directory");
    }
    let Some(held) = store.forget_shot(who, shot_key)? else {
        anyhow::bail!("{who} holds no picture {shot_key}");
    };
    println!("forgot {} ({} bytes) for {who}", held.name, held.bytes);

    let p = uploads_dir
        .join(who)
        .join("shots")
        .join(format!("{shot_key}.{}", held.format));
    if p.exists() {
        std::fs::remove_file(&p)?;
        println!("  removed {}", p.display());
    } else {
        println!("  no file at {} — the row is gone either way", p.display());
    }

    println!("  Any stat already transcribed from this picture stays on the");
    println!("  site: a reading is a person's work, not something derived from");
    println!("  the file. Its `evidence` still names {}.", held.name);
    Ok(())
}

/// Every picture a contributor has sent, with its key.
pub fn shots(uploads_dir: &std::path::Path, only: Option<&str>) -> Result<()> {
    let store = crate::uploads::UploadState::open(uploads_dir)?;
    let who = store.contributors_with_shots()?;
    if who.is_empty() {
        println!("no pictures");
    }
    for w in who {
        if only.is_some_and(|o| o != w) {
            continue;
        }
        let shots = store.uploaded_shots(&w)?;
        let total: u64 = shots.iter().map(|s| s.bytes).sum();
        println!(
            "{w}  {} picture(s), {:.1} MB",
            shots.len(),
            total as f64 / 1024.0 / 1024.0
        );
        for s in shots {
            println!(
                "    {}  {:>7.0} KB  {:<4} {}{}",
                s.shot_key,
                s.bytes as f64 / 1024.0,
                s.format,
                s.name,
                if s.sent_by.is_empty() {
                    String::new()
                } else {
                    format!("  (sent by, they say: {})", s.sent_by)
                },
            );
        }
    }
    Ok(())
}

/// What the upload directory holds against what the catalogue says it holds.
///
/// A file with no catalogue row is on the disk and in no count: the quota
/// does not see it and nothing will ever serve it (EQLDB-311). `place` now
/// takes a fresh file back out when its row fails, but a crash between the
/// rename and the row, or a file from before that fix, still leaves one.
///
/// This only reports. Removing an upload is the operator's call, made with
/// `--forget-shot`/`--forget-bundle` for a catalogued one and by hand for an
/// orphan, because a file this cannot account for may be one somebody put
/// there on purpose.
#[derive(Debug, Default, PartialEq)]
pub struct Orphans {
    /// Files where an upload belongs, with no row naming them.
    pub uncatalogued: Vec<(std::path::PathBuf, u64)>,
    /// `.incoming-*` files, and the `.incoming-*.unzip` directories a zip is
    /// unpacked into: a request's staging, in flight or left behind by one
    /// that died.
    pub staging: Vec<(std::path::PathBuf, u64)>,
    /// Anything else under a contributor's directory.
    pub unrecognised: Vec<(std::path::PathBuf, u64)>,
    /// Rows whose file is not there: `(contributor, kind, key)`.
    pub missing: Vec<(String, &'static str, String)>,
}

fn size_of(p: &std::path::Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| size_of(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn sorted_entries(dir: &std::path::Path) -> Result<Vec<std::fs::DirEntry>> {
    let mut v: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    v.sort_by_key(|e| e.file_name());
    Ok(v)
}

/// Walk the upload directory and sort every file into held, orphaned,
/// staging or unrecognised. Reads only.
pub fn find_orphans(uploads_dir: &std::path::Path) -> Result<Orphans> {
    let store = crate::uploads::UploadState::open(uploads_dir)?;
    let mut out = Orphans::default();
    let mut seen: std::collections::BTreeSet<String> = Default::default();

    for e in sorted_entries(uploads_dir)? {
        let name = e.file_name().to_string_lossy().into_owned();
        // The state database and its copies sit at the top, beside the
        // contributors; a contributor is a directory.
        if name.starts_with('.') || !e.file_type()?.is_dir() {
            continue;
        }
        let who = name;
        seen.insert(who.clone());
        let mine = e.path();
        let logs: std::collections::BTreeSet<String> = store
            .uploaded_logs(&who)?
            .into_iter()
            .map(|l| l.log_key)
            .collect();
        let bundles: std::collections::BTreeSet<String> = store
            .uploaded_bundles(&who)?
            .into_iter()
            .map(|b| b.bundle_id)
            .collect();
        let shots: std::collections::BTreeMap<String, String> = store
            .uploaded_shots(&who)?
            .into_iter()
            .map(|s| (s.shot_key, s.format))
            .collect();

        for f in sorted_entries(&mine)? {
            let fname = f.file_name().to_string_lossy().into_owned();
            let path = f.path();
            let is_dir = f.file_type()?.is_dir();
            if fname.starts_with(".incoming-") {
                out.staging.push((path.clone(), size_of(&path)));
                continue;
            }
            if is_dir && (fname == "shots" || fname == "bundles") {
                for g in sorted_entries(&path)? {
                    let gname = g.file_name().to_string_lossy().into_owned();
                    let gpath = g.path();
                    let held = if g.file_type()?.is_dir() {
                        None
                    } else if fname == "bundles" {
                        gname.strip_suffix(".json").map(|id| bundles.contains(id))
                    } else {
                        gname
                            .rsplit_once('.')
                            .map(|(key, ext)| shots.get(key).is_some_and(|f| f == ext))
                    };
                    let row = (gpath.clone(), size_of(&gpath));
                    match held {
                        Some(true) => {}
                        Some(false) => out.uncatalogued.push(row),
                        None => out.unrecognised.push(row),
                    }
                }
                continue;
            }
            let as_log = ["log.gz", "log"]
                .iter()
                .find_map(|ext| fname.strip_suffix(&format!(".{ext}")));
            let row = (path.clone(), size_of(&path));
            match as_log {
                Some(key) if !is_dir && logs.contains(key) => {}
                Some(_) if !is_dir => out.uncatalogued.push(row),
                _ => out.unrecognised.push(row),
            }
        }

        for key in &logs {
            if crate::uploads::store_path(&mine, key).is_none() {
                out.missing.push((who.clone(), "log", key.clone()));
            }
        }
        for (key, format) in &shots {
            if !mine.join("shots").join(format!("{key}.{format}")).exists() {
                out.missing.push((who.clone(), "picture", key.clone()));
            }
        }
        for id in &bundles {
            if !mine.join("bundles").join(format!("{id}.json")).exists() {
                out.missing.push((who.clone(), "bundle", id.clone()));
            }
        }
    }

    // A row for somebody with no directory at all is missing every file.
    let mut everyone = store.contributors_with_uploads()?;
    everyone.extend(store.contributors_with_shots()?);
    everyone.extend(store.contributors_with_bundles()?);
    everyone.sort();
    everyone.dedup();
    for who in everyone.into_iter().filter(|w| !seen.contains(w)) {
        for l in store.uploaded_logs(&who)? {
            out.missing.push((who.clone(), "log", l.log_key));
        }
        for s in store.uploaded_shots(&who)? {
            out.missing.push((who.clone(), "picture", s.shot_key));
        }
        for b in store.uploaded_bundles(&who)? {
            out.missing.push((who.clone(), "bundle", b.bundle_id));
        }
    }
    Ok(out)
}

/// Print [`find_orphans`]. Deletes nothing.
pub fn orphans(uploads_dir: &std::path::Path) -> Result<()> {
    let o = find_orphans(uploads_dir)?;
    let mb = |n: u64| n as f64 / 1024.0 / 1024.0;
    let section = |title: &str, rows: &[(std::path::PathBuf, u64)]| {
        if rows.is_empty() {
            return;
        }
        let total: u64 = rows.iter().map(|r| r.1).sum();
        println!("{title}: {} ({:.1} MB)", rows.len(), mb(total));
        for (p, n) in rows {
            println!("    {:>9.1} MB  {}", mb(*n), p.display());
        }
    };
    section("files with no catalogue row", &o.uncatalogued);
    section(
        "staging (in flight, or left by a request that died)",
        &o.staging,
    );
    section("not an upload this service writes", &o.unrecognised);
    if !o.missing.is_empty() {
        println!("catalogued with no file: {}", o.missing.len());
        for (who, kind, key) in &o.missing {
            println!("    {who}  {kind}  {key}");
        }
    }
    if o == Orphans::default() {
        println!("every stored file has its row, and every row its file.");
    } else {
        println!("Nothing was removed.");
    }
    Ok(())
}

/// Issue, revoke and list the tokens that permit a write.
///
/// The token is printed once and then only its digest is kept. There is no
/// command to read one back, because a token this database can print is a
/// token that leaks with every copy of the database.
pub fn tokens(
    uploads_dir: &std::path::Path,
    issue: Option<&str>,
    revoke: Option<&str>,
    list: bool,
    expires_in: Option<&str>,
) -> Result<()> {
    let store = crate::uploads::UploadState::open(uploads_dir)?;
    if let Some(who) = issue {
        // The name becomes a directory under `uploads/`, and the same check
        // runs on every request that presents the token. Refused here so it
        // is refused at the moment somebody can still choose a different
        // name: without it the token issues, looks fine on `--tokens`, and
        // every bundle sent with it answers 500 -- which reads as a broken
        // server rather than as a name that was never usable. The web form
        // has said this since the page existed; this is the same rule on the
        // other route in.
        anyhow::ensure!(
            super::name_is_a_safe_directory(who),
            "{who:?} cannot be a contributor name. It becomes a directory, so it is \
             1 to 64 characters of letters, digits, dot, dash and underscore, and \
             not \".\" or \"..\"."
        );
        // 32 bytes of randomness, hex. Long enough that guessing is not a
        // strategy; short enough to paste into a curl line.
        let mut raw = [0u8; 32];
        getrandom(&mut raw)?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let expires = match expires_in {
            Some(span) => {
                let secs = span_seconds(span)?;
                time::OffsetDateTime::now_utc().unix_timestamp() + secs
            }
            None => 0,
        };
        store.issue_token(who, &token, expires)?;
        println!("token for {who}:\n\n  {token}\n");
        println!("Kept as a digest. It cannot be shown again — issuing a new");
        println!("one for the same contributor replaces this.");
        match expires {
            0 => println!("It does not expire. If this is going anywhere public, it should."),
            t => {
                let when = time::OffsetDateTime::from_unix_timestamp(t)
                    .map(|d| d.date().to_string())
                    .unwrap_or_default();
                println!("It stops working on {when} ({}).", expires_in.unwrap_or(""));
            }
        }
    }
    if let Some(who) = revoke {
        let n = store.revoke_token(who)?;
        println!(
            "{}",
            if n > 0 {
                format!("revoked {who}")
            } else {
                format!("no token for {who}")
            }
        );
    }
    if list {
        let all = store.tokens()?;
        if all.is_empty() {
            println!("no tokens issued");
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        for (who, issued, used, expires) in all {
            let when = |t: i64| {
                if t == 0 {
                    "never".to_string()
                } else {
                    crate::fmt::date(t)
                }
            };
            // Said plainly, because a token that has quietly stopped working
            // looks exactly like a contributor who has quietly stopped
            // uploading.
            let life = match expires {
                0 => "does not expire".to_string(),
                t if t <= now => format!("EXPIRED {}", when(t)),
                t => format!("expires {}", when(t)),
            };
            println!(
                "  {who:<20} issued {}  last used {}  {life}",
                when(issued),
                when(used)
            );
        }
    }
    Ok(())
}

/// A span like `30m`, `12h`, `7d`, `4w` as seconds.
///
/// Refused rather than guessed at when it does not parse. A token that was
/// meant to last a week and silently lasts forever is the failure worth
/// avoiding, and it is the one a lenient parser produces.
pub fn span_seconds(s: &str) -> Result<i64> {
    let s = s.trim();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: i64 = num
        .parse()
        .map_err(|_| anyhow::anyhow!("{s:?} does not start with a number of units"))?;
    anyhow::ensure!(n > 0, "a span has to be more than nothing");
    let mult = match unit {
        "m" | "min" => 60,
        "h" | "hr" => 60 * 60,
        "d" | "day" => 24 * 60 * 60,
        "w" | "wk" => 7 * 24 * 60 * 60,
        "" => anyhow::bail!("{s:?} has no unit — say 30m, 12h, 7d or 4w"),
        _ => anyhow::bail!("{unit:?} is not a unit this knows — use m, h, d or w"),
    };
    Ok(n * mult)
}

/// Random bytes, from the OS.
pub fn getrandom(buf: &mut [u8]) -> Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(buf)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::UploadedLog;
    use crate::uploads::UploadState;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("eqldb-admin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("a scratch directory");
        d
    }

    fn a_log(key: &str) -> UploadedLog {
        UploadedLog {
            log_key: key.to_string(),
            name: "eqlog_Brannoc_qeynos.txt".into(),
            bytes: 300,
            digest: "d".into(),
            received: 1,
            parsed_at: 0,
            sent_by: "Brannoc".into(),
            // As it arrives: stored, and admitted by nobody.
            admitted_at: 0,
        }
    }

    /// Every stored file lands in exactly one pile, and only the catalogued
    /// ones in none. Each arm is written against a file that would land
    /// somewhere else if that arm were wrong.
    #[test]
    fn the_orphan_report_sorts_every_file_against_the_catalogue() {
        use crate::store::{UploadedBundle, UploadedShot};
        let root = scratch("orphans");
        let st = UploadState::open(&root).unwrap();
        let mine = root.join("Brannoc");
        std::fs::create_dir_all(mine.join("shots")).unwrap();
        std::fs::create_dir_all(mine.join("bundles")).unwrap();
        let put = |p: std::path::PathBuf, n: usize| std::fs::write(p, vec![b'x'; n]).unwrap();

        let (held_log, stray_log) = ("a".repeat(64), "b".repeat(64));
        st.record_upload("Brannoc", &a_log(&held_log)).unwrap();
        put(mine.join(format!("{held_log}.log.gz")), 10);
        put(mine.join(format!("{stray_log}.log.gz")), 11);

        let shot = |key: &str, format: &str| UploadedShot {
            shot_key: key.into(),
            name: "EQ000001.png".into(),
            format: format.into(),
            bytes: 12,
            received: 1,
            sent_by: String::new(),
        };
        st.record_shot("Brannoc", &shot("s1", "png")).unwrap();
        put(mine.join("shots/s1.png"), 12);
        // A row in another format is not this file's row.
        st.record_shot("Brannoc", &shot("s2", "jpg")).unwrap();
        put(mine.join("shots/s2.png"), 13);
        put(mine.join("shots/s3.png"), 14);

        let bundle = |id: &str| UploadedBundle {
            bundle_id: id.into(),
            bytes: 15,
            received: 1,
            generator: "test".into(),
            generated_at: 1,
            sent_by: String::new(),
            ingested_at: 0,
        };
        st.record_bundle("Brannoc", &bundle("b1")).unwrap();
        put(mine.join("bundles/b1.json"), 15);
        st.record_bundle("Brannoc", &bundle("gone")).unwrap();
        put(mine.join("bundles/b2.json"), 16);

        put(mine.join(".incoming-7-3"), 17);
        std::fs::create_dir_all(mine.join(".incoming-7-4.unzip")).unwrap();
        put(mine.join(".incoming-7-4.unzip/one.png"), 18);
        put(mine.join("notes.txt"), 19);
        // A contributor with rows and no directory.
        st.record_bundle("Fennick", &bundle("f1")).unwrap();

        let o = find_orphans(&root).unwrap();
        let names = |v: &[(std::path::PathBuf, u64)]| -> Vec<(String, u64)> {
            v.iter()
                .map(|(p, n)| {
                    let rel = p
                        .strip_prefix(&mine)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    (rel, *n)
                })
                .collect()
        };
        assert_eq!(
            names(&o.uncatalogued),
            vec![
                (format!("{stray_log}.log.gz"), 11),
                ("bundles/b2.json".into(), 16),
                ("shots/s2.png".into(), 13),
                ("shots/s3.png".into(), 14),
            ]
        );
        assert_eq!(
            names(&o.staging),
            vec![
                (".incoming-7-3".into(), 17),
                (".incoming-7-4.unzip".into(), 18)
            ]
        );
        assert_eq!(names(&o.unrecognised), vec![("notes.txt".into(), 19)]);
        assert_eq!(
            o.missing,
            vec![
                ("Brannoc".into(), "picture", "s2".into()),
                ("Brannoc".into(), "bundle", "gone".into()),
                ("Fennick".into(), "bundle", "f1".into()),
            ]
        );
        // The report removes nothing.
        orphans(&root).unwrap();
        assert!(mine.join(format!("{stray_log}.log.gz")).exists());
        assert!(mine.join(".incoming-7-3").exists());
    }

    /// Admission travels between copies; parsing does not.
    ///
    /// The operator attributes on the server, where the upload landed. That
    /// decision has to reach this machine, or the worker here would refuse a
    /// log the operator has already said yes to. A parse must not travel by
    /// the same route: it is a statement about a database, and the two copies
    /// do not share one.
    #[test]
    fn admission_comes_down_with_the_record_and_a_parse_does_not() {
        let root = scratch("carry");
        let (server, local) = (root.join("server"), root.join("local"));
        for d in [&server, &local] {
            std::fs::create_dir_all(d).unwrap();
        }
        let key = "d".repeat(64);

        // On the server: admitted there, and read there.
        let theirs = UploadState::open(&server).unwrap();
        let mut log = a_log(&key);
        log.admitted_at = 1_700_000_000;
        log.parsed_at = 1_700_000_001;
        theirs.record_upload("discord", &log).unwrap();

        take_records(&local, &server).unwrap();

        let here = UploadState::open(&local)
            .unwrap()
            .uploaded_log("discord", &key)
            .unwrap()
            .expect("the record came down");
        assert_eq!(
            here.admitted_at, 1_700_000_000,
            "the admission did not come down, so attributing on the server \
             leaves this machine refusing to read the log anyway"
        );
        assert_eq!(
            here.parsed_at, 0,
            "a parse on the server was taken as a parse here, so these facts \
             would never be ingested into this database"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The same log sent by two people is one log.
    ///
    /// `log_key` is the digest of the first 64 KiB, so this is not a guess
    /// about identity: it is the same file. Taking it under both names would
    /// have two contributors asserting one log's drops, and the site pools by
    /// contributor.
    #[test]
    fn one_log_is_taken_once_however_many_people_sent_it() {
        let root = scratch("twice");
        let (server, local) = (root.join("server"), root.join("local"));
        for d in [&server, &local] {
            std::fs::create_dir_all(d).unwrap();
        }
        let key = "b".repeat(64);
        let there = UploadState::open(&server).unwrap();
        there.record_upload("discord", &a_log(&key)).unwrap();
        there.record_upload("hammackj", &a_log(&key)).unwrap();

        take_records(&local, &server).unwrap();

        let mine = UploadState::open(&local).unwrap();
        let holders = mine.who_holds_log(&key).unwrap();
        assert_eq!(
            holders.len(),
            1,
            "one log, and {holders:?} were given it. Its drops would be \
             counted once per holder"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn a_bundle(id: &str, ingested_at: i64) -> crate::store::UploadedBundle {
        crate::store::UploadedBundle {
            bundle_id: id.to_string(),
            bytes: 10_600_418,
            received: 1_788_000_000,
            generator: "eqldb-export 0.16.0".into(),
            generated_at: 1_787_999_000,
            sent_by: "rowan".into(),
            ingested_at,
        }
    }

    /// A fetch has to carry bundle records, and carry whether they are in.
    ///
    /// `ingested_at` travels; `parsed_at` does not. The asymmetry is the same
    /// one `admitted_at` has: a parse is a fact about one machine's work, and
    /// an ingest is a change to the shared database. A bundle folded into the
    /// live site is folded in from everywhere's point of view, and a local
    /// copy calling it un-ingested would offer to do it again.
    #[test]
    fn a_fetch_carries_bundle_records_and_whether_they_were_ingested() {
        let root = scratch("take-bundles");
        let server = root.join("server");
        let here = root.join("here");
        std::fs::create_dir_all(&server).unwrap();
        std::fs::create_dir_all(&here).unwrap();

        {
            let s = UploadState::open(&server).unwrap();
            s.record_bundle("Rowan", &a_bundle("waiting0", 0)).unwrap();
            s.record_bundle("Rowan", &a_bundle("foldedin", 0)).unwrap();
            s.mark_bundle_ingested("Rowan", "foldedin", 1_788_000_500)
                .unwrap();
        }

        take_records(&here, &server).unwrap();

        let mine = UploadState::open(&here).unwrap();
        let got = mine.uploaded_bundles("Rowan").unwrap();
        assert_eq!(got.len(), 2, "both records should have come down: {got:?}");

        let waiting = got.iter().find(|b| b.bundle_id == "waiting0").unwrap();
        assert_eq!(waiting.ingested_at, 0, "a waiting bundle stays waiting");
        assert_eq!(
            waiting.generator, "eqldb-export 0.16.0",
            "and keeps what it is"
        );

        let done = got.iter().find(|b| b.bundle_id == "foldedin").unwrap();
        assert_eq!(
            done.ingested_at, 1_788_000_500,
            "an ingest is a change to the shared database and travels with the record"
        );

        // Twice is not two bundles, and does not undo the second one's state.
        take_records(&here, &server).unwrap();
        let again = mine.uploaded_bundles("Rowan").unwrap();
        assert_eq!(
            again.len(),
            2,
            "a second fetch must not duplicate: {again:?}"
        );
        assert_eq!(
            again
                .iter()
                .find(|b| b.bundle_id == "foldedin")
                .unwrap()
                .ingested_at,
            1_788_000_500,
            "and must not reset it to waiting"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A name that cannot be a directory is refused before the token exists.
    ///
    /// Found on eqldb-dev on 8 Sep: `--issue-token "Probe 8sep"` printed a
    /// token, `--tokens` listed it, and `POST /api/bundle` answered 500 for
    /// every request that used it. The endpoint's check is the guard and
    /// stays; this one exists so the refusal arrives while the name can still
    /// be changed.
    #[test]
    fn a_token_is_not_issued_for_a_name_that_cannot_be_a_directory() {
        let d = scratch("badname");
        for who in ["Probe 8sep", "..", "", "a/b"] {
            assert!(
                tokens(&d, Some(who), None, false, None).is_err(),
                "{who:?} was issued a token it could never use"
            );
        }
        let store = UploadState::open(&d).unwrap();
        assert!(
            store.tokens().unwrap().is_empty(),
            "a refused name still left a token behind"
        );

        tokens(&d, Some("Probe8sep"), None, false, None).expect("an ordinary name");
        assert_eq!(store.tokens().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
