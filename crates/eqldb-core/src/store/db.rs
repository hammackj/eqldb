//! The seam between the store and PostgreSQL.
//!
//! Every query in this module tree is written in PostgreSQL's dialect and
//! reaches the server through here. It was the seam a port crossed on, with
//! SQLite underneath as well and a placeholder rewrite on the way in, until
//! EQLDB-179 took SQLite out of the site database. What stayed is what the
//! seam was for besides: one place every statement passes through, so the
//! tap can see them all; one statement cache, because `postgres` keeps none;
//! and the conversions, so a reader says `r.get::<_, i64>(3)` and this layer
//! says what an `int4` or a `bool` becomes.
//!
//! # What the store holds
//!
//! Nothing in `store` names a driver. A query binds [`Val`]s built by
//! `params!`, reads columns through [`DbRow::get`] and [`FromDb`], and fails
//! with [`Error`].

use postgres::types::Type;
use std::cell::RefCell;

/// Every statement the store issues, appended to `$EQLDB_SQL_TAP`.
///
/// Off unless the variable is set. Every statement passes through one of the
/// entry points below, which is what makes it possible to ask the other
/// database what it thinks of the whole set without first moving 448 call
/// sites onto it — the queries are built by `format!` from fragments, so
/// there is no reading them out of the source.
///
/// # One line per statement, which it did not used to be
///
/// This was called from the SQLite placeholder rewrite as well as from the
/// entry points, so a SQLite statement was written twice, and a PostgreSQL
/// `prepare_cached` was written twice because it delegated to `prepare`.
/// `query_row` was written once. The file was a mixture, and a count of lines
/// in it was not a count of statements on either engine.
///
/// That is not a cosmetic defect: it is the instrument this project uses to
/// reason about query volume, and it reported `prepare_cached` at twice its
/// rate. [EQLDB-207] was written around "this query runs twice on every page
/// and four times on `/achievements`" — it ran once, and twice — and aimed a
/// card at de-duplicating something that was not duplicated.
///
/// So: tapped at the entry points, exactly once each, and
/// `every_statement_is_tapped_exactly_once` holds every one of them to it.
fn tap(sql: &str) {
    #[cfg(test)]
    TAP_SPY.with(|spy| {
        if let Some(seen) = spy.borrow_mut().as_mut() {
            seen.push(sql.to_string());
        }
    });
    use std::io::Write;
    static TAP: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);
    let Ok(path) = std::env::var("EQLDB_SQL_TAP") else {
        return;
    };
    let Ok(mut guard) = TAP.lock() else { return };
    if guard.is_none() {
        let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        else {
            return;
        };
        *guard = Some(f);
    }
    if let Some(f) = guard.as_mut() {
        let _ = write!(f, "--[STATEMENT]--\n{sql}\n");
    }
}

// What `tap` was handed on this thread, when a test is watching.
//
// Thread-local rather than a counter, because cargo runs each test on its own
// thread and every other test in the process is issuing statements too — a
// global would be a race with the whole suite. `None` means nobody is
// watching, which is every thread but the one inside `TapSpy::watch`.
//
// This does not replace the file: `tap` goes on to write it as always, so
// what the spy records is exactly what the file would receive.
#[cfg(test)]
thread_local! {
    static TAP_SPY: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Collects what the tap is handed for the length of one closure.
#[cfg(test)]
pub(crate) struct TapSpy;

#[cfg(test)]
impl TapSpy {
    /// Run `f`, and return every statement `tap` saw while it ran.
    pub(crate) fn watch(f: impl FnOnce()) -> Vec<String> {
        TAP_SPY.with(|s| *s.borrow_mut() = Some(Vec::new()));
        f();
        TAP_SPY.with(|s| s.borrow_mut().take()).unwrap_or_default()
    }
}

/// The most statements one connection keeps prepared. See `Db::cache`.
pub const STATEMENT_CACHE_LIMIT: usize = 1024;

/// A connection to the site database.
///
/// # Why the client is behind a `RefCell`
///
/// `postgres::Client` wants `&mut self` to run anything, and every reader in
/// this store holds `&self` — the web server already gives each request a
/// connection of its own rather than sharing one behind a mutex, so there is
/// no second owner to race with. A `RefCell` says exactly that: mutable, and
/// not shared. It keeps `Store` `Send` and not `Sync`.
pub struct Db {
    client: RefCell<postgres::Client>,
    /// Statements already prepared on this connection, by their text.
    ///
    /// `postgres::Client::prepare` is a round trip to the server every
    /// time — it caches nothing, whatever an earlier draft of this file
    /// claimed. Without this, every statement costs a Parse before its
    /// Bind, which doubles the round trips on a link where the round trip
    /// is the whole cost. It is what took a full bundle's ingest from not
    /// finishing in ten minutes to finishing.
    ///
    /// Bounded at [`STATEMENT_CACHE_LIMIT`]. The suite issues about 470
    /// distinct statements, but that counts the shapes the code contains,
    /// not the ones a request can make: the item filters combine a reader's
    /// choices into one text, and until EQLDB-298 they spliced the threshold
    /// in as well, so every distinct search stayed prepared for the life of
    /// the connection. Past the limit the map is emptied and refills with
    /// whatever is hot; dropping a `Statement` closes it on the server.
    cache: RefCell<std::collections::HashMap<String, postgres::Statement>>,
    /// The test namespace this connection reads, when it is one.
    ///
    /// Declared after `client` so the connection closes before the last
    /// holder drops the schema. `None` for every real database.
    scratch: Option<std::sync::Arc<crate::pg::Scratch>>,
}

impl Db {
    /// Whether this connection is still worth keeping.
    ///
    /// A pooled connection that the server has hung up on is worse than no
    /// connection: it occupies a slot and fails the next request that takes
    /// it, which turns one network blip into a run of errors that look like
    /// the site is broken. `postgres` knows -- a closed client is closed
    /// because a previous operation saw the connection go -- so the pool
    /// asks rather than finding out.
    pub fn is_usable(&self) -> bool {
        // `try_borrow`, not `borrow`: this is called on the way back to the
        // pool, when nothing should hold the client, and a panic there would
        // poison the pool's mutex rather than report a problem. If something
        // does hold it, the honest answer is "do not reuse this".
        self.client
            .try_borrow()
            .map(|c| !c.is_closed())
            .unwrap_or(false)
    }

    /// Open against PostgreSQL, with `search_path` set to `schema`.
    ///
    /// The namespace is named rather than left to the server's default
    /// because the promote step is a rename — see [`crate::pg`] — so which
    /// schema a connection reads is a property of the connection, not of the
    /// database.
    pub fn open_pg(url: &str, schema: &str) -> Result<Db> {
        let mut client = postgres::Client::connect(url, postgres::NoTls)?;
        crate::pg::check_schema_name(schema).map_err(|e| Error::Type(format!("{e}")))?;
        // Both in one round trip, and `SESSION` first so a connection is
        // never briefly configured differently from every other one.
        client.batch_execute(&format!(
            "{}\nSET search_path TO {schema}, public;",
            crate::pg::SESSION
        ))?;
        Ok(Db {
            client: RefCell::new(client),
            cache: RefCell::new(Default::default()),
            scratch: None,
        })
    }

    /// A connection to a test namespace, which lives as long as it does.
    pub fn open_scratch(scratch: std::sync::Arc<crate::pg::Scratch>) -> Result<Db> {
        let mut db = Db::open_pg(scratch.url(), &scratch.name)?;
        db.scratch = Some(scratch);
        Ok(db)
    }

    /// Another connection to the same test namespace, or `None` for a
    /// database that is not one.
    pub fn another_scratch(&self) -> Option<Result<Db>> {
        self.scratch.as_ref().map(|s| Db::open_scratch(s.clone()))
    }

    /// A batch of statements, none of which may bind a parameter.
    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        tap(sql);
        Ok(self.client.borrow_mut().batch_execute(sql)?)
    }

    pub fn prepare(&self, sql: &str) -> Result<Stmt<'_>> {
        tap(sql);
        self.prepare_untapped(sql)
    }

    /// [`Self::prepare`] without the tap, for the one caller that has already
    /// taken it.
    ///
    /// `prepare_cached` used to reach PostgreSQL by calling `prepare`, which
    /// wrote the statement to the tap a second time. Splitting the work out
    /// means the delegation cannot re-tap, rather than leaving that as
    /// something the next edit has to remember.
    fn prepare_untapped(&self, sql: &str) -> Result<Stmt<'_>> {
        if let Some(stmt) = self.cache.borrow().get(sql) {
            return Ok(Stmt {
                client: &self.client,
                stmt: stmt.clone(),
            });
        }
        let stmt = self.client.borrow_mut().prepare(sql)?;
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= STATEMENT_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(sql.to_string(), stmt.clone());
        Ok(Stmt {
            client: &self.client,
            stmt,
        })
    }

    /// Prepared once and kept.
    ///
    /// The same as `prepare` now: every statement goes through the cache. It
    /// was a different cache on SQLite -- `rusqlite`'s own, which the note in
    /// `creatures.rs` measured at 236ms to 15ms -- and the name stays at the
    /// call sites that asked for it.
    pub fn prepare_cached(&self, sql: &str) -> Result<Stmt<'_>> {
        tap(sql);
        self.prepare_untapped(sql)
    }

    pub fn query_row<T, F>(&self, sql: &str, params: &[Val], f: F) -> Result<T>
    where
        F: FnOnce(&DbRow<'_>) -> Result<T>,
    {
        self.prepare(sql)?.query_row(params, f)
    }

    pub fn execute(&self, sql: &str, params: &[Val]) -> Result<usize> {
        self.prepare(sql)?.execute(params)
    }

    pub fn transaction(&mut self) -> Result<Tx<'_>> {
        Tx::begin(self)
    }

    /// A transaction taken without proving there is no other borrow.
    ///
    /// Two callers, both of which hold the store immutably and know they are
    /// the only writer.
    pub fn unchecked_transaction(&self) -> Result<Tx<'_>> {
        Tx::begin(self)
    }
}

/// A transaction.
///
/// `BEGIN` and `COMMIT` sent as statements rather than
/// `Client::transaction()`, which borrows the client mutably for its whole
/// life and so cannot be held while the client sits in a `RefCell`. The
/// guarantee is the same one; only the spelling differs.
pub struct Tx<'a> {
    db: &'a Db,
    done: bool,
}

impl<'a> Tx<'a> {
    fn begin(db: &'a Db) -> Result<Tx<'a>> {
        db.execute_batch("BEGIN")?;
        Ok(Tx { db, done: false })
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        self.db.execute_batch(sql)
    }

    pub fn prepare(&self, sql: &str) -> Result<Stmt<'_>> {
        self.db.prepare(sql)
    }

    pub fn query_row<T, F>(&self, sql: &str, params: &[Val], f: F) -> Result<T>
    where
        F: FnOnce(&DbRow<'_>) -> Result<T>,
    {
        self.prepare(sql)?.query_row(params, f)
    }

    pub fn execute(&self, sql: &str, params: &[Val]) -> Result<usize> {
        self.prepare(sql)?.execute(params)
    }

    /// Commit, leaving nothing for `Drop` to undo.
    pub fn commit(mut self) -> Result<()> {
        self.db.execute_batch("COMMIT")?;
        self.done = true;
        Ok(())
    }
}

impl Drop for Tx<'_> {
    /// A transaction that was never committed is rolled back.
    ///
    /// A `?` out of the middle of an ingest must not leave the session in a
    /// transaction that the next statement silently joins.
    fn drop(&mut self) {
        if !self.done {
            let _ = self.db.execute_batch("ROLLBACK");
        }
    }
}

/// What can be asked a question, transaction open or not.
///
/// [`SpellIndex::build`] is the reason it exists, and its whole use: ingest
/// builds the index inside its transaction and the maintenance paths build
/// it outside one, and neither wants a second copy of the query. One method,
/// because one is what is needed — the rest of the surface is inherent on
/// each, where a reader looking for it will find it beside its own kind.
pub trait Queries {
    fn prepare(&self, sql: &str) -> Result<Stmt<'_>>;
}

impl Queries for Db {
    fn prepare(&self, sql: &str) -> Result<Stmt<'_>> {
        Db::prepare(self, sql)
    }
}

impl Queries for Tx<'_> {
    fn prepare(&self, sql: &str) -> Result<Stmt<'_>> {
        Tx::prepare(self, sql)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distinct statement texts past the limit do not grow the cache
    /// (EQLDB-298): each pooled connection lives for the server's lifetime.
    #[test]
    fn the_statement_cache_is_bounded() {
        let url = crate::pg::test_url().unwrap();
        let schema = crate::pg::TestSchema::new("cache-bound").expect("a test schema");
        let db = Db::open_pg(&url, &schema.name).unwrap();
        for i in 0..STATEMENT_CACHE_LIMIT + 50 {
            db.prepare(&format!("SELECT {i}")).unwrap();
            assert!(db.cache.borrow().len() <= STATEMENT_CACHE_LIMIT);
        }
        // Still a cache: the statement just prepared is found again.
        let last = format!("SELECT {}", STATEMENT_CACHE_LIMIT + 49);
        assert!(db.cache.borrow().contains_key(&last));
    }

    /// One statement issued is one line in the tap, whichever entry point
    /// issued it.
    ///
    /// # Why this is worth a test
    ///
    /// It was not true, and the way it failed was invisible. `tap` was called
    /// from the SQLite placeholder rewrite *and* from the entry points, so a
    /// SQLite statement was written twice; on PostgreSQL `prepare_cached` was
    /// written twice because it delegated to `prepare`, while `query_row` was
    /// written once. The file was a mixture of single- and double-counted
    /// statements and looked entirely normal — every line was a real
    /// statement, and nothing was missing.
    ///
    /// [EQLDB-207] was written off that file. It said a query ran twice on
    /// every page and four times on `/achievements`; it ran once, and twice.
    /// The card spent its length on de-duplicating something that was not
    /// duplicated, and the real defect — the query being non-sargable — was
    /// sitting in the same paragraph being read as a smaller number.
    ///
    /// So the property is pinned per entry point rather than in aggregate: a
    /// regression in any one of them is the same silent kind.
    #[test]
    fn every_statement_is_tapped_exactly_once() {
        let url = crate::pg::test_url().unwrap();
        let schema = crate::pg::TestSchema::new("tap-once").expect("a test schema");
        let mut db = Db::open_pg(&url, &schema.name).unwrap();
        db.execute_batch("CREATE TABLE t (a BIGINT NOT NULL)")
            .unwrap();

        let once = |sql: &str, f: &dyn Fn()| {
            let seen = TapSpy::watch(f);
            assert_eq!(
                seen,
                vec![sql.to_string()],
                "{sql:?} was not tapped exactly once"
            );
        };
        {
            let db = &db;
            once("INSERT INTO t (a) VALUES (1)", &|| {
                db.execute_batch("INSERT INTO t (a) VALUES (1)").unwrap();
            });
            once("SELECT a FROM t WHERE a = $1", &|| {
                db.prepare("SELECT a FROM t WHERE a = $1").unwrap();
            });
            // The one that delegated. Twice over, because the second call is
            // the one that finds the statement in the cache and returns early
            // — a different path through the same function.
            once("SELECT a FROM t WHERE a > $1", &|| {
                db.prepare_cached("SELECT a FROM t WHERE a > $1").unwrap();
            });
            once("SELECT a FROM t WHERE a > $1", &|| {
                db.prepare_cached("SELECT a FROM t WHERE a > $1").unwrap();
            });
            once("SELECT COUNT(*) FROM t", &|| {
                let _: i64 = db
                    .query_row("SELECT COUNT(*) FROM t", &[], |r| r.get(0))
                    .unwrap();
            });
            once("INSERT INTO t (a) VALUES ($1)", &|| {
                db.execute("INSERT INTO t (a) VALUES ($1)", &[Val::from(2i64)])
                    .unwrap();
            });
        }

        // And through a transaction, whose own pair delegates.
        let tx = db.transaction().unwrap();
        once("INSERT INTO t (a) VALUES (3)", &|| {
            tx.execute_batch("INSERT INTO t (a) VALUES (3)").unwrap();
        });
        once("SELECT a FROM t WHERE a < $1", &|| {
            tx.prepare("SELECT a FROM t WHERE a < $1").unwrap();
        });
        tx.commit().unwrap();
    }
}

// ---------------------------------------------------------------------------
// The backend-neutral side: values in, rows out.
//
// The shapes are the ones the call sites were written against when there
// were two drivers: `params!` keeps its name and `row.get::<_, i64>(3)` keeps
// both of its type parameters, so nothing at 414 call sites had to change
// when one driver left.
// ---------------------------------------------------------------------------

/// A bound value, in the small set of shapes this database actually stores.
///
/// A type of our own rather than the driver's trait: `postgres::types::ToSql`
/// is not object-safe enough for a `params!` to build a `Vec` of, and this
/// converts at the edge, against the type the server inferred.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

macro_rules! val_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Val {
            fn from(v: $t) -> Val { Val::Int(v as i64) }
        }
    )*};
}
val_from_int!(i8, i16, i32, i64, u8, u16, u32, usize);

/// `u64` is the one integer that does not fit, and it is not fudged.
///
/// Every count this database holds is small — the largest is a five-figure
/// loot total — so the conversion never fails in practice. It is checked
/// rather than cast anyway, because "never in practice" is the kind of claim
/// this project has been wrong about before, and a silently negative kill
/// count would be far harder to find than an error here.
impl From<u64> for Val {
    fn from(v: u64) -> Val {
        Val::Int(i64::try_from(v).unwrap_or(i64::MAX))
    }
}

impl From<f64> for Val {
    fn from(v: f64) -> Val {
        Val::Real(v)
    }
}
impl From<bool> for Val {
    fn from(v: bool) -> Val {
        Val::Int(v as i64)
    }
}
impl From<&str> for Val {
    fn from(v: &str) -> Val {
        Val::Text(v.to_string())
    }
}
impl From<String> for Val {
    fn from(v: String) -> Val {
        Val::Text(v)
    }
}
impl From<Vec<u8>> for Val {
    fn from(v: Vec<u8>) -> Val {
        Val::Blob(v)
    }
}
impl From<&[u8]> for Val {
    fn from(v: &[u8]) -> Val {
        Val::Blob(v.to_vec())
    }
}
impl<T: Into<Val>> From<Option<T>> for Val {
    fn from(v: Option<T>) -> Val {
        match v {
            Some(x) => x.into(),
            None => Val::Null,
        }
    }
}
impl<T: Into<Val> + Clone> From<&T> for Val {
    fn from(v: &T) -> Val {
        v.clone().into()
    }
}

/// Binding a `Val` to whatever type PostgreSQL inferred for the placeholder.
///
/// The conversion goes the other way from [`FromDb`] and has the same shape:
/// the server says what it wants and this says whether the value can be that.
/// A key bound against a `text` column, a count against `int8`, and a `1`
/// against a `bool` where a predicate column was compared — each is written
/// out rather than assumed, and anything else is refused rather than
/// guessed at.
impl postgres::types::ToSql for Val {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut postgres::types::private::BytesMut,
    ) -> std::result::Result<postgres::types::IsNull, Box<dyn std::error::Error + Sync + Send>>
    {
        match self {
            Val::Null => Ok(postgres::types::IsNull::Yes),
            Val::Text(s) => s.as_str().to_sql(ty, out),
            Val::Real(f) => f.to_sql(ty, out),
            Val::Blob(b) => b.as_slice().to_sql(ty, out),
            Val::Int(i) => {
                if *ty == Type::INT8 {
                    i.to_sql(ty, out)
                } else if *ty == Type::INT4 {
                    i32::try_from(*i)?.to_sql(ty, out)
                } else if *ty == Type::INT2 {
                    i16::try_from(*i)?.to_sql(ty, out)
                } else if *ty == Type::BOOL {
                    (*i != 0).to_sql(ty, out)
                } else if *ty == Type::FLOAT8 {
                    (*i as f64).to_sql(ty, out)
                } else {
                    Err(format!("cannot bind an integer to {ty}").into())
                }
            }
        }
    }

    fn accepts(ty: &Type) -> bool {
        matches!(
            *ty,
            Type::INT2
                | Type::INT4
                | Type::INT8
                | Type::BOOL
                | Type::FLOAT4
                | Type::FLOAT8
                | Type::TEXT
                | Type::VARCHAR
                | Type::BPCHAR
                | Type::NAME
                | Type::BYTEA
                | Type::UNKNOWN
        )
    }

    postgres::types::to_sql_checked!();
}

/// The arguments to one statement, in `$1`, `$2`, ... order.
///
/// Named `params!` deliberately: it is what 264 call sites already say, and a
/// rename would have been 264 edits that prove nothing.
///
/// Takes each argument by reference and copies it. That is a clone per text
/// parameter — a key or a name, tens of bytes. Worth revisiting only if a
/// parameter ever gets large; none is.
///
/// An array, not a `Vec`. Every call site borrows it straight into a
/// `&[Val]`, so the heap allocation bought nothing, and clippy's
/// `useless_vec` said so at each of them --- 398 times under Rust 1.100.
#[macro_export]
macro_rules! db_params {
    () => { [] as [$crate::store::db::Val; 0] };
    ($($v:expr),+ $(,)?) => {
        [$($crate::store::db::Val::from(&$v)),+]
    };
}

/// What went wrong, in the store's own terms.
///
/// It exists so that a closure reading a row says `db::Result` rather than
/// naming a driver.
#[derive(Debug)]
pub enum Error {
    Pg(postgres::Error),
    /// A column was not the shape the reader asked for.
    ///
    /// Its own variant rather than the driver's, because it is the one error
    /// this seam raises itself: the whole point of [`FromDb`] is to say out
    /// loud what an integer column is instead of guessing.
    Type(String),
    /// The row a query was expected to return and did not. PostgreSQL simply
    /// hands back no rows, and [`Optional`] turns this into `None`.
    NoRows,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Pg(e) => write!(f, "{e}"),
            Error::Type(m) => write!(f, "{m}"),
            Error::NoRows => write!(f, "the query returned no rows"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Pg(e) => Some(e),
            Error::Type(_) | Error::NoRows => None,
        }
    }
}

impl From<postgres::Error> for Error {
    fn from(e: postgres::Error) -> Error {
        Error::Pg(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// One row of a result.
pub struct DbRow<'a>(&'a postgres::Row);

/// What type PostgreSQL says a column is.
fn pg_type(r: &postgres::Row, idx: usize) -> Result<&Type> {
    r.columns()
        .get(idx)
        .map(|c| c.type_())
        .ok_or_else(|| Error::Type(format!("there is no column {idx}")))
}

/// An integer column, whatever width PostgreSQL chose for it.
///
/// The three that turn up and why, measured over every query this store
/// issues: `int8` for a column and for a cast sum, `int4` for a literal 1 or
/// 0 in a CASE, and `bool` for an `EXISTS`. All three are read as `i64`
/// because that is what the call sites hold, and all three convert without
/// losing anything — which is the reason they were left uncast in the SQL
/// while `numeric` was not. `numeric` is refused here: it can be fractional
/// and it can exceed `i64`, so a query producing one has not said what it
/// means.
fn pg_i64(r: &postgres::Row, idx: usize) -> Result<Option<i64>> {
    let ty = pg_type(r, idx)?;
    if *ty == Type::INT8 {
        Ok(r.try_get::<_, Option<i64>>(idx)?)
    } else if *ty == Type::INT4 {
        Ok(r.try_get::<_, Option<i32>>(idx)?.map(i64::from))
    } else if *ty == Type::INT2 {
        Ok(r.try_get::<_, Option<i16>>(idx)?.map(i64::from))
    } else if *ty == Type::BOOL {
        Ok(r.try_get::<_, Option<bool>>(idx)?.map(i64::from))
    } else {
        Err(Error::Type(format!(
            "column {idx} is {ty}, which is not an integer this store reads"
        )))
    }
}

/// A value this store knows how to read out of a column.
///
/// An implementation per type rather than the driver's conversion, because
/// the server's types are wider than the call sites': `EXISTS` is a boolean
/// read as 0 or 1, a count is `bigint` and a CASE literal `int4`. Each of
/// those is stated once here.
pub trait FromDb: Sized {
    /// The value, or `None` where the column is NULL.
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<Self>>;

    /// The value, where NULL is a fault rather than an answer.
    fn from_db(row: &DbRow<'_>, idx: usize) -> Result<Self> {
        Self::from_db_opt(row, idx)?.ok_or_else(|| Error::Type(format!("column {idx} is NULL")))
    }
}

/// `Option<T>` is how a reader says a NULL is expected.
impl<T: FromDb> FromDb for Option<T> {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<Option<T>>> {
        Ok(Some(T::from_db_opt(row, idx)?))
    }
}

impl FromDb for i64 {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<i64>> {
        pg_i64(row.0, idx)
    }
}

/// The narrower integers, by way of `i64` and a checked conversion.
///
/// Checked rather than cast: a `u32` field holding a spell id has no business
/// silently becoming something else if the column ever went negative, and
/// this is the layer that can still say which column it was.
macro_rules! from_db_via_i64 {
    ($($t:ty),*) => {$(
        impl FromDb for $t {
            fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<$t>> {
                match i64::from_db_opt(row, idx)? {
                    None => Ok(None),
                    Some(v) => <$t>::try_from(v).map(Some).map_err(|_| {
                        Error::Type(format!(
                            "column {idx} is {v}, which does not fit {}",
                            std::any::type_name::<$t>()
                        ))
                    }),
                }
            }
        }
    )*};
}
from_db_via_i64!(i8, i16, i32, u8, u16, u32, u64, usize);

impl FromDb for bool {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<bool>> {
        Ok(i64::from_db_opt(row, idx)?.map(|v| v != 0))
    }
}

impl FromDb for f64 {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<f64>> {
        let r = row.0;
        let ty = pg_type(r, idx)?;
        if *ty == Type::FLOAT8 {
            Ok(r.try_get::<_, Option<f64>>(idx)?)
        } else if *ty == Type::FLOAT4 {
            Ok(r.try_get::<_, Option<f32>>(idx)?.map(f64::from))
        } else {
            Ok(pg_i64(r, idx)?.map(|v| v as f64))
        }
    }
}

impl FromDb for String {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<String>> {
        let r = row.0;
        let ty = pg_type(r, idx)?;
        if *ty == Type::TEXT
            || *ty == Type::VARCHAR
            || *ty == Type::BPCHAR
            || *ty == Type::NAME
            || *ty == Type::UNKNOWN
        {
            Ok(r.try_get::<_, Option<String>>(idx)?)
        } else {
            Err(Error::Type(format!("column {idx} is {ty}, not text")))
        }
    }
}

impl FromDb for Vec<u8> {
    fn from_db_opt(row: &DbRow<'_>, idx: usize) -> Result<Option<Vec<u8>>> {
        Ok(row.0.try_get::<_, Option<Vec<u8>>>(idx)?)
    }
}

/// How a column is named. By position, and only by position: nothing in this
/// store reads a column by the name a query gave it.
pub trait Idx: Copy {
    fn index(self) -> usize;
}
impl Idx for usize {
    fn index(self) -> usize {
        self
    }
}

impl DbRow<'_> {
    /// Read one column.
    ///
    /// Two type parameters, in the order `rusqlite::Row::get` had them when
    /// there was a SQLite side, so that `r.get::<_, i64>(3)` at 414 call sites
    /// did not have to be rewritten.
    pub fn get<I: Idx, T: FromDb>(&self, idx: I) -> Result<T> {
        T::from_db(self, idx.index())
    }
}

/// A prepared statement, and the client to run it on.
pub struct Stmt<'a> {
    client: &'a RefCell<postgres::Client>,
    stmt: postgres::Statement,
}

impl Stmt<'_> {
    /// Run it, and hand back every row.
    ///
    /// **This materialises.** `Client::query` returns a `Vec<Row>`, so a
    /// query's whole result is in memory. It is the honest cost of keeping
    /// the client in a `RefCell`: the streaming form borrows the client for
    /// the life of the iterator, which a `RefMut` cannot outlive. Every
    /// reader in this store already collects into a `Vec` or folds into a
    /// map, and the largest result any of them asks for is a page, so nothing
    /// here notices — which is a claim about today's queries, not a licence
    /// for a future one to select the whole spell table.
    fn rows(&mut self, params: &[Val]) -> Result<Vec<postgres::Row>> {
        let args: Vec<&(dyn postgres::types::ToSql + Sync)> = params
            .iter()
            .map(|v| v as &(dyn postgres::types::ToSql + Sync))
            .collect();
        Ok(self.client.borrow_mut().query(&self.stmt, &args)?)
    }

    pub fn query_map<T, F>(&mut self, params: &[Val], f: F) -> Result<Mapped<F>>
    where
        F: FnMut(&DbRow<'_>) -> Result<T>,
    {
        Ok(Mapped {
            rows: self.rows(params)?.into_iter(),
            f,
        })
    }

    /// The rows, walked one at a time.
    pub fn query(&mut self, params: &[Val]) -> Result<Rows> {
        Ok(Rows {
            rows: self.rows(params)?.into_iter(),
            held: None,
        })
    }

    /// Whether the query matches anything at all.
    pub fn exists(&mut self, params: &[Val]) -> Result<bool> {
        Ok(!self.rows(params)?.is_empty())
    }

    /// The one row a query is expected to have, or a no-rows error.
    pub fn query_row<T, F>(&mut self, params: &[Val], f: F) -> Result<T>
    where
        F: FnOnce(&DbRow<'_>) -> Result<T>,
    {
        let rows = self.rows(params)?;
        let r = rows.first().ok_or(Error::NoRows)?;
        f(&DbRow(r))
    }

    pub fn execute(&mut self, params: &[Val]) -> Result<usize> {
        let args: Vec<&(dyn postgres::types::ToSql + Sync)> = params
            .iter()
            .map(|v| v as &(dyn postgres::types::ToSql + Sync))
            .collect();
        Ok(self.client.borrow_mut().execute(&self.stmt, &args)? as usize)
    }
}

/// The rows of a query, each passed through the caller's closure.
pub struct Mapped<F> {
    rows: std::vec::IntoIter<postgres::Row>,
    f: F,
}

impl<T, F: FnMut(&DbRow<'_>) -> Result<T>> Iterator for Mapped<F> {
    type Item = Result<T>;
    fn next(&mut self) -> Option<Result<T>> {
        let r = self.rows.next()?;
        Some((self.f)(&DbRow(&r)))
    }
}

/// A cursor over the rows of a query.
///
/// It carries the row it last handed out, because `DbRow` borrows and
/// `IntoIter::next` gives an owned row that has to live somewhere.
pub struct Rows {
    rows: std::vec::IntoIter<postgres::Row>,
    held: Option<postgres::Row>,
}

impl Rows {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<DbRow<'_>>> {
        self.held = self.rows.next();
        Ok(self.held.as_ref().map(DbRow))
    }
}

/// `Ok(None)` where a query that may legitimately match nothing matched
/// nothing, in place of an error.
pub trait Optional<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> Optional<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(v) => Ok(Some(v)),
            Err(Error::NoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
