//! A bundle's file and its catalogue row arrive together or not at all
//! (EQLDB-311).

use crate::uploads::{admit_bundle, place};
use eqldb_core::store::UploadedBundle;
use eqldb_core::uploads::UploadState;

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("eqldb-admit-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn bundle(id: &str, bytes: u64) -> UploadedBundle {
    UploadedBundle {
        bundle_id: id.into(),
        bytes,
        received: 1,
        generator: "test".into(),
        generated_at: 1,
        sent_by: "someone".into(),
        ingested_at: 0,
    }
}

/// A file a failed admission left at the bundle's path, with no row, used to
/// count as already held and was admitted free: on the disk, in no count.
#[test]
fn a_file_with_no_row_is_charged_like_any_new_bundle() {
    let d = dir("orphan");
    let s = UploadState::in_memory().unwrap();
    let to = d.join("b.json");
    std::fs::write(&to, b"left behind").unwrap();
    let from = d.join("b.tmp");
    std::fs::write(&from, b"left behind").unwrap();

    let got = admit_bundle(&s, "someone", &bundle("b", 100), &from, &to, 50).unwrap();
    assert!(got.is_none(), "100 bytes against a limit of 50 is refused");
    assert_eq!(s.held_bytes("someone").unwrap(), 0);

    let got = admit_bundle(&s, "someone", &bundle("b", 100), &from, &to, 1_000).unwrap();
    assert!(got.is_some());
    assert_eq!(s.held_bytes("someone").unwrap(), 100);
    // Held now, so a re-send is free.
    std::fs::write(&from, b"left behind").unwrap();
    let got = admit_bundle(&s, "someone", &bundle("b", 100), &from, &to, 100).unwrap();
    assert!(
        got.is_some(),
        "a re-send of a catalogued bundle costs nothing"
    );
}

/// When the row cannot be written the rename is taken back, but only for a
/// file this request put there.
#[test]
fn a_failed_record_takes_back_only_a_fresh_file() {
    let d = dir("failed");
    let from = d.join("x.tmp");
    let to = d.join("x.json");
    std::fs::write(&from, b"x").unwrap();
    let r = place(&from, &to, true, || anyhow::bail!("no row"));
    assert!(r.is_err());
    assert!(!to.exists(), "a fresh file with no row is removed");

    std::fs::write(&from, b"x").unwrap();
    std::fs::write(&to, b"x").unwrap();
    let r = place(&from, &to, false, || anyhow::bail!("no row"));
    assert!(r.is_err());
    assert!(to.exists(), "a held upload survives a failed re-send");
}

/// Uploads streaming at once share one disk budget, reserved chunk by chunk
/// and released when the request lets go of its file (EQLDB-300).
#[test]
fn uploads_in_flight_share_one_staging_budget() {
    use crate::uploads::{stream_to_file_within, UploadError};
    use std::sync::atomic::{AtomicU64, Ordering};
    static POOL: AtomicU64 = AtomicU64::new(0);
    let d = dir("staging");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let body = |n: usize| axum::body::Body::from(vec![7u8; n]);
        let (n, first) = stream_to_file_within(body(60), &d.join("a"), 1_000, &POOL, 100)
            .await
            .ok()
            .unwrap();
        assert_eq!(n, 60);
        assert_eq!(POOL.load(Ordering::Acquire), 60);

        let second = stream_to_file_within(body(60), &d.join("b"), 1_000, &POOL, 100).await;
        assert!(
            matches!(second, Err(UploadError::Busy)),
            "60 more against 60 held and a budget of 100"
        );
        assert_eq!(POOL.load(Ordering::Acquire), 60, "a refusal holds nothing");

        // Too big for its own limit: refused, and releases what it took.
        let big = stream_to_file_within(body(30), &d.join("c"), 10, &POOL, 100).await;
        assert!(matches!(big, Err(UploadError::TooBig)));
        assert_eq!(POOL.load(Ordering::Acquire), 60);

        drop(first);
        assert_eq!(POOL.load(Ordering::Acquire), 0);
        let (_, again) = stream_to_file_within(body(60), &d.join("b"), 1_000, &POOL, 100)
            .await
            .ok()
            .unwrap();
        drop(again);
    });
}

/// A request waiting on the upload state's lock does not hold its worker
/// thread: an unrelated request scheduled on the same one still finishes
/// (EQLDB-301). One worker, so there is nowhere else for it to run, and the
/// watch is kept on a plain thread because a stalled worker stalls tokio's
/// timers with it.
#[test]
fn a_wait_for_the_upload_state_does_not_stall_other_requests() {
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let lock = Arc::new(Mutex::new(()));
    let held = lock.lock().unwrap();
    let (tx, rx) = mpsc::channel();
    let l = lock.clone();
    rt.spawn(async move {
        let waiter = tokio::spawn(async move { crate::uploads::locked(&l, |_| Ok(())) });
        tokio::task::yield_now().await;
        let other = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
        });
        other.await.unwrap();
        tx.send(()).unwrap();
        waiter.await.unwrap().unwrap();
    });
    let finished = rx.recv_timeout(Duration::from_secs(3));
    drop(held);
    rt.shutdown_timeout(Duration::from_secs(5));
    assert!(
        finished.is_ok(),
        "an unrelated request did not finish while another waited on the lock"
    );
}
