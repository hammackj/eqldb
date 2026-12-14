//! Pictures the site draws or cuts: icon sheets, item icons, portraits, spell models.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// One spell icon sheet.
///
/// Both path segments are checked against an exact shape rather than
/// sanitised, because sanitising a path is a game you lose eventually: the
/// family must be one of two known words and the file must be two digits and
/// `.png`, so nothing that reaches the filesystem came from the request in
/// any form but those.
pub(crate) async fn spell_icon_sheet(
    State(app): State<App>,
    Path((family, file)): Path<(String, String)>,
) -> Response {
    // The family is checked against the set that exists, not sanitised as a
    // path. Anything else cannot reach the disk.
    let known_family = matches!(family.as_str(), "spells" | "gems");
    let named_sheet =
        file.len() == 6 && file.ends_with(".png") && file[..2].chars().all(|c| c.is_ascii_digit());
    if !known_family || !named_sheet {
        return (StatusCode::NOT_FOUND, "no such sheet").into_response();
    }
    // The game is gone from the URL but not from the directory.
    // `tools/extract-spell-icons.py` writes each installation's sheets under
    // its own game, and the two clients draw different art — so the segment is
    // supplied here rather than dropped, and a site that has already extracted
    // its icons does not have to do it again.
    let path = app
        .assets
        .join("spells")
        .join(eqldb_core::bundle::SITE_GAME.slug())
        .join(&family)
        .join(&file);
    match crate::uploads::offload(|| std::fs::read(&path)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "icon sheets are not installed").into_response(),
    }
}

/// One sheet of item icons.
///
/// Flatter than the spell route because there is only one family — the
/// client keeps every item icon in `dragitem*.dds` — but the same rule about
/// the filename: it is checked against the shape the extractor writes rather
/// than sanitised as a path, so nothing else can reach the disk.
/// The highest icon sheet a picker can offer, which is the last one of an
/// unbroken run from `001.png`.
///
/// Read from disk rather than held as a constant: the sheets are an asset the
/// deploy copies, an older box can be short of them, and a grid that offers a
/// sheet the server does not have is 36 icons a person can choose and nobody
/// can see.
///
/// # Why a run and not a count
///
/// This counted the files, and the grid draws `1..=n` --- correct only while
/// the sheets on disk are exactly `001..=n`. They were not. The deploy sent
/// only the sheets some item already had an icon from, which left production
/// holding 50 files scattered up to `273.png`: the grid drew 50 tiles, 22 of
/// them numbers with no file behind them, and the 20 sheets numbered above 50
/// could not be reached at all. A count answers "how many are here"; the grid
/// is asking "how far can I go", and those are the same number only by luck.
///
/// Cheap enough to do per render --- one `read_dir` of a directory with 380
/// entries --- and the alternative is a cache that goes stale exactly when the
/// assets are updated, which is the one moment it matters.
pub(crate) fn sheets_installed(app: &App) -> u32 {
    let dir = app.assets.join("items");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return 0;
    };
    last_sheet_in_run(
        entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned()),
    )
}

/// The run logic on its own, so it can be tested without a directory.
pub(crate) fn last_sheet_in_run(names: impl Iterator<Item = String>) -> u32 {
    let have: std::collections::HashSet<u32> = names
        .filter_map(|n| {
            let stem = n.strip_suffix(".png")?;
            if stem.len() != 3 || !stem.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            stem.parse().ok()
        })
        .collect();
    (1..).take_while(|n| have.contains(n)).last().unwrap_or(0)
}

pub(crate) async fn item_icon_sheet(State(app): State<App>, Path(file): Path<String>) -> Response {
    let named_sheet =
        file.len() == 7 && file.ends_with(".png") && file[..3].chars().all(|c| c.is_ascii_digit());
    if !named_sheet {
        return (StatusCode::NOT_FOUND, "no such sheet").into_response();
    }
    let path = app.assets.join("items").join(&file);
    match crate::uploads::offload(|| std::fs::read(&path)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "item icon sheets are not installed").into_response(),
    }
}

/// One item's icon, cut out of its sheet, as a picture a link preview can use.
///
/// The site draws an icon with CSS: a 40x40 window onto a 256x256 sheet,
/// moved into place by `background-position`. That is the right way to draw
/// 1,954 icons in a page and it is no use at all to Discord, which wants one
/// URL that answers with one picture.
///
/// So this cuts the cell out and scales it. Nearest neighbour and a whole
/// multiple, because the source is 40 pixels of pixel art: anything smoother
/// turns a crisp icon into a smudge, and a fractional scale puts seams
/// through it. 40 x 4 = 160, which is about what a chat client draws a
/// thumbnail at.
///
/// The item is named rather than the icon numbered, so the URL a page
/// advertises is the same shape as the page's own — `/og/item/foo.png` beside
/// `/item/foo` — and an icon nobody has recorded 404s here instead of
/// answering with a blank square.
pub(crate) async fn og_item_icon(State(app): State<App>, Path(file): Path<String>) -> Response {
    if !app.open("items") {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    let Some(name) = file.strip_suffix(".png") else {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    };
    let name = views::from_slug("item", name).unwrap_or_else(|| name.to_string());
    let icon = match app.with(|s| s.item_icon(&name)) {
        Ok(Some(i)) => i,
        _ => return (StatusCode::NOT_FOUND, "no icon recorded for that item").into_response(),
    };
    let Some(slot) = u32::try_from(icon)
        .ok()
        .and_then(eqldb_core::items::IconSlot::of)
    else {
        return (StatusCode::NOT_FOUND, "not an icon this sheet set holds").into_response();
    };
    let path = app
        .assets
        .join("items")
        .join(format!("{:03}.png", slot.sheet));
    let Ok(bytes) = crate::uploads::offload(|| std::fs::read(&path)) else {
        return (StatusCode::NOT_FOUND, "item icon sheets are not installed").into_response();
    };
    match crate::uploads::offload(|| crop_icon(&bytes, slot.col, slot.row)) {
        Some(png) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                // The sheets ship with the binary, so this can only change on
                // a deploy -- and an unfurler caches far longer than this
                // anyway.
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            png,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "that sheet could not be read").into_response(),
    }
}

/// How many times over the 40-pixel cell is drawn into the picture.
pub(crate) const OG_ICON_SCALE: u32 = 4;

/// Cut one cell out of an RGBA sheet and blow it up, whole pixels only.
///
/// `None` for anything that is not the sheet this expects — 8-bit RGBA, and
/// large enough to hold the cell being asked for. The sheets are written by
/// the project's own extractor so that is what they are; refusing rather than
/// indexing past the end is what keeps a replaced asset from becoming a
/// panic in a request handler.
pub(crate) fn crop_icon(sheet: &[u8], col: u32, row: u32) -> Option<Vec<u8>> {
    let cell = eqldb_core::items::ICON_PIXELS;
    let decoder = png::Decoder::new(std::io::Cursor::new(sheet));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let (sw, sh) = (info.width, info.height);
    let (x0, y0) = (col * cell, row * cell);
    if x0 + cell > sw || y0 + cell > sh {
        return None;
    }

    let out = cell * OG_ICON_SCALE;
    let mut pixels = vec![0u8; (out * out * 4) as usize];
    for y in 0..out {
        let sy = y0 + y / OG_ICON_SCALE;
        for x in 0..out {
            let sx = x0 + x / OG_ICON_SCALE;
            let from = ((sy * sw + sx) * 4) as usize;
            let to = ((y * out + x) * 4) as usize;
            pixels[to..to + 4].copy_from_slice(&buf[from..from + 4]);
        }
    }

    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, out, out);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
    }
    Some(png_bytes)
}

/// One creature's photograph out of `assets/creatures`.
///
/// The name in the URL is a slug this process generated, so the only thing
/// that has to be checked is that the request did not invent its own: the
/// filename must be exactly what `creature_slug` produces plus an extension,
/// which is lower-case letters, digits and hyphens and no dots or slashes at
/// all. That rules out `..` without going looking for it.
/// The URL of a creature's photograph, if one is on disk.
///
/// Looked for rather than recorded — the filename is the creature's name run
/// through `creature_slug`, so a picture is added by dropping it in the
/// directory. Shared by the page and the API so a hover card and the page it
/// leads to cannot disagree about whether there is a picture.
///
/// # Two names, and why the zone one is tried first
///
/// A creature is a creature *in a zone* now, and two of them sharing a name
/// do not look alike: `a tentacle terror` in The Estate of Unrest and the one
/// in Najena are different creatures, and one photograph standing for both
/// would be wrong on one of the pages without saying so.
///
/// So `najena-a-tentacle-terror.jpg` wins on Najena's page, and
/// `a-tentacle-terror.jpg` is what every page falls back to. That ordering is
/// what keeps the seven pictures already on disk working on every page they
/// worked on before: a name-only file is the answer until somebody takes a
/// zone's own.
pub(crate) fn portrait_url(app: &App, zone: Option<&str>, name: &str) -> Option<String> {
    let slug = views::creature_slug(name);
    let zoned = zone
        .map(views::creature_slug)
        .filter(|z| !z.is_empty())
        .map(|z| format!("{z}-{slug}"));
    // Most specific first. `into_iter().flatten()` drops the zone candidate
    // where there is no zone, rather than searching for `-a-ghoul`.
    zoned
        .into_iter()
        .chain(std::iter::once(slug))
        .find_map(|stem| {
            ["jpg", "png"].iter().find_map(|ext| {
                let file = format!("{stem}.{ext}");
                app.assets
                    .join("creatures")
                    .join(&file)
                    .is_file()
                    .then(|| format!("/static/creatures/{file}"))
            })
        })
}

/// A picture an editor attached to a creature, served to anybody.
///
/// # The one thing in the uploads directory that is public
///
/// Everything else under it is behind a sign-in, and `review_crop` says why:
/// an uploads directory is not a public directory and must not become one
/// because a page linked into it. This is the deliberate exception, and it is
/// narrow: the digest has to be attached to a creature note, which is a thing
/// only an editor can do. Detaching it takes the picture back off the
/// internet, because the answer is computed from the notes each time rather
/// than stored as a flag on the file.
///
/// Addressed by digest for the same reason the review crop is: the browser
/// caches one copy however many pages cite it, and the name is the content.
/// How a public NPC picture may be cached.
///
/// `no-cache`, not a week of `immutable` (EQLDB-321). The bytes never change
/// under a digest, but whether the picture is public does: an editor can
/// detach it, and a shared cache holding it fresh for a week went on serving
/// it. Every use now asks the origin, which answers 304 on the tag while the
/// picture is attached and 404 once it is not.
pub(crate) const SHOT_CACHE: &str = "public, no-cache";

pub(crate) async fn npc_shot(
    State(app): State<App>,
    Path(key): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(dir) = app.uploads.as_ref().clone() else {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    };
    // Checked as a digest before it is asked about and again before it names
    // a file. It came off a URL, and `..` in it is somebody walking the disk.
    if key.is_empty() || key.len() > 128 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    }
    match app.with(|s| s.shot_is_public(&key)) {
        Ok(true) => {}
        // The same answer for a picture nobody attached and one that is not
        // there. Which it is, is not a stranger's business.
        Ok(false) => return (StatusCode::NOT_FOUND, "no such picture").into_response(),
        Err(e) => return AppError(e).into_response(),
    }
    // The digest is the content, so it is the tag. Asked after the public
    // check, so a cache revalidating a withdrawn picture is told 404 rather
    // than 304.
    let tag = format!("\"{key}\"");
    let fresh = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|o| {
            o.split(',')
                .any(|one| one.trim().trim_start_matches("W/") == tag)
        });
    if fresh {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, tag.clone()),
                (header::CACHE_CONTROL, SHOT_CACHE.to_string()),
            ],
        )
            .into_response();
    }
    let Ok(entries) = std::fs::read_dir(&*dir) else {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    };
    for who in entries.flatten() {
        for ext in ["jpg", "jpeg", "png", "gif", "bmp", "webp"] {
            let p = who.path().join("shots").join(format!("{key}.{ext}"));
            if let Ok(bytes) = crate::uploads::offload(|| std::fs::read(&p)) {
                let ctype = match ext {
                    "png" => "image/png",
                    "gif" => "image/gif",
                    "bmp" => "image/bmp",
                    "webp" => "image/webp",
                    _ => "image/jpeg",
                };
                return (
                    [
                        (header::CONTENT_TYPE, ctype.to_string()),
                        (header::CACHE_CONTROL, SHOT_CACHE.to_string()),
                        (header::ETAG, tag),
                    ],
                    bytes,
                )
                    .into_response();
            }
        }
    }
    (StatusCode::NOT_FOUND, "no such picture").into_response()
}

/// The picture to draw on a creature's page.
///
/// A shot an editor attached wins over a file somebody put in
/// `assets/creatures/`. Both are photographs of the same thing; only one of
/// them can be changed without a shell on the server, which is the whole
/// reason attaching exists.
pub(crate) fn creature_picture(app: &App, p: &eqldb_core::store::CreaturePage) -> Option<String> {
    p.note
        .as_ref()
        .and_then(|n| n.shots.first())
        .map(|k| format!("/npc-shot/{k}"))
        .or_else(|| portrait_url(app, p.zone.as_deref(), &p.name))
}

pub(crate) async fn creature_portrait(
    State(app): State<App>,
    Path(file): Path<String>,
) -> Response {
    let Some((slug, ext)) = file.rsplit_once('.') else {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    };
    let named = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && matches!(ext, "jpg" | "png");
    if !named {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    }
    let path = app.assets.join("creatures").join(&file);
    match crate::uploads::offload(|| std::fs::read(&path)) {
        Ok(bytes) => (
            [
                (
                    header::CONTENT_TYPE,
                    if ext == "png" {
                        "image/png"
                    } else {
                        "image/jpeg"
                    },
                ),
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no such picture").into_response(),
    }
}

/// The URL of a render of the model a spell uses, if one is on disk.
///
/// `assets/spell-models/<id>.png`, written by `tools/render-spell-models.py`:
/// the creature a familiar summons or an illusion turns you into, drawn from
/// the client's own model files. Looked for rather than recorded, like a
/// creature's portrait, so a picture is added by dropping it in.
pub(crate) fn spell_model_url(app: &App, id: u32) -> Option<String> {
    let file = format!("{id}.png");
    app.assets
        .join("spell-models")
        .join(&file)
        .is_file()
        .then(|| format!("/static/spell-models/{file}"))
}

/// One render out of `assets/spell-models`.
///
/// The name must be digits and `.png` and nothing else, which rules out `..`
/// and every other path without going looking for them.
pub(crate) async fn spell_model(State(app): State<App>, Path(file): Path<String>) -> Response {
    let named = file.strip_suffix(".png").is_some_and(|id| {
        !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit())
    });
    if !named {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    }
    match crate::uploads::offload(|| std::fs::read(app.assets.join("spell-models").join(&file))) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no such picture").into_response(),
    }
}
