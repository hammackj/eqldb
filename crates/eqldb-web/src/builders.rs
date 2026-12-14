//! The editors' builders: quests, raids, NPCs and recipes, and the marks that publish them.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Every raid that has been stated, live version only.
pub(crate) fn read_raids(app: &App, path: &std::path::Path) -> Vec<eqldb_core::store::StatedRaid> {
    stated_of_kind(app, eqldb_core::site::content::RAID, path, "raids")
}

/// Which quest the builder opened on, for the edit links on its own list.
#[derive(Deserialize, Default)]
pub(crate) struct QuestBuilderQuery {
    #[serde(default)]
    pub(crate) quest: String,
    /// The id of a photographed Quest Journal window to open on, from the
    /// waiting list at the bottom of the page.
    #[serde(default)]
    pub(crate) task: String,
}

/// The Quest Journal windows nobody has written up, newest reading last.
///
/// Ordered by how badly the reader read them, worst first, for the reason the
/// item queue is: the window that needs eyes is the one where the machine was
/// unsure, and a list in arrival order buries it under the easy ones.
pub(crate) fn waiting_tasks(app: &App) -> Vec<views::TaskShot> {
    let rows = app
        .site(|s| s.queue(Some(eqldb_core::site::content::TASK)))
        .unwrap_or_default();
    let mut out: Vec<views::TaskShot> = rows
        .iter()
        .filter_map(|row| {
            let r = eqldb_core::reading::Reading::from_payload(&row.payload)?;
            let objectives = r.objectives();
            Some(views::TaskShot {
                id: row.id.clone(),
                // The row's key rather than the payload's, so a window whose
                // task name did not decode still lists as whatever it was
                // filed under instead of as a blank row.
                name: if r.task().trim().is_empty() {
                    row.key.clone()
                } else {
                    r.task().to_string()
                },
                objectives: objectives.len(),
                worst: objectives
                    .iter()
                    .filter_map(|o| o.score)
                    .fold(None, |acc: Option<f64>, s| {
                        Some(acc.map_or(s, |a| a.min(s)))
                    }),
            })
        })
        .collect();
    // Unscored last rather than first. A reading with no score is unmeasured,
    // which is neither good nor bad, and either end would be a claim about it
    // -- the same order `review::queue_rank` puts them in.
    out.sort_by(|a, b| {
        a.worst
            .unwrap_or(1.0)
            .partial_cmp(&b.worst.unwrap_or(1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// One photographed task, as a quest to open the form on, plus its crops.
///
/// `None` when the id names nothing, names something that is not a task
/// reading, or names one that has already been written up -- all three are a
/// stale link rather than an error, and the page then opens empty.
pub(crate) fn opened_task(app: &App, id: &str) -> Option<(eqldb_core::bundle::Quest, Vec<String>)> {
    let row = app.site(|s| s.content(id)).ok().flatten()?;
    if row.kind != eqldb_core::site::content::TASK {
        return None;
    }
    let reading = eqldb_core::reading::Reading::from_payload(&row.payload)?;
    let crops = crop_url(app, &reading).into_iter().collect();
    Some((reading.as_quest(), crops))
}

pub(crate) fn read_stated_quests(
    app: &App,
    path: &std::path::Path,
) -> Vec<eqldb_core::bundle::Quest> {
    stated_of_kind(app, eqldb_core::site::content::QUEST, path, "quests")
}

/// The names the giver and zone fields offer, sorted for a reader.
///
/// `creature_names` is longest-first, which is what substring matching in
/// achievement text needs and the wrong order for a list somebody scrolls.
pub(crate) fn builder_names(app: &App) -> (Vec<String>, Vec<String>) {
    let mut npcs = app.with(|s| s.creature_names()).unwrap_or_default();
    npcs.sort_by_key(|n| n.to_lowercase());
    let mut zones: Vec<String> = app
        .with(|s| s.zones())
        .unwrap_or_default()
        .into_iter()
        .map(|z| z.name)
        .collect();
    zones.sort_by_key(|z| z.to_lowercase());
    (npcs, zones)
}

#[derive(Deserialize, Default)]
pub(crate) struct NpcEditorQuery {
    #[serde(default)]
    pub(crate) npc: String,
    #[serde(default)]
    pub(crate) zone: String,
}

/// Say what a creature is for, where it stands, and which picture shows it.
///
/// The fourth builder. See `views::npc_editor` for what each of the three is
/// worth and why a placement replaces the observations rather than joining
/// them.
pub(crate) async fn npc_editor(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<NpcEditorQuery>,
    sel: Sel,
) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "The creature editor", "/admin/npc-editor"));
    }
    let nav = app.nav_sel(&sel);
    Ok(editing_page(
        "Creature editor",
        "zones",
        &nav,
        &[("Creature editor", "")],
        npc_editor_body(&app, &viewer, q.npc.trim(), q.zone.trim(), None)?,
    ))
}

/// The page, built from whatever is on file plus an optional draft.
///
/// `draft` is what a refused submission comes back as, so the fields somebody
/// typed are still in them. Everything else -- the observations, the pictures
/// this site holds, the roster -- is read fresh, because none of it is
/// something the form can have changed.
pub(crate) fn npc_editor_body(
    app: &App,
    viewer: &Viewer,
    name: &str,
    zone: &str,
    draft: Option<&eqldb_core::store::NpcNote>,
) -> Result<maud::Markup> {
    let choices: Vec<views::NpcChoice> = app
        .with(|s| s.creatures_with_a_marker())
        .unwrap_or_default()
        .into_iter()
        .filter(|(n, z, _)| !(n == name && z == zone))
        .map(|(name, zone, noted)| views::NpcChoice { name, zone, noted })
        .collect();

    if name.is_empty() || zone.is_empty() {
        return Ok(views::npc_editor(
            &views::Csrf(viewer.csrf.as_deref()),
            None,
            &choices,
        ));
    }

    let held = app.with(|s| s.npc_note(name, zone))?.unwrap_or_default();
    let note = draft.unwrap_or(&held);
    let placed = app.with(|s| s.placed_markers(name, zone))?;
    let observed: Vec<views::Superseded> = app
        .with(|s| s.observed_markers(name, zone))?
        .into_iter()
        .map(|m| views::Superseded {
            x: m.x,
            y: m.y,
            z: m.z,
            role: m.role,
        })
        .collect();
    // Every picture this site has been sent, so attaching one is a choice
    // from a list rather than a digest typed by hand. Across contributors:
    // an editor attaching a photograph is not claiming to have taken it.
    let mut shots: Vec<(String, String)> = Vec::new();
    if let Some(dir) = app.uploads.as_ref().clone() {
        if let Ok(entries) = std::fs::read_dir(&*dir) {
            for who in entries.flatten() {
                let Some(name) = who.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                for sh in app.state(|s| s.uploaded_shots(&name)).unwrap_or_default() {
                    shots.push((sh.shot_key, sh.name));
                }
            }
        }
    }
    shots.sort_by_key(|a| a.1.to_lowercase());
    shots.dedup_by(|a, b| a.0 == b.0);

    Ok(views::npc_editor(
        &views::Csrf(viewer.csrf.as_deref()),
        Some(&views::NpcSubject {
            name,
            zone,
            note,
            placed: &placed,
            observed: &observed,
            hidden: !placed.is_empty(),
            shots: &shots,
        }),
        &choices,
    ))
}

/// Flat, because HTML forms are flat. Six numbered position rows: see
/// `views::NPC_SPOT_ROWS`.
#[derive(Deserialize, Default)]
pub(crate) struct NpcForm {
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) zone: String,
    #[serde(default)]
    pub(crate) role: String,
    #[serde(default)]
    pub(crate) note: String,
    #[serde(default)]
    pub(crate) kind: String,
    /// `x1..x6`, `y1..y6`, `z1..z6`, `shot1..shot3`. Numbered rather than
    /// repeated for the reason every builder here gives: a flat form sends
    /// `x=1&x=2` and `serde_urlencoded` keeps only the last.
    #[serde(flatten)]
    pub(crate) rows: std::collections::HashMap<String, String>,
}

impl NpcForm {
    pub(crate) fn into_note(self) -> eqldb_core::store::NpcNote {
        let num = |k: &str| -> Option<f64> {
            self.rows
                .get(k)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())?
                .parse()
                .ok()
        };
        let mut spots = Vec::new();
        for i in 1..=views::NPC_SPOT_ROWS {
            // x and y both, or the row is not a position. A z with no x is
            // not half a placement, it is a typo, and storing it would put
            // the creature at the origin of the map.
            if let (Some(x), Some(y)) = (num(&format!("x{i}")), num(&format!("y{i}"))) {
                spots.push(eqldb_core::store::NpcSpot {
                    x,
                    y,
                    z: num(&format!("z{i}")).unwrap_or_default(),
                });
            }
        }
        let mut shots: Vec<String> = (1..=3)
            .filter_map(|i| self.rows.get(&format!("shot{i}")))
            .map(|v| v.trim().to_lowercase())
            .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        shots.dedup();
        eqldb_core::store::NpcNote {
            name: self.name.trim().to_string(),
            zone: self.zone.trim().to_string(),
            role: self.role.trim().to_string(),
            note: self.note.trim().to_string(),
            kind: match self.kind.trim() {
                "craft" => "craft".to_string(),
                _ => "npc".to_string(),
            },
            spots,
            shots,
        }
    }
}

/// Write one creature note, live.
pub(crate) async fn state_npc(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Form(form): axum::extract::Form<NpcForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let nav = app.nav_sel(&sel);
    let note = form.into_note();
    let (name, zone) = (note.name.clone(), note.zone.clone());

    // A note with nothing in it is not a note. Said rather than stored,
    // because an empty row would hide every observation behind a placement
    // that is not there and a subtitle that is blank.
    let refuse = if name.is_empty() || zone.is_empty() {
        Some("A note belongs to a creature on a zone's page.")
    } else if note.role.is_empty()
        && note.note.is_empty()
        && note.shots.is_empty()
        && note.spots.is_empty()
    {
        Some(
            "Nothing was written. A note is a subtitle, a position, a \
              photograph, or some prose — this is none of them.",
        )
    } else {
        None
    };
    if let Some(why) = refuse {
        let body = match npc_editor_body(&app, &viewer, &name, &zone, Some(&note)) {
            Ok(b) => b,
            Err(e) => return AppError(e).into_response(),
        };
        return page(&format!("Creature editor — {why}"), "zones", &nav, body);
    }

    let key = eqldb_core::store::key(&name);
    let payload = match serde_json::to_value(&note) {
        Ok(v) => v,
        Err(e) => return AppError(e.into()).into_response(),
    };
    // Keyed on the creature *and* the zone, because that is what the note is
    // about: two pages, two notes, and one `site.content` key per page.
    let content_key = format!("{key}|{}", eqldb_core::store::key(&zone));
    let written = if app.site.is_some() {
        save_stated(
            &app,
            eqldb_core::site::content::NPC,
            &content_key,
            &payload,
            "",
            viewer.account.as_ref().map(|a| a.id.as_str()).unwrap_or(""),
        )
        .and_then(|down| {
            app.with(|s| {
                for old in &down {
                    s.demote_npc(&old.payload)?;
                }
                s.promote_npc(&payload)
            })
        })
    } else {
        app.with(|s| s.promote_npc(&payload))
    };
    match written {
        Ok(()) => Redirect::to(&format!(
            "/admin/npc-editor?npc={}&zone={}",
            views::enc(&name),
            views::enc(&zone)
        ))
        .into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// Write the walkthrough a log cannot state.
///
/// The third builder, and the first whose table a bundle also writes. See
/// `Store::promote_quest` for why the two do not collide, and
/// `views::quest_builder` for the two fields this form deliberately does not
/// take.
pub(crate) async fn quest_builder(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<QuestBuilderQuery>,
    sel: Sel,
) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "The quest builder", "/admin/quest-builder"));
    }
    let nav = app.nav_sel(&sel);
    let path = app.assets.join("quests.json");
    let disp = path.display().to_string();
    let stated = read_stated_quests(&app, &path);
    let (npcs, zones) = builder_names(&app);
    let want = q.quest.trim().to_lowercase();
    // A stated quest to correct, or a photographed one to write up. Not both
    // -- `?quest=` is an entry that exists and `?task=` is evidence that has
    // not become one, so a link carrying both is asking two questions and the
    // written entry is the one with a person's judgement already in it.
    let from = (!q.task.trim().is_empty() && want.is_empty())
        .then(|| opened_task(&app, q.task.trim()))
        .flatten();
    let prefill = (!want.is_empty())
        .then(|| {
            stated
                .iter()
                .find(|x| x.name.to_lowercase() == want)
                .cloned()
        })
        .flatten()
        .or_else(|| from.as_ref().map(|(quest, _)| quest.clone()));
    let no_crops: Vec<String> = Vec::new();
    let waiting = waiting_tasks(&app);
    let shot = views::FromTask {
        waiting: &waiting,
        // Empty unless the form really opened on one: a hidden id for a
        // window the page could not load would take that window off the
        // waiting list on submit, for a form nobody filled in from it.
        opened: if from.is_some() { q.task.trim() } else { "" },
        crops: from
            .as_ref()
            .map(|(_, c)| c.as_slice())
            .unwrap_or(&no_crops),
    };
    Ok(editing_page(
        "Quest builder",
        "quests",
        &nav,
        &[("Quest builder", "")],
        views::quest_builder(
            &views::Csrf(viewer.csrf.as_deref()),
            &stated_store(&app, &disp),
            &stated,
            &npcs,
            &zones,
            prefill.as_ref(),
            &shot,
        ),
    ))
}

/// The form, flat because HTML forms are flat. See `QUEST_STEP_ROWS`.
#[derive(Deserialize, Default)]
pub(crate) struct QuestForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    /// The name the form opened on, so renaming a quest takes the old one
    /// down instead of leaving it standing beside the new.
    #[serde(default)]
    pub(crate) was: String,
    /// The photographed Quest Journal window this was written from, if it
    /// was. Taken off the waiting list once the quest is stated -- see
    /// `views::FromTask`.
    #[serde(default)]
    pub(crate) from_task: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) giver: String,
    #[serde(default)]
    pub(crate) zone: String,
    #[serde(default)]
    pub(crate) classes: String,
    #[serde(default)]
    pub(crate) start: String,
    #[serde(default)]
    pub(crate) reward: String,
    #[serde(default)]
    pub(crate) notes: String,
    #[serde(default)]
    pub(crate) achievement: String,
    /// A checkbox sends its value or nothing at all, so these are options
    /// rather than bools -- `serde` would refuse the absent case otherwise.
    #[serde(default)]
    pub(crate) task: Option<String>,
    #[serde(default)]
    pub(crate) weekly: Option<String>,
    #[serde(flatten)]
    pub(crate) rows: std::collections::HashMap<String, String>,
}

impl QuestForm {
    pub(crate) fn into_quest(self) -> eqldb_core::bundle::Quest {
        let rows = |prefix: &str, n: usize| -> Vec<String> {
            (1..=n)
                .filter_map(|i| {
                    let v = self.rows.get(&format!("{prefix}{i}"))?.trim();
                    (!v.is_empty()).then(|| v.to_string())
                })
                .collect()
        };
        eqldb_core::bundle::Quest {
            name: self.name.trim().to_string(),
            giver: self.giver.trim().to_string(),
            zone: self.zone.trim().to_string(),
            // Split on a comma, because every quest on file names at most one
            // class and the model takes a list. A class name has no comma in
            // it, so this cannot cut one in half.
            classes: self
                .classes
                .split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect(),
            start: self.start.trim().to_string(),
            steps: rows("step", views::QUEST_STEP_ROWS),
            items: rows("item", views::QUEST_ITEM_ROWS),
            reward: self.reward.trim().to_string(),
            // Watched, not stated. See `views::quest_builder`.
            reward_coin: None,
            reward_one_of: rows("oneof", views::QUEST_ONEOF_ROWS),
            notes: self.notes.trim().to_string(),
            dialogue: Vec::new(),
            // `promote_quest` fills this in; left empty here so the one place
            // that decides what a builder's provenance is called is the one
            // that writes the row.
            source: String::new(),
            // The editorial mark is what the page reads and what releasing
            // sets. This column is the bundle's own claim and a form is not
            // a bundle.
            verified: false,
            achievement: self.achievement.trim().to_string(),
            task: self.task.is_some(),
            weekly: self.weekly.is_some(),
            updated: 0,
        }
    }
}

/// Write one stated quest, live.
pub(crate) async fn state_quest(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Form(form): axum::extract::Form<QuestForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let nav = app.nav_sel(&sel);
    let path = app.assets.join("quests.json");
    let disp = path.display().to_string();
    let was = form.was.trim().to_string();
    let from_task = form.from_task.trim().to_string();
    let quest = form.into_quest();
    let quest_name = quest.name.clone();

    // What makes a quest worth having a page. A name alone is a row that says
    // nothing and outranks nothing -- `quests_where` skips a contributor who
    // was silent, so an empty statement would not even overwrite a blank.
    let refuse = if quest.name.trim().is_empty() {
        Some("A quest needs a name.")
    } else if quest.steps.is_empty() && quest.reward.trim().is_empty() {
        Some(
            "A quest with no steps and no reward is a name. Write down what \
              you do, or what comes back.",
        )
    } else {
        None
    };
    let stated = read_stated_quests(&app, &path);
    let (npcs, zones) = builder_names(&app);
    if let Some(why) = refuse {
        let waiting = waiting_tasks(&app);
        // Re-fetched rather than carried through the form: the crops are
        // addressed by digest and the id is on the form, so a refused
        // submission comes back with its picture still above it.
        let from = (!from_task.is_empty())
            .then(|| opened_task(&app, &from_task))
            .flatten();
        let no_crops: Vec<String> = Vec::new();
        let body = views::quest_builder(
            &views::Csrf(viewer.csrf.as_deref()),
            &stated_store(&app, &disp),
            &stated,
            &npcs,
            &zones,
            Some(&quest),
            &views::FromTask {
                waiting: &waiting,
                opened: if from.is_some() { &from_task } else { "" },
                crops: from
                    .as_ref()
                    .map(|(_, c)| c.as_slice())
                    .unwrap_or(&no_crops),
            },
        );
        return page(&format!("Quest builder — {why}"), "quests", &nav, body);
    }

    let key = eqldb_core::store::key(&quest.name);
    let payload = match serde_json::to_value(&quest) {
        Ok(v) => v,
        Err(e) => return AppError(e.into()).into_response(),
    };
    // No merge over the version this replaces, unlike the raid builder. The
    // form sends every field a quest has, so there is nothing on the old row
    // that the new one is silent about -- and a blank field here means "I do
    // not know this", which the reader's aggregate already answers by falling
    // through to whatever a log saw. Merging would make clearing a field
    // impossible and would say so nowhere.
    let written = if app.site.is_some() {
        save_stated(
            &app,
            eqldb_core::site::content::QUEST,
            &key,
            &payload,
            &was,
            viewer.account.as_ref().map(|a| a.id.as_str()).unwrap_or(""),
        )
        .and_then(|down| {
            app.with(|s| {
                for old in &down {
                    s.demote_quest(&old.payload)?;
                }
                s.promote_quest(&payload, true)
            })
        })
        // The three marks `promote_quest` just wrote, recorded where they
        // survive.
        //
        // Not belt and braces -- without this the quest un-releases itself.
        // `promote_quest` writes `game.published`, and `--promote-content`
        // ends by *replacing* every row there with what `site.marks` holds,
        // because replacing is what makes an un-mark work. A quest released
        // only in `game` is a row that content promote deletes; worse, this
        // one had a standing `quest-draft` in `site.marks`, so the next
        // promote would have taken a written walkthrough, un-released it, and
        // put the "waiting to be written" tag back on it.
        //
        // Measured on eqldb-dev before this line existed: `game.published`
        // said quest + quest-verified, `site.marks` said quest-draft.
        //
        // Ordered after the promote rather than before it, unlike
        // `quest_mark` -- there the mark *is* the decision, and here the
        // decision is the walkthrough. A mark recorded for a promote that
        // then failed would release a quest that was never written.
        .and_then(|()| {
            let who = viewer.who();
            keep_mark(&app, "quest", &key, true, who)?;
            keep_mark(&app, "quest-verified", &key, true, who)?;
            keep_mark(&app, "quest-draft", &key, false, who)
        })
    } else {
        // No accounts, so no `site` schema: the workstation, where the
        // database is the whole world and there is no publish to survive.
        app.with(|s| s.promote_quest(&payload, true))
    };
    if written.is_ok() && !from_task.is_empty() {
        // The window has done its job, so it leaves the queue. Published
        // rather than rejected or deleted: the reading was not wrong and was
        // not thrown away, it is the evidence this walkthrough was written
        // from, and `publish` stands down any earlier reading of the same
        // task on the way -- two photographs of one journal window are two
        // readings of it, and only the one somebody used is the answer.
        //
        // A failure here is reported and does not undo the quest. The quest
        // is the work; a window left on the waiting list is somebody seeing
        // it twice, which is a smaller wrong than a walkthrough that was
        // written and not saved.
        let who = viewer.who().to_string();
        if let Err(e) = app.site(|s| s.publish(&from_task, &who)) {
            eprintln!(
                "[eqldb-web] {} was stated but its photograph stayed on the \
                 waiting list: {e:#}",
                quest_name
            );
        }
    }
    match written {
        Ok(()) => {
            // A quest is a page kind, so a name written here for the first
            // time needs the index re-read before anything links to it. Same
            // defect the accept button had, one table over: `/quest/<slug>`
            // answered and the quest list beside it printed the name flat.
            relearn_slugs(&app, &quest_name);
            Redirect::to("/admin/quest-builder").into_response()
        }
        Err(e) => AppError(e).into_response(),
    }
}

/// Flat, because HTML forms are flat. Eight encounter slots: the Plane of
/// Fear has five and is the longest on file.
#[derive(Deserialize, Default)]
pub(crate) struct RaidForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    /// The key the form opened on -- the raid's name as it was before any
    /// edit, so renaming one takes the old name down instead of leaving it
    /// standing beside the new. Empty where the form opened blank.
    #[serde(default)]
    pub(crate) was: String,
    #[serde(default)]
    pub(crate) expansion: String,
    #[serde(default)]
    pub(crate) order: String,
    #[serde(default)]
    pub(crate) raid: String,
    #[serde(default)]
    pub(crate) zone: String,
    #[serde(default)]
    pub(crate) anyway: Option<String>,
    #[serde(flatten)]
    pub(crate) rows: std::collections::HashMap<String, String>,
}

impl RaidForm {
    pub(crate) fn into_raid(self) -> eqldb_core::store::StatedRaid {
        let encounters = (1..=views::RAID_ENCOUNTER_ROWS)
            .filter_map(|n| {
                let v = self.rows.get(&format!("enc{n}"))?.trim();
                (!v.is_empty()).then(|| v.to_string())
            })
            .collect();
        eqldb_core::store::StatedRaid {
            expansion: if self.expansion.trim().is_empty() {
                "Classic".to_string()
            } else {
                self.expansion.trim().to_string()
            },
            order: self.order.trim().parse().unwrap_or(1),
            raid: self.raid.trim().to_string(),
            zone: self.zone.trim().to_string(),
            encounters,
        }
    }
}

/// The raid review worklist: what is stated, and what is out.
pub(crate) async fn raid_review(State(app): State<App>, viewer: Viewer, sel: Sel) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "Raid review", "/admin/raids"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.raid_marks())?;
    Ok(editing_page(
        "Raid review",
        "raids",
        &nav,
        &[("Raids", "")],
        views::raid_review(&views::Csrf(viewer.csrf.as_deref()), &rows),
    ))
}

/// Set or clear one of a raid's marks.
pub(crate) async fn raid_mark(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<RaidMarkForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let Some((mark, yes)) = eqldb_core::store::RaidMark::from_action(&form.action) else {
        return (
            StatusCode::BAD_REQUEST,
            format!("{:?} is not something a raid can be marked", form.action),
        )
            .into_response();
    };
    match app.with(|s| s.raid_mark(&form.raid)) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                format!("no raid called {:?}", form.raid),
            )
                .into_response()
        }
        Err(e) => return AppError(e).into_response(),
    }
    let key = eqldb_core::store::key(&form.raid);
    if let Err(e) = keep_mark(&app, mark.kind(), &key, yes, viewer.who()) {
        return AppError(e).into_response();
    }
    match app.with(|s| s.mark_raid(&form.raid, mark, yes)) {
        Ok(_) => Redirect::to("/admin/raids").into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[derive(Deserialize)]
pub(crate) struct RaidMarkForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    pub(crate) raid: String,
    pub(crate) action: String,
}

/// The recipe review worklist: what is waiting, and what is out.
///
/// Recipes are gated the way quests are. A combine in a log names a product
/// and puts a floor under its ingredients, which is enough to *collect* a
/// recipe and not enough to publish one -- the log saw what came out of a
/// depot, which is not the same as what the recipe takes. So a log-found
/// recipe accumulates here and reaches the site when somebody says so.
///
/// Editable servers only, like every other mark. The gate is the same
/// `EQLDB_SHOW_UNPUBLISHED` switch, so a local run sees the whole list
/// unreleased and the deployed site sees only what has been let out.
pub(crate) async fn recipe_review(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<RecipeListQuery>,
    sel: Sel,
) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(&app, "Recipe review", "/admin/recipes"));
    }
    let nav = app.nav_sel(&sel);
    let rows = app.with(|s| s.recipe_marks())?;
    let filter = views::RecipeFilter {
        skill: q.skill.trim().to_string(),
        state: q.state.trim().to_string(),
        q: q.q.trim().to_string(),
    };
    Ok(editing_page(
        "Recipe review",
        "tradeskills",
        &nav,
        &[("Recipes", "")],
        views::recipe_review(
            &views::Csrf(viewer.csrf.as_deref()),
            &rows,
            eqldb_core::store::RECIPE_SKILLS,
            &filter,
        ),
    ))
}

/// The list's filters, from its query string.
#[derive(Deserialize, Default)]
pub(crate) struct RecipeListQuery {
    #[serde(default)]
    pub(crate) skill: String,
    #[serde(default)]
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) q: String,
}

/// Where a recipe save or mark returns to: the list it came from, filters
/// and all, at the row it was about.
///
/// The list URL travels in the form, so it is checked rather than believed:
/// only the list itself, with any query, is a place to go back to. Anything
/// else -- another host, another page -- goes to the plain list.
pub(crate) fn recipe_back(back: &str, product: &str, skill: &str) -> String {
    let back = back.split('#').next().unwrap_or("");
    let base = crate::accounts::safe_next(back)
        .filter(|b| *b == "/admin/recipes" || b.starts_with("/admin/recipes?"))
        .unwrap_or("/admin/recipes");
    if product.trim().is_empty() {
        base.to_string()
    } else {
        format!("{base}#{}", views::recipe_anchor(product, skill))
    }
}

/// Set or clear one of a recipe's three marks.
///
/// Product and skill travel in the form rather than the path: both can carry
/// a slash and the mark key is built by joining them with one, so a path
/// would have to be un-ambiguated on the way back in. A form field is the
/// shape that already survives the round trip.
pub(crate) async fn recipe_mark(
    State(app): State<App>,
    viewer: Viewer,
    axum::extract::Form(form): axum::extract::Form<RecipeMarkForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    // Told apart the way `quest_mark` tells them apart: a verb nobody
    // implements is the caller's mistake, and a recipe nothing on file makes
    // is a thing this site does not have. Neither is a 500.
    let Some((mark, yes)) = eqldb_core::store::RecipeMark::from_action(&form.action) else {
        return (
            StatusCode::BAD_REQUEST,
            format!("{:?} is not something a recipe can be marked", form.action),
        )
            .into_response();
    };
    match app.with(|s| s.recipe_mark(&form.product, &form.skill)) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                format!(
                    "nothing on file makes {:?} by {:?}",
                    form.product, form.skill
                ),
            )
                .into_response()
        }
        Err(e) => return AppError(e).into_response(),
    }
    // The source first, then the copy the reader's gate reads.
    let key = eqldb_core::store::recipe_mark_key(&form.product, &form.skill);
    if let Err(e) = keep_mark(&app, mark.kind(), &key, yes, viewer.who()) {
        return AppError(e).into_response();
    }
    match app.with(|s| s.mark_recipe(&form.product, &form.skill, mark, yes)) {
        Ok(_) => Redirect::to(&recipe_back(&form.back, &form.product, &form.skill)).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

/// `?product=&skill=` opens the builder on a recipe that already exists.
#[derive(Deserialize, Default)]
pub(crate) struct RecipeBuilderQuery {
    #[serde(default)]
    pub(crate) product: String,
    #[serde(default)]
    pub(crate) skill: String,
    /// One exact recipe, by `StatedRecipe::key`. What the **edit** link on
    /// the stated list carries, because three recipes share a product and a
    /// skill and a link built from the pair could only ever open the first.
    #[serde(default)]
    pub(crate) key: String,
    /// The list URL to return to.
    #[serde(default)]
    pub(crate) back: String,
}

#[derive(Deserialize)]
pub(crate) struct RecipeMarkForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    pub(crate) product: String,
    pub(crate) skill: String,
    pub(crate) action: String,
    /// The list URL, filters and all, to return to. See `recipe_back`.
    #[serde(default)]
    pub(crate) back: String,
}

/// State a tradeskill recipe, on a server that can.
///
/// The tradeskill section is nearly empty and cannot be filled by reading
/// anything: the recipe book eqlparser embeds is EQTraders' crawl of classic
/// EverQuest, of which exactly one recipe is a Legends recipe, and the client
/// has no recipe window to read out. A combine in a log says what was drawn
/// from a depot; only a person can say what a recipe *takes*.
///
/// So this is a form for a person, and what it writes is
/// `assets/recipes.json` -- not the database. `recipes` is a table a bundle
/// owns and the ingest empties per contributor, so a recipe typed straight
/// into the database would last until the next refresh and no longer. The
/// asset is the source, the export reads it through `--game-recipes`, and the
/// recipe reaches the site the same way every other one does.
pub(crate) async fn recipe_builder(
    State(app): State<App>,
    viewer: Viewer,
    Query(q): Query<RecipeBuilderQuery>,
    sel: Sel,
) -> PageResult {
    if !viewer.editor() {
        return Ok(no_editor(
            &app,
            "The recipe builder",
            "/admin/recipe-builder",
        ));
    }
    let nav = app.nav_sel(&sel);
    let stated = read_stated(&app, &app.assets.join("recipes.json"));
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());

    // `?key=` names one entry exactly and is what an old edit link carries;
    // it opens the page for that entry's product and skill.
    let (product, skill) = match stated
        .iter()
        .find(|r| !q.key.trim().is_empty() && same(&r.key(), &q.key))
    {
        Some(r) => (r.product.clone(), r.skill.clone()),
        None => (q.product.trim().to_string(), q.skill.trim().to_string()),
    };

    // Where nothing is stated yet, the combines a log watched are the
    // starting point: tedious to retype and easy to get almost right. A log
    // cannot say what a recipe takes, only what went in, so the page says
    // these are a floor.
    let alternates = stated_for(&stated, &product, &skill);
    let fresh = if alternates.is_empty() && !product.is_empty() {
        app.with(|s| s.observed_for_skill(&skill))
            .unwrap_or_default()
            .into_iter()
            .find(|o| same(&o.product, &product))
            .map(|o| eqldb_core::store::StatedRecipe {
                product: o.product,
                skill: o.skill,
                trivial: o.trivial,
                components: o
                    .components
                    .iter()
                    .map(|c| eqldb_core::store::StatedComponent {
                        item: c.item.clone(),
                        // A log counts what went in per combine and can
                        // average to something fractional. Rounded up rather
                        // than down: a component seen at all is needed at
                        // least once, and zero would drop it from the form.
                        qty: c.per_combine.round().max(1.0) as u32,
                    })
                    .collect(),
                ..Default::default()
            })
    } else {
        None
    };
    let back = recipe_back(&q.back, &product, &skill);
    Ok(recipe_edit_page(
        &app,
        &viewer,
        &nav,
        &stated,
        (&product, &skill),
        fresh.as_ref(),
        "",
        ("", &[]),
        &back,
    ))
}

/// Every stated recipe for one product and skill, in the order stated.
fn stated_for(
    stated: &[eqldb_core::store::StatedRecipe],
    product: &str,
    skill: &str,
) -> Vec<eqldb_core::store::StatedRecipe> {
    if product.trim().is_empty() {
        return Vec::new();
    }
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    stated
        .iter()
        .filter(|r| same(&r.product, product) && (skill.trim().is_empty() || same(&r.skill, skill)))
        .cloned()
        .collect()
}

/// The edit page, drawn by the page itself and by a save that was refused.
// Each argument is a separate thing the page shows; a struct holding them
// would be `views::RecipeEdit` under another name.
#[allow(clippy::too_many_arguments)]
fn recipe_edit_page(
    app: &App,
    viewer: &Viewer,
    nav: &(Present, Vec<ServerView>),
    stated: &[eqldb_core::store::StatedRecipe],
    (product, skill): (&str, &str),
    fresh: Option<&eqldb_core::store::StatedRecipe>,
    fresh_key: &str,
    (refused, unmatched): (&str, &[String]),
    back: &str,
) -> Response {
    let path = app.assets.join("recipes.json");
    let disp = path.display().to_string();
    let names = app.with(|s| s.item_names()).unwrap_or_default();
    let mut containers: Vec<String> = stated
        .iter()
        .flat_map(|r| r.containers.iter().cloned())
        .collect();
    containers.sort_by_key(|c| c.to_lowercase());
    containers.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let alternates = stated_for(stated, product, skill);
    let csrf = views::Csrf(viewer.csrf.as_deref());
    let store = stated_store(app, &disp);
    let title = if product.is_empty() {
        "Add a recipe"
    } else {
        "Edit recipe"
    };
    editing_page(
        title,
        "tradeskills",
        nav,
        &[("Recipes", "/admin/recipes"), (title, "")],
        views::recipe_edit(&views::RecipeEdit {
            csrf: &csrf,
            store: &store,
            skills: eqldb_core::store::RECIPE_SKILLS,
            item_names: &names,
            containers: &containers,
            product,
            skill,
            stated: &alternates,
            fresh,
            fresh_key,
            refused,
            unmatched,
            back,
        }),
    )
}

/// Write one stated recipe, live.
pub(crate) async fn state_recipe(
    State(app): State<App>,
    viewer: Viewer,
    sel: Sel,
    axum::extract::Form(form): axum::extract::Form<RecipeForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let nav = app.nav_sel(&sel);
    let path = app.assets.join("recipes.json");
    let anyway = form.anyway.is_some();
    let form_back = form.back.clone();
    let full = form.full.is_some();
    let was = form.was.trim().to_string();
    let mut recipe = form.into_recipe();

    // Said rather than swallowed. A builder that quietly wrote a recipe with
    // no product, or with no components, would be a way of putting a hole in
    // the asset -- and the export would carry it through as a real recipe.
    let refuse = if recipe.product.is_empty() {
        Some("A recipe needs a product.")
    } else if recipe.skill.is_empty() {
        Some("A recipe needs a skill — which tradeskill window it goes in.")
    } else if recipe.components.is_empty() {
        Some(
            "A recipe with no components is the thing the site already has \
              too many of. Name at least one.",
        )
    } else {
        None
    };
    if let Some(why) = refuse {
        let stated = read_stated(&app, &path);
        return recipe_edit_page(
            &app,
            &viewer,
            &nav,
            &stated,
            (&recipe.product, &recipe.skill),
            Some(&recipe),
            &was,
            (why, &[]),
            &recipe_back(&form_back, &recipe.product, &recipe.skill),
        );
    }

    // Every name the recipe uses, checked against what has a page. Asked once
    // and then obeyed: a recipe may legitimately name an item nobody has met,
    // so this is a question rather than a rule. Skipping it silently is what
    // lets `Fish Scale` sit forever beside the `Fish Scales` everything else
    // uses.
    if !anyway {
        let used: Vec<String> = std::iter::once(recipe.product.clone())
            .chain(recipe.components.iter().map(|c| c.item.clone()))
            .collect();
        let unmatched = app
            .with(|s| s.unknown_item_names(&used))
            .unwrap_or_default();
        if !unmatched.is_empty() {
            let stated = read_stated(&app, &path);
            return recipe_edit_page(
                &app,
                &viewer,
                &nav,
                &stated,
                (&recipe.product, &recipe.skill),
                Some(&recipe),
                &was,
                ("", &unmatched),
                &recipe_back(&form_back, &recipe.product, &recipe.skill),
            );
        }
    }

    // Written over the entry this replaces, so the fields the form has no box
    // for survive the save. `was` where the form opened on an existing
    // recipe; the new key otherwise, which catches re-stating the same recipe
    // from a blank form.
    let base = app
        .site(|s| {
            let k = if was.is_empty() {
                recipe.key()
            } else {
                was.clone()
            };
            s.live(eqldb_core::site::content::RECIPE, &k)
        })
        .unwrap_or(None)
        .map(|c| c.payload);
    // A blank form that lands on a recipe already stated is another way to
    // make it, not a replacement for it: its containers join the list.
    if was.is_empty() {
        if let Some(b) = &base {
            recipe.keep_containers_of(b);
        }
    }
    // The edit page has a box for every field, so an emptied one is cleared;
    // anything else that posts here can only add to what is on file.
    let payload = if full {
        recipe.entry_edited_over(base.as_ref())
    } else {
        recipe.entry_over(base.as_ref())
    };
    let written = if app.site.is_some() {
        save_stated(
            &app,
            eqldb_core::site::content::RECIPE,
            &recipe.key(),
            &payload,
            &was,
            viewer.account.as_ref().map(|a| a.id.as_str()).unwrap_or(""),
        )
        // Live means live: the row in `site.content` is the source, and the
        // copy in `game` is what every page that shows a recipe reads. An
        // editor who states a recipe and then cannot find it on the
        // tradeskill page has been told it saved and shown that it did not.
        .and_then(|down| {
            app.with(|s| {
                for old in &down {
                    s.demote_recipe(&old.payload)?;
                }
                // Released: the person who states a recipe here is an
                // editor, and an editor is who the marks were waiting for.
                s.promote_recipe(&payload, true).map(|_| ())
            })
        })
        // And the marks where they survive a promote. See `state_quest`:
        // `promote_recipe` sets them on `game.published`, and
        // `--promote-content` replaces every row there from `site.marks`, so
        // a recipe released only in `game` goes back to held-back the next
        // time content is laid down. It has been that way since the recipe
        // builder shipped.
        .and_then(|()| {
            use eqldb_core::store::RecipeMark as M;
            let key = eqldb_core::store::recipe_mark_key(&recipe.product, &recipe.skill);
            let who = viewer.who();
            // The enum's own spelling rather than a literal beside it.
            // `mark_recipe` takes a `RecipeMark` precisely so no caller can
            // invent a fourth kind that nothing gates on; a string here would
            // be that fourth kind, one layer up.
            keep_mark(&app, M::Published.kind(), &key, true, who)?;
            keep_mark(&app, M::Verified.kind(), &key, true, who)?;
            keep_mark(&app, M::Draft.kind(), &key, false, who)
        })
    } else {
        eqldb_core::store::Store::state_recipe(&path, &recipe).map(|_| ())
    };
    match written {
        // Back to the list it came from, at its row. `recipe_back` checks
        // the target rather than trusting it: a redirect taken from a form
        // field is an open redirect if it is believed.
        Ok(()) => {
            Redirect::to(&recipe_back(&form_back, &recipe.product, &recipe.skill)).into_response()
        }
        Err(e) => AppError(e).into_response(),
    }
}

/// Every recipe that has been stated, live version only.
pub(crate) fn read_stated(
    app: &App,
    path: &std::path::Path,
) -> Vec<eqldb_core::store::StatedRecipe> {
    stated_of_kind(app, eqldb_core::site::content::RECIPE, path, "recipes")
}

/// Where the builders read from, and which of the two places that is.
///
/// The database wherever there is one, which is every server with accounts
/// and so every server the builders are reachable on by anybody but the dev
/// switch. The asset otherwise, because the workstation is where the export
/// still reads `assets/recipes.json` from, and a local run that could not see
/// the file would show an empty list beside a full one.
pub(crate) fn stated_store<'a>(app: &App, path: &'a str) -> views::Stated<'a> {
    if app.site.is_some() {
        views::Stated::Database
    } else {
        views::Stated::Asset(path)
    }
}

/// The live entries of one kind, parsed back into the shape the asset had.
///
/// A read failure is an empty list rather than an error, for the reason it
/// always was: the page's job is the form, and it can still take a recipe
/// when the list under it could not be drawn. Writing is what would fail
/// visibly, and that failure is reported when it happens.
pub(crate) fn stated_of_kind<T: serde::de::DeserializeOwned>(
    app: &App,
    kind: &str,
    path: &std::path::Path,
    array: &str,
) -> Vec<T> {
    if app.site.is_some() {
        return app
            .site(|s| s.live_of_kind(kind))
            .unwrap_or_else(|e| {
                eprintln!("[eqldb-web] reading stated {kind}s: {e:#}");
                Vec::new()
            })
            .into_iter()
            .filter_map(|c| serde_json::from_value(c.payload).ok())
            .collect();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    doc.get(array)
        .and_then(|v| v.as_array())
        .map(|v| {
            v.iter()
                .filter_map(|r| serde_json::from_value(r.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Record an editorial mark where a publish cannot delete it.
///
/// `site.marks` is the source and the write into `game.published` that follows
/// this is a **copy** -- the one the reader's gate subqueries look at, because
/// a mark is read in a dozen places across the store and teaching each of them
/// to look somewhere else is a dozen chances to miss one.
///
/// Ordered site-first deliberately. If the copy then fails, the decision is
/// still recorded and the next `--promote-content` lays it down; if it were
/// the other way round, a failure here would leave a mark visible on the site
/// that nothing remembers, and the next publish would silently undo it.
///
/// A server with no accounts has no `site` schema and skips this entirely.
/// That is the workstation, where the database is the whole world and there
/// is no publish to survive.
pub(crate) fn keep_mark(app: &App, kind: &str, key: &str, yes: bool, who: &str) -> Result<()> {
    if app.site.is_none() {
        return Ok(());
    }
    app.site(|s| {
        if yes {
            s.mark(kind, key, who).map(|_| ())
        } else {
            s.unmark(kind, key).map(|_| ())
        }
    })
}

/// The same for an item flag, which carries a note rather than only a key.
pub(crate) fn keep_flag(app: &App, item: &str, note: &str, who: &str) -> Result<()> {
    if app.site.is_none() {
        return Ok(());
    }
    let k = eqldb_core::store::base_key(item);
    app.site(|s| {
        if note.trim().is_empty() {
            s.unflag(&k).map(|_| ())
        } else {
            s.flag(&k, note.trim(), who)
        }
    })
}

/// Write one stated thing, wherever this server keeps them.
///
/// `was` is the key the form opened on, empty where it opened blank. It is
/// what makes a correction a correction: a recipe's identity includes its
/// components, so changing one changes the key, and the old entry has to be
/// named to be taken down.
/// Returns the versions this replaced, which the caller takes back out of the
/// game schema -- a correction is a different `recipe_id`, so promoting it
/// without demoting what it replaced would show the mistake and the fix side
/// by side.
pub(crate) fn save_stated(
    app: &App,
    kind: &str,
    name: &str,
    payload: &serde_json::Value,
    was: &str,
    author: &str,
) -> Result<Vec<eqldb_core::site::content::Content>> {
    app.site(|s| {
        s.state_content(
            kind,
            name,
            payload,
            eqldb_core::site::content::Source::Web,
            author,
            Some(was),
        )
        .map(|(_, down)| down)
    })
}

/// The form, flat because HTML forms are flat.
///
/// Eight numbered component rows rather than a repeated field name: a plain
/// HTML form sends `item=a&item=b` and `serde_urlencoded` keeps only the
/// last, so a five-component recipe would silently become a one-component
/// one. Eight because the longest recipe in the asset has four, and a blank
/// row costs nothing.
#[derive(Deserialize, Default)]
pub(crate) struct RecipeForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) product: String,
    #[serde(default)]
    pub(crate) skill: String,
    #[serde(default)]
    pub(crate) trivial: String,
    /// Set by the "State it anyway" button, which is only rendered once the
    /// name check has already complained. Present only when that button was
    /// the one pressed.
    #[serde(default)]
    pub(crate) anyway: Option<String>,
    /// Which page drew this form, so a save returns to it.
    ///
    /// Matched against a fixed pair rather than believed: a redirect target
    /// taken from a form field and followed is an open redirect.
    #[serde(default)]
    pub(crate) back: String,
    /// The key the form opened on -- see `StatedRecipe::key`. A recipe's
    /// identity includes its components, so correcting one changes the key,
    /// and without the old key travelling with the correction the save would
    /// add a second recipe rather than replace the first.
    #[serde(default)]
    pub(crate) was: String,
    /// Sent by the edit page, which has a box for every field: an emptied
    /// one means cleared. See `StatedRecipe::entry_edited_over`.
    #[serde(default)]
    pub(crate) full: Option<String>,
    #[serde(default)]
    pub(crate) yields: String,
    /// Comma- or line-separated.
    #[serde(default)]
    pub(crate) containers: String,
    #[serde(default)]
    pub(crate) source: String,
    /// One note per line.
    #[serde(default)]
    pub(crate) notes: String,
    #[serde(flatten)]
    pub(crate) rows: std::collections::HashMap<String, String>,
}

impl RecipeForm {
    pub(crate) fn into_recipe(self) -> eqldb_core::store::StatedRecipe {
        use eqldb_core::store::{StatedComponent, StatedRecipe};
        let components = (1..=views::RECIPE_ROWS)
            .filter_map(|n| {
                let item = self.rows.get(&format!("item{n}"))?.trim();
                if item.is_empty() {
                    return None;
                }
                Some(StatedComponent {
                    item: item.to_string(),
                    // A blank quantity is one, which is what a blank
                    // quantity beside a named item means.
                    qty: self
                        .rows
                        .get(&format!("qty{n}"))
                        .and_then(|q| q.trim().parse().ok())
                        .unwrap_or(1),
                })
            })
            .collect();
        StatedRecipe {
            product: self.product.trim().to_string(),
            skill: self.skill.trim().to_string(),
            trivial: self.trivial.trim().parse().ok(),
            components,
            yields: self.yields.trim().parse().ok(),
            containers: self
                .containers
                .split([',', '\n'])
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect(),
            source: self.source.trim().to_string(),
            notes: self
                .notes
                .lines()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .collect(),
        }
    }
}

/// Flag an item as wrong, or clear the flag.
///
/// Gated on `viewer.editor()` -- `EQLDB_SHOW_UNPUBLISHED` -- exactly as quest
/// marking is, and 404 rather than 403 for the same reason: a server that
/// does not offer this does not have the path. One switch, so the button and
/// the endpoint cannot disagree.
///
/// A flag is a note about the data rather than a fact anybody reported, so it
/// is stored where re-ingesting a bundle cannot touch it. Clearing is the
/// same endpoint with an empty note, because a separate one would be a second
/// thing to get right and the form already knows which it means.
pub(crate) async fn item_flag(
    State(app): State<App>,
    viewer: Viewer,
    Path(name): Path<String>,
    axum::extract::Form(form): axum::extract::Form<FlagForm>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let name = views::from_slug("item", &name).unwrap_or(name);
    match app.with(|s| s.item(&name, None)) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (StatusCode::NOT_FOUND, format!("no item called {name:?}")).into_response()
        }
        Err(e) => return AppError(e).into_response(),
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let note = if form.clear.is_some() {
        ""
    } else {
        form.note.trim()
    };
    if let Err(e) = keep_flag(&app, &name, note, viewer.who()) {
        return AppError(e).into_response();
    }
    let done = app.with(|s| -> anyhow::Result<()> {
        if form.clear.is_some() {
            s.unflag_item(&name)
        } else {
            s.flag_item(&name, &form.note, now)
        }
    });
    match done {
        Ok(()) => Redirect::to(&views::item_url(&name)).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[derive(Deserialize)]
pub(crate) struct CsrfOnly {
    #[serde(default)]
    pub(crate) csrf: String,
}

#[derive(Deserialize)]
pub(crate) struct FlagForm {
    /// The token `Csrf::field` put in the form. Checked against the session
    /// the cookie names -- see `Viewer::csrf_ok`.
    #[serde(default)]
    pub(crate) csrf: String,
    #[serde(default)]
    pub(crate) note: String,
    /// Present when the Clear button was the one pressed. A submit button's
    /// name is only sent when it is the button used, which is how one form
    /// carries both actions without a second endpoint.
    #[serde(default)]
    pub(crate) clear: Option<String>,
}

pub(crate) async fn quest_mark(
    State(app): State<App>,
    viewer: Viewer,
    Path((name, action)): Path<(String, String)>,
    // The only thing this form carries. The verb is in the path -- see the
    // doc above -- so before there was a token there was nothing to send,
    // and the buttons submitted an empty body. They send one field now.
    axum::extract::Form(form): axum::extract::Form<CsrfOnly>,
) -> Response {
    if !viewer.editor() {
        return (StatusCode::NOT_FOUND, "no such path").into_response();
    }
    if !viewer.csrf_ok(Some(&form.csrf)) {
        return stale();
    }
    let name = views::from_slug("quest", &name).unwrap_or(name);

    // The two ways this can be asked wrongly are told apart, because a 500
    // says the server broke and neither of these is that. A typed URL with a
    // verb nobody implements is the client's mistake; a quest that does not
    // exist is a path this site does not have.
    let known = matches!(
        action.as_str(),
        "publish" | "unpublish" | "verify" | "unverify" | "draft" | "undraft"
    );
    if !known {
        return (
            StatusCode::BAD_REQUEST,
            format!("{action:?} is not something a quest can be marked"),
        )
            .into_response();
    }
    match app.with(|s| s.resolve_quest(&name)) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (StatusCode::NOT_FOUND, format!("no quest called {name:?}")).into_response()
        }
        Err(e) => return AppError(e).into_response(),
    }

    // The kind and the polarity the verb means, spelled once. `published`
    // has always taken these three kinds for a quest; the site row uses the
    // same pair, so the copy laid back after a publish is the same row.
    let (kind, yes) = match action.as_str() {
        "publish" => ("quest", true),
        "unpublish" => ("quest", false),
        "verify" => ("quest-verified", true),
        "unverify" => ("quest-verified", false),
        "draft" => ("quest-draft", true),
        "undraft" => ("quest-draft", false),
        _ => unreachable!("checked above"),
    };
    let key = eqldb_core::store::key(&name);
    if let Err(e) = keep_mark(&app, kind, &key, yes, viewer.who()) {
        return AppError(e).into_response();
    }
    let done = app.with(|s| -> anyhow::Result<bool> {
        match action.as_str() {
            "publish" => s.publish_quest(&name, true),
            "unpublish" => s.publish_quest(&name, false),
            "verify" => s.verify_quest(&name, true),
            "unverify" => s.verify_quest(&name, false),
            "draft" => s.draft_quest(&name, true),
            "undraft" => s.draft_quest(&name, false),
            _ => unreachable!("checked above"),
        }
    });
    match done {
        Ok(_) => {}
        Err(e) => return AppError(e).into_response(),
    }
    // Back to the page it was pressed on, as a redirect rather than a rendered
    // page: a reload should not repeat the write.
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, views::quest_url(&name))],
    )
        .into_response()
}
