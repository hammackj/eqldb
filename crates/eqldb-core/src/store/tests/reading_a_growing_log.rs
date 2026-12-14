use super::*;
use std::io::Write;

const GATE: &str = "[Tue Jul 28 15:03:13 2026] You have been granted the following spell: Gate.\n\
[Tue Jul 28 15:03:13 2026] You have gained a level! Welcome to level 4!\n";
const SOW: &str =
    "[Tue Jul 28 16:03:13 2026] You have been granted the following spell: Spirit of Wolf.\n\
[Tue Jul 28 16:03:13 2026] You have gained a level! Welcome to level 5!\n";

fn log(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("eqldb-growing-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("eqlog_Someone_legends.txt");
    let _ = std::fs::remove_file(&p);
    p
}

fn append(p: &std::path::Path, s: &str) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .unwrap();
    f.write_all(s.as_bytes()).unwrap();
}

fn filler(bytes: usize) -> String {
    let line = "[Tue Jul 28 15:30:00 2026] You say, 'still here'\n";
    line.repeat(bytes / line.len() + 1)
}

fn observations(s: &Store, spell: &str) -> i64 {
    s.conn
        .query_row(
            "SELECT COALESCE(SUM(observations), 0)::BIGINT FROM spell_grants
              WHERE contributor = 'someone' AND spell = $1",
            &params![spell],
            |r| r.get(0),
        )
        .unwrap()
}

fn progress_rows(s: &Store) -> i64 {
    s.conn
        .query_row(
            "SELECT COUNT(*) FROM log_progress WHERE contributor = 'someone'",
            &[],
            |r| r.get(0),
        )
        .unwrap()
}

/// Every append to a short log moves its key, and each read used to start
/// from byte zero and count every grant again.
#[test]
fn a_short_log_read_as_it_grows_counts_each_grant_once() {
    let mut s = Store::scratch().unwrap();
    let p = log("short");
    append(&p, GATE);
    s.read_log(&p, "someone", 1).unwrap();
    append(&p, SOW);
    let r = s.read_log(&p, "someone", 2).unwrap();
    assert_eq!(r.grants, 1, "only Spirit of Wolf is new");
    // Past the key prefix: the key moves for the last time.
    append(&p, &filler(crate::uploads::KEY_PREFIX));
    s.read_log(&p, "someone", 3).unwrap();
    append(&p, GATE);
    s.read_log(&p, "someone", 4).unwrap();
    s.read_log(&p, "someone", 5).unwrap();

    assert_eq!(
        observations(&s, "Gate"),
        2,
        "read once, then granted once more"
    );
    assert_eq!(observations(&s, "Spirit of Wolf"), 1);
    assert_eq!(
        progress_rows(&s),
        1,
        "one log, one row, under its newest key"
    );
}

/// An older, shorter copy of a log has nothing new, and reading it must not
/// rewrite the stored digest to the short span, which would make the full
/// copy look edited the next time it is read.
#[test]
fn a_shorter_copy_leaves_the_progress_alone() {
    let mut s = Store::scratch().unwrap();
    let p = log("shorter");
    append(&p, &filler(crate::uploads::KEY_PREFIX));
    append(&p, GATE);
    append(&p, SOW);
    s.read_log(&p, "someone", 1).unwrap();
    let full = std::fs::read(&p).unwrap();

    std::fs::write(&p, &full[..full.len() - SOW.len()]).unwrap();
    let r = s.read_log(&p, "someone", 2).unwrap();
    assert_eq!(r.read, 0);

    std::fs::write(&p, &full).unwrap();
    append(&p, GATE);
    s.read_log(&p, "someone", 3)
        .expect("the full copy is still an append");
    assert_eq!(observations(&s, "Gate"), 2);
    assert_eq!(observations(&s, "Spirit of Wolf"), 1);
}
