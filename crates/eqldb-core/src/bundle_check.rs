//! What a bundle must satisfy before anything reads its rows.
//!
//! One routine, called by the upload endpoint before a bundle is stored and
//! by the ingest before anything is written, so the two cannot disagree
//! about what is admissible (EQLDB-320, EQLDB-309).

use anyhow::Result;

use crate::Bundle;

/// The format version, and every count in range for a SQL `BIGINT`.
///
/// The bundle's counters are `u64`; the columns they land in are `BIGINT`,
/// and the ingest writes them with `as i64`. A value above `i64::MAX` wraps
/// to a negative count without an error, so it is refused here, once, for
/// every field at once rather than at each of forty casts. Walked through the
/// serialised form because the bundle type belongs to the parser crate and a
/// field added there is covered without a line here.
pub fn check_bundle(bundle: &Bundle) -> Result<()> {
    bundle.check_version()?;
    let v = serde_json::to_value(bundle)?;
    if let Some(at) = too_big(&v, &mut String::new()) {
        anyhow::bail!(
            "{at} is larger than a database count can hold ({} at most); \
             the bundle is refused rather than stored as a negative number",
            i64::MAX
        );
    }
    Ok(())
}

/// The path of the first number above `i64::MAX`, if any.
fn too_big(v: &serde_json::Value, path: &mut String) -> Option<String> {
    match v {
        serde_json::Value::Number(n) => n
            .as_u64()
            .is_some_and(|u| u > i64::MAX as u64)
            .then(|| path.clone()),
        serde_json::Value::Array(xs) => xs.iter().enumerate().find_map(|(i, x)| {
            let len = path.len();
            path.push_str(&format!("[{i}]"));
            let hit = too_big(x, path);
            path.truncate(len);
            hit
        }),
        serde_json::Value::Object(m) => m.iter().find_map(|(k, x)| {
            let len = path.len();
            path.push('.');
            path.push_str(k);
            let hit = too_big(x, path);
            path.truncate(len);
            hit
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sides of the signed limit (EQLDB-309).
    #[test]
    fn a_count_past_bigint_is_refused_and_one_at_it_is_not() {
        let mut b = crate::store::tests::ingest::bundle_with("Hammackj", i64::MAX as u64, 1);
        check_bundle(&b).expect("i64::MAX is a count a BIGINT holds");

        b.drops[0].looted = i64::MAX as u64 + 1;
        let e = check_bundle(&b).expect_err("a count that wraps negative was admitted");
        assert!(format!("{e:#}").contains("looted"), "{e:#}");
    }

    #[test]
    fn a_version_ingest_cannot_read_is_refused() {
        let mut b = crate::store::tests::ingest::bundle_with("Hammackj", 1, 1);
        b.bundle_version = crate::BUNDLE_VERSION + 1;
        assert!(check_bundle(&b).is_err());
    }
}
