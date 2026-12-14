//! Middleware every response passes through: the content security policy,
//! the NUL-byte refusal, and the ETag cache with the JSON helper that feeds
//! it. Moved out of main.rs by EQLDB-204.

use super::*;

/// The most of a response this will hold to hash it.
///
/// Every JSON body here is a page's worth of one object and comfortably under
/// a megabyte; the cap exists so that a route which one day streams something
/// large passes through untouched rather than being buffered into memory by a
/// layer that only wanted to hash it.
pub(crate) const MOST_TAGGED_BYTES: usize = 4 * 1024 * 1024;

/// Give every JSON and HTML answer an ETag, and answer a matching one with 304.
///
/// The API sets freshness and offered no way to revalidate, so a consumer
/// refetched a whole spell — icons, effect slots, the lot — once an hour
/// whether or not anything had changed. Spell data changes when the game
/// patches.
///
/// A layer rather than a change to each handler, because there are eight JSON
/// routes and only two of them went through the one helper that set cache
/// headers. Doing it here means the two that did and the six that did not are
/// answered the same way, and a route added later is covered without anybody
/// remembering to.
///
/// The tag is a hash of the bytes actually sent. That is the honest thing to
/// key on — it changes when and only when the answer changes — and it needs no
/// version column or timestamp on any of the tables behind it.
/// Standard base64, which is the only encoding a CSP hash may be written in.
///
/// Written here rather than taken as a dependency. This is the one call site
/// in the whole workspace, the input is always a 32-byte digest, and the
/// transform is fixed by RFC 4648 — a crate would be more moving parts than
/// the fifteen lines it replaced. The known-answer test below is what makes
/// that a reasonable trade rather than a hopeful one: a base64 that is subtly
/// wrong produces a policy that blocks every script on the site, which is
/// visible, but it would be visible in a browser and not in a build.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18 & 63) as usize] as char);
        out.push(ALPHABET[(n >> 12 & 63) as usize] as char);
        // The tail: two input bytes give three characters and one `=`, one
        // gives two and two `=`. Getting this wrong is the classic base64
        // bug and it only shows on inputs whose length is not a multiple of
        // three -- which a 32-byte digest always is not.
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The site's content security policy, built from the scripts it inlines.
///
/// Every inline script is hashed and named. That is only possible because
/// there are six of them, all `include_str!` of a file fixed at build time,
/// and none of them is a `<script src=>` or an `onclick=`. The alternative is
/// `'unsafe-inline'`, which permits any script an injection manages to place
/// and so permits exactly what the policy is for.
///
/// # What is deliberately loose
///
/// `style-src` keeps `'unsafe-inline'`. The pages carry no `<style>` block,
/// but they do carry fifteen-odd `style=` attributes, and an attribute cannot
/// be hashed — `'unsafe-hashes'` exists for it and is not worth relying on.
/// The exposure is smaller than it sounds: a style attribute cannot run
/// script, and with `default-src 'none'` it cannot fetch anything either.
///
/// # What is deliberately absent
///
/// **`frame-ancestors`.** Caddy sets its own CSP under `/embed/*` naming the
/// two blog hostnames, because the spell tooltips are meant to be embedded
/// there. Two CSP headers are both enforced and the browser takes the
/// intersection, so a `frame-ancestors 'none'` here would silently override
/// that and break the embed. Framing is the proxy's to decide; it already
/// sends `X-Frame-Options: DENY` everywhere else.
///
/// `report-uri` too: nothing here would receive a report.
pub(crate) fn csp() -> String {
    use sha2::{Digest, Sha256};
    let hashes: Vec<String> = views::INLINE_SCRIPTS
        .iter()
        .map(|js| format!("'sha256-{}'", base64(&Sha256::digest(js.as_bytes()))))
        .collect();
    [
        // Nothing loads unless a directive below says so, which is what makes
        // the list of what does load an actual statement rather than a
        // decoration on top of a default of "anything".
        "default-src 'none'".to_string(),
        format!("script-src {}", hashes.join(" ")),
        "style-src 'self' 'unsafe-inline'".to_string(),
        // Icon sheets, zone maps and creature portraits, all served from here.
        "img-src 'self'".to_string(),
        // `hover.js` fetching `/api/card/`. Same origin and nothing else.
        "connect-src 'self'".to_string(),
        // The search box, which is a real form on every page -- this said
        // `'none'` first, on the assumption that a reference site has no
        // forms, and would have blocked the one thing on the page a reader
        // types into. `'self'` still closes the way an injected <form>
        // redirects a submission off-site.
        "form-action 'self'".to_string(),
        // No <base> anywhere, and an injected one rewrites every relative
        // link on the page at once.
        "base-uri 'none'".to_string(),
    ]
    .join("; ")
}

/// Whether a body of this content type gets a tag, and whether it is HTML.
///
/// `Some(true)` is HTML, `Some(false)` is JSON, `None` passes straight
/// through. Split out so it can be tested against the types the site actually
/// serves: the difference between tagging a page and not tagging it is
/// invisible from the outside — the page still arrives — so a wrong answer
/// here is a caching regression nobody would report.
///
/// HTML was left out at first on the reading that the API was the thing with
/// a caching consumer, which had it backwards. The 165 pages are what people
/// actually load, they are the larger bodies, and they were the ones re-sent
/// in full on every visit with nothing to revalidate against.
///
/// Everything else passes through. An icon sheet and a zone map are static
/// files with a long `max-age` already, and hashing a 237 KB SVG on every
/// request — to save a byte-identical resend it is not making — is work for
/// nothing.
pub(crate) fn taggable(content_type: &str) -> Option<bool> {
    if content_type.starts_with("text/html") {
        Some(true)
    } else if content_type.starts_with("application/json") {
        Some(false)
    } else {
        None
    }
}

/// Refuse an address carrying an encoded NUL, rather than asking the
/// database about it.
///
/// `%00` decodes to a byte no PostgreSQL text value can hold, so
/// `/item/%00` came back 500 with `invalid byte sequence for encoding
/// "UTF8": 0x00` in the journal. SQLite took the same string, matched
/// nothing and answered 404 -- so this only ever showed on the engine the
/// site now runs.
///
/// A layer rather than a check in the item handler: every route that takes
/// a name from the path has the same hole, and the answer is the same for
/// all of them. No address the site builds contains one, so nothing
/// legitimate is turned away; what arrives is a scanner or a broken client,
/// and 404 is the honest answer to a name that cannot exist.
pub(crate) async fn no_nul(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    // The URI is still percent-encoded here -- a raw NUL never survives the
    // request line -- so the encoded form is what there is to look for.
    let uri = req.uri();
    let suspect = |s: &str| s.to_ascii_lowercase().contains("%00");
    if suspect(uri.path()) || uri.query().is_some_and(suspect) {
        // Bare rather than the styled 404: the nav that page needs comes
        // from state this layer does not hold, and no reader ever sees
        // this address.
        return (StatusCode::NOT_FOUND, "No such page.").into_response();
    }
    next.run(req).await
}

/// The application CSP on every HTML response, whatever made it.
///
/// It was set only in `etagged`, after that layer's early return for
/// anything but a 200 GET, so the token page a POST draws, a refused
/// sign-in and every error page went out without it (EQLDB-319). This layer
/// sits outside the router's fallback too, so a 404 page carries it.
pub(crate) async fn csp_on_html(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut res = next.run(req).await;
    let html = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"));
    if html {
        if let Ok(v) = header::HeaderValue::from_str(&POLICY) {
            res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
        }
    }
    res
}

/// Built once per process, not per request: the scripts are consts.
static POLICY: std::sync::LazyLock<String> = std::sync::LazyLock::new(csp);

pub(crate) async fn etagged(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    // GET and HEAD. A HEAD is a question about the headers, so it is exactly
    // the request that wants a validator — and answering it without one, as
    // this first did, sends a client away with nothing to revalidate against.
    //
    // Not POST: one that answers 200 has done something, and telling the
    // sender it matches what they already hold would be a lie about that.
    let getting = matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    );
    let offered = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let res = next.run(req).await;
    if !getting || res.status() != StatusCode::OK {
        return res;
    }
    let Some(html) = taggable(
        res.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
    ) else {
        return res;
    };

    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MOST_TAGGED_BYTES).await else {
        // Too big to hold, or it failed midway. Either way there is nothing
        // left to send, and a 500 is honest where a truncated body would not
        // be.
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the response could not be read back to tag it",
        )
            .into_response();
    };

    let tag = {
        use sha2::{Digest, Sha256};
        // Sixteen hex characters of SHA-256. It does not need to resist
        // anybody: it needs to differ when the bytes differ, and be the same
        // across restarts and across the two processes behind a proxy, which
        // rules out a hash seeded at random.
        format!("\"{}\"", &eqldb_core::hex(&Sha256::digest(&bytes))[..16])
    };

    // A client may send several, and may weaken them. Compared after both,
    // because a weak match is exactly what this wants: the question is whether
    // the reader already has this answer, not whether the bytes are identical
    // in some stricter sense.
    let matched = offered.as_deref().is_some_and(|offered| {
        offered.split(',').any(|one| {
            let one = one.trim();
            one == "*" || one.trim_start_matches("W/") == tag
        })
    });

    if let Ok(value) = header::HeaderValue::from_str(&tag) {
        parts.headers.insert(header::ETAG, value);
    }
    if html {
        if let Ok(v) = header::HeaderValue::from_str(&POLICY) {
            parts.headers.insert(header::CONTENT_SECURITY_POLICY, v);
        }
        // A page may depend on the server selection, and that arrives in a
        // cookie when it is not in the query string -- see `Sel`. So a cache
        // that does not key on the cookie could hand one reader another
        // reader's selection.
        //
        // That was speculative when it was written -- one ruleset is on file,
        // so every selection rendered the same bytes and the tag was the same
        // tag -- and it is not any more: the theme cookie changes the palette
        // and therefore the bytes, so without this a cache would hand one
        // reader another reader's colours. It was a header against a bug that
        // had not happened yet, and the bug arrived.
        parts
            .headers
            .insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    }
    if matched {
        // 304 carries the headers that would have come with the body, and no
        // body. Content-Length must go with it, or a client is told to expect
        // bytes that are not coming.
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

/// A JSON body, cached the way the pages are and readable from anywhere.
///
/// CORS is open because this is public reference data with no cookie behind
/// it — the site itself does not read this route, so there is no session for
/// a cross-origin call to borrow. It is also mostly beside the point for the
/// consumer that asked, which fetches at build time rather than in a browser.
///
/// A JSON answer drawn from what people have observed.
///
/// Five minutes. Drops, creatures and zones change every time somebody
/// contributes, not when the game patches, so holding one for a day would
/// show a reader a corpus that has since grown. The ETag makes the frequent
/// revalidation cheap: most of them are a 304 and no body.
///
/// The spell endpoints answer here too, which they did not always. A spell
/// comes from a file the client ships and was cached for a day on that
/// basis — until it started carrying which spells the game has been seen to
/// grant, which arrives as logs are parsed. An endpoint keeps the freshness
/// of the most volatile thing in it, so the day-long tier lost its last
/// caller and went with it.
pub(crate) fn json_observed<T: serde::Serialize>(body: T) -> Response {
    (
        [
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        Json(body),
    )
        .into_response()
}
