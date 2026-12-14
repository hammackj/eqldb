//! What `deploy/eqldb.service` becomes once deploy.sh has filled it in.
//!
//! This is a test about a file no compiler reads. It exists because the unit
//! has a shape that fails quietly in exactly one direction: systemd treats
//!
//!     ReadWritePaths=
//!
//! not as "add nothing to the list" but as "reset the list, and every earlier
//! assignment has no effect". So the obvious way to make the upload directory
//! optional — substitute an empty string for the marker — would have silently
//! taken away the `data/` entry sitting above it, and the site would have come
//! up unable to write its own WAL. Nothing about that is a syntax error, and
//! `systemd-analyze verify` is happy with it.
//!
//! deploy.sh therefore *deletes* the two upload lines rather than emptying
//! them. This renders the unit both ways and checks what came out, because the
//! difference between the two is invisible in the template.

use std::path::PathBuf;

fn template() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/eqldb.service");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}

/// deploy.sh's substitution, kept in step with it by hand.
///
/// A second copy of a rule is the fault this project produces most often, so
/// it is worth saying why this one is not that: the shell does the real
/// substitution and this reproduces it, which means the two can drift. What
/// makes it worth having anyway is that the interesting half — `/@UPLOADS@/d`
/// versus `s|@UPLOADS@||` — is a one-character difference with no symptom
/// until a deploy, and this is the only thing that would notice. The check
/// below that the shell still contains the delete form is what ties them.
fn render(uploads: Option<&str>) -> String {
    let mut out = String::new();
    for line in template().lines() {
        if line.contains("@UPLOADS@") {
            match uploads {
                None => continue,
                Some(dir) => out.push_str(&line.replace("@UPLOADS@", dir)),
            }
        } else {
            out.push_str(
                &line
                    .replace("@DIR@", "/srv/eqldb")
                    .replace("@SCHEMA@", "game")
                    .replace("@PORT@", "8780")
                    .replace("@BASEURL@", "https://eqldb.example.com")
                    .replace("@SECTIONS@", "items,zones")
                    .replace("@UPLOADERS@", "someone")
                    // The default deploy.sh applies when DEPLOY_ACCOUNTS is
                    // unset, spelled here as the value and not the shell's
                    // `${DEPLOY_ACCOUNTS:-0}` -- the test below reads that
                    // expansion out of the script and compares the marker
                    // sets, which is the coupling that matters.
                    .replace("@ACCOUNTS@", "0"),
            );
        }
        out.push('\n');
    }
    out
}

/// The `@NAME@` markers on one line, matching deploy.sh's own `@[A-Z]*@`.
///
/// Scoped to a line, and uppercase-only, because systemd has its own `@`
/// syntax: `SystemCallFilter=@system-service` names a syscall set and is not
/// a placeholder. A looser search for "any @" reported that line as an
/// unfilled marker on the first run of this file.
fn markers_in(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    for (i, _) in line.match_indices('@') {
        let rest = &line[i + 1..];
        let Some(end) = rest.find('@') else { continue };
        let name = &rest[..end];
        if !name.is_empty() && name.bytes().all(|c| c.is_ascii_uppercase()) {
            out.push(format!("@{name}@"));
        }
    }
    let _ = b;
    out
}

/// Every directive, minus the comments — which is what systemd reads.
fn directives(unit: &str) -> Vec<&str> {
    unit.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// The one that matters: turning uploads off must not cost the site `data/`.
#[test]
fn uploads_off_leaves_the_database_writable() {
    let unit = render(None);
    let rw: Vec<&str> = directives(&unit)
        .into_iter()
        .filter(|l| l.starts_with("ReadWritePaths="))
        .collect();

    assert_eq!(
        rw,
        vec!["ReadWritePaths=/srv/eqldb/data"],
        "with uploads off the service must still be able to write its own \
         database, and exactly one ReadWritePaths line should remain"
    );
    assert!(
        !unit.contains("ReadWritePaths=\n") && !unit.contains("ReadWritePaths= "),
        "an empty ReadWritePaths= resets the list rather than adding nothing \
         to it — this is the failure the whole file is arranged to avoid"
    );
    assert!(
        !directives(&unit)
            .iter()
            .any(|l| l.contains("EQLDB_UPLOADS")),
        "uploads off means the variable is absent, not empty: the endpoint \
         should 404 like a path the site does not serve"
    );
}

/// And turning it on must add, not replace.
#[test]
fn uploads_on_adds_a_writable_path_and_keeps_the_old_one() {
    let unit = render(Some("/srv/eqldb/uploads"));
    let rw: Vec<&str> = directives(&unit)
        .into_iter()
        .filter(|l| l.starts_with("ReadWritePaths="))
        .collect();

    assert!(
        rw.contains(&"ReadWritePaths=/srv/eqldb/data"),
        "the database is still written: {rw:?}"
    );
    assert!(
        rw.contains(&"ReadWritePaths=/srv/eqldb/uploads"),
        "uploads need their own writable path under ProtectSystem=strict: {rw:?}"
    );
    assert!(
        directives(&unit).contains(&r#"Environment="EQLDB_UPLOADS=/srv/eqldb/uploads""#),
        "the binary learns the directory from the environment"
    );

    // The upload directory is not inside data/. Nothing aimed at a deploy
    // directory should be able to reach the one thing here that cannot be
    // rebuilt from this repository -- `--data` once rsynced a file into data/.
    assert!(
        !"/srv/eqldb/uploads".starts_with("/srv/eqldb/data"),
        "uploaded logs must not live under the directory the deploy writes into"
    );
}

/// Nothing may reach the server still holding a marker.
///
/// An unsubstituted `@UPLOADS@` is not an error to systemd. It would set the
/// upload directory to that literal string and create it relative to the
/// working directory, which works well enough to go unnoticed.
#[test]
fn every_marker_is_substituted_either_way() {
    for (what, unit) in [
        ("off", render(None)),
        ("on", render(Some("/srv/eqldb/uploads"))),
    ] {
        let left: Vec<String> = unit.lines().flat_map(markers_in).collect();
        assert!(
            left.is_empty(),
            "unsubstituted marker with uploads {what}: {left:?}"
        );
    }
}

/// The template and the shell agree about which markers exist.
///
/// This is the seam: `render` above is a second copy of deploy.sh's sed, and
/// this is what keeps the copy honest. If somebody adds a `@THING@` to the
/// unit and teaches only the shell about it, the rendering here stops covering
/// the real thing and the tests above start passing vacuously.
#[test]
fn the_shell_substitutes_exactly_the_markers_the_unit_has() {
    let unit = template();
    let mut in_unit: Vec<String> = unit.lines().flat_map(markers_in).collect();
    in_unit.sort();
    in_unit.dedup();

    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/deploy.sh"),
    )
    .expect("reading deploy.sh");

    for marker in &in_unit {
        assert!(
            sh.contains(marker),
            "{marker} is in the unit and deploy.sh never substitutes it — it \
             would reach the server as a literal string"
        );
    }

    // The other direction, which is the one that actually drifted: a marker
    // the shell fills in and `render` above does not. `@BASEURL@` went into
    // the unit with link previews and only deploy.sh was taught about it, so
    // `every_marker_is_substituted_either_way` had been failing since — a
    // red test rather than a broken deploy, but it is the check that would
    // have caught a broken one.
    for marker in &in_unit {
        assert!(
            render(None).find(marker).is_none() && render(Some("/x")).find(marker).is_none(),
            "{marker} is substituted by deploy.sh but not by `render` in this \
             file, so the tests above are not rendering the real unit"
        );
    }

    // And the delete form specifically. `s|@UPLOADS@||` would pass every other
    // test in this file while resetting ReadWritePaths on the real server.
    assert!(
        sh.contains("/@UPLOADS@/d"),
        "deploy.sh must delete the upload lines when uploads are off, not \
         empty them: an empty ReadWritePaths= resets the list"
    );
}

/// The credential is not on the command line, and is read from a file.
///
/// systemd copies `ExecStart=` into the process's argv, and the kernel makes
/// `/proc/<pid>/cmdline` mode 0444 — readable by every local account on the
/// box for as long as the service runs. The production PostgreSQL password
/// was readable that way by four accounts from the first PostgreSQL deploy
/// until 3 September, with the unit file itself sitting at 0600 the whole
/// time: the careful half undone by the next line.
///
/// `Environment=` would take it out of argv and put it into `systemctl show`
/// output instead, so it is `EnvironmentFile=` pointing at a file deploy.sh
/// writes 0600. `/proc/<pid>/environ` is 0400.
///
/// This is a test rather than a comment because the old shape *worked*. There
/// is no symptom to notice, no error and nothing in a log — a URL on
/// ExecStart serves the site exactly as well as one in the environment does,
/// which is why it survived four deploys.
#[test]
fn the_credential_is_not_on_the_command_line() {
    for (what, unit) in [
        ("off", render(None)),
        ("on", render(Some("/srv/eqldb/uploads"))),
    ] {
        let d = directives(&unit);

        let exec: Vec<&&str> = d.iter().filter(|l| l.starts_with("ExecStart=")).collect();
        assert_eq!(exec.len(), 1, "uploads {what}: one ExecStart: {exec:?}");
        assert!(
            !exec[0].contains("--db"),
            "uploads {what}: the database goes in the environment, not argv,              because argv is world-readable: {}",
            exec[0]
        );
        assert!(
            !exec[0].contains("postgres"),
            "uploads {what}: no part of a credential belongs on ExecStart: {}",
            exec[0]
        );

        // And it is read from somewhere. Dropping `--db` without adding this
        // would leave the site opening the default `eqldb.sqlite` relative to
        // WorkingDirectory — a file that does not exist, which SQLite creates
        // empty rather than refusing. Every page would answer, with nothing
        // on it.
        assert!(
            d.contains(&"EnvironmentFile=/srv/eqldb/eqldb.db.env"),
            "uploads {what}: the database has to come from somewhere: {d:?}"
        );
        // Unprefixed. `EnvironmentFile=-` makes a missing file not an error,
        // which is exactly the empty-database failure above, silently.
        assert!(
            !d.iter().any(|l| l.starts_with("EnvironmentFile=-")),
            "uploads {what}: a missing credential file must stop the unit,              not start it against an empty database"
        );
        // `Environment=` for the same variable would undo the point of the
        // file: `systemctl show eqldb` prints those, and a systemd --user
        // unit's properties are readable by the user, not just root.
        assert!(
            !d.iter().any(|l| l.starts_with("Environment=EQLDB_DATABASE")
                || l.starts_with("Environment=\"EQLDB_DATABASE")),
            "uploads {what}: EQLDB_DATABASE belongs in the file, not inline"
        );
    }
}

/// deploy.sh writes that file, and writes it 0600.
///
/// The unit naming a path is half of it; the other half is in the shell, and
/// the two are only connected by the string above matching the string below.
#[test]
fn the_shell_writes_the_credential_file_and_states_its_mode() {
    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/deploy.sh"),
    )
    .expect("reading deploy.sh");

    assert!(
        sh.contains("eqldb.db.env"),
        "the unit reads @DIR@/eqldb.db.env and deploy.sh never writes it —          the service would refuse to start"
    );
    // rsync without this gives the destination file whatever mode it had, or
    // the default for a new one. The mode is the whole point of the file, so
    // it is stated on every deploy rather than set once by hand and trusted.
    assert!(
        sh.contains("--chmod=F600"),
        "the credential file's mode must be stated on the transfer, not          inherited from whatever is already on the server"
    );
    // And nothing may echo it. `set -x` aside, the value is only ever written
    // through a redirect — never passed as an argument, which would put it in
    // rsync's or printf's own /proc entry.
    assert!(
        !sh.contains("echo \"$DEPLOY_DB\"") && !sh.contains("echo $DEPLOY_DB"),
        "the credential must not be echoed"
    );
}

/// A rebuild keeps the *ingest* credential out of argv too.
///
/// The same rule as the test above and a different secret. A rebuild writes
/// with `eqldb_ingest`, which owns the live schema -- a strictly more
/// dangerous credential than the site's read-only one, since renaming a
/// schema is what a rebuild *is*.
///
/// The tempting shape is `ssh HOST "export EQLDB_DATABASE=$DEPLOY_INGEST_DB;
/// ..."`, and it would work. It also puts the password in argv twice -- in
/// the local ssh process and in the remote shell -- where `/proc/<pid>/cmdline`
/// is mode 0444 for the length of the copy. That is exactly the leak closed on
/// 3 September, and the tool that does the copy is the obvious place to
/// reopen it.
///
/// So each URL travels as a 0600 file that the remote shell sources and
/// deletes before it runs anything, and the remote script reads PG* variables
/// and EQLDB_* from its environment.
#[test]
fn the_publish_credential_is_not_on_a_command_line() {
    let sh = deploy_file("pg-copy.sh");

    // Never interpolated into a command string. Any line that mentions a
    // credential and also invokes ssh is that mistake.
    for line in sh.lines() {
        let l = line.trim();
        if l.starts_with('#') {
            continue;
        }
        for secret in ["DEPLOY_INGEST_DB", "DEPLOY_DB", "PGPASSWORD"] {
            assert!(
                !(l.contains(secret) && l.contains("ssh ")),
                "a credential is on an ssh command line, which is argv on both \
                 machines and 0444: {l}"
            );
        }
    }
    assert!(
        !sh.contains("echo \"$TO_DEPLOY_INGEST_DB\"") && !sh.contains("echo $TO_DEPLOY_INGEST_DB"),
        "the ingest credential must not be echoed"
    );
    // It reaches each server the one way that is not argv, with its mode
    // stated on the transfer rather than inherited, and is gone before the
    // remote script starts.
    assert!(
        sh.matches("--chmod=F600 \"$work/").count() >= 2,
        "both credential files are sent 0600"
    );
    assert_eq!(
        sh.matches(". ./pgcopy.env && set +a && rm -f pgcopy.env && ./pg-copy-remote.sh")
            .count(),
        2,
        "the export and the load both source the credential and delete it \
         before the remote script runs"
    );
    // And the URL becomes PG* variables through python's environment, not
    // its argv.
    assert!(
        sh.contains(r#"EQLDB_URL="$1" python3 -c"#) && sh.contains(r#"os.environ["EQLDB_URL"]"#),
        "the URL is parsed from the environment, never passed as an argument"
    );
}
/// Nothing in the remote script runs on the *local* machine.
///
/// `ssh HOST bash <<EOF` is an unquoted heredoc, so bash expands it here
/// before ssh ever sees it: `$x` is substituted, and `$(...)` and backticks
/// are **executed**, locally, at deploy time. Everything meant for the remote
/// shell is therefore escaped, and everything left bare is a local value
/// deliberately baked in.
///
/// This is a test because the failure is invisible. Two backticks in a
/// *comment* — ``\`--verify\` alone would not catch…`` — had bash trying to
/// run `--verify` on the workstation while writing the script. It printed
/// `--verify: command not found` to stderr, changed nothing, and the publish
/// would have carried on: a stray line in a deploy log that nobody would
/// connect to a heredoc. A `$(rm …)` in the same position would not have been
/// so harmless.
#[test]
fn the_remote_script_is_not_executed_locally() {
    // Every deploy script that sends a shell to a server, not just deploy.sh.
    //
    // It was one file until `deploy/pg-backup.sh` was written and put a
    // backtick in a *comment* inside its heredoc -- `\`pg_restore -l\` parses
    // the header...` -- which ran pg_restore on the workstation, where it is
    // not installed, and printed "command not found" in the middle of a
    // backup. Exactly the failure this test already covered, in a file it did
    // not read. A guard that names one file guards one file.
    let mut files = 0;
    let mut blocks = 0;
    for name in [
        "deploy.sh",
        "pg-backup.sh",
        "fetch-uploads.sh",
        "backup.sh",
        "worker.sh",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../deploy")
            .join(name);
        let Ok(sh) = std::fs::read_to_string(&path) else {
            continue;
        };
        files += 1;
        blocks += check_heredocs(name, &sh);
    }
    assert!(files >= 2, "expected several deploy scripts, read {files}");
    assert!(
        blocks >= 3,
        "expected deploy.sh's restart and publish blocks and pg-backup.sh's, \
         found {blocks}. If the heredoc marker changed, this test stopped \
         looking rather than started passing."
    );
}

/// Every unquoted `ssh ... <<EOF` block in one script. Returns how many it read.
fn check_heredocs(name: &str, sh: &str) -> usize {
    let mut blocks = 0;
    for (n, chunk) in sh.split("bash -euo pipefail <<EOF\n").enumerate().skip(1) {
        blocks += 1;
        let body = chunk
            .split("\nEOF\n")
            .next()
            .expect("an unterminated heredoc");
        for (i, line) in body.lines().enumerate() {
            // A bare `$(` or backtick runs here. `\$(` and ``\` `` do not.
            let bare_sub = line
                .match_indices("$(")
                .any(|(at, _)| at == 0 || !line[..at].ends_with('\\'));
            let bare_tick = line
                .match_indices('`')
                .any(|(at, _)| at == 0 || !line[..at].ends_with('\\'));
            assert!(
                !bare_sub && !bare_tick,
                "{name}, heredoc {n}, line {}: `{}`\n  A bare $( or backtick \
                 in an unquoted heredoc is executed on the *build* machine \
                 while the script is being written, not on the server. Escape \
                 it as \\$( or \\` if it is meant for the remote shell.",
                i + 1,
                line.trim(),
            );
        }
    }
    blocks
}

/// The rebuild refuses the failures that still exit zero.
///
/// A comparison over zero tables passes by counting: "0 of 0 agree". An
/// empty schema compared against nothing produces exactly that, which is the
/// shape that reached production on 3 September. So every comparison goes
/// through one verdict, and that verdict fails when it compared nothing.
#[test]
fn the_publish_refuses_the_failures_that_still_exit_zero() {
    let sh = deploy_file("pg-copy-remote.sh");

    let verdict = sh
        .find("verdict() {")
        .expect("pg-copy-remote.sh has no verdict()");
    let body = &sh[verdict..sh[verdict..].find("\n}\n").map(|e| verdict + e).unwrap()];
    assert!(
        body.contains(r#"if [ "$1" -lt 1 ]; then"#) && body.contains("return 1"),
        "the verdict must refuse a comparison over zero tables -- a check that \
         compared nothing reads as a pass"
    );
    // The read-back against the file each table was loaded from, the shrink
    // comparison against the live schema, and the recheck after the rename.
    // Each asks a different question and each can report a pass over zero
    // tables.
    assert_eq!(
        sh.matches("verdict \"$compared\"").count(),
        3,
        "the read-back, the shrink comparison and the post-promote recheck all \
         go through the verdict"
    );
    assert!(
        sh.contains("if ! verdict \"$compared\" \"$smaller\""),
        "the shrink comparison goes through the verdict"
    );
    // And the promote never runs before the checks. Ordering is the whole
    // safety property here, and it is the one thing a reader of this file
    // cannot check by grepping for a string.
    let readback = sh.find("\"read-back\"").expect("the rebuild reads back");
    let shrink = sh
        .find("\"$smaller\" \"shrink comparison")
        .expect("the rebuild checks for a shrink");
    let promote = sh
        .find("--pg-promote \"$next\"")
        .expect("the rebuild promotes");
    assert!(
        readback < promote && shrink < promote,
        "both comparisons have to come before the promote"
    );
}
/// `--data` and `--publish` both say where they went.
///
/// Both are about somebody's muscle memory reaching for the wrong script.
/// `--data` shipped a SQLite site database, and there is none since
/// EQLDB-179; `--publish` moved to rebuild.sh on 4 September. Neither is a
/// flag here any more, so the default answer would be "unknown argument" --
/// which is true and useless.
#[test]
fn the_deploy_refuses_the_two_flags_that_are_not_its_job() {
    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/deploy.sh"),
    )
    .expect("reading deploy.sh");

    assert!(
        sh.contains("\t--data)\n") && sh.contains("deploy/worker.sh --env $env_file --client"),
        "--data must be refused with where the data goes now, not run and not \
         answered with `unknown argument`"
    );
    assert!(
        !sh.contains("sqlite3 ") && !sh.contains("eqldb.sqlite"),
        "deploy.sh still ships or checks a SQLite site database"
    );
    assert!(
        sh.contains("--publish | --allow-shrink)") && sh.contains("deploy/rebuild.sh"),
        "deploy.sh must name rebuild.sh when somebody types the flag that used \
         to live here, rather than answering `unknown argument`"
    );
    assert!(
        !sh.contains("--pg-build") && !sh.contains("--pg-promote"),
        "deploy.sh still builds or promotes a schema; the whole point of the \
         split is that shipping code cannot rebuild the database"
    );
}

/// A database smaller than the live one is refused, and the refusal can be
/// overridden deliberately.
///
/// This is the only check in the rebuild that looks at *what* is being
/// copied rather than at whether the copy was faithful. Every other one
/// would have passed on 3 September: that bundle was copied perfectly into
/// the schema and verified perfectly against it. It was the wrong database,
/// and nothing compared it to what the site already had.
///
/// The failure to fear is not an empty copy but a plausible small one. A
/// config that stopped naming `game_recipes` produced a bundle carrying
/// exactly one recipe rather than none, which reads as a small honest answer
/// rather than as an absence.
#[test]
fn a_smaller_database_is_refused_unless_it_is_meant() {
    let remote = deploy_file("pg-copy-remote.sh");
    let copy = deploy_file("pg-copy.sh");
    let rebuild = deploy_file("rebuild.sh");

    // It compares against the *live* schema, not the one just built. Against
    // `game_next` alone it would be comparing the copy to itself, which is
    // what the read-back already does and cannot detect a shrink.
    assert!(
        remote.contains(r#"was=$(q -c "SELECT count(*) FROM $schema.\"$t\"")"#)
            && remote.contains(r#"now=$(q -c "SELECT count(*) FROM $next.\"$t\"")"#),
        "the shrink check has to compare the live schema with the incoming one"
    );
    // Refused by default. `allow_shrink` defaulting to 1 would turn the whole
    // check into a message.
    assert!(
        remote.contains("allow_shrink=0"),
        "the shrink check refuses by default"
    );
    assert!(
        copy.contains("allow_shrink=0"),
        "pg-copy.sh passes no --allow-shrink by default"
    );
    // A deliberate shrink -- a deduplication, an item split -- needs a way
    // through that is a decision rather than a line in a log, and it has to
    // reach the remote script. An unknown flag there exits 1, which is safe
    // and baffling.
    assert!(
        rebuild.contains("--allow-shrink)")
            && copy.contains(r#"flags="$flags --allow-shrink""#)
            && remote.contains("--allow-shrink) allow_shrink=1"),
        "--allow-shrink has to reach pg-copy-remote.sh from rebuild.sh"
    );
}

fn deploy_file(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../deploy")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}
fn worker_sh() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/worker.sh");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}

/// The worker's credential is not on a command line either, and does not stay.
///
/// It is the same URL the publish uses and the same rule, but a second script
/// now sends it, so the rule needs checking in the second place. The
/// difference that makes it worth writing down: a publish is occasional and
/// this is meant to be routine, so "left behind once" would become "standing
/// write credential on the server" without anybody deciding that.
///
/// Measured before this script existed: a run under `eqldb.db.env` — the
/// site's own, read-only — parses a 104 MB log for three and a quarter minutes
/// and then fails with `permission denied for table logs`. So the worker needs
/// a credential that can write, and the only question is how long it is there.
#[test]
fn the_worker_credential_travels_as_a_file_and_is_removed() {
    let sh = worker_sh();

    for line in sh.lines() {
        let l = line.trim();
        if l.starts_with('#') {
            continue;
        }
        assert!(
            !(l.contains("DEPLOY_INGEST_DB") && l.contains("ssh ")),
            "the ingest credential is on an ssh command line, which is argv on \
             both machines and 0444: {l}"
        );
        assert!(
            !(l.contains("echo") && l.contains("DEPLOY_INGEST_DB")),
            "the ingest credential is echoed: {l}"
        );
    }
    assert!(
        sh.contains("--chmod=F600"),
        "the credential file's mode is inherited from the destination rather \
         than stated on the transfer"
    );
    // Twice, and both are load-bearing: the trap covers a failed run or a
    // Ctrl-C inside the remote shell, and the line after the ssh covers the
    // case where that shell never started.
    assert_eq!(
        sh.matches("rm -f worker.env").count() + sh.matches("rm -f $DEPLOY_DIR/worker.env").count(),
        2,
        "the credential is removed in only one of the two ways it has to be: a \
         trap inside the remote shell, and a sweep after ssh returns for when \
         that shell never ran"
    );
}

/// Nothing on the server runs the worker.
///
/// hammackj's decision, 4 September: third-party uploads do not insert
/// themselves yet. The admission gate decides what is *eligible*; this is what
/// decides that anything runs at all, and a timer would quietly retire it.
///
/// Written as a test because adding a unit is a natural-looking thing to do
/// later — the two backup timers are right there as a template — and the
/// reason not to is not visible from the deploy script.
#[test]
fn the_worker_has_no_timer_and_no_unit() {
    let deploy = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
    for entry in std::fs::read_dir(&deploy).expect("deploy/") {
        let name = entry
            .expect("an entry")
            .file_name()
            .to_string_lossy()
            .to_string();
        assert!(
            !(name.contains("worker") && (name.ends_with(".timer") || name.ends_with(".service"))),
            "deploy/{name} exists, so the worker runs on a schedule. Ingesting \
             contributor data is a decision rather than a schedule until \
             somebody says otherwise."
        );
    }

    let sh = std::fs::read_to_string(deploy.join("deploy.sh")).expect("deploy.sh");
    assert!(
        !sh.contains("eqldb-worker.timer") && !sh.contains("eqldb-worker.service"),
        "deploy.sh installs a unit for the worker"
    );
}

/// Every binary comes out of one build, and the worker ships with the
/// ingest it drives.
///
/// It drove `eqldb-logscan` and `eqldb-export` too, until log uploads were
/// removed on 12 Nov 2026. Those are still *built* in the same invocation --
/// cargo unifies features across a build, so dropping them would change the
/// binaries that do ship -- and no longer shipped.
#[test]
fn the_worker_ships_with_what_it_drives() {
    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/deploy.sh"),
    )
    .expect("deploy.sh");

    let lib = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/lib.sh"),
    )
    .expect("lib.sh");
    for p in [
        "eqldb-web",
        "eqldb-ingest",
        "eqldb-worker",
        "eqldb-logscan",
        "eqldb-export",
    ] {
        assert!(
            lib.contains(&format!("-p {p}")),
            "build_binaries does not build {p}, so what reaches the server is \
             whatever was there before"
        );
    }
    // One invocation, not five. Cargo unifies features across the packages
    // named in a single build, so building a package alone produces a
    // different binary from building it alongside the others -- and writes it
    // to the same path. Measured 4 September: eqldb-ingest built on its own is
    // 5f8975a5, and built with the other four is 6bf79492, which is what the
    // deploy ships. Two `cargo build` lines here would be the two arms of the
    // static/dynamic choice; a third would mean somebody has split the set.
    //
    // Counted over code and not over prose: the comment above `build_binaries`
    // quotes both commands to show the digests they produce, and a plain
    // substring count reads those as two more builds.
    let invocations = lib
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.starts_with("cargo build --release"))
        .count();
    assert_eq!(
        invocations, 2,
        "build_binaries runs {invocations} builds rather than the static and \
         dynamic arms of one. Every binary has to come out of a single \
         invocation or they are not the binaries the deploy ships."
    );
    assert!(
        lib.contains("worker_bins=\"eqldb-worker\""),
        "the worker ships without being named in worker_bins"
    );
    assert!(
        sh.contains("for w in $worker_bins"),
        "deploy.sh no longer ships worker_bins"
    );
}

/// `fetch-uploads.sh` must not free a bundle the server has not ingested.
///
/// The two file kinds pull opposite ways and the free loop treats every file
/// alike: it removes anything on the server that has a byte-identical copy
/// here. That is right for a log, which comes down *to be parsed here*, and
/// wrong for a bundle, which is ingested *there* — the ingest is round-trip
/// bound at 8.2 ms a row, so doing it from the workstation takes minutes for
/// 0.86 s of work. Freeing one early leaves the record saying "waiting" with
/// no file behind it, and no way to ingest it server-side at all.
#[test]
fn the_fetch_keeps_a_bundle_until_the_server_has_ingested_it() {
    let src = std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/fetch-uploads.sh"),
    )
    .expect("fetch-uploads.sh");

    let free = src
        .split("---- free the server")
        .nth(1)
        .expect("the free section is gone; this test is about it");

    assert!(
        free.contains("*/bundles/*.json)"),
        "the free loop no longer singles bundles out, so it frees them like logs"
    );
    assert!(
        free.contains("ingested_at"),
        "the bundle guard no longer asks whether the server ingested it"
    );
    // Asked of the server's snapshot, not the local records: the question is
    // what the *server* believes about its own file.
    assert!(
        free.contains("$staging/state.sqlite"),
        "the guard reads the wrong database; it must ask the server's snapshot"
    );
    // Absent or zero both mean "not ingested". A missing row must fail safe.
    assert!(
        free.contains("-z \"$ing\"") && free.contains("\"$ing\" = \"0\""),
        "a bundle with no record must be kept, not freed"
    );
}

/// Two copies at once used to share `$DEPLOY_DIR/pgcopy` on both hosts and
/// one `${schema}_next` on the target: each `rm -rf`'d the other's files, and
/// both built the same staging schema (EQLDB-326). Each run now has its own
/// remote directory, and the load holds a lock the second one is refused by.
#[test]
fn two_copies_at_once_share_no_remote_directory_and_one_load_runs() {
    let sh = deploy_file("pg-copy.sh");
    let code: Vec<&str> = sh
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    for l in &code {
        assert!(
            !l.contains("_DEPLOY_DIR/pgcopy\"")
                && !l.contains("_DEPLOY_DIR/pgcopy ")
                && !l.contains("_DEPLOY_DIR/pgcopy/"),
            "a fixed remote directory another run shares: {l}"
        );
    }
    let load = code
        .iter()
        .find(|l| l.contains("pg-copy-remote.sh load"))
        .expect("no load");
    let lock = "exec 9>$TO_DEPLOY_DIR/pgcopy.lock && { flock -n 9 || exit 75; } && ";
    assert!(
        load.contains(lock),
        "the load does not take the target's lock first: {load}"
    );
    assert!(
        sh.contains("if [ \"$rc\" = 75 ]; then"),
        "a refused lock is not reported as such"
    );

    // And the idiom does what it says: while one shell holds the lock, a
    // second exits 75 without running its command.
    let dir = std::env::temp_dir().join(format!("eqldb-pgcopy-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let idiom = |cmd: &str| {
        format!(
            "exec 9>{}/pgcopy.lock && {{ flock -n 9 || exit 75; }} && {cmd}",
            dir.display()
        )
    };
    let mut first = std::process::Command::new("sh")
        .arg("-c")
        .arg(idiom("touch first.started; sleep 3"))
        .current_dir(&dir)
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if dir.join("first.started").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let second = std::process::Command::new("sh")
        .arg("-c")
        .arg(idiom("touch second.ran"))
        .current_dir(&dir)
        .status()
        .unwrap();
    first.kill().ok();
    first.wait().ok();
    assert_eq!(second.code(), Some(75), "the second load was not refused");
    assert!(
        !dir.join("second.ran").exists(),
        "the second load ran anyway"
    );
    std::fs::remove_dir_all(&dir).ok();
}
