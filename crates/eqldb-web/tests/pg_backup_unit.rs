//! What `deploy/pg-backup.sh` must keep doing, and why each of these is here.
//!
//! Nothing compiles this script and nothing runs it in CI — it needs a droplet
//! and a PostgreSQL. So these read it as text, the way `deploy_unit.rs` reads
//! the deploy, and they cover the parts that fail *quietly* rather than the
//! parts that fail.
//!
//! The quiet one, measured on eqldb-dev before the script was written:
//!
//!     schema has a table, no USAGE   pg_dump exits 1, permission denied  LOUD
//!     USAGE but no SELECT            pg_dump exits 1, permission denied  LOUD
//!     empty schema, no USAGE         pg_dump exits 0, 2,474 bytes, zero
//!                                    tables in it                       QUIET
//!
//! The third is production's exact shape today: `site` is empty and both eqldb
//! roles are revoked from it, so a dump of it succeeds and contains nothing of
//! it. A valid empty custom-format dump is 2.4 KB, which is also what a correct
//! dump of an empty schema weighs — the file cannot tell you which you have.

use std::path::PathBuf;

fn deploy(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../deploy")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}

/// The credential goes as a 0600 file, never as an ssh argument.
///
/// `/proc/<pid>/cmdline` is 0444 and `/proc/<pid>/environ` is 0400. That is the
/// leak closed on 3 September in `df89b58` and `21f9fd6`, and every new script
/// that talks to the database is another chance to reopen it.
#[test]
fn the_backup_credential_is_not_on_a_command_line() {
    let sh = deploy("pg-backup.sh");

    for (i, line) in sh.lines().enumerate() {
        assert!(
            !(line.contains("DEPLOY_BACKUP_DB") && line.contains("ssh ")),
            "pg-backup.sh:{}: the credential is on an ssh command line, where \
             /proc/<pid>/cmdline is world-readable on both machines.\n    {}",
            i + 1,
            line.trim()
        );
    }

    assert!(
        sh.contains("chmod 600 \"$bkenv\""),
        "the env file is not made 0600 here"
    );
    assert!(
        sh.contains("--chmod=F600"),
        "rsync must set the mode on arrival; the umask on the server is not ours"
    );
    assert!(
        sh.contains("rm -f backup/backup.env"),
        "the credential must not outlive the run on the server"
    );
}

/// It asks whether it can read a schema before it believes an empty answer.
///
/// This is the whole reason the script exists in this shape. The privilege
/// check has to come *before* the dump: afterwards it would be explaining a
/// file that has already been declared good.
#[test]
fn it_asks_whether_it_can_read_each_schema_before_dumping() {
    let sh = deploy("pg-backup.sh");

    let ask = sh
        .find("has_schema_privilege")
        .expect("nothing checks whether the role can read the schemas");
    let dump = sh.find("pg_dump -Fc").expect("nothing dumps anything");
    assert!(
        ask < dump,
        "the privilege check runs after the dump, which is too late to stop one"
    );

    // And it must refuse, not warn.
    let after = &sh[ask..dump];
    assert!(
        after.contains("exit 1"),
        "the privilege check reports and carries on. An empty dump of a schema \
         this role cannot read exits 0 and weighs the same as a correct one."
    );
}

/// A comparison over zero schemas is not a pass.
///
/// The same rule the publish gate applies to `0 table(s) identical; 0 differ`.
/// Both halves need it: the server compares the dump against the live catalogue,
/// and this machine re-reads what the server recorded.
#[test]
fn a_comparison_over_no_schemas_is_refused_at_both_ends() {
    let sh = deploy("pg-backup.sh");

    assert!(
        sh.contains("nothing was compared. That is not a pass, it is a check"),
        "the server side does not refuse a comparison that covered nothing"
    );
    assert!(
        sh.contains("records no schema comparison, so nothing was checked."),
        "the local check does not refuse a manifest that records no comparison"
    );
    assert!(
        sh.matches("covered").count() > 5,
        "the covered-schema bookkeeping has gone; the vacuity guard has nothing \
         to count"
    );
}

/// A dump is identified by digest, because size cannot do it.
///
/// An empty dump and a correct dump of an empty schema are both 2,474 bytes.
/// Proven while writing this: appending one byte to a good dump left `size`
/// in the manifest matching and the digest not.
#[test]
fn the_dump_is_identified_by_digest_and_not_by_size() {
    let sh = deploy("pg-backup.sh");

    assert!(
        sh.contains("sha256sum backup/eqldb.dump"),
        "no digest is recorded"
    );
    assert!(
        sh.contains("is not the file the manifest describes"),
        "nothing compares the digest on disk against the one recorded"
    );
    // The byte-count comparison is about the *transfer*, and is not the check.
    assert!(
        sh.contains("bytes there and") && sh.contains("bytes here"),
        "nothing confirms the file that arrived is the size the server sent"
    );
}

/// The copy on the droplet is not a backup, and does not stay.
#[test]
fn the_server_side_copy_is_removed_once_this_machine_has_it() {
    let sh = deploy("pg-backup.sh");
    let rsync = sh
        .find("rsync -az \"$DEPLOY_HOST:$DEPLOY_DIR/backup/eqldb.dump\"")
        .expect("nothing fetches the dump");
    let rm = sh
        .find("rm -f $DEPLOY_DIR/backup/eqldb.dump")
        .expect("the dump is left on the same disk as the database it came from");
    assert!(
        rsync < rm,
        "the dump is deleted from the server before it is fetched"
    );
}

/// Its own tree, not a subdirectory of the other backup's.
///
/// `backup.sh` takes "the newest backup" as the newest *directory* under
/// `$BACKUP_DIR` and only rotates the ones carrying a `MANIFEST.txt`. A
/// `postgres/` directory in there would be chosen as the newest by `--check`
/// and never rotated: two bugs for one shared path.
#[test]
fn the_two_backup_trees_do_not_collide() {
    let pg = deploy("pg-backup.sh");
    let sqlite = deploy("backup.sh");

    assert!(
        sqlite.contains(r#"BACKUP_DIR="${BACKUP_DIR:-$HOME/eqldb-backups}""#),
        "backup.sh's default tree has moved; this test is comparing against a \
         path that no longer exists"
    );
    assert!(
        pg.contains(r#"PG_BACKUP_DIR="${PG_BACKUP_DIR:-$HOME/eqldb-pg-backups}""#),
        "pg-backup.sh's default tree has moved"
    );
    assert!(
        !pg.contains("$BACKUP_DIR/"),
        "pg-backup.sh writes inside backup.sh's tree, where its directories \
         will be picked up as backups by one script and ignored by the other"
    );
}

/// And the *remote* trees do not collide either, which is the half that bites
/// harder.
///
/// Both scripts source `deploy/deploy.env` and both read the same
/// `BACKUP_REMOTE_DIR` out of it, and both mirror with `rsync --delete`. So a
/// script that copies to the bare `$BACKUP_REMOTE_DIR/` does not merely share a
/// directory with the other — it *removes* everything the other put there,
/// every run, and the two timers take turns doing it. Nothing reports this: two
/// green backup logs a night, and one surviving tree.
///
/// Found on 4 September when `BACKUP_HOST` was set for the first time. Until
/// then both branches were dead code and the collision could not be observed.
#[test]
fn the_two_remote_backup_trees_do_not_collide() {
    for (name, sub) in [("backup.sh", "sqlite"), ("pg-backup.sh", "postgres")] {
        let sh = deploy(name);
        let rsync: Vec<&str> = sh
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("rsync ") && l.contains("$BACKUP_HOST:"))
            .collect();

        // A test that finds no rsync line is not a pass.
        assert_eq!(
            rsync.len(),
            1,
            "{name} has {} rsync lines to $BACKUP_HOST; this test expects the \
             one that takes the second copy",
            rsync.len()
        );
        assert!(
            rsync[0].contains(&format!("$BACKUP_REMOTE_DIR/{sub}/")),
            "{name} mirrors to a destination that is not \
             $BACKUP_REMOTE_DIR/{sub}/:\n  {}\n\
             Both scripts read BACKUP_REMOTE_DIR out of the same deploy.env and \
             both carry --delete, so each needs its own subdirectory under it.",
            rsync[0]
        );
    }
}

/// The second copy is read back, and by digest.
///
/// `rsync` exiting 0 says the transfer ran. It does not say the far end holds
/// the dump — and with `--delete` in the command, a wrong or empty source
/// *removes* the copy and still exits 0. `backup.sh` has counted the files that
/// arrived since it was written; this script trusted the exit code until
/// 4 September.
///
/// A file count would pass on a truncated dump. The manifest already carries a
/// sha256 and `check_local` has just verified the local file against it, so the
/// far end is asked for the same number: the thing, not a proxy for it.
#[test]
fn the_second_copy_is_verified_at_the_far_end() {
    let pg = deploy("pg-backup.sh");

    let (_, after) = pg
        .split_once("second copy")
        .expect("pg-backup.sh no longer has a second-copy section");

    assert!(
        after.contains("sha256sum") && after.contains("$BACKUP_HOST"),
        "pg-backup.sh does not read the far end back after copying to it, so a \
         copy that did not arrive reports as a backup that did"
    );
    assert!(
        after.contains(r#"[ "$local_sha" = "$remote_sha" ]"#),
        "pg-backup.sh reads a digest from $BACKUP_HOST but does not compare it \
         against the manifest's"
    );
}

/// The role the setup creates is the role the backup uses, and it can read
/// tables that do not exist yet.
///
/// `site` holds zero tables today. `GRANT SELECT ON ALL TABLES IN SCHEMA site`
/// therefore grants nothing, and the first table created there would be one the
/// backup role cannot read. That failure is loud — pg_dump exits 1 — but it
/// would be loud on the day accounts start working, which is the worst day for
/// it. `ALTER DEFAULT PRIVILEGES` is what settles it now instead.
#[test]
fn the_setup_grants_the_backup_role_tables_that_do_not_exist_yet() {
    let setup = deploy("postgres-setup.sh");
    let pg = deploy("pg-backup.sh");

    assert!(
        setup.contains("CREATE ROLE eqldb_backup LOGIN"),
        "no backup role is created"
    );
    assert!(
        setup.contains("GRANT USAGE ON SCHEMA $SCHEMA, site TO eqldb_backup"),
        "the backup role is not granted USAGE on both schemas"
    );
    assert!(
        setup.contains("ALTER DEFAULT PRIVILEGES FOR ROLE postgres IN SCHEMA site"),
        "nothing covers the site tables that do not exist yet, so the first \
         account table will be unreadable by the backup"
    );
    assert!(
        setup.contains("DEPLOY_BACKUP_DB="),
        "the setup does not print the variable pg-backup.sh reads"
    );
    assert!(
        pg.contains("DEPLOY_BACKUP_DB"),
        "pg-backup.sh does not read the variable the setup prints"
    );
    // And the two must not be the same credential as the site's.
    assert!(
        !pg.contains("DEPLOY_INGEST_DB"),
        "the backup uses the import's credential, which owns the schema it is \
         supposed to only read"
    );
}

/// A second run must not change a password.
///
/// `postgres-setup.sh` said "idempotent: every step is written so a second run
/// changes nothing" at the top while running `ALTER ROLE ... PASSWORD` on all
/// three roles unconditionally at the bottom. Re-running it on 3 September
/// rotated eqldb_web's password out from under the unit's EnvironmentFile and
/// the site answered 502 on every page until deploy.env was updated and
/// redeployed.
///
/// The comment was not describing the script. This is the part that describes
/// the script.
#[test]
fn a_second_setup_run_does_not_rotate_a_password() {
    let setup = deploy("postgres-setup.sh");

    for (i, line) in setup.lines().enumerate() {
        let t = line.trim_start();
        // A bare `ALTER ROLE ... PASSWORD` with nothing deciding whether it
        // runs. The guarded forms sit inside a `$( ... && echo ... )`.
        assert!(
            !(t.starts_with("ALTER ROLE") && t.contains("PASSWORD")),
            "postgres-setup.sh:{}: this sets a password on every run, including \
             runs made only to re-apply grants. The site holds the old one in \
             its EnvironmentFile and answers 502 on the next connection it \
             opens.\n    {}",
            i + 1,
            t
        );
    }

    // What replaced it: existence checked first, and a password set only for a
    // role this run creates.
    assert!(
        setup.contains("role_exists()"),
        "nothing asks which roles are already there"
    );
    for role in ["eqldb_web", "eqldb_ingest", "eqldb_backup"] {
        assert!(
            setup.contains(&format!("role_exists {role}")),
            "{role}'s existence is not checked before its password is decided"
        );
    }
    assert!(
        setup.contains("--rotate"),
        "there is no way to deliberately rotate, so the only way back is to \
         edit SQL by hand"
    );
    // And a rotation has to say what it costs, because it takes the site down.
    assert!(
        setup.contains("answer 502 on the next"),
        "--rotate does not warn that the running site is now holding a \
         credential that no longer works"
    );
}

/// The tables the site may write are the same ones in all three places.
///
/// They are named three times and have to agree: `eqldb_core::pg::
/// OVERLAY_TABLES` grants them on `game_next` inside `--pg-build`,
/// `postgres-setup.sh` grants them on today's `game`, and the readback at the
/// bottom of that script proves the grant landed. A table added to the Rust
/// constant and forgotten in the shell script works on every box that has
/// been published to since, and fails on the one that has not -- which is a
/// production box after a `postgres-setup.sh` run and before the next
/// publish. Exactly the shape of failure the readback was written for.
///
/// The negatives are checked too. `drops`, `spells` and `item_facts` are what
/// makes the grant an exception rather than a policy: a readback that only
/// asserted the writable ones would still pass after somebody replaced the whole thing
/// with `GRANT INSERT ON ALL TABLES`.
/// The tables a promote writes that are *not* overlay tables.
///
/// The test above walks `pg::OVERLAY_TABLES`, which is the list
/// `promote_overlay` clears and lays again. `item_expansion` is neither:
/// `stamp_new_items` writes it once per batch, after the readings land, to
/// record when an item first appeared and when it stopped being a bare name.
/// So it was outside every check here and outside the grant, and stayed that
/// way until a promote on eqldb-dev said *the readings landed and the arrival
/// dates did not*.
///
/// The failure it guards is the quiet kind. Missing the privilege does not
/// stop the promote or spoil the item's page -- it leaves the item absent
/// from "recently added" and from every other list that asks when it arrived,
/// which is the shape of a promote nobody notices only half worked.
///
/// Kept as its own list rather than folded into `OVERLAY_TABLES`, because
/// putting it there would be a lie the other test acts on: `clear_overlay`
/// would then delete arrival dates on every promote.
#[test]
fn the_tables_a_promote_writes_outside_the_overlay_are_granted_too() {
    let setup = deploy("postgres-setup.sh");
    assert!(
        setup.contains("ON $SCHEMA.item_expansion TO eqldb_web"),
        "postgres-setup.sh never grants eqldb_web anything on item_expansion, \
         so a release lands the reading and cannot date it"
    );
    // And --pg-build, which is what a rebuild's new schema gets. Granting it
    // only in the setup script covered the live schema and no schema built
    // after it: the rebuild rehearsed on 23 Sep laid 571 readings into
    // game_next and could date none of them.
    let pg = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../eqldb-core/src/pg.rs"),
    )
    .expect("eqldb-core/src/pg.rs");
    assert!(
        pg.contains(r#"pub const STAMPED_BY_THE_SITE: [&str; 1] = ["item_expansion"];"#)
            && pg.contains("named(&STAMPED_BY_THE_SITE)"),
        "--pg-build does not grant item_expansion on the schema it builds, so \
         the first promote into a rebuilt schema cannot date a reading"
    );
}

#[test]
fn the_writable_tables_agree_across_the_grant_the_setup_and_the_readback() {
    let setup = deploy("postgres-setup.sh");
    let pg = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../eqldb-core/src/pg.rs"),
    )
    .expect("eqldb-core/src/pg.rs");

    // Eighteen since 13 Nov 2026, when `book_pages`, `book_tags` and
    // `book_recipes` joined for the book editor; fifteen from 8 Sep. The last four are the accepted item readings,
    // which the site releases through `promote_item` -- the only overlay
    // tables written under a real contributor's name rather than a reserved
    // one, and the reason `item_facts` appears in the negatives below with
    // DELETE and not INSERT.
    let overlay = [
        "published",
        "item_flags",
        "recipes",
        "recipe_components",
        "raids",
        "raid_encounters",
        "quests",
        "quest_items",
        "item_icons",
        "markers",
        "npc_notes",
        "book_pages",
        "book_tags",
        "book_recipes",
        "item_facts",
        "item_facts_stats",
        "item_augments",
        "item_effects",
    ];

    // The Rust constant, read as text rather than linked: this test is about
    // three files saying the same thing, and importing one of them would make
    // it about two.
    let start = pg
        .find("pub const OVERLAY_TABLES")
        .expect("pg.rs has no OVERLAY_TABLES");
    let block = &pg[start..start + pg[start..].find("];").expect("unterminated") + 2];
    for t in overlay {
        assert!(
            block.contains(&format!("\"{t}\"")),
            "eqldb_core::pg::OVERLAY_TABLES does not name {t}"
        );
    }
    assert_eq!(
        block.matches('"').count() / 2,
        overlay.len(),
        "OVERLAY_TABLES names something this test does not: {block}"
    );

    // The grant in the setup script, and the readback row that proves it.
    for t in overlay {
        assert!(
            setup.contains(&format!("$SCHEMA.{t}")),
            "postgres-setup.sh never grants eqldb_web anything on {t}, so the \
             site cannot write it until the next publish re-grants it"
        );
        assert!(
            setup.contains(&format!("eqldb_web\ttable\t$SCHEMA.{t}\t")),
            "nothing in the readback checks eqldb_web's write on {t}, so a \
             grant that silently failed would still print 'all privileges are \
             as intended'"
        );
    }

    // And the rows that say it is an exception.
    for (table, priv_) in [
        ("drops", "INSERT"),
        ("spells", "UPDATE"),
        ("item_facts", "DELETE"),
    ] {
        assert!(
            setup.contains(&format!("eqldb_web\ttable\t$SCHEMA.{table}\t{priv_}\tf\t")),
            "the readback does not check that eqldb_web CANNOT {priv_} {table}. \
             Without that row, replacing the named grant with ALL TABLES passes \
             this script's own check."
        );
    }

    // The readback has to know how to ask about a table at all.
    assert!(
        setup.contains("has_table_privilege("),
        "the readback rows name tables and the loop has no branch that asks \
         about one, so every table row reads as a database privilege"
    );
}

/// The shrink guard compares the copy with the overlay already in it.
///
/// The overlay -- stated recipes, raids, quests, NPC notes, accepted item
/// readings, icon picks, marks and flags -- has its source in `site` on the
/// target box, and is in the live schema and never in the copy. The first
/// version left those rows out of the comparison by naming tables and a
/// contributor, and the list was short: rehearsed against production, it read
/// 180 icon picks and an accepted reading's stat as rows the copy had lost
/// and refused. Before that, a guard that knew the recipes but not the
/// contributor's spelling refused every publish after the first on the dev
/// box -- 328 recipes live against 164 incoming.
///
/// So the overlay is laid into the new schema first, by the same
/// `--promote-content` the site uses, and the comparison is whole-table on
/// both sides with nothing to keep in step.
#[test]
fn the_shrink_guard_compares_with_the_overlay_laid_in() {
    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/pg-copy-remote.sh"),
    )
    .expect("deploy/pg-copy-remote.sh");

    let lay = sh
        .find(r#"EQLDB_PG_SCHEMA="$next" ./bin/eqldb-web --promote-content"#)
        .expect("the overlay is not laid into the new schema before it is compared");
    let readback = sh.find(r#""read-back""#).expect("no read-back");
    let shrink = sh
        .find(r#""$smaller" "shrink comparison"#)
        .expect("no shrink comparison");
    assert!(
        readback < lay && lay < shrink,
        "the overlay goes in after the read-back, which compares against the \
         files, and before the shrink comparison, which compares against the \
         live schema that already carries it"
    );
    assert!(
        sh.contains(r#"was=$(q -c "SELECT count(*) FROM $schema.\"$t\"")"#)
            && sh.contains(r#"now=$(q -c "SELECT count(*) FROM $next.\"$t\"")"#),
        "the shrink comparison counts whole tables on both sides"
    );
    // A failed lay is not a comparison with a missing overlay: it would read
    // every overlay row as lost, or worse, pass because nothing was.
    let after = &sh[lay..shrink];
    assert!(
        after.contains("exit 1"),
        "a failure to lay the overlay into the new schema must stop the copy"
    );
}

/// A rebuilt schema keeps every role that could read the one it replaces.
///
/// `--pg-build` grants USAGE to the site's role alone. Production's `game`
/// also lets `eqldb_backup` in, by a grant made by hand, so the first promote
/// would have locked the nightly dump out of the whole schema -- found on
/// 23 Sep by reading the ACLs of `game_old`, which a build had made, beside
/// `game`, which a person had.
#[test]
fn a_rebuilt_schema_keeps_the_readers_of_the_live_one() {
    let sh = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/pg-copy-remote.sh"),
    )
    .expect("deploy/pg-copy-remote.sh");
    let build = sh.find("--pg-build \"$next\"").expect("no build");
    let grant = sh
        .find(r#"GRANT USAGE ON SCHEMA $next TO $r"#)
        .expect("the live schema's readers are not granted the new one");
    assert!(
        sh.contains("GRANT SELECT ON ALL SEQUENCES IN SCHEMA $next TO $r"),
        "the readers are not granted the sequences, which no default privilege covers"
    );
    assert!(
        sh.contains("has_sequence_privilege('$r', c.oid, 'SELECT')"),
        "the check asks about tables and not sequences -- the one pg-backup refused on"
    );
    let check = sh
        .find("has_table_privilege('$r', c.oid, 'SELECT')")
        .expect("nothing asks whether each reader can read every table");
    let load = sh.find("\\copy $next").expect("no load");
    assert!(
        build < grant && grant < check && check < load,
        "grant and check, after the build and before the load"
    );
    assert!(
        sh[check..load].contains("exit 1"),
        "a reader locked out must stop the copy"
    );
}
