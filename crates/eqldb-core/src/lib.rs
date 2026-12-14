//! Shared guts of eqldb: the contribution format, the site database, and the
//! handful of formatters both the web pages and the command-line tools need.
//!
//! The domain model deliberately lives elsewhere. Recipes, creature profiles,
//! zone modes and the game tag are `eqlparser-core` types, used here directly
//! rather than restated, so there is exactly one definition of what a recipe
//! is and no way for the parser and the site to drift apart.

pub mod aa;
pub mod bundle_check;
pub use bundle_check::check_bundle;
/// The contribution bundle format.
///
/// Re-exported rather than defined here. The bundle is the contract *between*
/// the parser that produces one and the site that ingests it, so it lives in
/// the crate both sides already depend on — `eqlparser-core`. Defining it here
/// meant the producer had to depend on the consumer, which is the wrong way
/// round and is why the parse had to be re-implemented on this side to avoid
/// it.
///
/// Every `eqldb_core::bundle::…` path keeps working.
pub use eqlparser_core::bundle;
pub mod fmt;
pub mod history;
pub mod items;
pub mod logread;
pub mod logscan;
/// The site database on PostgreSQL: connect, build a schema, and give a test
/// a throwaway one. The foundation the port stands on; `store` still speaks
/// SQLite until its call sites move across.
pub mod pg;
pub mod quests;
/// One window read off a screenshot, on its way to a person: the wire
/// format `ocr/push.py` posts and the review queue renders.
pub mod reading;
/// Accounts, sessions and roles, in the one schema a publish cannot reach.
///
/// The other half of the game/site split: `store` is derived from the
/// bundles and rebuilt by every publish, and nothing in here is derived at
/// all.
pub mod site;
pub mod slug;
pub mod spells;
pub mod store;
pub mod uploads;

pub use aa::{aa_key, Agreement, RankRow};
pub use bundle::{Bundle, DropRow, KillRow, LogSource, VendorRow, BUNDLE_VERSION};
pub use reading::Reading;
pub use slug::slug;

/// Lower-case hex, two digits a byte: how every digest here is written down.
///
/// sha2 0.10's output formatted itself with `{:x}`; 0.11's does not, so the
/// fifteen places that wrote `format!("{:x}", h.finalize())` come here
/// instead. The output is the same string -- `digest_known_answers` pins that
/// against values recorded under 0.10, because a token digest, a session, an
/// item id and a log key are all stored and all keys (EQLDB-256).
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}
pub use store::{recipe_id, Store};

/// Every stored digest, pinned to what it was under sha2 0.10.
///
/// These are not hashes of anything in particular -- they are ids. A token's
/// digest is what `site.tokens` holds, a session's is the cookie's row, an
/// item, creature or recipe id is a key other tables point at, and a log's is
/// how an upload is recognised again. A dependency bump that changed one
/// byte of any of them would orphan every stored row while every test that
/// only computes-then-compares stayed green. Recorded once, on the old
/// version, and asserted on every one since (EQLDB-256).
#[cfg(test)]
mod digest_known_answers {
    #[test]
    fn stored_digests_are_byte_identical_across_versions() {
        let recipe: eqlparser_core::recipe::Recipe = serde_json::from_str(
            r#"{"product":"Adrenaline Tap","skill":"Alchemy","trivial":31,
                "containers":["Medicine Bag"],
                "components":[{"item":"Bandages","qty":2},{"item":"Rat Ears","qty":1}]}"#,
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("eqldb-kat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("log.txt");
        let body: Vec<u8> = (0..5000u32)
            .flat_map(|i| format!("[Thu Aug 20 12:00:00 2026] line {i}\n").into_bytes())
            .collect();
        std::fs::write(&f, &body).unwrap();
        let (fp_key, fp_whole, fp_len) = crate::uploads::fingerprint(&f).unwrap();

        let got = [
            ("token_digest", crate::store::token_digest("tok-123")),
            ("session_digest", crate::site::session_digest("sess-456")),
            ("item_id", crate::store::item_id("Fine Steel Long Sword")),
            ("npc_id", crate::store::npc_id("a decaying skeleton")),
            ("recipe_id", crate::store::recipe_id(&recipe)),
            ("log_key", crate::uploads::log_key(&body)),
            ("digest", crate::uploads::digest(&body)),
            ("digest_whole", crate::uploads::digest_whole(&f).unwrap().0),
            ("fingerprint.key", fp_key),
            ("fingerprint.whole", fp_whole),
            (
                "prefix_digest",
                crate::uploads::prefix_digest(&f, 1000).unwrap(),
            ),
        ];
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(fp_len, body.len() as u64);

        // Recorded under sha2 0.10.9 on 12 Nov 2026. token_digest checked by
        // hand: printf 'eqldb-token-v1\\0tok-123' | sha256sum.
        let want: &[(&str, &str)] = &[
            (
                "token_digest",
                "be00573ac308989626e2d9870c9feb370b455f2c686e24441d707621be190696",
            ),
            (
                "session_digest",
                "4e711ed6bba430e718986b590fddc45547f8a79424bee1510c16e3c0115124fc",
            ),
            ("item_id", "d4bd30f0f34e0551"),
            ("npc_id", "74bcb18e3b1c6360"),
            ("recipe_id", "fadf71825c1f95f1"),
            (
                "log_key",
                "e74133d4431919c8c9365dde72e25e00f2e4aa28874794a77f3913c061a2d9f9",
            ),
            (
                "digest",
                "551a1db0f5b9962823b302ab6f4db330c0225c523e8d16b1c4652a0c9bd515a9",
            ),
            (
                "digest_whole",
                "551a1db0f5b9962823b302ab6f4db330c0225c523e8d16b1c4652a0c9bd515a9",
            ),
            (
                "fingerprint.key",
                "e74133d4431919c8c9365dde72e25e00f2e4aa28874794a77f3913c061a2d9f9",
            ),
            (
                "fingerprint.whole",
                "551a1db0f5b9962823b302ab6f4db330c0225c523e8d16b1c4652a0c9bd515a9",
            ),
            (
                "prefix_digest",
                "202399ce5919d007d0cd35efcff3f7caf64df6366b3e12416d92307566667170",
            ),
        ];
        for ((name, value), (wname, wvalue)) in got.iter().zip(want) {
            assert_eq!(name, wname);
            assert_eq!(
                value, wvalue,
                "{name} changed: every stored {name} is orphaned"
            );
        }
        assert_eq!(want.len(), got.len(), "a recorded value is missing");
    }
}
