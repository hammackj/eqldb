//! Two things about `tools/check-counts.py` that nothing else would notice.
//!
//! That file is the project's independent count: it asks the site and the
//! database the same question separately and exits non-zero when the answers
//! differ. Nothing runs it. No test calls it, no CI step does, and it needs a
//! server on :8788 to say anything at all — so it is run by hand, when
//! somebody remembers.
//!
//! That is the whole reason these two tests exist. On 3 September at 01:11,
//! `drop_zones` was retired — deliberately, by a migration that proved the
//! table said nothing `drop_places` does not. Three queries in check-counts
//! still named it. The next run died with `no such table: drop_zones` on its
//! second group of checks, and because nothing runs it, that went unnoticed
//! for ten commits and about twenty hours, including the two that built the
//! publish path.
//!
//! Neither test runs check-counts. They read it as text, which is the only
//! thing a cargo test can do for a tool with a server dependency, and they
//! cover the two ways it goes quiet: naming a table that no longer exists,
//! and answering an exception with a pass.

use std::collections::BTreeSet;
use std::path::PathBuf;

fn repo(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
}

/// The identifier after each `FROM` or `JOIN`, where one is a table name.
///
/// Deliberately dumb: uppercase keyword, then the next token, trimmed of the
/// punctuation SQL embedded in Python collects — quotes, parentheses,
/// semicolons. `FROM (SELECT ...` yields a token starting with `(`, which is
/// not an identifier and is dropped, and an alias (`FROM drops d`) is never
/// the token taken. A subquery aliased with a bare name would be a false
/// positive; there are none today, and one would fail loudly here rather
/// than quietly there.
fn tables_named(src: &str) -> BTreeSet<String> {
    let toks: Vec<&str> = src.split_whitespace().collect();
    let mut out = BTreeSet::new();
    for w in toks.windows(2) {
        if w[0] != "FROM" && w[0] != "JOIN" {
            continue;
        }
        let name: String = w[1]
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if name.len() > 1 && w[1].starts_with(|c: char| c.is_ascii_lowercase()) {
            out.insert(name);
        }
    }
    out
}

/// Every table the schema builds, from the PostgreSQL definition.
///
/// `schema.pg.sql` rather than `store/schema.rs` because it is the complete
/// list — 73 tables, the number the live `game` schema holds — where the Rust
/// one builds 62 and leaves the patch, achievement and catalogue tables to
/// their own importers. A check-counts query may name any of them.
fn tables_built() -> BTreeSet<String> {
    let sql = repo("crates/eqldb-core/schema.pg.sql");
    let toks: Vec<&str> = sql.split_whitespace().collect();
    let mut out = BTreeSet::new();
    for i in 0..toks.len().saturating_sub(2) {
        if toks[i] != "CREATE" || toks[i + 1] != "TABLE" {
            continue;
        }
        let mut j = i + 2;
        // `CREATE TABLE IF NOT EXISTS foo`
        if toks[j..].starts_with(&["IF", "NOT", "EXISTS"]) {
            j += 3;
        }
        let name: String = toks[j]
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if !name.is_empty() {
            out.insert(name);
        }
    }
    out
}

/// A retired table leaves this file naming something that is not there.
///
/// This is the test that would have caught `drop_zones` in the commit that
/// retired it, instead of twenty hours later. It costs one read of two files
/// and needs no database and no server, which is the point: the tool it
/// guards needs both.
#[test]
fn every_table_check_counts_names_is_one_the_schema_builds() {
    let named = tables_named(&repo("tools/check-counts.py"));
    let built = tables_built();

    assert!(
        built.len() > 60,
        "schema.pg.sql parsed to {} table(s), which is not the schema — this test \
         is reading the wrong thing and would pass on anything",
        built.len()
    );
    assert!(
        named.len() > 20,
        "check-counts.py parsed to {} table name(s). It queries far more than \
         that, so the scan is broken and this test proves nothing.",
        named.len()
    );

    let missing: Vec<&String> = named.difference(&built).collect();
    assert!(
        missing.is_empty(),
        "tools/check-counts.py queries {missing:?}, which schema.pg.sql does not \
         build. A retired table does not fail at compile time; it fails the next \
         time somebody runs check-counts, and nothing runs check-counts."
    );
}

/// An exception that reports a pass is the failure this project keeps finding.
///
/// Thirteen blocks in check-counts ended
///
///     c.add(name, True, f"not checked ({e})")
///
/// so any error inside them — a renamed column, a page that stopped carrying
/// a section, a typo — printed `ok` and exited 0. Proven rather than assumed:
/// pointing one of those queries at a table that does not exist still printed
/// `ok  items: an SV Void row equals the item's grade` and `38/38 agree`.
/// They now call `c.broke`, which fails and is counted separately.
#[test]
fn an_exception_does_not_report_a_pass() {
    let py = repo("tools/check-counts.py");

    // The old shape took two forms — all on one line, and broken after the
    // `True,` — so each call is read together with the line under it.
    //
    // Anchored on a line that *starts* with `c.add(`, not one that merely
    // contains it, because the docstring on `broke` quotes the old shape in
    // order to explain it. A test that cannot tell a call from a description
    // of a call fails on the comment that documents the fix, which is what
    // the first run of this did.
    let lines: Vec<&str> = py.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("c.add(") {
            continue;
        }
        let call = format!("{line} {}", lines.get(i + 1).copied().unwrap_or(""));
        assert!(
            !(call.contains(", True,") && call.contains("not checked")),
            "tools/check-counts.py:{}: an exception handler answers with a pass. \
             Use c.broke(name, e).\n    {}",
            i + 1,
            line.trim()
        );
    }

    // And the replacement is really there, doing what its name says.
    assert!(
        py.contains("def broke(self, name, exc):"),
        "check-counts.py has no c.broke — the handlers have nowhere honest to go"
    );
    assert!(
        py.contains(r#"self.rows.append((name, False, str(exc), "did not run"))"#),
        "c.broke must record a failure. A third outcome that still counts as a \
         pass is the bug it was written to remove."
    );
    assert!(
        py.matches("c.broke(").count() >= 13,
        "only {} call(s) to c.broke; there were 13 handlers that turned an \
         exception into a pass",
        py.matches("c.broke(").count()
    );

    // The run has to end non-zero when one of them fires, which is a
    // property of `failed`, not of `broke`.
    assert!(
        py.contains(r#"return [r for r in self.rows if not r[1]]"#),
        "Check.failed must include the rows c.broke appends, or a check that \
         did not run exits 0 after all"
    );
}
