//! The site: an HTTP server over the ingested bundles.
//!
//! Public read, private write. Nothing here can change the database — the
//! only way in is [`eqldb-ingest`] running on the machine, which is a
//! deliberate choice rather than an unfinished feature. There are no accounts
//! and no upload form to defend.

mod api;
mod style;
mod views;

// Handler families, split out of this file by EQLDB-204. Each is glob-imported
// so the router and the tests keep naming handlers as they always have; `cli`
// and `routes` are called by path from `run`.
mod accounts;
mod admin;
mod api_handlers;
mod book_editor;
mod builders;
mod cli;
mod guides;
mod media;
mod middleware;
mod pages;
mod patches;
mod review_queue;
mod routes;
mod spell_pages;
mod uploads;
mod viewer;

use accounts::*;
use admin::*;
use api_handlers::*;
use book_editor::*;
use builders::*;
use media::*;
use middleware::*;
use pages::*;
use patches::*;
use review_queue::*;
use spell_pages::*;
use uploads::*;
use viewer::*;

use anyhow::{Context, Result};
use axum::extract::{FromRequestParts, Path, Query, RawQuery, State};
use axum::http::request::Parts;
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use eqldb_core::store::{Census, Present, QuestView, Sections, ServerView};
use eqldb_core::uploads::UploadState;
use eqldb_core::Store;
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct App {
    /// One connection behind a mutex. Every query here is a keyed lookup over
    /// a few thousand rows, so the lock is held for microseconds; a pool is
    /// something to add when a profile says to, not before.
    /// Whether this server may be used to mark quests.
    ///
    /// The same switch as `EQLDB_SHOW_UNPUBLISHED`, deliberately: a server
    /// that shows unreleased quests is a server somebody is using to decide
    /// about them, and a server that does not must not offer to change them.
    /// One value rather than two, so there is no arrangement where the buttons
    /// appear and the endpoint refuses, or worse the other way round.
    editable: bool,
    store: Arc<StorePool>,
    /// Where the spell icon sheets live. They are the game's own images,
    /// extracted from a local installation rather than committed, so a
    /// checkout without them simply serves no icons.
    assets: Arc<std::path::PathBuf>,
    /// Which sections are open to the public.
    ///
    /// The database holds far more than the site is ready to stand behind.
    /// Rather than delete the pages or ship a half-finished section and hope
    /// nobody looks, a release list names what is out; everything else is
    /// built, tested and simply not reachable yet.
    ///
    /// `None` means everything, which is what a local run wants.
    released: Arc<Released>,
    /// The level the server currently caps characters at.
    ///
    /// A property of the server on a given day rather than of this software:
    /// EverQuest Legends stops at 50 now and will not always. So it is
    /// configuration, and raising it when an expansion unlocks is a redeploy
    /// of the unit file rather than a change here.
    ///
    /// The spell file is the modern EverQuest one — 33,951 castable spells,
    /// of which 1,448 are reachable at 50 — so without this the list is 96%
    /// content nobody can cast.
    level_cap: i64,
    /// The expansions this server actually has.
    ///
    /// The client ships every expansion's spells; EverQuest Legends runs the
    /// base game and nothing else so far. Configuration for the same reason
    /// the cap is: it is true of the server on a given day, and when the next
    /// one unlocks the data has to be collected before the name is added
    /// here — which is a deploy either way, but not a code change.
    live_expansions: Arc<Vec<String>>,
    /// Where uploaded logs are written, or `None` for a site that takes none.
    ///
    /// `None` is the default and the endpoint is absent rather than closed —
    /// see where this is read.
    uploads: Arc<Option<std::path::PathBuf>>,
    /// What the server itself knows: which logs have been sent, and who holds
    /// a token. Kept beside the uploads rather than in the site database,
    /// because a publish replaces that one wholesale with what the
    /// workstation derived -- see `uploads::state`.
    ///
    /// `None` when the site takes no uploads, which is when there is nothing
    /// for it to know.
    state: Arc<Option<Mutex<UploadState>>>,
    /// Accounts, or `None` for a site that has none.
    ///
    /// The `site` schema, which a publish cannot reach -- see
    /// [`eqldb_core::site`]. `None` is not a degraded mode: it is a local
    /// checkout and a dev server, where `EQLDB_SHOW_UNPUBLISHED` still opens
    /// the editor because there is nobody to sign in as. Which of the two a
    /// server is, is declared by `EQLDB_ACCOUNTS` rather than discovered, so
    /// that a production box whose grants are missing fails to start instead
    /// of quietly serving a site nobody can sign in to.
    site: Arc<Option<SitePool>>,
}

/// Which sections are released.
///
/// `EQLDB_SECTIONS=spells,aa` releases those two and nothing else. Unset means
/// the whole site, which is what a local run wants.
///
/// It used to read a `game:sections` form as well, so one site could hold back
/// different things for each of two games. There is one game here, so that
/// form said the same thing twice and gave a misspelled game name somewhere to
/// hide — `everquestt:spells` restricted nothing and left the real game open,
/// which is a lock that unlocks when you type it wrong.
#[derive(Default)]
struct Released {
    /// `None` means no restriction at all, which is different from an empty
    /// set — that is a site with every section held back.
    open: Option<std::collections::HashSet<String>>,
}

impl Released {
    /// Parse the variable. Unknown syntax is not silently ignored: the caller
    /// prints what was understood, so a typo shows up as a section missing
    /// from the summary rather than as a page that 404s in production.
    fn parse(v: &str) -> Released {
        let mut set = std::collections::HashSet::new();
        for name in v.split([';', ',']) {
            let name = name.trim().to_lowercase();
            if !name.is_empty() {
                set.insert(name);
            }
        }
        Released { open: Some(set) }
    }

    /// Whether anything is being held back at all.
    fn gating(&self) -> bool {
        self.open.is_some()
    }

    fn open(&self, section: &str) -> bool {
        // The front page, which always exists.
        if section.is_empty() {
            return true;
        }
        self.open.as_ref().is_none_or(|d| d.contains(section))
    }
}

/// Connections to the database, one per reader rather than one for everybody.
///
/// # Why this is not a mutex any more
///
/// Every page took one lock over one connection, so two readers queued
/// behind each other for work SQLite can do at the same time: the database
/// is in WAL, which is exactly the mode where concurrent readers do not
/// block. The rate-limit jail's own comment named the cost -- *"the site
/// runs on one SQLite connection behind one mutex, so a client going flat
/// out is felt by everybody else"* -- and that was true of readers, before
/// any write path existed.
///
/// # Why it is a cache and not a fixed pool
///
/// A pool with a cap has to decide what to do when it is empty, and every
/// answer is a way to make a slow query into a stuck page. This lends a
/// connection if it has one and opens a new one if it does not, so a burst
/// is served rather than queued, and only `KEEP` are held afterwards.
/// Opening a SQLite connection is microseconds; the thing worth avoiding is
/// doing it on every request, not doing it at all.
///
/// The mutex that is left is held for the length of a `Vec` push or pop,
/// never across a query and never across a render.
/// What a pool answers when every connection is out and none came back.
///
/// Its own type so `AppError` can tell it from a failed query and answer 503
/// with a `Retry-After` instead of 500. A saturated pool is a *temporary*
/// condition and the difference matters to whoever is reading the page and to
/// whatever is retrying it.
#[derive(Debug)]
struct PoolSaturated {
    what: &'static str,
    max: usize,
    waited: std::time::Duration,
}

impl std::fmt::Display for PoolSaturated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "all {} {} connections are in use and none came back in {:?}",
            self.max, self.what, self.waited
        )
    }
}

impl std::error::Error for PoolSaturated {}

/// What a pool needs to know about the thing it holds.
///
/// Only whether it is still alive. A connection the server has hung up on
/// occupies a slot *and* fails the next request that takes it, so one blip
/// becomes a run of errors that reads as a broken site.
trait Pooled {
    fn is_usable(&self) -> bool;
}

impl Pooled for Store {
    fn is_usable(&self) -> bool {
        Store::is_usable(self)
    }
}

impl Pooled for eqldb_core::site::Site {
    fn is_usable(&self) -> bool {
        eqldb_core::site::Site::is_usable(self)
    }
}

/// The total-connection accounting, shared by both pools.
///
/// Before this, `take` opened a connection whenever the idle list was empty
/// and nothing counted them. The comment above `StorePool` explained why --
/// "opening a SQLite connection is microseconds; the thing worth avoiding is
/// doing it on every request, not doing it at all" -- and it was right about
/// SQLite and written before PostgreSQL. There, a connection is a backend
/// process, `max_connections` is 100 with 3 held back for superusers, and the
/// site is not the only role that needs one: an ingest that cannot connect is
/// a publish that fails, and a backup that cannot connect is the thing this
/// whole system is insured by.
///
/// So a burst of concurrent requests could take the database away from the
/// two jobs that matter most, and the site would be the one that caused it.
///
/// `live` counts every connection that exists -- idle and checked out alike --
/// because both hold a backend open. Waiters are woken by either of the two
/// things that can help them: a connection coming back to the idle list, or a
/// slot being freed by one being dropped.
struct Slots<T: Pooled> {
    inner: Mutex<SlotsInner<T>>,
    room: std::sync::Condvar,
    /// The most connections that may exist at once.
    max: usize,
    /// How many are kept when they come back. The rest are closed.
    keep: usize,
    /// How long a request waits before being told the database is busy.
    wait: std::time::Duration,
    what: &'static str,
}

struct SlotsInner<T: Pooled> {
    idle: Vec<T>,
    live: usize,
}

impl<T: Pooled> Slots<T> {
    fn new(what: &'static str, max: usize, keep: usize, first: Vec<T>) -> Slots<T> {
        Slots {
            room: std::sync::Condvar::new(),
            max: max.max(1),
            keep: keep.min(max.max(1)),
            wait: std::time::Duration::from_secs(5),
            what,
            inner: Mutex::new(SlotsInner {
                live: first.len(),
                idle: first,
            }),
        }
    }

    /// An idle connection, or a new one, or a wait, or a refusal -- in that
    /// order.
    ///
    /// `open` is passed rather than stored so that the two pools can build
    /// their different connections without this having to know how, and so
    /// that it is called *outside* the lock. Opening a PostgreSQL connection
    /// is a network round trip; holding the mutex across it would serialise
    /// every other request behind the slowest possible operation.
    fn take(&self, open: impl FnOnce() -> Result<T>) -> Result<Lease<'_, T>> {
        let began = std::time::Instant::now();
        let mut g = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("the {} pool is poisoned", self.what))?;
        loop {
            if let Some(c) = g.idle.pop() {
                // Checked on the way out as well as on the way back, and it
                // is worth being clear about how little that buys.
                //
                // `postgres::Client::is_closed` reports what the client has
                // already *observed*, not what is true of the socket. A
                // backend killed server-side -- PostgreSQL restarting, or a
                // `pg_terminate_backend` -- is not known to be closed until
                // something tries to use it. So this does not catch that
                // case, and the measurement says so: killing all 8 idle
                // backends on the test box and making 10 requests costs two
                // 500s, with this check and without it, three runs out of
                // three. The pool then recovers by itself.
                //
                // What it does catch is a connection whose client already
                // knows: returned by a request that failed on it, or closed
                // between the check in `give_back` and this one. Cheap, and
                // it costs a request nothing to ask.
                if c.is_usable() {
                    // Already counted in `live`: it exists, it was resting.
                    return Ok(Lease {
                        slots: self,
                        conn: Some(c),
                    });
                }
                g.live = g.live.saturating_sub(1);
                drop(g);
                drop(c);
                self.room.notify_one();
                g = self
                    .inner
                    .lock()
                    .map_err(|_| anyhow::anyhow!("the {} pool is poisoned", self.what))?;
                continue;
            }
            if g.live < self.max {
                // Reserved before the lock is released, so two threads
                // cannot both see the last slot.
                g.live += 1;
                drop(g);
                return match open() {
                    Ok(c) => Ok(Lease {
                        slots: self,
                        conn: Some(c),
                    }),
                    Err(e) => {
                        // The slot was reserved for a connection that never
                        // existed. Give it back, or the pool shrinks by one
                        // every time the database is briefly unreachable.
                        self.release();
                        Err(e)
                    }
                };
            }
            let left = self.wait.saturating_sub(began.elapsed());
            if left.is_zero() {
                return Err(PoolSaturated {
                    what: self.what,
                    max: self.max,
                    waited: began.elapsed(),
                }
                .into());
            }
            let (next, timeout) = self
                .room
                .wait_timeout(g, left)
                .map_err(|_| anyhow::anyhow!("the {} pool is poisoned", self.what))?;
            g = next;
            if timeout.timed_out() && g.idle.is_empty() && g.live >= self.max {
                return Err(PoolSaturated {
                    what: self.what,
                    max: self.max,
                    waited: began.elapsed(),
                }
                .into());
            }
        }
    }

    /// A connection is gone for good. One fewer exists, so one more may.
    fn release(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.live = g.live.saturating_sub(1);
        }
        self.room.notify_one();
    }

    fn give_back(&self, c: T) {
        // A dead connection is not put back. It frees its slot instead, so
        // the next request opens a live one rather than inheriting this
        // one's failure -- and so a server restart costs the pool nothing
        // beyond the connections that were open across it.
        if !c.is_usable() {
            self.release();
            drop(c);
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            if g.idle.len() < self.keep {
                g.idle.push(c);
                drop(g);
                self.room.notify_one();
                return;
            }
            // Over the resting limit: close it and free the slot. The drop
            // happens after the lock is released, because closing a
            // PostgreSQL connection talks to the server.
            g.live = g.live.saturating_sub(1);
            drop(g);
        }
        drop(c);
        self.room.notify_one();
    }

    #[cfg(test)]
    fn live(&self) -> usize {
        self.inner.lock().map(|g| g.live).unwrap_or(0)
    }
}

/// A borrowed connection that goes back when it is dropped.
///
/// The reason this exists rather than a `put` call at the end of `with`: the
/// old shape was `let out = f(&store); self.store.put(store); out`, and a
/// panic anywhere in `f` -- or in one of the 139 handlers it runs -- skipped
/// the `put`. That leaked nothing while nothing was counted. With a cap it
/// would leak a *slot*, permanently, and the site would answer 503 for ever
/// after a handful of panics. Drop runs on the unwind.
struct Lease<'a, T: Pooled> {
    slots: &'a Slots<T>,
    conn: Option<T>,
}

impl<T: Pooled> std::ops::Deref for Lease<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.conn
            .as_ref()
            .expect("a lease always holds its connection")
    }
}

impl<T: Pooled> std::ops::DerefMut for Lease<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.conn
            .as_mut()
            .expect("a lease always holds its connection")
    }
}

impl<T: Pooled> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        if let Some(c) = self.conn.take() {
            self.slots.give_back(c);
        }
    }
}

/// How many connections the site may hold open at once, per pool.
///
/// Sized against PostgreSQL's `max_connections`, which is 100 on the server
/// with 3 reserved. 24 + 8 leaves the importer, the backup and a psql plenty
/// of room; the site is not entitled to the whole database.
///
/// Overridable because the number belongs to the deployment, not to the code:
/// a bigger box with a bigger `max_connections` should be able to say so
/// without a rebuild.
fn max_conns(var: &str, default: usize) -> usize {
    std::env::var(var)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(default)
}

struct StorePool {
    source: eqldb_core::store::Source,
    show_unpublished: bool,
    slots: Slots<Store>,
}

impl StorePool {
    /// How many connections are kept between requests. Small on purpose: the
    /// site is one process serving a handful of concurrent readers, and an
    /// idle connection is a file handle and a page cache doing nothing.
    const KEEP: usize = 8;

    /// And how many may exist at once, which is the different question the
    /// one above used not to answer. See [`Slots`].
    const MAX: usize = 24;

    /// `first` is the connection that opened the database and ran the
    /// migrations. It goes into the pool rather than being dropped, so the
    /// work it did is not repeated on the next request.
    fn new(source: eqldb_core::store::Source, show_unpublished: bool, first: Store) -> StorePool {
        let max = max_conns("EQLDB_MAX_DB_CONNS", Self::MAX);
        StorePool {
            source,
            show_unpublished,
            slots: Slots::new("game", max, Self::KEEP, vec![first]),
        }
    }

    fn take(&self) -> Result<Lease<'_, Store>> {
        self.slots
            .take(|| self.source.reader(self.show_unpublished))
    }
}

/// Connections to the `site` schema, the same shape as [`StorePool`] and for
/// the same reasons.
///
/// Separate from it rather than a second schema on the same connection,
/// because `search_path` is a property of a connection: one that reads
/// `game` cannot also read `site` without qualifying every table, and a
/// qualified name in the store's SQL is a name that breaks the day a
/// publish renames the schema it points at.
struct SitePool {
    url: String,
    slots: Slots<eqldb_core::site::Site>,
}

impl SitePool {
    /// Fewer than the store keeps. A connection is taken here only by a
    /// request that presents a cookie, and only for a single indexed lookup.
    const KEEP: usize = 4;

    /// And fewer may exist, for the same reason: a signed-in reader is a
    /// small share of the traffic, and every one of these is a backend
    /// process the importer and the backup are not getting.
    const MAX: usize = 8;

    /// `first` is the connection that opened `site` and migrated it, kept
    /// for the same reason the store keeps its own: the work it did should
    /// not be repeated on the next request that presents a cookie.
    fn new(url: String, first: eqldb_core::site::Site) -> SitePool {
        let max = max_conns("EQLDB_MAX_SITE_CONNS", Self::MAX);
        SitePool {
            url,
            slots: Slots::new("site", max, Self::KEEP, vec![first]),
        }
    }

    fn take(&self) -> Result<Lease<'_, eqldb_core::site::Site>> {
        // `reader_pg`, not `open_pg`: a pool must not be able to migrate.
        self.slots
            .take(|| eqldb_core::site::Site::reader_pg(&self.url))
    }
}

impl App {
    /// Read or write the accounts.
    ///
    /// `block_in_place` for the reason [`App::with`] gives at length: the
    /// `postgres` crate is synchronous and drives its own runtime, which
    /// panics if called straight from an async handler.
    ///
    /// `&mut Site` rather than `&Site` because publishing content is a
    /// transaction and `Db::transaction` takes the connection by mutable
    /// reference. The pool owns the connection for the length of the call,
    /// so handing it out mutably costs nothing -- nobody else holds it.
    fn site<T>(&self, f: impl FnOnce(&mut eqldb_core::site::Site) -> Result<T>) -> Result<T> {
        let Some(pool) = self.site.as_ref() else {
            anyhow::bail!("this site has no accounts");
        };
        let body = move || {
            // The lease goes back on drop, including on an unwind. See
            // `Lease`: the `put` this replaces was skipped by any panic.
            let mut site = pool.take()?;
            f(&mut site)
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(body)
        } else {
            body()
        }
    }

    /// Against the server's own state, not the site's.
    ///
    /// Errors when the site takes no uploads, which the caller has already
    /// ruled out by the time it asks: the endpoint answers 404 without a
    /// directory configured.
    fn state<T>(&self, f: impl FnOnce(&UploadState) -> Result<T>) -> Result<T> {
        let Some(lock) = self.state.as_ref() else {
            anyhow::bail!("this site takes no uploads");
        };
        uploads::locked(lock, f)
    }

    /// Read the database.
    ///
    /// Unchanged for its 139 callers on purpose: the gateway is the point,
    /// and it is what let the connection behind it become a pool without any
    /// of them noticing. When the backend moves it changes again here and
    /// nowhere else.
    /// Borrow a connection, ask it something, give it back.
    ///
    /// The body runs inside `block_in_place`, which is what makes talking to
    /// PostgreSQL possible at all from here. `postgres` is the synchronous
    /// crate — chosen because `Store` is synchronous and these 153 callers
    /// are — and it drives its own runtime with `block_on`. Called straight
    /// from an axum handler that is `async fn`, that panics with "cannot
    /// start a runtime from within a runtime", which is how this was found:
    /// the first request to a PostgreSQL-backed server, before it had served
    /// a page.
    ///
    /// `block_in_place` moves the rest of this worker's tasks to another
    /// thread and lets the current one block, which is exactly the situation.
    /// It is the right thing for SQLite too, and always was: a query that
    /// reads from disk on a runtime thread stalls every other request that
    /// thread was carrying.
    ///
    /// Guarded, because it panics outside a runtime and not every caller is
    /// in one — `--issue-token` and its neighbours run before the server
    /// starts, and the tests have no runtime at all.
    fn with<T>(&self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.with_gate(false, f)
    }

    /// The same, with the release gate lifted for this one read.
    ///
    /// The gate used to be a property of the process -- `EQLDB_SHOW_UNPUBLISHED`
    /// on the dev server, unset everywhere else -- and an editor signed in to
    /// production could act on held-back things but never see them. `/quests`
    /// showed the 98 released quests, so the draft filter narrowed 98 to the
    /// 3 that were marked released, verified *and* draft at once, and the 24
    /// drafts that had never been released were not in the set being filtered.
    /// The list was right about the wrong question.
    ///
    /// So the gate moves from the process to the caller, which is where the
    /// answer lives: a reader sees what is released, an editor sees what there
    /// is. `viewer.editor()` decides, per request.
    ///
    /// # Why the flag is always set and never merely raised
    ///
    /// A connection comes from a pool and carries the last request's answer.
    /// `if ungated { set(true) }` would leave it true for the next anonymous
    /// reader who happened to be handed the same connection -- a release gate
    /// that leaks under load and nowhere else. Every read goes through here,
    /// including `with`, and every one of them says which it wants.
    /// Every ability, with its icon where `assets/ability-icons.json` has one.
    ///
    /// Through here rather than `with(|s| s.abilities())`: the store cannot
    /// know an ability's art (EQLDB-108), so a caller that went straight to
    /// it would draw the page without icons and nothing would say so.
    fn abilities(&self) -> Result<Vec<eqldb_core::store::AbilityView>> {
        let mut v = self.with(|s| s.abilities())?;
        let icons = ability_icons(&self.assets);
        for a in &mut v {
            a.icon = icons.get(&ability_icon_key(&a.name)).copied();
        }
        Ok(v)
    }

    /// One ability, with its icon. See [`App::abilities`].
    fn ability(&self, name: &str) -> Result<Option<eqldb_core::store::AbilityView>> {
        let mut a = self.with(|s| s.ability(name))?;
        if let Some(a) = a.as_mut() {
            a.icon = ability_icons(&self.assets)
                .get(&ability_icon_key(&a.name))
                .copied();
        }
        Ok(a)
    }

    fn with_gate<T>(&self, ungated: bool, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        let body = move || {
            let mut store = self.store.take()?;
            // `||` the process default: a dev server stays ungated for
            // everybody, which is what it is for.
            store.show_unpublished(self.store.show_unpublished || ungated);
            f(&store)
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(body)
        } else {
            body()
        }
    }

    /// The same, for the handful of calls that write through a transaction.
    ///
    /// `Db::transaction` takes `&mut self`, so `with` cannot reach it. Most
    /// of the site's writes go through statements that do not need one --
    /// `promote_quest` is a sequence of upserts and takes `&self` -- but
    /// `promote_item` writes four tables that have to land together, and half
    /// a released reading on an item's page is worse than none.
    ///
    /// Ungated deliberately and without the option: the gate decides what a
    /// *reader* is shown, and nothing here is a read. A writer that could be
    /// gated would be a writer whose effect depended on who tripped it.
    fn with_mut<T>(&self, f: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let body = move || {
            let mut store = self.store.take()?;
            store.show_unpublished(self.store.show_unpublished);
            f(&mut store)
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(body)
        } else {
            body()
        }
    }

    /// Whether a section is open. Detail pages are gated on the section they
    /// belong to, so locking "items" takes the item list *and* every item page
    /// with it — a lock that only hid the nav link would be a lock in name
    /// only.
    fn open(&self, section: &str) -> bool {
        self.released.open(section)
    }

    /// The live expansions as the store wants them.
    fn live(&self) -> Vec<&str> {
        self.live_expansions.iter().map(String::as_str).collect()
    }

    /// The site's navigation: which sections have anything, and which servers
    /// there are to choose between.
    ///
    /// A [`Present`] rather than a `Sections`, because the bar asks only
    /// whether a section holds anything and asking is far cheaper than
    /// counting --- 3.4ms against 61ms for the three that matter, on every
    /// page of the site. See [`eqldb_core::store::Store::present`].
    fn nav(&self) -> (Present, Vec<ServerView>) {
        let live = self.live();
        let present = self
            .with(|s| s.present(self.level_cap, &live))
            .unwrap_or_default();
        self.gate_nav(present)
    }

    /// The nav, and the section counts as the store gave them — before the
    /// release gate zeroed anything.
    ///
    /// Both, because they answer two different questions and the difference is
    /// load-bearing. The nav must not offer a section that is held back. The
    /// census takes `achievements` and `factions` from the *ungated* counts:
    /// it zeroes items, zones, recipes and quests itself when those are shut
    /// and has never zeroed these two. That may be an inconsistency worth
    /// settling, but it is the behaviour today, and the point of this pair is
    /// that reusing one `sections()` for both callers does not quietly change
    /// it — `/about` reported the same bytes before and after.
    ///
    /// This is the *counting* path, for the two pages that print a figure:
    /// the front page's cards and `/about`'s census. They derive the nav's
    /// `Present` from the counts they have already paid for rather than
    /// asking a second time, so neither page pays twice --- and every other
    /// page takes `nav()`, which never counts at all.
    fn nav_with_raw(&self) -> ((Present, Vec<ServerView>), Sections) {
        let live = self.live();
        let raw = self
            .with(|s| s.sections(self.level_cap, &live))
            .unwrap_or_default();
        (self.gate_nav(raw.present()), raw)
    }

    /// The same gate, applied to counts rather than to the nav.
    ///
    /// [`Self::nav_with_raw`] hands back the counts as the store gave them,
    /// because `/about`'s census wants two of them ungated. The front page
    /// prints its counts on cards, and a card for a section that is shut must
    /// not say how much is behind the door — so it reads them through here,
    /// and gets the same zeroes the nav does.
    fn gated_counts(&self, raw: &Sections) -> Sections {
        let mut counts = raw.clone();
        if self.released.gating() {
            counts.hide_unreleased(|k| self.open(k));
        }
        counts
    }

    /// Hold back what is not released, in the nav and in the server picker.
    fn gate_nav(&self, mut sections: Present) -> (Present, Vec<ServerView>) {
        let mut servers = self.with(|s| s.servers()).unwrap_or_default();
        if self.released.gating() {
            sections.hide_unreleased(|k| self.open(k));
            // Choosing a server is choosing whose rules the evidence is read
            // under. With the server list held back there is nothing to read
            // it against and no page explaining what the choice would mean, so
            // the choice is not offered.
            //
            // Emptying the list here rather than hiding the control is what
            // makes that hold. The picker already declines to render when
            // there is no choice to make, the cookie is only set from a server
            // marked on, and a query only filters by ruleset when one is in
            // force — so all three follow from the list being empty, and none
            // of them can quietly disagree.
            if !self.open("servers") {
                servers.clear();
            }
        }
        (sections, servers)
    }

    /// The nav with the reader's chosen server marked, so the picker can show
    /// which one is in force rather than offering four links that all look
    /// equally unselected.
    fn nav_sel(&self, sel: &Sel) -> (Present, Vec<ServerView>) {
        let (sections, servers) = self.nav();
        (sections, mark_chosen(servers, sel))
    }

    /// [`Self::nav_sel`], keeping the ungated counts for a caller that also
    /// wants a census — see [`Self::nav_with_raw`].
    fn nav_sel_with_raw(&self, sel: &Sel) -> ((Present, Vec<ServerView>), Sections) {
        let ((sections, servers), raw) = self.nav_with_raw();
        ((sections, mark_chosen(servers, sel)), raw)
    }

    /// The census, with the totals of held-back sections zeroed.
    ///
    /// Drop sightings and kills are the evidence behind items and creatures.
    /// Quoting them while both are shut describes a corpus the reader cannot
    /// see any of, so the pages that print them drop the sentence instead —
    /// which they do by the count being zero, not by asking a second question.
    fn census(&self) -> Census {
        let live = self.live();
        let sections = self.with(|s| s.sections(self.level_cap, &live)).ok();
        self.census_from(sections.as_ref())
    }

    /// The census, reusing a `Sections` the caller has already paid for.
    ///
    /// `census()` needs two of its numbers out of `sections()`, and every page
    /// that draws a nav has computed one already. `/about` is the page that
    /// wants both, and it was computing the whole site census twice for those
    /// two fields — measured on eqldb-dev at 229 ms against 175 ms for the
    /// pages that draw a nav and stop there, which is the second call.
    ///
    /// Passed in rather than cached: a cache of `sections()` would have to be
    /// invalidated, and `eqldb_web` holds INSERT, UPDATE and DELETE on
    /// `published`, `item_flags`, `recipes`, `recipe_components`, `raids` and
    /// `raid_encounters` — four of which `sections()` counts. An editor
    /// marking a recipe changes a number in the nav, so a value held across
    /// requests would show a count the site had already stopped believing.
    fn census_from(&self, sections: Option<&Sections>) -> Census {
        // Every figure the nav's `Sections` already holds is taken from it
        // rather than asked for again: achievements and factions, which the
        // store leaves blank on purpose, and the four counts whose SQL is
        // character for character what `sections()` just ran. /about was
        // paying twice for three of the most expensive statements on the
        // site -- 62ms of a 223ms page on eqldb-dev -- to print one number
        // each. See `Store::census_beside`.
        let mut c = match sections {
            Some(s) => {
                let mut c = self
                    .with(|st| st.census_beside(s))
                    .unwrap_or_else(|_| empty_census());
                c.achievements = s.achievements;
                c.factions = s.factions;
                c
            }
            None => self.census_raw(),
        };
        mask_census(&mut c, |section| self.open(section));
        c
    }

    fn census_raw(&self) -> Census {
        self.with(|s| s.census()).unwrap_or_else(|_| empty_census())
    }
}

/// Zero every count whose section is closed, in one place (EQLDB-322).
///
/// A count is the section talking. Saying "4,923 items" while every item
/// page 404s describes a corpus the reader cannot see any of, and tells
/// anybody asking exactly how much is being held back -- which is the one
/// thing a locked section is supposed not to do. Achievements and factions
/// were copied in after the mask and never masked, so `/api/census` gave
/// their sizes with both sections shut.
///
/// Zeroed rather than flagged, so everything downstream keeps asking the
/// question it already asks: has this anything in it. `contributors` and
/// `logs` are about the site, not a section, and stay.
fn mask_census(c: &mut Census, open: impl Fn(&str) -> bool) {
    if !open("items") {
        c.items = 0;
    }
    if !open("zones") {
        c.zones = 0;
        // Creatures have no section of their own; they are reached
        // through a zone and gated on zones, as hide_unreleased has it.
        c.creatures = 0;
    }
    if !open("tradeskills") {
        c.recipes = 0;
    }
    if !open("quests") {
        c.quests = 0;
    }
    if !open("achievements") {
        c.achievements = 0;
    }
    if !open("factions") {
        c.factions = 0;
    }
    if !open("items") && !open("zones") {
        c.drop_sightings = 0;
        c.kills = 0;
    }
}

/// Mark the server the reader chose, so the picker shows which is in force.
fn mark_chosen(mut servers: Vec<ServerView>, sel: &Sel) -> Vec<ServerView> {
    if let Some(want) = sel.as_deref() {
        let want = want.trim().to_lowercase();
        for sv in &mut servers {
            sv.on = sv.server.eq_ignore_ascii_case(&want);
        }
    }
    servers
}

/// A census of nothing, for when the database will not answer.
///
/// A page that cannot read its own counts shows zero rather than 500: the
/// numbers are a summary beside the content, and the content is elsewhere.
fn empty_census() -> Census {
    Census {
        items: 0,
        creatures: 0,
        zones: 0,
        recipes: 0,
        drop_sightings: 0,
        kills: 0,
        quests: 0,
        contributors: 0,
        logs: 0,
        achievements: 0,
        factions: 0,
    }
}

/// The palettes this site knows, as `(value, label)`.
///
/// `""` is the default and deliberately has no block of its own in the
/// stylesheet -- it lives on bare `:root`, so there is no state in which no
/// theme applies and no flash of an unthemed page. That is eqlparser's
/// arrangement and the names are its names, because a reader who picked
/// Spellbook in the parser should meet it here rather than a near-miss.
///
/// A closed list rather than anything the query string says: the value is
/// written into an HTML attribute, so an open one would be an injection
/// point for the price of a feature nobody asked for.
pub(crate) const THEMES: [(&str, &str); 3] = [
    // The default is the parser's greys, and is named for them.
    //
    // It used to be labelled "hammackj — the house palette" while painting
    // eqlparser's values, which it had taken on 11 Sep 2026 so the two sites
    // would stop being near-identical. A label naming one thing over another
    // thing's colours is the same confusion in a smaller place, so the greys
    // are called what they are and the house palette is a theme again.
    // eqlparser became Norrlog in Dec 2026; the greys went with it.
    ("", "norrlog — the parser's greys"),
    ("hammackj", "hammackj — the house palette"),
    ("spellbook", "Spellbook — indigo and gold leaf"),
];

const THEME_COOKIE: &str = "eqdb_theme";

tokio::task_local! {
    /// This request's query string with any `theme=` taken out of it.
    ///
    /// So the palette links in the footer can say "this page, in that
    /// palette" rather than "the bare path, in that palette". Written the
    /// naive way -- `href="?theme=spellbook"` -- clicking one on a sorted,
    /// filtered or `?all=` page throws every one of those away, and the
    /// reader lands back at the top of an unfiltered list having asked only
    /// to change the colours.
    static QUERY: String;
}

/// A link to this same page in `value`'s palette.
pub(crate) fn theme_href(value: &str) -> String {
    let rest = QUERY.try_with(|q| q.clone()).unwrap_or_default();
    if rest.is_empty() {
        format!("?theme={value}")
    } else {
        format!("?{rest}&theme={value}")
    }
}

tokio::task_local! {
    /// The palette the request being served asked for.
    ///
    /// # Why this is not a parameter
    ///
    /// Because `layout` is not the only thing that renders a page. `locked`,
    /// `missing`, `no_editor`, `no_accounts` and `stale` build responses of
    /// their own from 112 call sites between them, and none of those has the
    /// request to hand -- `missing(&nav, "...")` takes a nav and a sentence.
    /// Threading a theme through all of them would have been a hundred-odd
    /// edits to carry a value that every one of them only passes along, and
    /// the failure mode of forgetting one is a 404 page in the wrong palette,
    /// which is exactly the kind of miss nobody notices for a year.
    ///
    /// So it is set once by a middleware and read once by `layout`. Outside a
    /// request -- in a test, or a page rendered by a tool -- `try_with` fails
    /// and the house palette is the answer, which is the right answer there.
    static THEME: String;
}

/// The palette this request is being drawn in, or the house one.
pub(crate) fn theme() -> String {
    THEME.try_with(|t| t.clone()).unwrap_or_default()
}

/// Which palette a request gets, from what it asked for and what it carries.
///
/// Split out of the middleware because it is the whole of the decision and
/// the only part of it worth testing: the rest is plumbing a `Response`
/// through a scope, which needs a router and a store to exercise and would
/// prove nothing this does not.
///
/// An unknown name is not an error and does not 400 -- it falls back to the
/// house palette, which is what a stale bookmark or a hand-edited URL should
/// get. The caller keeps `asked.is_some()` separately, so `?theme=` with a
/// bad value still *writes* the fallback: otherwise a reader on Spellbook
/// could not get back to the default by fumbling the name.
fn resolve_theme(asked: Option<&str>, from_cookie: Option<&str>) -> &'static str {
    let picked = asked.or(from_cookie).unwrap_or("");
    THEMES
        .iter()
        .find(|(v, _)| *v == picked)
        .map(|(v, _)| *v)
        .unwrap_or("")
}

/// Read the theme, remember it, and draw the request in it.
///
/// `?theme=` first and the cookie second, for the same reason `?s=` beats the
/// server cookie: the URL is the more specific statement and the one the
/// sender meant. Unlike `?s=` this is not really a sharing mechanism -- a
/// palette is a property of the reader, not of the page -- so the query form
/// exists mostly so the picker can be three links instead of a form.
async fn themed(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let asked = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("theme=")))
        .map(percent_decode);
    let (parts, body) = req.into_parts();
    let from_cookie = cookie(&parts, THEME_COOKIE);
    let req = axum::extract::Request::from_parts(parts, body);

    let name = resolve_theme(asked.as_deref(), from_cookie.as_deref());

    // Everything the reader asked for except the palette, so a palette link
    // can put it back. `theme` is dropped rather than overwritten because two
    // `theme=` pairs in one query is a question with two answers.
    let rest: String = req
        .uri()
        .query()
        .map(|q| {
            q.split('&')
                .filter(|kv| !kv.starts_with("theme=") && !kv.is_empty())
                .collect::<Vec<_>>()
                .join("&")
        })
        .unwrap_or_default();

    let mut res = QUERY
        .scope(rest, THEME.scope(name.to_string(), next.run(req)))
        .await;

    // Only on an explicit ask. A page rendered without one must not write a
    // cookie -- the same rule the server picker follows, and for the same
    // reason: the first pageview would otherwise record a choice the reader
    // never made.
    if asked.is_some() {
        // `append`, not `insert`. The server picker sets a cookie of its own
        // on the same response, and `insert` replaces every `Set-Cookie`
        // already on the headers rather than adding to them -- so whichever
        // of the two ran second would have silently eaten the other.
        if let Ok(v) = header::HeaderValue::from_str(&format!(
            "{THEME_COOKIE}={name}; Path=/; Max-Age=31536000; SameSite=Lax; HttpOnly"
        )) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

/// The server whose rules the reader is looking at.
///
/// Read from `?s=` first and a cookie second. The query parameter is what
/// makes a link shareable — send somebody a Mischief loot table and they see
/// the Mischief loot table — and the cookie is what stops the choice
/// evaporating the moment they click through to an item. When both are
/// present the URL wins, because it is the more specific statement and the
/// one the sender meant.
///
/// The cost of the cookie half is honest and worth stating: a link *without*
/// `?s=` shows the reader whatever they last chose. Every link in the picker
/// carries `?s=`, so anything copied from there is explicit.
const SERVER_COOKIE: &str = "eqdb_server";

#[derive(Clone, Default)]
struct Sel(Option<String>);

impl Sel {
    fn as_deref(&self) -> Option<&str> {
        self.0.as_deref().filter(|s| !s.is_empty())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Sel {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        if let Some(q) = parts.uri.query() {
            for pair in q.split('&') {
                if let Some(v) = pair.strip_prefix("s=") {
                    let v = percent_decode(v);
                    return Ok(Sel(Some(v)));
                }
            }
        }
        let from_cookie = parts
            .headers
            .get(header::COOKIE)
            .and_then(|c| c.to_str().ok())
            .and_then(|c| {
                c.split(';').find_map(|kv| {
                    let kv = kv.trim();
                    kv.strip_prefix(SERVER_COOKIE)
                        .and_then(|r| r.strip_prefix('='))
                })
            })
            .map(|v| v.to_string());
        Ok(Sel(from_cookie))
    }
}

/// Enough of a decoder for a server token: `+` for space and `%XX`.
///
/// Not a general percent-decoder, and does not need to be — the value is
/// matched against the registry, so anything it mangles simply fails to
/// resolve and the page falls back to showing every ruleset.
fn percent_decode(s: &str) -> String {
    let b = s.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&String::from_utf8_lossy(&b[i + 1..i + 3]), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A section that exists but is not released yet.
///
/// Deliberately not a 404: the page is not missing, it is not open, and
/// saying so is both true and more use to somebody who followed a link.
fn locked(app: &App) -> Response {
    let (sections, _) = app.nav();
    // The menu still shows: the reader is not lost, they are early. Keeping it
    // means the page can point at what *is* open rather than just saying the
    // words.
    let chrome = views::Chrome {
        section: "",
        sections: &sections,
    };
    let body = views::not_released();
    (
        StatusCode::NOT_FOUND,
        Html(views::layout("Not open yet", &chrome, None, body).into_string()),
    )
        .into_response()
}

/// Whether a failing request may describe itself to the reader.
///
/// This used to be unconditional, and the reasoning held while the only
/// reader was the operator: a query error is a bug worth reading rather than
/// something to hide behind a generic apology. On a public host the same page
/// hands a stranger the database path, the SQL that failed and a good deal of
/// the schema, which is a worse trade. EQLDB_ERROR_DETAIL=1 asks for the old
/// behaviour; the log gets the whole chain either way.
static ERROR_DETAIL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct AppError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        eprintln!("[eqldb-web] {:#}", self.0);
        // A busy database is not a broken page. 503 says come back, 500 says
        // something is wrong with the site -- and the difference is what a
        // crawler, a monitor and a reader all act on differently. The
        // `Retry-After` is short because the condition clears as soon as one
        // request finishes.
        if let Some(busy) = self.0.downcast_ref::<PoolSaturated>() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, "2")],
                Html(format!(
                    "<h1>Busy</h1><p>The database is serving as many requests as it \
                     can right now ({} at once). Try again in a moment.</p>",
                    busy.max
                )),
            )
                .into_response();
        }
        let body = if ERROR_DETAIL.load(std::sync::atomic::Ordering::Relaxed) {
            format!("<pre>{}</pre>", html_escape(&format!("{:#}", self.0)))
        } else {
            // No apology and no detail: say what happened and that somebody
            // can see it, which is the part a reader can act on.
            "<h1>Something went wrong</h1><p>That page could not be built. \
             The failure is in the server's log.</p>"
                .to_string()
        };
        (StatusCode::INTERNAL_SERVER_ERROR, Html(body)).into_response()
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

type PageResult = std::result::Result<Response, AppError>;

/// Not `#[tokio::main]`, and the reason is the database.
///
/// Everything from reading the arguments to building the router is
/// synchronous, and some of it opens and queries the store. The synchronous
/// `postgres` client drives a runtime of its own with `block_on`, which
/// panics if it is already inside one — so the runtime starts below, after
/// the store has been opened and asked its startup questions, rather than
/// around the whole program. Per-request access is the other half of this;
/// see `App::with`.
fn main() {
    if let Err(e) = run() {
        eprintln!("eqldb-web: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut db = std::env::var("EQLDB_DATABASE").unwrap_or_default();
    // Which PostgreSQL namespace to read. `game`
    // is the live one and the promote step renames into it, so this is a fact
    // about the deployment rather than about the database.
    let mut schema = std::env::var("EQLDB_PG_SCHEMA").unwrap_or_default();
    let mut addr: SocketAddr = std::env::var("EQLDB_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8778".to_string())
        .parse()?;

    // Administering the upload service, rather than serving the site.
    //
    // These are here rather than in `eqldb-ingest`, which is where every
    // other operator command lives, for one reason: they write `state.sqlite`
    // in the upload directory, so they have to run on the machine that holds
    // it. For a public site that is the server, and `eqldb-ingest` does not go
    // to the server — it is the parser, and nothing parses remotely. Without
    // these flags a token could only be issued on a box the upload directory
    // is not on, which is to say not at all.
    //
    // The implementations are `eqldb_core::uploads::admin`, shared with
    // ingest, so the two cannot drift about what a span means or how a token
    // is printed.
    let mut uploads_dir_flag: Option<String> = None;
    // Where this deployment answers, for the absolute URLs a link preview
    // needs. `EQLDB_BASE_URL=https://eqldb.hammackj.com` in the unit file, or
    // the flag. Empty on a local run, and a preview then carries no picture
    // rather than one pointing at 127.0.0.1.
    let mut base_url = std::env::var("EQLDB_BASE_URL").unwrap_or_default();
    let (mut issue, mut revoke, mut expires_in, mut forget) = (None, None, None, None);
    let (mut list_tokens, mut list_uploads, mut list_shots) = (false, false, false);
    let (mut forget_shot, mut take_from) = (None, None);
    let mut forget_bundle = None;
    let mut list_orphans = false;

    // Accounts. These act on the PostgreSQL `site` schema rather than on the
    // upload directory, and are here for the same reason the upload commands
    // are: they need the machine the database is on, and there is no signup,
    // so this is the only way an account is ever made.
    let mut list_accounts = false;
    let (mut add_account, mut set_password, mut set_role) = (None, None, None);
    let (mut disable_account, mut enable_account, mut role_flag) = (None, None, None);
    // Carrying the stated JSON assets into the content store, once.
    let mut import_stated: Option<String> = None;
    let mut promote_content = false;
    let mut stand_down: Option<String> = None;
    let mut stand_down_dry = false;
    let mut import_marks = false;
    let mut import_ranks: Option<String> = None;
    let mut list_content = false;

    // Whether `--db` was given, as opposed to the environment or the default.
    // Only an argv credential is readable by other accounts, so only an argv
    // credential is refused; see below.
    let mut db_on_argv = false;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--db" => {
                db = it.next().unwrap_or_default();
                db_on_argv = true;
            }
            "--schema" => schema = it.next().unwrap_or_default(),
            "--listen" => addr = it.next().unwrap_or_default().parse()?,
            "--uploads-dir" => uploads_dir_flag = it.next(),
            "--base-url" => base_url = it.next().unwrap_or_default(),
            "--issue-token" => issue = it.next(),
            "--revoke-token" => revoke = it.next(),
            "--expires-in" => expires_in = it.next(),
            "--tokens" => list_tokens = true,
            "--uploads" => list_uploads = true,
            "--forget-log" => forget = it.next(),
            "--forget-bundle" => forget_bundle = it.next(),
            "--shots" => list_shots = true,
            "--orphans" => list_orphans = true,
            "--forget-shot" => forget_shot = it.next(),
            "--take-records" => take_from = it.next(),
            "--accounts" => list_accounts = true,
            "--add-account" => add_account = it.next(),
            "--set-password" => set_password = it.next(),
            "--set-role" => set_role = it.next(),
            "--disable-account" => disable_account = it.next(),
            "--enable-account" => enable_account = it.next(),
            "--role" => role_flag = it.next(),
            "--import-stated" => import_stated = it.next(),
            "--promote-content" => promote_content = true,
            "--stand-down" => stand_down = it.next(),
            "--stand-down-dry-run" => stand_down_dry = true,
            "--import-marks" => import_marks = true,
            "--import-icon-ranks" => import_ranks = it.next(),
            "--content" => list_content = true,
            "-h" | "--help" => {
                println!("usage: eqldb-web [--schema NAME] [--listen ADDR:PORT]");
                println!("                 [--base-url URL]");
                println!();
                println!("  The database is the postgresql:// URL in $EQLDB_DATABASE. There");
                println!("  is no --db: the URL carries a password and argv is world-readable.");
                println!("  --schema which PostgreSQL namespace to read; default game.");
                println!("           $EQLDB_PG_SCHEMA");
                println!();
                println!("Running the site is the default. The rest administer the upload");
                println!("service, and act on $EQLDB_UPLOADS or --uploads-dir instead of");
                println!("starting a server:");
                println!();
                println!("  --issue-token WHO   issue a write token and print it once");
                println!("  --expires-in SPAN   make it stop working after 30m, 12h, 7d, 4w.");
                println!("                      Without it the token never expires, which is");
                println!("                      wrong for one posted anywhere public.");
                println!("  --revoke-token WHO  withdraw it");
                println!("  --tokens            who has one, when it was last used");
                println!("  --uploads           what each contributor has sent");
                println!("  --shots             every picture, with its key");
                println!("  --orphans           stored files with no catalogue row, staging");
                println!("                      left behind, and rows with no file. Reports;");
                println!("                      removes nothing.");
                println!("  --forget-shot WHO:KEY");
                println!("                      take one picture back out: the row and");
                println!("                      the file. A stat already transcribed from");
                println!("                      it is a person's work and stays.");
                println!("  --forget-log WHO:KEY");
                println!("                      take one back out: the row and the file.");
                println!("                      The parser history is not here — it is on");
                println!("                      whichever machine parses, and eqldb-ingest");
                println!("                      --forget-log --work drops it there.");
                println!("  --forget-bundle WHO:ID");
                println!("                      take a stored bundle back out: the row and");
                println!("                      the file. Not its facts — once ingested,");
                println!("                      those are in the site under its");
                println!("                      contributor's name, and only another bundle");
                println!("                      of theirs replaces them.");
                println!("  --take-records DIR  fold another copy's upload records into");
                println!("                      this one, as deploy/fetch-uploads.sh does");
                println!("                      after bringing the files down. Rows are");
                println!("                      added, never overwritten.");
                println!("  --uploads-dir PATH  where the logs are [or $EQLDB_UPLOADS]");
                println!();
                println!("Accounts, in the PostgreSQL `site` schema. There is no signup, so");
                println!("this is how every account is made. $EQLDB_DATABASE must be the");
                println!("postgresql:// URL; a password is never taken as an argument.");
                println!();
                println!("  --accounts          who has one, and what they may do");
                println!("  --add-account NAME --role ROLE");
                println!("                      make one, asking for a password twice. The");
                println!("                      first has to be an admin: nothing else can");
                println!("                      create the second.");
                println!("  --role ROLE         contributor, editor or admin");
                println!("  --set-password NAME give somebody a new one. Signs them out");
                println!("                      everywhere, which is the point of doing it.");
                println!("  --set-role NAME --role ROLE");
                println!("  --disable-account NAME");
                println!("                      turn it off and end its sessions. The last");
                println!("                      admin is refused.");
                println!("  --enable-account NAME");
                println!();
                println!("Authored content, in the same schema. Recipes and raids used to");
                println!("live in assets/*.json, which only worked on the machine the file");
                println!("was on -- the builders on the live site had no file to write.");
                println!();
                println!("  --content           what is drafted, waiting and live");
                println!("  --import-stated DIR carry assets/recipes.json and raids.json");
                println!("  --promote-content  lay the live overlay into the game schema again");
                println!(
                    "  --stand-down WHO   take every live reading from WHO out of the overlay,"
                );
                println!(
                    "                     which is the `site` half of a withdrawal. The other"
                );
                println!(
                    "                     half is eqldb-ingest --withdraw WHO, and neither is"
                );
                println!("                     enough alone. --stand-down-dry-run to rehearse.");
                println!("  --import-marks     carry the marks already in game into site, once");
                println!("                      into the content store, as published. Safe to");
                println!("                      run twice: it skips anything already live.");
                return Ok(());
            }
            other => anyhow::bail!("unexpected argument {other}"),
        }
    }

    // Administer and exit, before anything opens the site database or binds a
    // port. A token is issued by a person at a terminal, usually on a server
    // already running one of these; starting a second listener to do it would
    // fail on the port and look like the token command was broken.
    let admin = issue.is_some()
        || revoke.is_some()
        || forget.is_some()
        || forget_shot.is_some()
        || forget_bundle.is_some()
        || take_from.is_some()
        || list_tokens
        || list_uploads
        || list_shots
        || list_orphans;
    if admin {
        let dir = uploads_dir_flag
            .or_else(|| std::env::var("EQLDB_UPLOADS").ok())
            .filter(|d| !d.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("pass --uploads-dir, or set EQLDB_UPLOADS: the records live there")
            })?;
        let dir = std::path::PathBuf::from(dir);
        if issue.is_some() || revoke.is_some() || list_tokens {
            eqldb_core::uploads::admin::tokens(
                &dir,
                issue.as_deref(),
                revoke.as_deref(),
                list_tokens,
                expires_in.as_deref(),
            )?;
        }
        if let Some(from) = take_from.as_deref() {
            eqldb_core::uploads::admin::take_records(&dir, std::path::Path::new(from))?;
        }
        if list_shots {
            eqldb_core::uploads::admin::shots(&dir, None)?;
        }
        if list_orphans {
            eqldb_core::uploads::admin::orphans(&dir)?;
        }
        if let Some(spec) = forget_shot.as_deref() {
            eqldb_core::uploads::admin::forget_shot(&dir, spec)?;
        }
        // The census of a bundle being forgotten goes with it. It lives in
        // `site` rather than beside the file, so this is the one upload
        // command that has to reach the database --- and it says so if it
        // cannot, rather than reporting a clean removal over a record that is
        // still there. What the counts are *for* is judging the next bundle
        // against this sender's history, and a bundle nobody can open any
        // more has no business being in it.
        if let Some(spec) = forget_bundle.as_deref() {
            let (who, id) = spec.split_once(':').unwrap_or((spec, ""));
            if db.starts_with("postgres") {
                match eqldb_core::site::Site::open_pg(&db)
                    .and_then(|s| s.forget_census(who, id).map(|n| (s, n)))
                {
                    Ok((_, n)) if n > 0 => println!("  forgot {n} census row(s) as well"),
                    Ok(_) => {}
                    Err(e) => eprintln!(
                        "  the file is going, and its census is not: {e:#}\n                           Those counts still weigh on what this sender's next \n                           bundle is compared against."
                    ),
                }
            } else {
                eprintln!(
                    "  no $EQLDB_DATABASE, so any census of this bundle is left \n                       where it is. Set it to the postgresql:// URL to have it \n                       removed too."
                );
            }
        }

        if list_uploads || forget.is_some() || forget_bundle.is_some() {
            // No `--work`: the parser history lives wherever the parsing
            // happens, which is deliberately not this machine. `admin::uploads`
            // says so plainly rather than reporting a clean removal, because
            // "the file is gone and its facts are not" is the failure worth
            // being loud about.
            eqldb_core::uploads::admin::uploads(
                list_uploads,
                forget.as_deref(),
                forget_bundle.as_deref(),
                Some(dir.as_path()),
                None,
            )?;
        }
        return Ok(());
    }

    // The credential does not go on the command line -- see the same refusal
    // in eqldb-ingest, which this is the other half of.
    //
    // The unit file is written 0600 so the password is not readable, and then
    // `ExecStart=` used to pass it as `--db postgresql://eqldb_web:PASSWORD@...`
    // and the kernel published it in `/proc/<pid>/cmdline`, mode 0444, for
    // the life of the service. Every local account on the droplet could read
    // it, and there are four. The careful half was undone by the next line.
    //
    // `eqldb_web` only reads, so what leaked was a faster way to get data the
    // site serves anyway -- but a password in the clear on a public host is
    // still a password in the clear, and the same unit shape would have
    // exposed the write role the day anything ran that way.
    //
    // `EnvironmentFile=` in the unit now, pointing at a 0600 file that
    // deploy.sh writes, because `/proc/<pid>/environ` is 0400. This refuses
    // rather than warns so the old shape cannot come back quietly.
    if db_on_argv && db.starts_with("postgres") {
        anyhow::bail!(
            "refusing a postgresql:// URL on the command line: it carries a \
             password, and /proc/<pid>/cmdline is world-readable.\n\n  \
             Pass it in the environment instead:\n\n    \
             export EQLDB_DATABASE='{}'\n    \
             eqldb-web ...               # without --db\n\n  \
             In the systemd unit that is EnvironmentFile=, not Environment=, \
             so the\n  value is not in `systemctl show` either.",
            "postgresql://USER:PASSWORD@HOST/DB"
        );
    }
    if db_on_argv {
        anyhow::bail!(
            "--db {db}: there is no SQLite site database since EQLDB-179. The \
             database is the postgresql:// URL in $EQLDB_DATABASE."
        );
    }

    // Accounts, and then exit.
    //
    // After the argv refusal above and before anything binds a port, for the
    // reasons each of those has: the URL these need is the one carrying a
    // password, and a person running `--accounts` on the server is running it
    // beside a service that already holds the port.
    let site_admin = list_accounts
        || list_content
        || promote_content
        || import_marks
        || import_ranks.is_some()
        || stand_down.is_some()
        || import_stated.is_some()
        || add_account.is_some()
        || set_password.is_some()
        || set_role.is_some()
        || disable_account.is_some()
        || enable_account.is_some();
    if site_admin {
        return cli::site_admin(
            &db,
            &schema,
            cli::SiteAdminFlags {
                list_accounts,
                list_content,
                promote_content,
                import_marks,
                import_ranks,
                stand_down,
                stand_down_dry,
                import_stated,
                add_account,
                set_password,
                set_role,
                disable_account,
                enable_account,
                role_flag,
            },
        );
    }

    let source = eqldb_core::store::Source::parse(&db, &schema)?;
    let mut store = source.open()?;
    // Individual quests are released one at a time, and a dev server wants to
    // see the ones that are not. Opt in, so a production run that never sets
    // it shows only what has been published.
    let show_unpublished = std::env::var("EQLDB_SHOW_UNPUBLISHED").is_ok_and(|v| v == "1");
    if show_unpublished {
        store.show_unpublished(true);
        println!(
            "[eqldb-web] showing unpublished quests, and quests can be marked here (dev only)"
        );
    }
    // The URL builder needs these before anything is served. Learned from
    // logs, so most zones have none and keep their display-name URL.
    views::learn_zone_shortnames(store.zone_shortnames().unwrap_or_default());
    // Comma separated, and named exactly as the client's own expansion column
    // spells them — "EverQuest" for the base game. A name that matches
    // nothing would show an empty spell list, so the names present in the
    // database are printed beside it rather than left to be guessed at.
    let live_expansions: Vec<String> = std::env::var("EQLDB_EXPANSIONS")
        .unwrap_or_else(|_| DEFAULT_EXPANSIONS.to_string())
        .split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect();
    println!("[eqldb-web] expansions: {}", live_expansions.join(", "));
    // Before the addresses, because which achievements have a page depends
    // on it: an achievement rooted in an expansion this server does not run
    // has none, and an index that did not know that linked to a 404.
    let live: Vec<&str> = live_expansions.iter().map(String::as_str).collect();

    // Every page's address, worked out once. A clash would mean two pages
    // answering at one URL, so it is said out loud rather than resolved by
    // whichever row happened to be inserted last.
    match store.slug_clashes(&live) {
        Ok(c) if c.is_empty() => {}
        Ok(c) => {
            for (kind, s, keys) in &c {
                eprintln!("[eqldb-web] two {kind} pages both want /{kind}/{s}: {keys:?}");
            }
        }
        Err(e) => eprintln!("[eqldb-web] could not check page addresses: {e}"),
    }
    views::learn_slugs(store.page_keys(&live).unwrap_or_default());
    drop(live);
    let census = store.census()?;
    let assets = std::env::var("EQLDB_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("assets"));
    // EQLDB_SECTIONS=spells,aa releases those two and nothing else, for every
    // game. A game can be named to give it its own list — see Released. Unset
    // means the whole site, which is what a local run wants.
    let released = std::env::var("EQLDB_SECTIONS")
        .ok()
        .map(|v| Released::parse(&v))
        .unwrap_or_default();
    // Set before the first request, and never again. A link preview needs
    // absolute URLs and a render function has no other way to learn where
    // this deployment answers.
    if !base_url.is_empty() {
        views::set_base_url(&base_url);
        println!("[eqldb-web] link previews will point at {base_url}");
    }
    if std::env::var("EQLDB_ERROR_DETAIL").is_ok_and(|v| v == "1") {
        ERROR_DETAIL.store(true, std::sync::atomic::Ordering::Relaxed);
        println!("[eqldb-web] error pages will carry their reason");
    }
    // The server's current level cap. 50 for EverQuest Legends today; it is
    // read once here rather than compiled in, because it rises.
    //
    // A value that is not a number, or is outside what a character can be, is
    // refused rather than defaulted: silently falling back to 50 when the unit
    // file says `EQLDB_LEVEL_CAP=fifty` would hide half the catalogue and look
    // exactly like it was meant to.
    let level_cap: i64 = match std::env::var("EQLDB_LEVEL_CAP") {
        Err(_) => DEFAULT_LEVEL_CAP,
        Ok(v) => match v.trim().parse::<i64>() {
            Ok(n) if (1..=HIGHEST_REAL_LEVEL).contains(&n) => n,
            _ => anyhow::bail!(
                "EQLDB_LEVEL_CAP is {v:?}, which is not a level between 1 and \
                 {HIGHEST_REAL_LEVEL}. Refusing to start: defaulting it would \
                 hide most of the spell list and look deliberate."
            ),
        },
    };
    println!("[eqldb-web] level cap: {level_cap}");

    // And which sections answer, so a page that mentions a skill in
    // passing links to it only where the link would resolve.
    views::learn_open_sections(
        eqldb_core::store::SECTION_KEYS
            .iter()
            .filter(|k| released.open(k))
            .map(|k| k.to_string())
            .collect(),
    );
    if released.gating() {
        // Printed rather than assumed. A section name that means nothing —
        // "spels" — silently releases nothing, and a site that quietly holds
        // back everything looks exactly like a site with no data yet.
        let mut open: Vec<&str> = eqldb_core::store::SECTION_KEYS
            .iter()
            .copied()
            .filter(|k| released.open(k))
            .collect();
        open.sort();
        println!(
            "[eqldb-web] released: {}",
            if open.is_empty() {
                "nothing".into()
            } else {
                open.join(", ")
            }
        );
    }
    // Whether the two passes that follow a spell load actually ran.
    //
    // `--spells` replaces the spell table and resets what they write. Both
    // failures are silent — no error, no 404, just a smaller spell list — and
    // this is the last place anybody looks before the site is serving.
    //
    // Reported rather than refused: a checkout with no icons and no lists is
    // a legitimate thing to run, and a site that will not start because an
    // optional asset is missing is worse than one that says so.
    {
        let (spells, hidden, tagged) = store.spell_marks().unwrap_or((0, 0, 0));
        if spells > 0 {
            let listed = |p: &str| -> usize {
                std::fs::read(assets.join(p))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                    .and_then(|v| v.get("spells").and_then(|x| x.as_array()).map(Vec::len))
                    .unwrap_or(0)
            };
            let want_hidden = listed("unobtainable-spells.json");
            if want_hidden > 0 && hidden == 0 {
                println!(
                    "[eqldb-web] warning: assets/unobtainable-spells.json lists \
                     {want_hidden} spell(s) and none are marked in the database. \
                     Run: eqldb-ingest --unobtainable assets/unobtainable-spells.json"
                );
            }
            // The wiki pass fills the expansion column for about a fifth of
            // the castable spells. A database where nothing carries one has
            // either never had the pass run or has had a --spells load since.
            if tagged == 0 {
                println!(
                    "[eqldb-web] warning: no spell carries an expansion. Run: \
                     eqldb-ingest --wiki-spells assets/wiki-spells.json"
                );
            }
        }
    }

    // Where uploaded logs are kept, and whether uploads happen at all.
    //
    // Unset means the endpoint does not exist: it answers 404 like any other
    // path the site does not serve, rather than 403, because "no upload here"
    // is the truth and an endpoint that admits to existing invites attempts at
    // it. The README's claim is that this site is public read and private
    // write, and that has to stay true of a default build.
    let uploads: Option<std::path::PathBuf> = std::env::var("EQLDB_UPLOADS")
        .ok()
        .map(std::path::PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = &uploads {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("creating the upload directory {}", dir.display()))?;
        println!(
            "[eqldb-web] uploads: {} (POST /api/shots, /api/bundle, \
             /api/readings; bearer token)",
            dir.display()
        );
        let who = uploads::uploaders();
        if who.is_empty() {
            println!("[eqldb-web] uploads: EQLDB_UPLOADERS is empty, so every token is refused");
        } else {
            println!("[eqldb-web] uploads: admitted senders {}", who.join(", "));
        }
    }

    // Accounts, declared rather than discovered.
    //
    // `EQLDB_ACCOUNTS=1` says this deployment has them, and a failure to open
    // the schema is then fatal. That is the point of the variable: without
    // it, a box whose grants had not been applied would start, serve every
    // public page, and answer 404 on /login -- which reads as "that feature
    // is not deployed yet" rather than as the misconfiguration it is. An
    // operator who asked for accounts and did not get them should be told at
    // start, in the journal, once.
    //
    // Opening also migrates, which is how the tables come to exist: eqldb_web
    // holds CREATE on `site` for exactly this. See postgres-setup.sh.
    let want_accounts = std::env::var("EQLDB_ACCOUNTS").is_ok_and(|v| v == "1");
    let site = if want_accounts {
        anyhow::ensure!(
            db.starts_with("postgres"),
            "EQLDB_ACCOUNTS=1, but $EQLDB_DATABASE is {db:?}. Accounts live in \
             the PostgreSQL `site` schema."
        );
        let first = eqldb_core::site::Site::open_pg(&db).context(
            "opening the `site` schema. EQLDB_ACCOUNTS=1 asked for accounts, so \
             this is fatal rather than a site without a login. If the grants \
             are missing, `sudo /srv/eqldb/postgres-setup.sh` applies them.",
        )?;
        let n = first.accounts()?.len();
        println!(
            "[eqldb-web] accounts: {} in the `site` schema (v{}){}",
            n,
            first.schema_version()?,
            if n == 0 {
                " -- `--add-account NAME --role admin` makes the first"
            } else {
                ""
            }
        );
        Some(SitePool::new(db.clone(), first))
    } else {
        if show_unpublished {
            println!(
                "[eqldb-web] no accounts (EQLDB_ACCOUNTS unset); \
                 EQLDB_SHOW_UNPUBLISHED gives this server an editor's rights"
            );
        }
        None
    };

    let app = App {
        editable: show_unpublished,
        site: Arc::new(site),
        store: Arc::new(StorePool::new(source.clone(), show_unpublished, store)),
        assets: Arc::new(assets),
        released: Arc::new(released),
        level_cap,
        live_expansions: Arc::new(live_expansions),
        state: Arc::new(match &uploads {
            Some(dir) => Some(Mutex::new(UploadState::open(dir)?)),
            None => None,
        }),
        uploads: Arc::new(uploads),
    };

    println!(
        // `describe`, never `db`: since --db takes a URL, the raw string
        // carries a password and this line goes to the journal.
        "[eqldb-web] {}: {} items, {} creatures, {} recipes, {} contributor(s)",
        source.describe(),
        census.items,
        census.creatures,
        census.recipes,
        census.contributors
    );

    let router = routes::router(app);

    // Named without its password: a URL carries a credential and this line
    // reaches the journal.
    println!("[eqldb-web] reading {}", source.describe());

    // And only now a runtime, with everything it will serve already built.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async move {
            let listener = tokio::net::TcpListener::bind(addr).await?;
            println!("[eqldb-web] listening on http://{addr}");
            axum::serve(listener, router).await?;
            Ok::<(), anyhow::Error>(())
        })
}

// ------------------------------------------------------------------ handlers

/// Nothing here is for a search engine.
///
/// The blog bakes its tooltips from the JSON at build time, so the spell text
/// it wants indexed is already in its own pages, on the domain where ranking
/// matters. What is left here is a data source and an image host, and every
/// page of it is one row of a table the game shipped — 145,000 of them, near
/// identical, which is the exact shape of what a search engine is right to
/// treat as thin. Allakhazam and Lucy have had this data indexed for twenty
/// years; there is no gap to fill.
///
/// It is also 145,000 pages of load on a shared box, repeated by every
/// crawler forever, for nobody's benefit.
///
/// Readers are unaffected: this asks crawlers not to index, and a link from
/// a post opens the page as it always did.
/// The bots that are not crawlers.
///
/// A chat client asked to preview a pasted link fetches exactly the one page
/// somebody already chose to share, reads its `og:` tags and fetches nothing
/// else. That is the opposite of a crawl, and refusing it does not save a
/// byte of load -- it only means a link into eqldb arrives in a Discord
/// channel as a bare blue URL while every other site in the conversation
/// shows what it is.
///
/// Discord's unfurler honours robots.txt, which is why the site-wide
/// `Disallow` was enough to stop it on its own, before a single `og:` tag was
/// missing. Named one at a time rather than by opening the site up: the rule
/// above still holds for anything that would walk the whole thing.
const UNFURLERS: &[&str] = &[
    "Discordbot",
    "Twitterbot",
    "Slackbot-LinkExpanding",
    "facebookexternalhit",
    "TelegramBot",
    "WhatsApp",
    "Mastodon",
    "Iframely",
    "SkypeUriPreview",
    "LinkedInBot",
    "redditbot",
    "Signal",
];

async fn robots() -> impl IntoResponse {
    // Built from lines rather than one continued literal. The previous form
    // was a `\n\`-continued string and a later edit dropped the backslashes,
    // which put eight spaces in front of `Disallow: /` -- still a file, no
    // longer reliably a rule.
    let mut out = String::new();
    for line in [
        "# eqldb is a data source for hammackj.com, not a site to index.",
        "# The spell pages are a transcription of the game's own table and",
        "# add nothing to a search result that Allakhazam has not had for",
        "# twenty years.",
        "#",
        "# Nothing here is hidden: follow a link and the page opens.",
        "",
        "User-agent: *",
        "Disallow: /",
        "",
        "# A link preview is not a crawl. Each of these fetches the one page",
        "# somebody pasted, reads its og: tags and stops, so a shared link",
        "# shows what it is instead of arriving as a bare URL.",
    ] {
        out.push_str(line);
        out.push('\n');
    }
    for bot in UNFURLERS {
        out.push_str(&format!("\nUser-agent: {bot}\nAllow: /\n"));
    }
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], out)
}

async fn css() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        style::css(),
    )
}

/// A zone's map, if one is installed.
///
/// The shortname comes out of the database rather than the URL, but it still
/// gets checked before it reaches the filesystem: a value that has been
/// through an ingest is not the same thing as a value nobody can influence,
/// and `../` in a zone shortname should fail here rather than somewhere more
/// interesting.
/// The map for a zone, where this site can say which zone it is.
///
/// `assets/maps` is eqmaps' output over a licensed *EverQuest* install: all
/// 253 classic zones, geometry read out of the `.s3d` archives. EverQuest
/// Legends runs the original world, so where the two games share a zone the
/// picture is the same picture — but they do not share all of them, and the
/// directory is the wrong shape to tell them apart. 186 files landed here and
/// only 25 belong to a zone eqldb has ever been shown. The rest are Kunark,
/// Velious, Luclin: `burningwood`, `charasis`, `bazaar`. Serving those says
/// this game has zones it does not have, which is the defect the item
/// catalogue was pulled for.
///
/// So a file is served only where a log has paired its shortname with a zone,
/// which is the same rule `zone_shortnames` already answers for the zone page.
/// A file on disk with no pairing is not a map of anything this site can name.
///
/// It is deliberately not a hand-written list of which zones Legends has.
/// That would be a claim needing its own upkeep, and a wrong entry in it is
/// invisible. A pairing is an observation — somebody zoned in and the log said
/// so — and it heals itself: walk into Blackburrow once and its map appears,
/// no edit anywhere. The cost is the far side of the same coin, 114 zones the
/// game has that nobody has walked into yet (EQLDB-76) draw no map.
fn zone_map_svg(app: &App, short: &str) -> Option<String> {
    if short.is_empty()
        || short.len() > 32
        || !short
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return None;
    }
    if !zone_short_is_known(app, short) {
        return None;
    }
    std::fs::read_to_string(app.assets.join("maps").join(format!("{short}.svg"))).ok()
}

/// Whether a log has ever paired this shortname with a zone.
fn zone_short_is_known(app: &App, short: &str) -> bool {
    app.with(|s| s.zone_shortnames())
        .map(|pairs| pairs.iter().any(|(_, sh)| sh == short))
        .unwrap_or(false)
}

/// Render a page inside the chrome for a section.
///
/// `section` is the URL segment the navigation bar highlights. Detail pages
/// pass the section they belong to — an AA's page is part of "aa" — so the bar
/// shows where you are rather than going blank on every page that is not a
/// list.
fn page(
    title: &str,
    section: &str,
    nav: &(Present, Vec<ServerView>),
    body: maud::Markup,
) -> Response {
    page_previewed(title, section, nav, None, body)
}

/// An editing page, with the trail back to `/admin` above it.
///
/// The crumb is prepended here rather than inside each view so that adding an
/// editing page cannot mean forgetting it, and so the thirteen of them cannot
/// drift into thirteen slightly different back-links --- which is how
/// `review_one`'s hand-written one came to be the only one on the site.
///
/// `trail` is what comes *after* `Editing`; see [`views::crumbs`].
fn editing_page(
    title: &str,
    section: &str,
    nav: &(Present, Vec<ServerView>),
    trail: &[(&str, &str)],
    body: maud::Markup,
) -> Response {
    page(
        title,
        section,
        nav,
        maud::html! { (views::crumbs(trail)) (body) },
    )
}

/// The same, for a page worth showing when somebody pastes a link to it.
///
/// Separate rather than a sixth argument on `page`, because fifty callers are
/// list pages and index pages that have nothing of their own to preview --
/// the site's own description is the right answer for all of them, and making
/// each one say so would be fifty copies of `None`.
fn page_previewed(
    title: &str,
    section: &str,
    nav: &(Present, Vec<ServerView>),
    preview: Option<&views::Preview>,
    body: maud::Markup,
) -> Response {
    let (sections, servers) = nav;
    let chrome = views::Chrome { section, sections };
    let mut res = Html(views::layout(title, &chrome, preview, body).into_string()).into_response();
    // Remember an explicit choice. Only when one is actually marked: a page
    // rendered without a selection must not write a cookie, or the first
    // pageview would pin whichever server happened to sort first and the
    // reader would never have chosen anything.
    if let Some(sv) = servers.iter().find(|sv| sv.on) {
        // HttpOnly because nothing in the page reads this back — the picker
        // is a form that submits `?s=`, and the server writes the cookie. It
        // costs nothing here and takes the cookie out of reach of any script
        // that ever manages to run on the page.
        //
        // Not Secure: it records which ruleset to read evidence under, not
        // anything worth protecting, and a run over plain HTTP on a LAN
        // address would silently stop remembering the choice.
        if let Ok(v) = header::HeaderValue::from_str(&format!(
            "{SERVER_COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax; HttpOnly",
            sv.server
        )) {
            // `append` rather than `insert`: the theme middleware may set a
            // cookie on this same response, and `insert` would replace it.
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

/// Accept or reject, with the reason a rejection needs.
#[derive(Deserialize)]
struct DecideForm {
    csrf: String,
    action: String,
    #[serde(default)]
    why: String,
}

/// What a *page* gets when the reader is not an editor.
///
/// Two answers, because there are two situations and they want different
/// things said. A site with no accounts has no sign-in to offer, so this is
/// the same "not open" page every unreleased section shows -- which is the
/// truth there. A site with accounts is usually being reached by somebody
/// who has one and is not signed in, and telling them "not open" would be
/// unhelpful and slightly untrue.
///
/// 404 either way. A path a reader may not use is a path this site does not
/// have, as far as they can tell, and that is the answer every other closed
/// door here gives.
/// The addresses the editing pages used to have, sending each to its new one.
///
/// # Why they moved
///
/// Eleven editor-only pages sat at the top level --- `/reviews`, `/bundles`,
/// `/tokens`, `/flagged`, `/item-tags`, four builders and two review queues
/// --- beside `/items`, `/spells` and `/zones`. A reader who guesses a URL on
/// this site is guessing at game data, and every one of those names was a
/// plausible guess that turned out to be a locked door. `/admin/...` says
/// which kind of page it is before the gate does.
///
/// # Every path is listed, and the list is the test's fixture
///
/// A wildcard `/{old}` catch-all would have been shorter and would also have
/// swallowed every genuine 404 on the site. These are enumerated, and
/// `every_moved_page_still_answers_at_its_old_address` walks the same table
/// so a page added to one and not the other is a failing test rather than a
/// dead bookmark.
///
/// The two with parameters are separate because a redirect has to rebuild the
/// path, not just prefix it.
const MOVED: &[(&str, &str)] = &[
    ("/reviews", "/admin/reviews"),
    ("/reviews/prompt", "/admin/reviews/prompt"),
    ("/bundles", "/admin/bundles"),
    ("/tokens", "/admin/tokens"),
    ("/flagged", "/admin/flagged"),
    ("/item-tags", "/admin/item-tags"),
    ("/item-icon", "/admin/item-icon"),
    ("/item-icons", "/admin/item-icons"),
    ("/recipe-builder", "/admin/recipe-builder"),
    ("/raid-builder", "/admin/raid-builder"),
    ("/quest-builder", "/admin/quest-builder"),
    ("/npc-editor", "/admin/npc-editor"),
    ("/recipes/review", "/admin/recipes"),
    ("/raids/review", "/admin/raids"),
];

fn moved_under_admin() -> axum::Router<App> {
    let mut r = axum::Router::new();
    for (from, to) in MOVED {
        // `any`, so a POST to an old form action lands on the new handler
        // with its body intact rather than becoming a GET.
        r = r.route(
            from,
            axum::routing::any(
                move |axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
                    // The query string survives: `/recipe-builder?product=X` is
                    // how half the links into these pages are written, and
                    // dropping it would land somebody on an empty form.
                    let q = q.unwrap_or_default();
                    let at = if q.is_empty() {
                        to.to_string()
                    } else {
                        format!("{to}?{q}")
                    };
                    Redirect::permanent(&at)
                },
            ),
        );
    }
    // The two that carry a parameter. Rebuilt rather than prefixed, so the
    // shape of the new path is stated here and not implied.
    r.route(
        "/reviews/{id}",
        axum::routing::any(
            |axum::extract::Path(id): axum::extract::Path<String>| async move {
                Redirect::permanent(&format!("/admin/reviews/{id}"))
            },
        ),
    )
    .route(
        "/reviews/{key}/crop",
        axum::routing::any(
            |axum::extract::Path(key): axum::extract::Path<String>| async move {
                Redirect::permanent(&format!("/admin/reviews/{key}/crop"))
            },
        ),
    )
    .route(
        "/bundles/{who}/{id}",
        axum::routing::any(
            |axum::extract::Path((who, id)): axum::extract::Path<(String, String)>| async move {
                Redirect::permanent(&format!("/admin/bundles/{who}/{id}"))
            },
        ),
    )
}

fn no_editor(app: &App, what: &str, path: &str) -> Response {
    if app.site.is_none() {
        return locked(app);
    }
    let (sections, _) = app.nav();
    let chrome = views::Chrome {
        section: "",
        sections: &sections,
    };
    (
        StatusCode::NOT_FOUND,
        Html(
            views::layout("Not open", &chrome, None, views::needs_sign_in(what, path))
                .into_string(),
        ),
    )
        .into_response()
}

/// What a mutating request gets when its token is absent or wrong.
///
/// 403 and a sentence, not a redirect: the two ways to arrive here are a
/// form left open across a sign-out, and a cross-site submission. The first
/// wants to be told to reload; the second is not reading the answer.
fn stale() -> Response {
    (
        StatusCode::FORBIDDEN,
        "that form is stale -- reload the page and try again",
    )
        .into_response()
}

fn missing(nav: &(Present, Vec<ServerView>), what: &str) -> Response {
    let chrome = views::Chrome {
        section: "",
        sections: &nav.0,
    };
    (
        StatusCode::NOT_FOUND,
        Html(views::layout("Not on file", &chrome, None, views::not_found(what)).into_string()),
    )
        .into_response()
}

async fn fallback(State(app): State<App>) -> Response {
    missing(&app.nav(), "No such page.")
}

// ----------------------------------------------------------------------- api

async fn embed_spell(State(app): State<App>, Path(id): Path<u32>) -> PageResult {
    // Closed with the rest of the spells, as /api/spell is (EQLDB-323).
    if !app.open("spells") {
        return Ok((StatusCode::NOT_FOUND, "spells are not open").into_response());
    }
    let Some(p) = app.with(|s| s.spell(id))? else {
        return Ok((StatusCode::NOT_FOUND, "no such spell").into_response());
    };
    let card = views::spell_tooltip(&p);
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{} · eqldb</title><style>{}\n\
         body {{ margin: 0; background: transparent; }}\n\
         .tt-spell {{ margin: 0; }}\n\
         </style></head><body>{}</body></html>",
        html_escape(&p.name),
        style::TOOLTIP_CSS,
        card.into_string()
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            // Spells change when the game patches, not between page views.
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        Html(html),
    )
        .into_response())
}

/// Every zone map eqldb holds, as data.
///
/// eqldb is where the Legends maps live. They are built by eqmaps out of the
/// client's own geometry and were previously reachable only by being inlined
/// into a zone page, which is no use to anything that wants the file. This
/// lists what exists, keyed by the shortname the file is named for, with the
/// zone's display name where a log has taught eqldb the pairing.
async fn map_index(State(app): State<App>) -> std::result::Result<Response, AppError> {
    if !app.open("zones") {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not on file"})),
        )
            .into_response());
    }
    let named: std::collections::HashMap<String, String> = app
        .with(|s| s.zone_shortnames())?
        .into_iter()
        .map(|(zone, short)| (short, zone))
        .collect();
    let dir = app.assets.join("maps");
    let mut out: Vec<serde_json::Value> = Vec::new();
    let mut unpaired = 0usize;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(short) = name.strip_suffix(".svg") else {
                continue;
            };
            // A file whose shortname no log has paired with a zone is not
            // listed and is not served — see `zone_map_svg`, which holds the
            // rule. This listing used to carry them with a null `zone`, on the
            // reading that the map was fine and only its label was missing.
            // That was wrong in the other direction: most of them are zones
            // EverQuest Legends does not have.
            let Some(zone) = named.get(short) else {
                unpaired += 1;
                continue;
            };
            out.push(serde_json::json!({
                "shortname": short,
                "zone": zone,
                "url": format!("/maps/{name}"),
                "bytes": e.metadata().map(|m| m.len()).unwrap_or(0),
            }));
        }
    }
    out.sort_by(|a, b| a["shortname"].as_str().cmp(&b["shortname"].as_str()));
    Ok(Json(serde_json::json!({
        "note": "Zone maps for EverQuest Legends, built by eqmaps from a \
                 client's own geometry. Named for the client's shortname. \
                 Only zones a log has walked into are here: eqmaps reads a \
                 licensed EverQuest install, which has zones this game does \
                 not, and a map eqldb cannot pair with a zone it knows is a \
                 map of nothing it can name.",
        "count": out.len(),
        "unpaired": unpaired,
        "maps": out,
    }))
    .into_response())
}

/// One zone map.
///
/// The filename is checked against an exact shape rather than sanitised,
/// like the spell icon sheets: a shortname is lowercase letters, digits,
/// underscore and dash, and nothing else reaches the filesystem.
async fn map_svg(
    State(app): State<App>,
    Path(file): Path<String>,
) -> std::result::Result<Response, AppError> {
    if !app.open("zones") {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let Some(short) = file.strip_suffix(".svg") else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Some(svg) = zone_map_svg(&app, short) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        svg,
    )
        .into_response())
}

#[cfg(test)]
#[path = "tests/icon_state_tests.rs"]
mod icon_state_tests;

#[cfg(test)]
#[path = "tests/etag_tests.rs"]
mod etag_tests;

#[cfg(test)]
#[path = "tests/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/uploader_tests.rs"]
mod uploader_tests;

#[cfg(test)]
#[path = "tests/media_tests.rs"]
mod media_tests;

#[cfg(test)]
#[path = "tests/page_tests.rs"]
mod page_tests;

#[cfg(test)]
#[path = "tests/pool_tests.rs"]
mod pool_tests;

#[cfg(test)]
#[path = "tests/token_page_tests.rs"]
mod token_page_tests;

#[cfg(test)]
#[path = "tests/builder_mark_tests.rs"]
mod builder_mark_tests;

#[cfg(test)]
#[path = "tests/overlay_tests.rs"]
mod overlay_tests;

#[cfg(test)]
#[path = "tests/quest_builder_tests.rs"]
mod quest_builder_tests;

#[cfg(test)]
#[path = "tests/recipe_editor_tests.rs"]
mod recipe_editor_tests;

#[cfg(test)]
#[path = "tests/release_gate_tests.rs"]
mod release_gate_tests;

#[cfg(test)]
#[path = "tests/admin_page_tests.rs"]
mod admin_page_tests;

#[cfg(test)]
#[path = "tests/review_tests.rs"]
mod review_tests;

#[cfg(test)]
#[path = "tests/maintenance_flag_tests.rs"]
mod maintenance_flag_tests;

#[cfg(test)]
#[path = "tests/bundle_page_tests.rs"]
mod bundle_page_tests;

#[cfg(test)]
#[path = "tests/icon_sheet_tests.rs"]
mod icon_sheet_tests;

#[cfg(test)]
#[path = "tests/ability_icon_tests.rs"]
mod ability_icon_tests;

// The handler code as text, for the tests that read it (EQLDB-204). At the
// end, not with the other `mod`s: `source_text::code()` cuts each file at its
// first column-zero `#[cfg(test)]`, and one up there would cut everything.
// The handler code as text, for the tests that read it (EQLDB-204).
#[cfg(test)]
#[path = "../tests/common/source.rs"]
mod source_text;

#[cfg(test)]
#[path = "tests/bundle_admission_tests.rs"]
mod bundle_admission_tests;
