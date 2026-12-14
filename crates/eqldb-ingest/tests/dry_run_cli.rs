//! The built binary, not the helper (EQLDB-290).
//!
//! `dry_run_refusal` has a unit test, but it is handed a ready-made flag list;
//! an argument-parsing or dispatch change that stopped calling it would pass
//! that test and save a token again (EQLDB-282). This runs `eqldb-ingest` as a
//! person would, against a fresh directory and no database.

use std::process::Command;

#[test]
fn issue_token_with_dry_run_is_refused_and_writes_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "eqldb-ingest-dry-run-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_eqldb-ingest"))
        .args(["--uploads-dir"])
        .arg(&dir)
        .args(["--issue-token", "review", "--dry-run"])
        .env_remove("EQLDB_DATABASE")
        .env_remove("EQLDB_UPLOADS")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();

    assert!(!out.status.success(), "exit 0; stderr: {stderr}");
    // The refusal itself, not some later failure: with no database the
    // command would also exit non-zero, for a reason that says nothing
    // about --dry-run.
    assert!(
        stderr.contains("--dry-run cannot be honoured with --issue-token"),
        "not refused as a dry run: {stderr}"
    );
    assert!(left.is_empty(), "wrote {left:?}");
}
