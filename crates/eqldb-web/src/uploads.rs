//! Contributions over HTTP: screenshots, bundles and readings.
//!
//! The upload endpoints, their admission gate and limits, and the streaming
//! and offloading that keep a slow sender off the request threads. Moved out
//! of `main.rs` by EQLDB-204; nothing here changed in the move.

use super::*;

/// The most a single upload may be.
///
/// A log is around 120 MB after a long campaign, and the largest on file here
/// is 335 MB. 512 MB leaves room to grow while still being a number: without a
/// cap the limit is the disk, and the first person to find that out is
/// everybody, because the site and the database share it.
pub(crate) const MOST_UPLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// The most one contributor may hold in total.
///
/// Per contributor rather than site-wide, so one person cannot fill the disk
/// and the site can say whose it is. Generous: a contributor with a dozen
/// characters and a year of play is a few gigabytes.
/// How many uploads one contributor may start in [`UPLOAD_WINDOW`].
///
/// Generous for real use and far short of what hammering looks like: a
/// contributor with five characters uploads five logs after a session, and
/// does that a few times a day.
///
/// This counts *attempts*, not stored logs. A refused upload costs the same
/// bandwidth and the same disk as an accepted one -- it is streamed, expanded
/// and sniffed before anything says no -- so counting only successes would
/// leave the cheapest way to hurt the server unmetered.
pub(crate) const MOST_UPLOADS_PER_WINDOW: usize = 20;

/// The contributors whose tokens may upload, from `EQLDB_UPLOADERS`
/// (comma separated). Everybody else's token is refused by [`admitted`]
/// before a byte of the body is read -- bundles, shots and readings alike.
///
/// Unset or empty admits nobody: a token can be issued and stays valid, it
/// just cannot send. This was a constant naming the site's operator until
/// the code went public; production sets the same one name.
pub(crate) fn uploaders() -> &'static [String] {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_uploaders(&std::env::var("EQLDB_UPLOADERS").unwrap_or_default()))
}

/// The names in an `EQLDB_UPLOADERS` value. Each is trimmed of the spaces
/// around a comma and nothing else: a token's contributor is matched exactly.
pub(crate) fn parse_uploaders(v: &str) -> Vec<String> {
    v.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `who` may upload at all. See [`uploaders`].
pub(crate) fn may_upload(who: &str) -> bool {
    listed(uploaders(), who)
}

/// Whether `who` is on `list`, exactly.
pub(crate) fn listed(list: &[String], who: &str) -> bool {
    list.iter().any(|u| u == who)
}

/// The window the count is over.
/// The most a credential form may be, in bytes.
///
/// Well above a username, two passwords and a CSRF token, and far below
/// axum's 2 MiB default for a buffered extractor. It is the outermost of
/// three bounds on the same attack -- this, then `MAX_USERNAME` and
/// `MAX_PASSWORD` in `sign_in`, then Argon2 -- and the only one that acts
/// before the bytes are allocated.
pub(crate) const FORM_BYTES: usize = 8 * 1024;

pub(crate) const UPLOAD_WINDOW: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// When each contributor last started an upload, newest last.
///
/// In memory rather than in `state.sqlite`, which is a real trade and worth
/// naming. It resets when the process restarts, and a restart is a deploy --
/// rare, and not something a stranger can cause. Against that: this has to
/// count refused attempts, and writing a row per attempt to record something
/// nobody will ever read again is heavier than the thing it is guarding.
///
/// A `Vec` per contributor because there are a handful of them and at most
/// `MOST_UPLOADS_PER_WINDOW` timestamps each. When that stops being true this
/// wants to be a token bucket, not a bigger `Vec`.
pub(crate) static UPLOAD_TIMES: std::sync::LazyLock<
    Mutex<std::collections::HashMap<String, Vec<std::time::Instant>>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// Whether this contributor may start another upload, counting this one.
///
/// Checked after the token is known and before a byte of the body is read, so
/// a refusal costs the sender their request and the server nothing.
pub(crate) fn upload_allowed(who: &str, kind: &str, ceiling: usize) -> Result<bool, ()> {
    let now = std::time::Instant::now();
    let mut all = UPLOAD_TIMES.lock().map_err(|_| ())?;
    // Keyed by kind as well as contributor, because the two are not the same
    // shape of work. A session is one or two logs; a photographing pass is
    // fifty screenshots, and making them share a bucket would mean either a
    // limit too low to send an evening's pictures or one too high to be worth
    // having on a 512 MB log.
    let times = all.entry(format!("{kind}:{who}")).or_default();
    times.retain(|t| now.duration_since(*t) < UPLOAD_WINDOW);
    if times.len() >= ceiling {
        return Ok(false);
    }
    times.push(now);
    Ok(true)
}

/// The most pictures one contributor may send in [`UPLOAD_WINDOW`].
///
/// Higher than the log ceiling and for a plain reason: photographing items is
/// done in passes. Somebody working through a zone's loot takes fifty windows
/// in an evening, and each is its own request. A picture is also two orders of
/// magnitude smaller than a log, so the ceiling that matters for bandwidth is
/// the byte quota rather than this.
pub(crate) const MOST_SHOTS_PER_WINDOW: usize = 400;

/// The most one picture may be.
///
/// A screenshot of a tooltip is well under a megabyte. This leaves room for
/// somebody sending a full-resolution capture of a 4K screen as PNG, which is
/// the largest honest thing that arrives here, and refuses anything that could
/// only be a mistake or an attempt to fill the disk.
pub(crate) const MOST_SHOT_BYTES: u64 = 32 * 1024 * 1024;

/// Who says they sent this, from `X-Contributor`.
///
/// A label, never an identity and never a path. The contributor is the token,
/// and the token is what decides whose facts an ingest replaces; this is free
/// text out of a form field. If it decided identity then a key posted in a
/// public channel could be used to overwrite somebody else's contribution by
/// typing their name, which is a worse failure than not knowing who sent a
/// file.
///
/// Filtered to the same set a log name is, for the same reason: it is written
/// into a database and printed in a terminal, and neither wants a control
/// character.
pub(crate) fn sent_by(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-contributor")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ' | '\''))
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Everything both upload endpoints do before they look at a body.
///
/// Factored out rather than written twice: this is the part that decides
/// whether a stranger may write to this disk, and two copies of it is two
/// places for a check to be missing from. What differs between the two
/// endpoints is what a good body looks like, which is below this line in each.
///
/// Returns the contributor and the directory theirs go in.
// The Err is the finished refusal a handler returns as-is; boxing it buys
// nothing on a once-per-upload path.
#[allow(clippy::result_large_err)]
pub(crate) fn admitted(
    app: &App,
    headers: &axum::http::HeaderMap,
    kind: &str,
    ceiling: usize,
) -> Result<(String, std::path::PathBuf), Response> {
    // Absent rather than closed on a site that takes no uploads: an endpoint
    // that admits to existing invites attempts at it.
    let Some(dir) = app.uploads.as_ref().clone() else {
        return Err((StatusCode::NOT_FOUND, "no such path").into_response());
    };

    let offered = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or_default();
    if offered.is_empty() {
        return Err((StatusCode::UNAUTHORIZED, "send a bearer token").into_response());
    }
    let who = match app.state(|s| s.contributor_for_token(offered)) {
        Ok(Some(who)) => who,
        // The same answer for a token that never existed and one that was
        // revoked. Which it is, is not the sender's business.
        Ok(None) => {
            return Err((StatusCode::UNAUTHORIZED, "not a token this site knows").into_response())
        }
        Err(e) => return Err(AppError(e).into_response()),
    };

    // The contributor's name becomes a directory, so it is checked as one
    // rather than trusted because of where it came from.
    if !eqldb_core::uploads::name_is_a_safe_directory(&who) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "this token names a contributor that cannot be a directory",
        )
            .into_response());
    }

    if !may_upload(&who) {
        return Err((StatusCode::FORBIDDEN, "uploads are closed for now").into_response());
    }

    // Before a byte of the body is read, so a refusal costs the sender their
    // request and this server nothing.
    //
    // Counted per contributor rather than per address, because the token is
    // what identifies somebody here and an address is not: a key posted in a
    // public channel is used from everywhere, and everybody using it is one
    // contributor by construction.
    match upload_allowed(&who, kind, ceiling) {
        Ok(true) => {}
        Ok(false) => {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, UPLOAD_WINDOW.as_secs().to_string())],
                format!(
                    "{who} has started {ceiling} {kind} uploads in the last hour, \
                     which is the limit. Nothing was read."
                ),
            )
                .into_response())
        }
        Err(()) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "the rate limiter is poisoned",
            )
                .into_response())
        }
    }

    let mine = dir.join(&who);
    if let Err(e) = std::fs::create_dir_all(&mine) {
        return Err(AppError(e.into()).into_response());
    }
    Ok((who, mine))
}

/// A temporary name for a body whose identity is not known yet.
///
/// Unique per request, which it once was not: the name was the process id and
/// the *length of the token*, and every token this issues is 32 random bytes
/// as hex -- so that length is 64 for everybody, always. Two uploads from one
/// contributor at the same moment wrote into one file and interleaved, and
/// what got stored was a mixture of two logs that would very likely pass the
/// sniff, because both halves are real log lines.
pub(crate) fn incoming(mine: &std::path::Path) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ticket = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    mine.join(format!(".incoming-{}-{ticket}", std::process::id()))
}

pub(crate) const MOST_CONTRIBUTOR_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// How many uploads may be past their body and being processed at once.
///
/// Processing is whole-file work -- expand, sniff, hash, unzip, parse a
/// bundle -- up to 512 MB of it for a zip of screenshots. The per-hour
/// limits in [`admitted`] bound how often somebody may start one, not how
/// many run together, so without this a handful of simultaneous uploads
/// could hold every thread the site has (EQLDB-265). Two, because the
/// droplet has two cores and the site still has pages to serve. A request
/// past that waits for a slot rather than being refused.
pub(crate) static UPLOAD_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Run blocking file work without stalling the requests sharing this thread.
///
/// The same arrangement as [`App::with`]: `block_in_place` hands this worker's
/// other tasks to another thread and lets this one block. Outside a runtime
/// -- the tests -- it simply runs.
///
/// Only on the multi-threaded runtime, which is the one the site runs:
/// `block_in_place` panics on a current-thread runtime, where there is no
/// other worker to hand anything to.
pub(crate) fn offload<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(f)
        }
        _ => f(),
    }
}

/// Take a `std` mutex and run `f` under it, both off the async workers.
///
/// The wait is the part that matters: the upload state's SQLite can sit on a
/// busy writer for seconds, and every request queued behind its mutex would
/// otherwise park the worker thread it is on, and every unrelated request
/// scheduled there with it (EQLDB-301). The lock is taken inside the blocking
/// section, so a wait for it is a blocking wait like any other.
pub(crate) fn locked<S, T>(
    lock: &std::sync::Mutex<S>,
    f: impl FnOnce(&S) -> Result<T>,
) -> Result<T> {
    offload(|| {
        let guard = lock
            .lock()
            .map_err(|_| anyhow::anyhow!("upload state poisoned"))?;
        f(&guard)
    })
}

/// Removes a temporary upload when the request ends, however it ends.
///
/// Every error path removed its file by hand, and a request that simply went
/// away did not take one: a client that disconnects mid-body drops the
/// handler at its `.await`, and the half-written `.incoming-*` stayed on disk
/// with nothing tracking it. Removal is a no-op once the file has been
/// renamed into place, so the success path needs nothing either.
pub(crate) struct RemoveOnDrop(pub(crate) std::path::PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if self.0.is_dir() {
            std::fs::remove_dir_all(&self.0).ok();
        } else {
            std::fs::remove_file(&self.0).ok();
        }
    }
}

/// Take a screenshot from an invited contributor.
///
/// `POST /api/shots`, bearer token, the picture as the raw body, its filename
/// in `X-Shot-Name`. Same auth, same rate limiter and same directory as a log
/// -- see [`admitted`], which is where all of that lives once.
///
/// # Why it is a different endpoint and a different table
///
/// A log and a picture are not the same kind of thing to this server, and the
/// differences are not cosmetic:
///
///   * a log is appended to between uploads, so its identity is its first
///     64 KiB and a later upload must be a continuation of the earlier one. A
///     picture is never appended to: two files are the same picture or they
///     are two pictures, so identity is the hash of the whole thing and there
///     is no `Diverged` to be had.
///   * a log is text and stores at a tenth of its size. A JPEG is already
///     compressed, and gzipping it makes it slightly bigger.
///   * **`eqldb-worker` reads uploaded logs and hands each one to a log
///     parser.** A screenshot in that list would be read as a log, recognise
///     nothing, and be marked parsed -- silently, because a log the parser
///     makes nothing of is not an error. A separate table makes that
///     impossible rather than dependent on a `WHERE kind = 'log'` somebody has
///     to remember.
///
/// # What it does not do
///
/// It does not decode the image. The format comes from the opening bytes and
/// the size from the file, and nothing here parses pixel data: doing so to
/// decide whether to keep a file would be a far larger attack surface than the
/// thing it guards. This server stores bytes. A person reads them, on another
/// machine, which is the same rule the log endpoint follows.
/// How big a zip of screenshots may be on the wire.
///
/// The same ceiling a log gets. A screenshot folder is the one thing a
/// contributor sends in bulk, and the alternative to one archive is four
/// hundred requests.
pub(crate) const MOST_SHOT_ZIP_BYTES: u64 = MOST_UPLOAD_BYTES;

/// How much a zip may expand to in total.
///
/// Larger than the archive because pictures barely compress, and bounded
/// because "it decompressed" is not the same as "there is room for it".
pub(crate) const MOST_SHOT_ZIP_EXPANDED: u64 = 2 * MOST_UPLOAD_BYTES;

/// Take a zip of screenshots, and treat every picture in it as an upload.
///
/// # Why this exists beside the single-picture endpoint
///
/// A capture session is hundreds of files. Sending them one at a time works
/// and costs a request each, and the batch is the shape the person actually
/// has — a folder the client wrote.
///
/// # What it does and does not trust
///
/// Every entry goes through exactly what a lone picture goes through: the
/// format is read from its opening bytes, its identity is the hash of its
/// content, and nothing decodes pixel data. What the archive *says* about an
/// entry is used for nothing: not its size, which is bounded by what is
/// actually written, and not its path, which is reduced to a file name.
///
/// The names are kept, and that is the point of doing this properly rather
/// than accepting a tarball of unnamed bytes: a transcribed reading cites
/// its evidence as `EQ000098.jpg`, so the name inside the archive is the
/// link between a stat on the site and the picture it was read off.
pub(crate) async fn api_upload_shot_zip(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    // Admitted once, as one upload rather than as N pictures: the point of a
    // batch is that it is one request, and the per-picture cost is bounded by
    // the archive ceiling and the contributor's byte quota below.
    let (who, mine) = match admitted(&app, &headers, "shot-zip", MOST_UPLOADS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    let from = sent_by(&headers);

    let tmp = incoming(&mine);
    let _tmp = RemoveOnDrop(tmp.clone());
    let _staged = match stream_to_file(body, &tmp, MOST_SHOT_ZIP_BYTES).await {
        Ok((0, _)) => {
            std::fs::remove_file(&tmp).ok();
            return (StatusCode::BAD_REQUEST, "the body was empty").into_response();
        }
        Ok((_, staged)) => staged,
        Err(UploadError::TooBig) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "an archive may be at most {} MB",
                    MOST_SHOT_ZIP_BYTES / 1024 / 1024
                ),
            )
                .into_response();
        }
        Err(UploadError::Busy) => {
            std::fs::remove_file(&tmp).ok();
            return staging_full();
        }
        Err(UploadError::Io(e)) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };

    // After the body, not before: a slot held while a slow sender trickles
    // bytes in would let two of them stop every other upload. The body is
    // async and cheap; what is bounded is the whole-file work below.
    let Ok(_slot) = UPLOAD_SLOTS.acquire().await else {
        return AppError(anyhow::anyhow!("upload slots closed")).into_response();
    };

    // Per request, as the temporary file is: two batches unpacking at once
    // into one shared `unzip/` would each sweep up the other's pictures.
    let work = mine.join(format!(
        "{}.unzip",
        tmp.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(".incoming")
    ));
    let _work = RemoveOnDrop(work.clone());
    if let Err(e) = std::fs::create_dir_all(&work) {
        std::fs::remove_file(&tmp).ok();
        return AppError(e.into()).into_response();
    }
    let found = match offload(|| {
        eqldb_core::uploads::unpack_pictures(&tmp, &work, MOST_SHOT_BYTES, MOST_SHOT_ZIP_EXPANDED)
    }) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            std::fs::remove_dir_all(&work).ok();
            return (
                StatusCode::BAD_REQUEST,
                format!("that does not read as a zip: {e}"),
            )
                .into_response();
        }
    };
    std::fs::remove_file(&tmp).ok();

    let shots_dir = mine.join("shots");
    if let Err(e) = std::fs::create_dir_all(&shots_dir) {
        std::fs::remove_dir_all(&work).ok();
        return AppError(e.into()).into_response();
    }

    let mut new = 0usize;
    let mut duplicate = 0usize;
    let mut full: Option<String> = None;
    for pic in &found.pictures {
        // Each picture is identified and admitted exactly as a lone one is.
        let Ok(format) = offload(|| eqldb_core::uploads::sniff_picture(&pic.path)) else {
            continue;
        };
        let Ok(format) = format else { continue };
        let Ok((digest, bytes)) = offload(|| eqldb_core::uploads::digest_whole(&pic.path)) else {
            continue;
        };
        let held = match app.state(|s| s.uploaded_shot(&who, &digest)) {
            Ok(v) => v,
            Err(e) => return AppError(e).into_response(),
        };
        let stored = shots_dir.join(format!("{digest}.{}", format.extension()));
        let record = eqldb_core::store::UploadedShot {
            shot_key: digest.clone(),
            name: match &held {
                Some(h) if !h.name.trim().is_empty() => h.name.clone(),
                _ => pic.name.clone(),
            },
            format: format.extension().to_string(),
            bytes,
            received: time::OffsetDateTime::now_utc().unix_timestamp(),
            sent_by: match &held {
                Some(h) if !h.sent_by.is_empty() => h.sent_by.clone(),
                _ => from.clone(),
            },
        };
        // The quota is checked per picture, so a batch stops at the ceiling
        // rather than being refused whole or admitted whole -- and against
        // everything held, bundles included, in the same step as the record
        // (EQLDB-276).
        match app.state(|s| admit_shot(s, &who, &record, &pic.path, &stored)) {
            Ok(Some(())) => {}
            Ok(None) => {
                full = Some(pic.name.clone());
                break;
            }
            Err(e) => {
                std::fs::remove_dir_all(&work).ok();
                return AppError(e).into_response();
            }
        }
        if held.is_some() {
            duplicate += 1
        } else {
            new += 1
        }
    }
    std::fs::remove_dir_all(&work).ok();

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "read",
            "new": new,
            "duplicate": duplicate,
            // Everything refused, and why, rather than a count that hides
            // which file somebody has to look at.
            "not_pictures": found.not_pictures,
            "too_big": found.too_big,
            "truncated": found.truncated,
            "stopped_at_quota": full,
        })),
    )
        .into_response()
}

pub(crate) async fn api_upload_shot(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let (who, mine) = match admitted(&app, &headers, "shot", MOST_SHOTS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };

    // The name matters more here than on a log. A transcribed reading cites
    // its evidence by exactly this string -- `EQ000098.jpg` -- so it is the
    // link between a stat on the site and the picture it was read off. Still
    // never a path: filtered to the same set, and the stored file is named
    // after the content hash regardless.
    let name: String = headers
        .get("x-shot-name")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
        .take(120)
        .collect();
    let from = sent_by(&headers);

    let tmp = incoming(&mine);
    let _tmp = RemoveOnDrop(tmp.clone());
    let (written, _staged) = match stream_to_file(body, &tmp, MOST_SHOT_BYTES).await {
        Ok(v) => v,
        Err(UploadError::TooBig) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "a picture may be at most {} MB",
                    MOST_SHOT_BYTES / 1024 / 1024
                ),
            )
                .into_response();
        }
        Err(UploadError::Busy) => {
            std::fs::remove_file(&tmp).ok();
            return staging_full();
        }
        Err(UploadError::Io(e)) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };
    if written == 0 {
        std::fs::remove_file(&tmp).ok();
        return (StatusCode::BAD_REQUEST, "the body was empty").into_response();
    }

    // After the body, not before: a slot held while a slow sender trickles
    // bytes in would let two of them stop every other upload. The body is
    // async and cheap; what is bounded is the whole-file work below.
    let Ok(_slot) = UPLOAD_SLOTS.acquire().await else {
        return AppError(anyhow::anyhow!("upload slots closed")).into_response();
    };

    // Expanded if it arrived gzipped, so `EQ000098.jpg.gz` is the same picture
    // as `EQ000098.jpg` rather than a second one. Nothing else here would
    // notice the difference, since identity is the hash of the whole file.
    match offload(|| eqldb_core::uploads::expand_in_place(&tmp, MOST_SHOT_BYTES)) {
        Ok(eqldb_core::uploads::Expanded::TooBig) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "that expands past the {} MB a picture may be",
                    MOST_SHOT_BYTES / 1024 / 1024
                ),
            )
                .into_response();
        }
        Ok(_) => {}
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::BAD_REQUEST,
                format!("that says it is gzip and does not decompress: {e}"),
            )
                .into_response();
        }
    }

    let format = match offload(|| eqldb_core::uploads::sniff_picture(&tmp)) {
        Ok(Ok(kind)) => kind,
        Ok(Err(why)) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                Json(serde_json::json!({
                    "status": "not a picture",
                    "detail": "send the screenshot itself. JPEG, PNG, GIF, BMP \
                               and WebP are read; the client writes JPEG.",
                    "why": why,
                })),
            )
                .into_response();
        }
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };

    // The whole file, not a prefix: a picture has no continuation.
    let (digest, bytes) = match offload(|| eqldb_core::uploads::digest_whole(&tmp)) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };

    let held = match app.state(|s| s.uploaded_shot(&who, &digest)) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e).into_response();
        }
    };

    // Stored under the content hash, in a `shots` directory of their own.
    // Not gzipped: every format here is already compressed, and wrapping a
    // JPEG in gzip makes it very slightly larger for nothing.
    let shots_dir = mine.join("shots");
    if let Err(e) = std::fs::create_dir_all(&shots_dir) {
        std::fs::remove_file(&tmp).ok();
        return AppError(e.into()).into_response();
    }
    let stored = shots_dir.join(format!("{digest}.{}", format.extension()));

    let record = eqldb_core::store::UploadedShot {
        shot_key: digest.clone(),
        // The name it already had wins over the name this one came with, so
        // re-sending a picture under a different filename does not rewrite the
        // string a transcribed reading cites as its evidence.
        name: match &held {
            Some(h) if !h.name.trim().is_empty() => h.name.clone(),
            _ if !name.trim().is_empty() => name,
            _ => format!("{digest}.{}", format.extension()),
        },
        format: format.extension().to_string(),
        bytes,
        received: time::OffsetDateTime::now_utc().unix_timestamp(),
        sent_by: match &held {
            Some(h) if !h.sent_by.is_empty() => h.sent_by.clone(),
            _ => from,
        },
    };

    // Measured, placed and recorded in one step against everything this
    // contributor holds, bundles included (EQLDB-276). A picture already held
    // adds nothing.
    match app.state(|s| admit_shot(s, &who, &record, &tmp, &stored)) {
        Ok(Some(())) => {}
        Ok(None) => {
            std::fs::remove_file(&tmp).ok();
            return over_quota(&who);
        }
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e).into_response();
        }
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": if held.is_some() { "duplicate" } else { "new" },
            "shot_key": digest,
            "format": format.extension(),
            "bytes": bytes,
            "name": record.name,
        })),
    )
        .into_response()
}

/// The most a contribution bundle may be, expanded.
///
/// Six times the largest one written so far (10.6 MB, September 2026), which
/// is room to grow without being an invitation. Deliberately far below a
/// log's 512 MB: a log is streamed to disk and never held, while a bundle has
/// to be parsed to be checked at all, so this number is roughly how much
/// memory one request can ask for -- times whatever `serde_json` expands it
/// to. `MOST_BUNDLES_PER_WINDOW` is what bounds the total.
pub(crate) const MOST_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

/// Bundles started per contributor per hour.
///
/// Much lower than the log ceiling because a bundle is not incremental: each
/// one states everything its sender knows, so sending six in an hour is
/// already five more than the format has any use for.
pub(crate) const MOST_BUNDLES_PER_WINDOW: usize = 6;

/// Take a contribution bundle from an invited contributor -- and stop there.
///
/// `POST /api/bundle`, bearer token, the bundle as the raw body, gzip
/// accepted. Answers 202 with the id it was filed under.
///
/// # It does not ingest
///
/// 202 rather than 200, and "stored" rather than a row count, because that is
/// the literal truth: nothing about the live site has changed when this
/// returns. Ingest is a second step, run on the server by hand.
///
/// That is not caution for its own sake. `eqldb-web` connects as `eqldb_web`,
/// which may read `game` and write six named tables in it; an ingest replaces
/// a contributor's rows across dozens. The credential that can do that is
/// `eqldb_ingest`, and `deploy/postgres-setup.sh` says why the two are
/// separate roles: *what a bundle says is the importer's to write and a form
/// on a page must not be able to reach it*. An endpoint on the public
/// internet is a form on a page. Handing this process the importer's
/// credential so it could report nicer statistics would trade that boundary
/// for a number the operator can read afterwards anyway.
///
/// The cost is one command. The 47-second publish this replaces is gone
/// either way: the ingest runs on the server, against a local socket, which
/// is the entire point -- at 8.2 ms a round trip, doing it from the
/// workstation is what made it slow.
///
/// # What is checked before it is filed
///
/// The body must parse as a [`Bundle`](eqldb_core::bundle::Bundle), describe
/// this site's game, and -- the one that matters -- name the same contributor
/// the token does. Ingest replaces `WHERE contributor = $1`, so a bundle that
/// were allowed to declare somebody else's name would let any token erase any
/// contributor's facts and substitute its own. That is refused here rather
/// than at ingest time, because by then the file is on disk and the refusal
/// is the operator's problem instead of the sender's.
pub(crate) async fn api_upload_bundle(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let (who, mine) = match admitted(&app, &headers, "bundle", MOST_BUNDLES_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    let from = sent_by(&headers);

    let tmp = incoming(&mine);
    let _tmp = RemoveOnDrop(tmp.clone());
    let (written, _staged) = match stream_to_file(body, &tmp, MOST_BUNDLE_BYTES).await {
        Ok(v) => v,
        Err(UploadError::TooBig) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "a bundle may be at most {} MB",
                    MOST_BUNDLE_BYTES / 1024 / 1024
                ),
            )
                .into_response();
        }
        Err(UploadError::Busy) => {
            std::fs::remove_file(&tmp).ok();
            return staging_full();
        }
        Err(UploadError::Io(e)) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };
    if written == 0 {
        std::fs::remove_file(&tmp).ok();
        return (StatusCode::BAD_REQUEST, "the body was empty").into_response();
    }

    // After the body, not before: a slot held while a slow sender trickles
    // bytes in would let two of them stop every other upload. The body is
    // async and cheap; what is bounded is the whole-file work below.
    let Ok(_slot) = UPLOAD_SLOTS.acquire().await else {
        return AppError(anyhow::anyhow!("upload slots closed")).into_response();
    };

    // Gzipped or not, the same bundle. A bundle is JSON and compresses about
    // ten to one, so senders will gzip it; the id is the digest of the
    // *expanded* bytes, so how it travelled is not part of what it is. Same
    // ceiling as the raw upload, so a bomb costs what a large upload costs.
    match offload(|| eqldb_core::uploads::expand_in_place(&tmp, MOST_BUNDLE_BYTES)) {
        Ok(eqldb_core::uploads::Expanded::TooBig) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "that expands past the {} MB a bundle may be",
                    MOST_BUNDLE_BYTES / 1024 / 1024
                ),
            )
                .into_response();
        }
        Ok(_) => {}
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::BAD_REQUEST,
                format!("that says it is gzip and does not decompress: {e}"),
            )
                .into_response();
        }
    }

    // Parsing is the sniff. A log gets a heuristic because a log is 120 MB of
    // free text; a bundle either deserialises or it is not a bundle, and the
    // answer is exact.
    //
    // Read once, parsed and digested from the same bytes, so the id cannot
    // end up describing a file other than the one that was checked. That is
    // what `bundle::read_identified` is for and this is deliberately not it:
    // that one names the path in its errors, which is right for an operator
    // at a shell and wrong here, where the reply goes to whoever sent the
    // body. It answered `parsing /srv/eqldb/uploads/ApiTest/.incoming-70095-0
    // as a contribution bundle: ...`, handing a stranger the upload root, the
    // directory layout and confirmation of their own contributor name.
    let raw = match offload(|| std::fs::read(&tmp)) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e.into()).into_response();
        }
    };
    let doc: eqldb_core::bundle::Bundle = match offload(|| serde_json::from_slice(&raw)) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                Json(serde_json::json!({
                    "status": "not a bundle",
                    "detail": "the body did not parse as a contribution bundle. \
                               Send what `eqldb-export` wrote, as it is on disk -- \
                               gzipped is fine.",
                    // serde's own message: a line and column in what they
                    // sent, which is theirs already and is the one thing that
                    // helps them fix it.
                    "why": e.to_string(),
                })),
            )
                .into_response();
        }
    };
    let bundle_id = offload(|| eqldb_core::bundle::bundle_id(&raw));
    drop(raw);

    // A format version ingest will refuse is refused here, before it is
    // stored and put in front of a reviewer: accepting it filled the queue
    // with bundles that failed every worker run after approval (EQLDB-320).
    // The same check eqldb-ingest makes, so the two cannot disagree; it also
    // refuses a count too large for the database (EQLDB-309). Offloaded,
    // because it walks the whole bundle.
    if let Err(e) = offload(|| eqldb_core::check_bundle(&doc)) {
        std::fs::remove_file(&tmp).ok();
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "status": "not admissible", "detail": format!("{e:#}") })),
        )
            .into_response();
    }
    // Which game, before which contributor: a bundle for the wrong site is
    // wrong no matter who sent it.
    if let Err(e) = doc.check_game() {
        std::fs::remove_file(&tmp).ok();
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "status": "wrong game", "detail": format!("{e:#}") })),
        )
            .into_response();
    }

    // The check this endpoint exists to make. See the note above the
    // function: an ingest replaces by contributor, so this is the difference
    // between a token speaking for its owner and a token speaking for
    // everybody.
    if let Err(e) = doc.check_sender(&who) {
        std::fs::remove_file(&tmp).ok();
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "status": "not yours to send",
                "detail": format!("{e:#}"),
            })),
        )
            .into_response();
    }

    let bytes = written_len(&tmp);

    // The same ceiling a contributor's logs and pictures share, counted with
    // them: the disk does not care which kind of file filled it. A bundle
    // already held costs nothing further -- its id is its content, so it is
    // the same file.
    let mine_dir = mine.join("bundles");
    let stored = mine_dir.join(format!("{bundle_id}.json"));
    if let Err(e) = std::fs::create_dir_all(&mine_dir) {
        std::fs::remove_file(&tmp).ok();
        return AppError(e.into()).into_response();
    }
    let held = match app.state(|s| {
        Ok(s.uploaded_bundles(&who)?
            .into_iter()
            .find(|b| b.bundle_id == bundle_id))
    }) {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e).into_response();
        }
    };
    let record = eqldb_core::store::UploadedBundle {
        bundle_id: bundle_id.clone(),
        bytes,
        received: time::OffsetDateTime::now_utc().unix_timestamp(),
        generator: doc.generator.chars().take(120).collect(),
        generated_at: doc.generated_at,
        sent_by: match &held {
            Some(h) if !h.sent_by.is_empty() => h.sent_by.clone(),
            _ => from,
        },
        // Untouched by a re-send: `record_bundle` leaves this column alone,
        // and a bundle that has already been folded in stays folded in.
        ingested_at: held.as_ref().map(|h| h.ingested_at).unwrap_or(0),
    };
    // Measured against everything held, placed and recorded in one step
    // (EQLDB-276). A bundle already held costs nothing further -- its id is
    // its content, so it is the same file. "Held" is the catalogue row, asked
    // under the same lock as the admission, and never the file: a file with
    // no row is one a failed admission left behind, and admitting it free
    // would put its bytes on the disk and nowhere in the count (EQLDB-311).
    match app.state(|s| admit_bundle(s, &who, &record, &tmp, &stored, MOST_CONTRIBUTOR_BYTES)) {
        Ok(Some(())) => {}
        Ok(None) => {
            std::fs::remove_file(&tmp).ok();
            return over_quota(&who);
        }
        Err(e) => {
            std::fs::remove_file(&tmp).ok();
            return AppError(e).into_response();
        }
    }

    // What it carried, per table, so the *next* one can be read against this
    // sender's own history rather than against a number somebody picked.
    //
    // Counted here rather than when somebody opens the page, because a
    // bundle that is never opened is still part of the history --- and the
    // document is already parsed at this point, so it costs a walk over
    // vectors that are in hand.
    //
    // Best effort, and deliberately unlike `bundle_decisions`: that is read
    // *before* an ingest and its absence is the answer "no", so a worker
    // that cannot reach it refuses. This is a record. Losing one costs the
    // page a comparison; failing an upload over it would cost a contributor
    // their evening for the sake of a statistic.
    if app.site.is_some() {
        let counted: Vec<eqldb_core::site::census::Counted> = eqldb_core::store::carried_by(&doc)
            .into_iter()
            .map(|(_, table, n)| eqldb_core::site::census::Counted {
                table_name: table.to_string(),
                rows: n as i64,
            })
            .collect();
        let now = record.received;
        if let Err(e) =
            app.site(|s| s.record_census(&who, &bundle_id, doc.generated_at, &counted, now))
        {
            eprintln!("[eqldb-web] could not record what {bundle_id} carried: {e:#}");
        }
    }

    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({
            "status": if held.is_some() { "already held" } else { "stored" },
            "bundle_id": bundle_id,
            "bytes": bytes,
            "contributor": who,
            "generator": record.generator,
            "ingested": record.ingested_at != 0,
            "detail": "stored, not ingested. The site is unchanged until the \
                       ingest is run on the server.",
        })),
    )
        .into_response()
}

/// How big a file on disk is, or 0 if it cannot be asked.
///
/// A separate step from the write because the body may have arrived gzipped,
/// in which case what was written and what is now on disk are different
/// numbers and the one that matters is the second.
pub(crate) fn written_len(p: &std::path::Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// How many readings one contributor may post in an hour.
///
/// Higher than the bundle ceiling and lower than the picture one, because
/// that is the shape of the work: a reading is one window, an evening's
/// photography is a few hundred of them, and each is a small JSON body that
/// has already had its picture uploaded separately.
pub(crate) const MOST_READINGS_PER_WINDOW: usize = 600;

/// A reading is a window's worth of JSON. The lines and the per-field scores
/// are most of it; 256 KB is about forty times the largest one measured.
pub(crate) const MOST_READING_BYTES: u64 = 256 * 1024;

/// Take one reading off the item reader.
///
/// `POST /api/readings`, bearer token, the reading as the body. Same auth,
/// same rate limiter and same contributor as a picture — see [`admitted`].
///
/// # Why the crop is not in this body
///
/// It is uploaded first, to `POST /api/shots`, and cited here by the digest
/// that answered. Three reasons, in the order they bite:
///
/// - A crop is 150 KB of PNG and base64 in JSON would make it 200 KB, on a
///   body that is otherwise 6 KB. The picture would dominate a request that
///   is not about the picture.
/// - `/api/shots` already dedupes by content, counts against the
///   contributor's quota, and sniffs that the bytes really are a picture.
///   Re-implementing any of that here would be a second place for it to be
///   wrong.
/// - Re-reading a window after the parser improves posts a *new* reading of
///   the *same* crop. Cited by digest, that costs nothing; embedded, it would
///   store the picture again.
///
/// # What it does about a window it already holds
///
/// Refuses it, and says which row it already has. A reading is keyed on its
/// crop, and the reason is the local page's oldest bug: the sender rebuilds
/// its queue from the whole stream on every cycle, so without this a second
/// push hands a person back every window they have already judged. It handed
/// back 129 of 344 once.
///
/// A sender that means to replace a reading — because the reader improved —
/// sends `?again=1`, which is honoured only while nobody has decided. Once
/// there is a verdict the window is finished, and quietly replacing the row
/// under it would throw away a person's answer.
/// The shape `POST /api/readings/icon` takes.
#[derive(Deserialize)]
pub(crate) struct IconAmend {
    crop: String,
    icon: i64,
    #[serde(default)]
    icon_score: f64,
    #[serde(default)]
    icon_gap: f64,
    /// The whole ranking, best first. Optional: a sender that has only the
    /// winner is still worth listening to, and the picker simply has nothing
    /// to draw.
    #[serde(default)]
    icon_candidates: Vec<(i64, f64)>,
}

/// Put the matcher's icon on a reading that is already in the queue.
///
/// # Why this is not `?again=1`
///
/// Re-posting a whole reading replaces it, and says so plainly: *the
/// editor's corrections so far are deliberately not carried over*. That is
/// right for a re-read from an improved parser and wrong for this. Nothing
/// about the words changed --- the matcher looked at the same picture and
/// answered a question nobody had asked it --- so replacing the record to
/// deliver three numbers would be trading somebody's corrections for an
/// icon.
///
/// So this writes the three icon fields and touches nothing else. It cannot
/// lose an edit, because it never reads the record.
///
/// # Why it exists at all
///
/// Two hundred and seventeen readings were queued before the icon travelled
/// with them, and every one of them was photographed with its icon in frame.
/// Without this the only routes are to re-read all of them, which risks a
/// different answer to a question that was already settled, or to type each
/// sprite's number by hand.
///
/// # What it refuses
///
/// A decided window. Once somebody has accepted or rejected a reading its
/// icon is the picker's business, and amending the row underneath a verdict
/// would change what was agreed to after the fact.
pub(crate) async fn api_post_reading_icon(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let (who, _mine) = match admitted(&app, &headers, "reading", MOST_READINGS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    if app.site.is_none() {
        return (
            StatusCode::NOT_FOUND,
            "this site has no accounts, so it has no review queue to amend",
        )
            .into_response();
    }
    let raw = match axum::body::to_bytes(body, MOST_READING_BYTES as usize).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response(),
    };
    let amend: IconAmend = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                Json(serde_json::json!({
                    "status": "not an icon amendment",
                    "detail": "send {crop, icon, icon_score, icon_gap}",
                    "why": e.to_string(),
                })),
            )
                .into_response()
        }
    };
    if amend.icon <= 0 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "status": "not an icon",
                "detail": "an icon number is positive; zero would be stored and \
                           then invisible, which looks exactly like this not \
                           having run",
            })),
        )
            .into_response();
    }

    let held = match app.site(|s| s.reading_for_crop(&amend.crop)) {
        Ok(v) => v,
        Err(e) => return AppError(e).into_response(),
    };
    let Some(h) = held else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "status": "no such window", "crop": amend.crop,
            })),
        )
            .into_response();
    };
    use eqldb_core::site::content::State;
    if matches!(h.state, State::Published | State::Rejected) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "status": "already decided", "id": h.id, "state": h.state.as_str(),
                "detail": "that window has a verdict; its icon is the picker's now",
            })),
        )
            .into_response();
    }
    let Some(mut reading) = eqldb_core::reading::Reading::from_payload(&h.payload) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "that reading will not parse",
        )
            .into_response();
    };
    if reading.contributor != who {
        return not_your_reading(&h.id, &amend.crop);
    }
    reading.icon = Some(amend.icon);
    reading.icon_score = amend.icon_score;
    reading.icon_gap = amend.icon_gap;
    // Replaced rather than merged. A ranking is one matcher's answer about
    // one picture, and half of an old ranking beside half of a new one would
    // be an order that neither of them produced.
    if !amend.icon_candidates.is_empty() {
        reading.icon_candidates = amend.icon_candidates.clone();
    }
    let certain = reading.icon_is_certain();
    // Only the icon fields, merged by the database, so an editor's change
    // to anything else since the read above is kept (EQLDB-304).
    match app.site(|s| s.amend_reading_icon_for(&h.id, &who, &reading.payload())) {
        Ok(false) => decided_meanwhile(&h.id, &amend.crop),
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "icon recorded", "id": h.id, "crop": amend.crop,
                "icon": amend.icon,
                "candidates": amend.icon_candidates.len(),
                // Said back, because it decides what accepting will do and a
                // sender that cannot see the bar cannot tell the two apart.
                "certain": certain,
            })),
        )
            .into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

pub(crate) async fn api_post_reading(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    Query(q): Query<ReadingQuery>,
    body: axum::body::Body,
) -> Response {
    let (who, _mine) = match admitted(&app, &headers, "reading", MOST_READINGS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    if app.site.is_none() {
        return (
            StatusCode::NOT_FOUND,
            "this site has no accounts, so it has no review queue to post to",
        )
            .into_response();
    }

    let raw = match axum::body::to_bytes(body, MOST_READING_BYTES as usize).await {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("a reading may be at most {} KB", MOST_READING_BYTES / 1024),
            )
                .into_response()
        }
    };
    if raw.is_empty() {
        return (StatusCode::BAD_REQUEST, "the body was empty").into_response();
    }
    let mut reading: eqldb_core::reading::Reading = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                Json(serde_json::json!({
                    "status": "not a reading",
                    "detail": "the body did not parse as a reading. Send what \
                               `ocr/push.py` sends: the crop name, the record, \
                               the per-field scores and the decoded lines.",
                    "why": e.to_string(),
                })),
            )
                .into_response()
        }
    };
    // From the token, never from the body. The same rule the bundle endpoint
    // enforces with `check_sender`: a name a sender chooses is a name any
    // token could claim, and a reading attributed to somebody else is a
    // misattribution nothing downstream can catch.
    reading.contributor = who.clone();
    if let Err(e) = reading.check() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "status": "not a reading", "detail": format!("{e:#}") })),
        )
            .into_response();
    }

    let held = match app.site(|s| s.reading_for_crop(&reading.crop)) {
        Ok(v) => v,
        Err(e) => return AppError(e).into_response(),
    };
    if let Some(h) = held {
        use eqldb_core::site::content::State;
        let decided = matches!(h.state, State::Published | State::Rejected);
        if decided || !q.again {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "status": "already held",
                    "id": h.id,
                    "state": h.state.as_str(),
                    "crop": reading.crop,
                    "detail": if decided {
                        "that window has already been decided; re-sending it \
                         would put a judged window back in front of somebody"
                    } else {
                        "that window is already in the queue; send ?again=1 to \
                         replace it with a fresh reading"
                    },
                })),
            )
                .into_response();
        }
        // Only the sender it was filed under may replace it. Another token
        // could otherwise swap a pending reading, and its credit, for its own
        // (EQLDB-293).
        let theirs = eqldb_core::reading::Reading::from_payload(&h.payload)
            .map(|r| r.contributor)
            .unwrap_or_default();
        if theirs != who {
            return not_your_reading(&h.id, &reading.crop);
        }
        // Replacing an undecided reading. The editor's corrections so far are
        // deliberately *not* carried over: a fresh reading from an improved
        // parser is a different answer, and merging a correction made against
        // the old one into it would produce a record neither of them holds.
        return match app.site(|s| s.amend_reading_for(&h.id, &who, &h.payload, &reading.payload()))
        {
            Ok(false) => decided_meanwhile(&h.id, &reading.crop),
            Ok(true) => (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "replaced", "id": h.id, "crop": reading.crop,
                    "item": reading.item(), "task": reading.task(),
                })),
            )
                .into_response(),
            Err(e) => AppError(e).into_response(),
        };
    }

    // The item, or for a Lore-tab window the item's Lore tab: the two tabs
    // are filed apart so both can be live (EQLDB-291).
    let subject = reading.content_name();
    // Which window it is decides which queue it joins. A Quest Journal
    // reading is not an item and has no item page to be checked against; it
    // is evidence for a walkthrough, so it waits where the person writing one
    // will look — see `views::quest_builder`.
    let kind = if reading.is_task() {
        eqldb_core::site::content::TASK
    } else {
        eqldb_core::site::content::ITEM
    };
    // `State::Review` and `Source::Ocr`: waiting, and read by a machine.
    // Source is not decoration — the queue shows it, and a reading a machine
    // took off a screenshot deserves a different amount of suspicion from a
    // recipe somebody typed.
    match app.site(|s| {
        s.put_content(
            kind,
            &subject,
            &reading.payload(),
            eqldb_core::site::content::State::Review,
            eqldb_core::site::content::Source::Ocr,
            // No account behind it: this arrived on a contributor token,
            // which is not a sign-in. The contributor is on the payload.
            "",
        )
    }) {
        Ok(c) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "status": "queued",
                "id": c.id,
                "kind": kind,
                "crop": reading.crop,
                "item": reading.item(),
                "task": reading.task(),
                "needs_review": reading.needs_review,
                "detail": if reading.is_task() {
                    "queued for the quest builder. The site is unchanged until \
                     somebody writes the walkthrough and states it."
                } else {
                    "queued for review. The site is unchanged until \
                     somebody accepts it and the workstation publishes."
                },
            })),
        )
            .into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// 403 for an amendment to a reading another contributor sent.
fn not_your_reading(id: &str, crop: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "status": "not yours", "id": id, "crop": crop,
            "detail": "that window was sent by another contributor; only they \
                       or an editor on the site can change it",
        })),
    )
        .into_response()
}

/// 409 for a reading that was decided between the lookup and the write.
fn decided_meanwhile(id: &str, crop: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({
            "status": "already decided", "id": id, "crop": crop,
            "detail": "that window was decided while this was on its way; nothing changed",
        })),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
pub(crate) struct ReadingQuery {
    /// Replace a reading already in the queue, where nobody has decided it.
    #[serde(default, deserialize_with = "truthy")]
    again: bool,
}

/// `?again=1`, `?again=true`, `?again=yes`. Absent is false.
///
/// Hand-written because the sender is a Python script writing a query string,
/// and `serde`'s bool wants exactly `true` or `false` — `again=1` would be a
/// 400 that reads as "your reading was malformed" rather than "that is not
/// how you spell yes".
pub(crate) fn truthy<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<bool, D::Error> {
    let s = String::deserialize(d).unwrap_or_default();
    Ok(matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    ))
}

/// Which crops this site already holds a reading for.
///
/// `GET /api/readings/known`, bearer token. One request answering the
/// question a whole batch asks, so that a push of two hundred windows is two
/// hundred posts and *one* of these rather than two hundred lookups.
///
/// Not scoped to the caller's own contributions on purpose: two people
/// photographing the same evening produce the same crop names, and a queue
/// that showed one person's window twice because the other had already sent
/// it would be worse than a listing that is slightly more than the caller's.
/// Crop names are not secrets; what they are is a filename.
pub(crate) async fn api_readings_known(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
) -> Response {
    // Admitted, not rate-limited to nothing: this is a read, and a sender
    // that asks it before every push is doing the right thing.
    let (_who, _mine) = match admitted(&app, &headers, "reading", MOST_READINGS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    if app.site.is_none() {
        return (StatusCode::NOT_FOUND, "this site has no review queue").into_response();
    }
    match app.site(|s| s.ocr_crops()) {
        Ok(rows) => {
            let held: serde_json::Map<String, serde_json::Value> = rows
                .into_iter()
                .map(|(crop, id, state)| {
                    (crop, serde_json::json!({"id": id, "state": state.as_str()}))
                })
                .collect();
            (StatusCode::OK, Json(serde_json::json!({"crops": held}))).into_response()
        }
        Err(e) => AppError(e).into_response(),
    }
}

/// What has been decided, for the workstation to take back.
///
/// `GET /api/readings/verdicts?since=<unix>`, bearer token. The other half of
/// the arrangement this queue is built on: the site is where readings are
/// *judged* and the workstation is still where the dataset is *made*, so a
/// verdict has to travel back to `pipeline/ocr_accepted.jsonl` before it can
/// reach an item page by the ordinary publish.
///
/// # Why paging is on `decided` and not on `updated`
///
/// Because `updated` moves every time an editor touches a field. A puller
/// paging on it would re-fetch a row each time somebody edited it, and could
/// skip one decided while the page was being built. `decided` is written once
/// by the decision and never again.
///
/// `since` is inclusive, so the caller passes back the last timestamp it saw
/// rather than that plus one. Two verdicts in the same second are ordinary,
/// and exclusive paging would drop the second of them — silently, and only
/// sometimes, which is the worst way for it to be wrong.
pub(crate) async fn api_reading_verdicts(
    State(app): State<App>,
    headers: axum::http::HeaderMap,
    Query(q): Query<VerdictQuery>,
) -> Response {
    let (_who, _mine) = match admitted(&app, &headers, "reading", MOST_READINGS_PER_WINDOW) {
        Ok(v) => v,
        Err(refused) => return refused,
    };
    if app.site.is_none() {
        return (StatusCode::NOT_FOUND, "this site has no review queue").into_response();
    }
    let limit = q.limit.unwrap_or(500).clamp(1, 5000);
    // `after` is `decided:id`, as `next_after` hands it out. The id may hold
    // anything but the first colon is the split, and decided is a number.
    let after = match q.after.as_deref().filter(|a| !a.is_empty()) {
        None => None,
        Some(a) => match a
            .split_once(':')
            .and_then(|(t, id)| Some((t.parse::<i64>().ok()?, id)))
        {
            Some(c) => Some(c),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    "after is decided:id, as next_after gives it",
                )
                    .into_response()
            }
        },
    };
    let page = match app.site(|s| {
        s.verdicts_after(
            eqldb_core::site::content::ITEM,
            q.since.unwrap_or(0),
            after,
            limit,
        )
    }) {
        Ok(v) => v,
        Err(e) => return AppError(e).into_response(),
    };
    let rows = &page.rows;
    let mut out = Vec::with_capacity(rows.len());
    let mut newest = q.since.unwrap_or(0);
    for row in rows {
        // Over every row, read or not: a row that cannot be parsed is still
        // one the cursor has to step past (EQLDB-270).
        newest = newest.max(row.decided);
        let Some(reading) = eqldb_core::reading::Reading::from_payload(&row.payload) else {
            continue;
        };
        out.push(serde_json::json!({
            "id": row.id,
            "crop": reading.crop,
            "item": reading.item(),
            "verdict": if row.state == eqldb_core::site::content::State::Published {
                "accept"
            } else {
                "reject"
            },
            "why": row.note,
            "decided": row.decided,
            // The record as it stands after any correction, and the list of
            // what was corrected. Together they are exactly what a row in
            // `ocr_accepted.jsonl` holds — see `edited` there, which has
            // always been in that file and until now was always empty.
            "record": reading.record,
            "edited": reading.edited,
            "original": reading.original,
            // The evidence, on a rejection only. A rejected window is one
            // somebody has to go and look at on the machine that read it,
            // and the fix-list written there is only as useful as what it
            // can say about *why* the reader landed where it did -- the raw
            // text off the pixels, the score, the line. An accepted window
            // needs none of that: it is going into the dataset, not back to
            // the decoder, and sending it would put a few KB of per-glyph
            // scores in every row of an ordinary pull.
            "fields": if row.state == eqldb_core::site::content::State::Rejected {
                reading.fields.clone()
            } else {
                serde_json::Value::Null
            },
            "needs_review": reading.needs_review,
        }));
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "verdicts": out,
            // What to pass as `after` next time: exclusive and exact, so a
            // second holding more verdicts than a page is paged through
            // rather than handed back whole every time (EQLDB-270).
            "next_after": page.next.as_ref().map(|(t, id)| format!("{t}:{id}")),
            // The timestamp-only cursor, for a caller that predates `after`.
            // Inclusive, so on its own it repeats the last second's rows.
            "next_since": newest,
            "more": page.more,
        })),
    )
        .into_response()
}

/// Admit one picture: charged only if it is not already held, measured
/// against everything the contributor holds, and moved into place and
/// recorded only if it fits (EQLDB-276). Whether it is already held is asked
/// in the same step, under the state lock every upload takes, so two requests
/// carrying one picture are one file and one charge.
fn admit_shot(
    s: &eqldb_core::uploads::UploadState,
    who: &str,
    record: &eqldb_core::store::UploadedShot,
    from: &std::path::Path,
    to: &std::path::Path,
) -> Result<Option<()>> {
    let adding = if s.uploaded_shot(who, &record.shot_key)?.is_some() {
        0
    } else {
        record.bytes
    };
    s.admit(who, adding, MOST_CONTRIBUTOR_BYTES, |s| {
        place(from, to, adding > 0, || s.record_shot(who, record))
    })
}

/// Admit one bundle: [`admit_shot`]'s rules, with "already held" meaning a
/// catalogue row for this id and never a file at its path.
pub(crate) fn admit_bundle(
    s: &eqldb_core::uploads::UploadState,
    who: &str,
    record: &eqldb_core::store::UploadedBundle,
    from: &std::path::Path,
    to: &std::path::Path,
    limit: u64,
) -> Result<Option<()>> {
    let fresh = !s
        .uploaded_bundles(who)?
        .iter()
        .any(|b| b.bundle_id == record.bundle_id);
    let adding = if fresh { record.bytes } else { 0 };
    s.admit(who, adding, limit, |s| {
        place(from, to, fresh, || s.record_bundle(who, record))
    })
}

/// Move an upload into place and catalogue it, or neither.
///
/// The rename cannot join the SQLite transaction, so when the row fails the
/// rename is undone by hand: a file with no row is on the disk and in no
/// count (EQLDB-311). Only a `fresh` file is taken back out. One already
/// catalogued was there before this request and is replaced by the same
/// bytes, so removing it would lose a held upload over a failed re-send.
pub(crate) fn place(
    from: &std::path::Path,
    to: &std::path::Path,
    fresh: bool,
    record: impl FnOnce() -> Result<()>,
) -> Result<()> {
    std::fs::rename(from, to)?;
    if let Err(e) = record() {
        if fresh {
            std::fs::remove_file(to).ok();
        }
        return Err(e);
    }
    Ok(())
}

fn over_quota(who: &str) -> Response {
    (
        StatusCode::INSUFFICIENT_STORAGE,
        format!(
            "that would put {} over the {} GB a contributor may hold",
            who,
            MOST_CONTRIBUTOR_BYTES / 1024 / 1024 / 1024
        ),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
pub(crate) struct VerdictQuery {
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

/// Why a body could not be taken.
pub(crate) enum UploadError {
    TooBig,
    /// Every upload in flight together already holds [`STAGING_BUDGET`].
    Busy,
    Io(std::io::Error),
}

/// How many bytes every upload in flight may hold on disk together, before
/// any of them has been admitted against a contributor's quota (EQLDB-300).
///
/// The per-request ceilings bound one body and the quota bounds what is kept,
/// but neither bounds the temporary files of uploads streaming at once. Two of
/// the largest archive, which is what [`UPLOAD_SLOTS`] lets be worked on
/// together.
pub(crate) const STAGING_BUDGET: u64 = 2 * MOST_SHOT_ZIP_BYTES;

/// What the temporary files of uploads in flight hold, by [`Staged`] guards.
static STAGING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Bytes a request has written to its temporary file, held against a shared
/// budget until the request is finished with the file.
pub(crate) struct Staged {
    bytes: u64,
    pool: &'static std::sync::atomic::AtomicU64,
}

impl Staged {
    fn new(pool: &'static std::sync::atomic::AtomicU64) -> Self {
        Staged { bytes: 0, pool }
    }

    /// Reserve `n` more, or nothing if that would pass `budget`.
    fn take(&mut self, n: u64, budget: u64) -> bool {
        use std::sync::atomic::Ordering;
        let ok = self
            .pool
            .try_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                held.checked_add(n).filter(|&t| t <= budget)
            })
            .is_ok();
        if ok {
            self.bytes += n;
        }
        ok
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.pool
            .fetch_sub(self.bytes, std::sync::atomic::Ordering::AcqRel);
    }
}

/// A 503 for a body refused by [`STAGING_BUDGET`]: nothing is wrong with it,
/// it only arrived while the disk was spoken for.
fn staging_full() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(axum::http::header::RETRY_AFTER, "60")],
        "other uploads are being received; send this again in a minute",
    )
        .into_response()
}

/// Write a request body to a file, refusing past `limit`.
///
/// Counted as it is written rather than trusted from `Content-Length`, which
/// is the sender's claim about their own body and is exactly what somebody
/// filling the disk would understate.
///
/// Every chunk is reserved against [`STAGING_BUDGET`] before it is written,
/// and the returned [`Staged`] holds the reservation: keep it for as long as
/// the file is on disk. A refusal or a dropped connection releases it.
pub(crate) async fn stream_to_file(
    body: axum::body::Body,
    path: &std::path::Path,
    limit: u64,
) -> std::result::Result<(u64, Staged), UploadError> {
    stream_to_file_within(body, path, limit, &STAGING, STAGING_BUDGET).await
}

/// [`stream_to_file`] against a given pool and budget, for the tests.
pub(crate) async fn stream_to_file_within(
    body: axum::body::Body,
    path: &std::path::Path,
    limit: u64,
    pool: &'static std::sync::atomic::AtomicU64,
    budget: u64,
) -> std::result::Result<(u64, Staged), UploadError> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    // tokio's file, so a slow disk parks this request and not the thread
    // every other request on it is sharing (EQLDB-265).
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(UploadError::Io)?;
    let mut written = 0u64;
    let mut staged = Staged::new(pool);
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| UploadError::Io(std::io::Error::other(e)))?;
        written += chunk.len() as u64;
        if written > limit {
            return Err(UploadError::TooBig);
        }
        if !staged.take(chunk.len() as u64, budget) {
            return Err(UploadError::Busy);
        }
        file.write_all(&chunk).await.map_err(UploadError::Io)?;
    }
    file.flush().await.map_err(UploadError::Io)?;
    Ok((written, staged))
}
