//! Patches: the list, a patch's page, and the media and files a patch shipped.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Every patch that has been compared.
pub(crate) async fn patch_list(State(app): State<App>, sel: Sel) -> PageResult {
    if !app.open("patches") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.patch_summaries())?;
    Ok(page("Patches", "patches", &nav, views::patches(&rows)))
}

/// One patch.
pub(crate) async fn patch(
    State(app): State<App>,
    Path(date): Path<String>,
    sel: Sel,
) -> PageResult {
    if !app.open("patches") {
        return Ok(locked(&app));
    }
    let nav = app.nav_sel(&sel);
    match app.with(|s| s.patch(&date))? {
        // Titled by label, not date: two patches shared 2026-08-25 and a tab
        // reading `Patch 2026-08-25` could be either of them.
        Some(p) => {
            // Spell pictures are spell data: shown where spells are released,
            // like every other spell fact that surfaces on another page.
            let models = if app.open("spells") {
                patch_models(&app, &p)
            } else {
                Vec::new()
            };
            let media = patch_media(&app, &p.label);
            let zones = patch_zone_objects(&app, &p.label)?;
            let reinc = reincarnation_on(&app, &p.label);
            let artes = artes_on(&app, &p.label);
            let files = patch_files(&app, &p.label);
            Ok(page(
                &format!("Patch {}", p.label),
                "patches",
                &nav,
                views::patch(&p, &models, &media, &zones, reinc, artes, &files),
            ))
        }
        None => Ok(missing(&nav, &format!("No patch on {date}."))),
    }
}

/// The model renders for the spells a patch added or changed, one per picture.
///
/// A familiar and its pet illusion are drawn from the same model and get the
/// same file, so the spells are grouped by the bytes of their picture rather
/// than by anything in their names: two spells share a tile exactly when
/// they share an image.
pub(crate) fn patch_models(
    app: &App,
    p: &eqldb_core::store::PatchView,
) -> Vec<(String, Vec<(u32, String)>)> {
    let ids = p
        .added
        .iter()
        .map(|(id, name)| (*id, name))
        .chain(p.changed.iter().map(|(id, name, _)| (*id, name)));
    let mut out: Vec<(String, Vec<(u32, String)>)> = Vec::new();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for (id, name) in ids {
        let Ok(id) = u32::try_from(id) else { continue };
        let Some(url) = spell_model_url(app, id) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(app.assets.join("spell-models").join(format!("{id}.png")))
        else {
            continue;
        };
        match seen.iter().position(|b| *b == bytes) {
            Some(i) => out[i].1.push((id, name.clone())),
            None => {
                seen.push(bytes);
                out.push((url, vec![(id, name.clone())]));
            }
        }
    }
    out
}

/// `assets/patch-media/<label>/media.json`, written by
/// `tools/render-patch-media.py`.
#[derive(Deserialize)]
pub(crate) struct PatchMedia {
    pub(crate) groups: Vec<PatchMediaGroup>,
}

#[derive(Deserialize)]
pub(crate) struct PatchMediaGroup {
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) wide: bool,
    pub(crate) items: Vec<PatchMediaItem>,
}

#[derive(Deserialize)]
pub(crate) struct PatchMediaItem {
    pub(crate) file: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) note: String,
}

/// A patch label or a picture's stem: lowercase, digits and hyphens.
///
/// Both halves of a `/static/patch-media/` path pass through this, which
/// rules out `..`, a slash and every other way out of the directory without
/// having to list them.
pub(crate) fn media_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A patch-media file's content type: a PNG still or a GIF animation, with
/// a stem `media_name` accepts. Anything else is not one.
pub(crate) fn media_kind(file: &str) -> Option<&'static str> {
    let (stem, kind) = if let Some(stem) = file.strip_suffix(".png") {
        (stem, "image/png")
    } else {
        (file.strip_suffix(".gif")?, "image/gif")
    };
    media_name(stem).then_some(kind)
}

/// The renders of what a patch added to the client's art, in their groups.
///
/// Looked for on disk like the spell pictures: a patch has them when
/// `tools/render-patch-media.py` has a table for it and has been run. A
/// listed file that is not there is left out rather than drawn as a broken
/// image, and a group left empty by that goes too.
pub(crate) fn patch_media(app: &App, label: &str) -> Vec<views::MediaGroup> {
    if !media_name(label) {
        return Vec::new();
    }
    let dir = app.assets.join("patch-media").join(label);
    let Ok(text) = std::fs::read_to_string(dir.join("media.json")) else {
        return Vec::new();
    };
    let Ok(media) = serde_json::from_str::<PatchMedia>(&text) else {
        return Vec::new();
    };
    media
        .groups
        .into_iter()
        .map(|g| views::MediaGroup {
            title: g.title,
            wide: g.wide,
            items: g
                .items
                .into_iter()
                .filter(|i| media_kind(&i.file).is_some() && dir.join(&i.file).is_file())
                .map(|i| {
                    (
                        format!("/static/patch-media/{label}/{}", i.file),
                        i.title,
                        i.note,
                    )
                })
                .collect(),
        })
        .filter(|g| !g.items.is_empty())
        .collect()
}

/// `assets/patch-media/<label>/zone-objects.json`, written by
/// `tools/zone-objects.py --diff --json`.
#[derive(Deserialize)]
pub(crate) struct ZoneObjectsFile {
    pub(crate) zones: Vec<ZoneObjectsRow>,
}

#[derive(Deserialize)]
pub(crate) struct ZoneObjectsRow {
    pub(crate) zone: String,
    pub(crate) before: Option<u32>,
    pub(crate) after: Option<u32>,
    #[serde(default)]
    pub(crate) models: Vec<(String, u32, u32)>,
}

/// What a patch did to the zones' placed objects, each zone under its
/// display name where the database knows its short name.
///
/// On disk beside the renders, and looked for the same way: a patch has it
/// when somebody counted both sides. Under the zones lock, like a zone page.
pub(crate) fn patch_zone_objects(app: &App, label: &str) -> Result<Vec<views::ZoneObjects>> {
    if !media_name(label) || !app.open("zones") {
        return Ok(Vec::new());
    }
    let path = app
        .assets
        .join("patch-media")
        .join(label)
        .join("zone-objects.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(Vec::new());
    };
    let Ok(file) = serde_json::from_str::<ZoneObjectsFile>(&text) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for z in file.zones {
        let (zone, linked) = match app.with(|s| s.zone_by_short(&z.zone))? {
            Some(name) => (name, true),
            None => (z.zone, false),
        };
        out.push(views::ZoneObjects {
            zone,
            linked,
            before: z.before,
            after: z.after,
            models: z.models,
        });
    }
    Ok(out)
}

/// `assets/patch-media/<label>/files.json`, written by `tools/patch-files.py`.
#[derive(Deserialize)]
pub(crate) struct PatchFilesFile {
    pub(crate) files: Vec<views::FileDetail>,
}

/// What a patch did inside each file it shipped. Empty where the file is not
/// there, which is every patch before 10 Nov 2026.
pub(crate) fn patch_files(app: &App, label: &str) -> Vec<views::FileDetail> {
    if !media_name(label) {
        return Vec::new();
    }
    std::fs::read_to_string(
        app.assets
            .join("patch-media")
            .join(label)
            .join("files.json"),
    )
    .ok()
    .and_then(|t| serde_json::from_str::<PatchFilesFile>(&t).ok())
    .map(|f| f.files)
    .unwrap_or_default()
}

/// One render out of `assets/patch-media/<label>/`.
pub(crate) async fn patch_media_file(
    State(app): State<App>,
    Path((label, file)): Path<(String, String)>,
) -> Response {
    let kind = media_kind(&file);
    let Some(kind) = kind.filter(|_| app.open("patches") && media_name(&label)) else {
        return (StatusCode::NOT_FOUND, "no such picture").into_response();
    };
    match std::fs::read(app.assets.join("patch-media").join(&label).join(&file)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "public, max-age=604800"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no such picture").into_response(),
    }
}
