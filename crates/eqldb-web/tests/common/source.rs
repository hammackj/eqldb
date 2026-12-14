//! The web crate's handler code, as text, for the tests that read it.
//!
//! Several tests prove a property by reading the source: that every upload
//! handler takes a slot before it works, that a gate is called, that a route
//! is in the fail2ban jail. They read `src/main.rs`, which was right while
//! every handler lived there. EQLDB-204 moved handlers into modules beside
//! it, and a test still reading `main.rs` alone would find nothing to check
//! and -- for the ones written as "every handler that does X also does Y" --
//! pass on an empty set.
//!
//! So this reads every top-level `src/*.rs` that holds handler code: all of
//! them but `api.rs`, `style.rs` and `views.rs`, which never lived in
//! `main.rs` and are not what these tests are about. A new module is covered
//! the day it is added, with no list to keep. The modules come first and
//! `main.rs` last, so a test that slices "everything before `mod
//! overlay_tests`" still sees the moved code.
//!
//! `pub(crate) ` is taken off the start of each line. Moving an item out of
//! `main.rs` is what adds it, and several tests find the end of a function
//! by the next `\nasync fn ` -- which a `pub(crate) async fn` would not
//! match, so the slice would run on to the end of the file and the
//! assertion inside it would be checking everything.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

const NOT_HANDLER_CODE: &[&str] = &["api.rs", "style.rs", "views.rs"];

fn files() -> Vec<PathBuf> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&src)
        .unwrap_or_else(|e| panic!("reading {}: {e}", src.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .filter(|p| {
            let name = p.file_name().unwrap().to_str().unwrap();
            name != "main.rs" && !NOT_HANDLER_CODE.contains(&name)
        })
        .collect();
    out.sort();
    out.push(src.join("main.rs"));
    out
}

fn read(p: &Path) -> String {
    let text =
        std::fs::read_to_string(p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()));
    format!("\n{text}").replace("\npub(crate) ", "\n")
}

/// Every handler file, whole, tests included.
pub fn whole() -> String {
    files().iter().map(|p| read(p)).collect()
}

/// Every handler file with its tests cut off.
///
/// A test that greps a file it is written in finds its own assertion, so
/// each file is cut at its first column-zero `#[cfg(test)]`. Column zero,
/// because an inner item can carry one and cutting there would leave nothing.
pub fn code() -> String {
    files()
        .iter()
        .map(|p| {
            let t = read(p);
            match t.find("\n#[cfg(test)]") {
                Some(end) => t[..end].to_string(),
                None => t,
            }
        })
        .collect()
}

/// The files read, for a test that wants to say which.
pub fn names() -> Vec<String> {
    files()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}
