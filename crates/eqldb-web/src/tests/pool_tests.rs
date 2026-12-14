use super::{PoolSaturated, Pooled, Slots};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// A stand-in connection. The pool does not care what one is; what is
/// under test is the accounting around it.
#[derive(Debug)]
struct Conn(usize);

impl Pooled for Conn {
    fn is_usable(&self) -> bool {
        // The dead ones say so by their number; see the test below.
        self.0 != DEAD
    }
}

/// A `Conn` numbered this pretends the server hung up on it.
const DEAD: usize = usize::MAX;

/// Exactly `MAX` connections can be held at once, and not one more.
///
/// Deterministic on purpose. The first version of this threw 32 threads
/// at the pool and asserted the peak never exceeded the cap -- which
/// passed, and proved nothing: the threads mostly finished before each
/// other started, so the peak was one or two and the assertion was
/// satisfied by a pool that never contended at all. Asking it to *reach*
/// the cap turned it flaky, which is how that came out.
///
/// So the contention is arranged rather than hoped for. `MAX` threads
/// each take a connection and hold it on a barrier, so all `MAX` are
/// genuinely live at the same instant, and the next request is made while
/// they are.
#[test]
fn exactly_the_cap_can_be_held_at_once() {
    const MAX: usize = 4;
    let mut slots: Slots<Conn> = Slots::new("test", MAX, MAX, Vec::new());
    slots.wait = std::time::Duration::from_millis(50);
    let slots = Arc::new(slots);

    let opened = Arc::new(AtomicUsize::new(0));
    // MAX holders plus this thread.
    let hold = Arc::new(std::sync::Barrier::new(MAX + 1));
    let got = Arc::new(std::sync::Barrier::new(MAX + 1));

    let mut threads = Vec::new();
    for _ in 0..MAX {
        let (slots, opened) = (Arc::clone(&slots), Arc::clone(&opened));
        let (hold, got) = (Arc::clone(&hold), Arc::clone(&got));
        threads.push(std::thread::spawn(move || {
            let lease = slots
                .take(|| {
                    opened.fetch_add(1, Ordering::SeqCst);
                    Ok(Conn(0))
                })
                .expect("the first MAX must all be served");
            got.wait(); // all MAX are now held
            hold.wait(); // released only when the main thread says
            drop(lease);
        }));
    }

    got.wait();
    assert_eq!(slots.live(), MAX, "the cap should be fully taken up");
    assert_eq!(
        opened.load(Ordering::SeqCst),
        MAX,
        "each holder opened its own"
    );

    // The one that must not be served. This is the assertion the old
    // pool failed: it opened a fifth connection without counting it.
    let refused = slots.take(|| {
        opened.fetch_add(1, Ordering::SeqCst);
        Ok(Conn(0))
    });
    let err = refused
        .err()
        .expect("a fifth connection was opened past the cap");
    assert!(err.downcast_ref::<PoolSaturated>().is_some(), "{err:#}");
    assert_eq!(
        opened.load(Ordering::SeqCst),
        MAX,
        "the refused request still opened a connection"
    );

    hold.wait();
    for t in threads {
        t.join().expect("no holder panicked");
    }
    assert_eq!(slots.live(), MAX, "all MAX came back to rest");
}

/// And under an unarranged hammering, the cap still holds.
///
/// The stress half, kept beside the deterministic one rather than
/// instead of it. This cannot promise it contends -- thread scheduling is
/// not ours -- so it asserts only safety, and the test above is what
/// proves the cap is reached at all.
#[test]
fn a_burst_never_opens_more_than_the_cap() {
    const MAX: usize = 4;
    let opened = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let slots: Arc<Slots<Conn>> = Arc::new(Slots::new("test", MAX, 2, Vec::new()));

    let mut threads = Vec::new();
    for _ in 0..32 {
        let slots = Arc::clone(&slots);
        let opened = Arc::clone(&opened);
        let peak = Arc::clone(&peak);
        threads.push(std::thread::spawn(move || {
            for _ in 0..20 {
                let lease = slots.take(|| {
                    let n = opened.fetch_add(1, Ordering::SeqCst) + 1;
                    Ok(Conn(n))
                });
                let Ok(lease) = lease else { continue };
                peak.fetch_max(slots.live(), Ordering::SeqCst);
                std::thread::yield_now();
                drop(lease);
            }
        }));
    }
    for t in threads {
        t.join().expect("no thread panicked");
    }

    let high = peak.load(Ordering::SeqCst);
    assert!(
        high <= MAX,
        "live connections peaked at {high}, above the cap of {MAX}"
    );
    assert!(
        slots.live() <= MAX,
        "more connections are resting than the cap allows: {}",
        slots.live()
    );
}

/// A lease dropped on an unwind gives its slot back.
///
/// This is the whole reason `Lease` exists. The shape it replaced was
/// `let out = f(&store); pool.put(store); out`, and a panic in any of the
/// 139 handlers skipped the `put`. Uncounted that leaked nothing; counted
/// it would leak a slot for the life of the process, and a handful of
/// panics would leave the site answering 503 for ever.
#[test]
fn a_panic_does_not_leak_a_slot() {
    let slots: Arc<Slots<Conn>> = Arc::new(Slots::new("test", 2, 2, Vec::new()));
    for _ in 0..8 {
        let s = Arc::clone(&slots);
        let _ = std::thread::spawn(move || {
            let _lease = s.take(|| Ok(Conn(0))).unwrap();
            panic!("a handler blew up while holding a connection");
        })
        .join();
    }
    // The threads ran one after another, so only one connection was ever
    // needed and only one exists. The number is not the point.
    //
    // What is: the whole cap must still be available. A leaked slot is
    // invisible in `live` -- it looks exactly like a connection resting --
    // and shows up only when the next request cannot have one. So both
    // are taken at once, which is impossible if either was lost.
    let a = slots
        .take(|| Ok(Conn(98)))
        .expect("the pool is still usable");
    let b = slots
        .take(|| Ok(Conn(99)))
        .expect("a slot was leaked by an unwind: the cap is permanently smaller");
    drop(a);
    drop(b);
}

/// A connection the server hung up on is not put back in the pool.
///
/// Returning one would cost twice: it holds a slot, and it fails the next
/// request that takes it — so a single network blip becomes a run of
/// errors that reads as a broken site rather than a blip. The pool asks
/// `postgres::Client::is_closed` instead of finding out.
#[test]
fn a_dead_connection_frees_its_slot_instead_of_resting_in_the_pool() {
    let slots: Slots<Conn> = Slots::new("test", 2, 2, Vec::new());

    // Two live ones, returned: both rest.
    let a = slots.take(|| Ok(Conn(1))).unwrap();
    let b = slots.take(|| Ok(Conn(2))).unwrap();
    drop(a);
    drop(b);
    assert_eq!(slots.live(), 2);

    // A resting connection the client already knows is closed is
    // discarded when taken, not handed out.
    //
    // Injected here, because the case cannot be produced from outside: a
    // backend killed server-side does not read as closed until something
    // uses it, so this branch does not fire for a PostgreSQL restart.
    // See the note in `Slots::take`. It covers the connection that was
    // returned before its failure was noticed.
    {
        let mut g = slots.inner.lock().unwrap();
        g.idle.clear();
        g.idle.push(Conn(DEAD));
        g.idle.push(Conn(DEAD));
    }
    let fresh = slots
        .take(|| Ok(Conn(7)))
        .expect("a dead idle connection should be replaced, not handed out");
    assert!(
        fresh.is_usable(),
        "the pool handed out a connection it knew was dead"
    );
    drop(fresh);

    // Back to two live ones for the rest of this.
    let a = slots.take(|| Ok(Conn(1))).unwrap();
    let b = slots.take(|| Ok(Conn(2))).unwrap();
    drop(a);
    drop(b);
    assert_eq!(slots.live(), 2);

    // Now one of them comes back dead.
    let mut lease = slots.take(|| Ok(Conn(3))).unwrap();
    *lease = Conn(DEAD);
    drop(lease);
    assert_eq!(
        slots.live(),
        1,
        "a closed connection stayed in the pool, holding a slot it cannot use"
    );

    // And the slot it freed is usable, so the cap did not shrink.
    let c = slots.take(|| Ok(Conn(4))).unwrap();
    let d = slots.take(|| Ok(Conn(5))).unwrap();
    assert!(c.is_usable() && d.is_usable());
    drop(c);
    drop(d);
    assert_eq!(
        slots.live(),
        2,
        "the pool did not come back to full strength"
    );
}

/// A failed open gives the slot back rather than shrinking the pool.
#[test]
fn an_open_that_fails_does_not_cost_a_slot() {
    let slots: Slots<Conn> = Slots::new("test", 2, 2, Vec::new());
    for _ in 0..10 {
        let e = slots.take(|| anyhow::bail!("the database is down"));
        assert!(e.is_err());
    }
    assert_eq!(
        slots.live(),
        0,
        "a connection that never existed still counted"
    );
    let ok = slots.take(|| Ok(Conn(1)));
    assert!(
        ok.is_ok(),
        "the pool shrank to nothing after transient failures"
    );
}

/// When it really is saturated, it says so as its own error type.
///
/// `AppError` downcasts to this to answer 503 with a `Retry-After`
/// instead of 500: a busy database is not a broken page, and a monitor
/// and a crawler act on the difference.
#[test]
fn a_saturated_pool_refuses_with_a_type_the_response_can_recognise() {
    let mut slots: Slots<Conn> = Slots::new("test", 1, 1, Vec::new());
    slots.wait = std::time::Duration::from_millis(50);
    let held = slots.take(|| Ok(Conn(1))).expect("the first one is free");

    let began = std::time::Instant::now();
    let refused = slots.take(|| Ok(Conn(2)));
    let err = refused
        .err()
        .expect("the second must not open past the cap");
    assert!(
        err.downcast_ref::<PoolSaturated>().is_some(),
        "a saturated pool must be distinguishable from a failed query: {err:#}"
    );
    assert!(
        began.elapsed() >= std::time::Duration::from_millis(40),
        "it must wait for a connection before giving up, not refuse instantly"
    );

    // And it recovers the moment one comes back.
    drop(held);
    assert!(
        slots.take(|| Ok(Conn(3))).is_ok(),
        "the pool never recovered"
    );
}
