//! Step-by-step quest guides: the class epics and the Cabilis class quests.
//!
//! A guide is a walkthrough somebody researched, not something the client
//! announced or a log saw, so it does not travel in a bundle and does not sit
//! in `game.quests`. It is a file in `assets/guides/`, compiled in like the
//! page scripts are, and a deploy is what publishes a change to one.
//!
//! The quest page falls back to a guide when no quest row has the name, so
//! `/quest/<reward>` is the address either way.

use serde::Deserialize;
use std::sync::OnceLock;

/// Every guide file. `every_guide_file_is_listed` holds this to the directory.
pub(crate) const FILES: &[(&str, &str)] = &[
    (
        "all-epics.json",
        include_str!("../../../assets/guides/all-epics.json"),
    ),
    (
        "epic-bard.json",
        include_str!("../../../assets/guides/epic-bard.json"),
    ),
    (
        "epic-beastlord.json",
        include_str!("../../../assets/guides/epic-beastlord.json"),
    ),
    (
        "epic-berserker.json",
        include_str!("../../../assets/guides/epic-berserker.json"),
    ),
    (
        "epic-cleric.json",
        include_str!("../../../assets/guides/epic-cleric.json"),
    ),
    (
        "epic-druid.json",
        include_str!("../../../assets/guides/epic-druid.json"),
    ),
    (
        "epic-enchanter.json",
        include_str!("../../../assets/guides/epic-enchanter.json"),
    ),
    (
        "epic-magician.json",
        include_str!("../../../assets/guides/epic-magician.json"),
    ),
    (
        "epic-monk.json",
        include_str!("../../../assets/guides/epic-monk.json"),
    ),
    (
        "epic-necromancer.json",
        include_str!("../../../assets/guides/epic-necromancer.json"),
    ),
    (
        "epic-paladin.json",
        include_str!("../../../assets/guides/epic-paladin.json"),
    ),
    (
        "epic-ranger.json",
        include_str!("../../../assets/guides/epic-ranger.json"),
    ),
    (
        "epic-rogue.json",
        include_str!("../../../assets/guides/epic-rogue.json"),
    ),
    (
        "epic-shadow-knight.json",
        include_str!("../../../assets/guides/epic-shadow-knight.json"),
    ),
    (
        "epic-shaman.json",
        include_str!("../../../assets/guides/epic-shaman.json"),
    ),
    (
        "epic-warrior.json",
        include_str!("../../../assets/guides/epic-warrior.json"),
    ),
    (
        "epic-wizard.json",
        include_str!("../../../assets/guides/epic-wizard.json"),
    ),
    (
        "cabilis-beastlord.json",
        include_str!("../../../assets/guides/cabilis-beastlord.json"),
    ),
    (
        "cabilis-monk.json",
        include_str!("../../../assets/guides/cabilis-monk.json"),
    ),
    (
        "cabilis-necromancer.json",
        include_str!("../../../assets/guides/cabilis-necromancer.json"),
    ),
    (
        "cabilis-shadow-knight.json",
        include_str!("../../../assets/guides/cabilis-shadow-knight.json"),
    ),
    (
        "cabilis-shaman.json",
        include_str!("../../../assets/guides/cabilis-shaman.json"),
    ),
    (
        "cabilis-warrior.json",
        include_str!("../../../assets/guides/cabilis-warrior.json"),
    ),
];

#[derive(Debug, Deserialize)]
pub struct Guide {
    pub name: String,
    #[serde(default)]
    pub series: String,
    #[serde(default)]
    pub classes: Vec<String>,
    #[serde(default)]
    pub reward: Vec<String>,
    #[serde(default)]
    pub giver: String,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub story: String,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub sources: Vec<Source>,
    /// What the research could not confirm. Shown to editors only: it is a
    /// list of things to go and check, not something a reader acts on.
    #[serde(default)]
    pub unverified: Vec<String>,
    /// Released to readers. Until then only an editor sees the guide, the
    /// same gate a drafted quest sits behind.
    #[serde(default)]
    pub published: bool,
    /// The file it came from, without `.json`: the key the page's progress
    /// is saved under in the browser.
    #[serde(skip)]
    pub slug: String,
}

#[derive(Debug, Deserialize)]
pub struct Part {
    pub title: String,
    #[serde(default)]
    pub story: String,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Deserialize)]
pub struct Step {
    #[serde(default)]
    pub kind: String,
    #[serde(rename = "do")]
    pub action: String,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub npc: String,
    #[serde(default)]
    pub say: Vec<String>,
    #[serde(default)]
    pub give: Vec<String>,
    #[serde(default)]
    pub get: Vec<String>,
    #[serde(default)]
    pub kill: Vec<String>,
    #[serde(default)]
    pub note: String,
    /// In a combined guide, the guide and step this one is copied from.
    #[serde(default)]
    pub from: Option<StepFrom>,
}

#[derive(Debug, Deserialize)]
pub struct StepFrom {
    pub guide: String,
    pub step: String,
}

#[derive(Debug, Deserialize)]
pub struct Source {
    pub title: String,
    #[serde(default)]
    pub url: String,
}

impl Guide {
    pub fn steps(&self) -> usize {
        self.parts.iter().map(|p| p.steps.len()).sum()
    }

    /// The combined route first, then the epics, then Cabilis, each by
    /// class: the order the list shows.
    fn order(&self) -> (u8, &str) {
        let rank = if self.slug == "all-epics" {
            0
        } else if self.series.ends_with("Epic") {
            1
        } else {
            2
        };
        (rank, &self.series)
    }
}

fn parse() -> Vec<Guide> {
    let mut out: Vec<Guide> = FILES
        .iter()
        .map(|(file, text)| {
            let mut g: Guide =
                serde_json::from_str(text).unwrap_or_else(|e| panic!("assets/guides/{file}: {e}"));
            g.slug = file.trim_end_matches(".json").to_string();
            for c in &mut g.classes {
                *c = class_name(c).to_string();
            }
            g
        })
        .collect();
    out.sort_by(|a, b| a.order().cmp(&b.order()));
    out
}

/// The class as the quest list's picker names it. The guides are written
/// with the client's three-letter codes and the logged quests with the
/// whole word, and a filter comparing the two would match nothing.
fn class_name(abbr: &str) -> &str {
    match abbr {
        "WAR" => "Warrior",
        "CLR" => "Cleric",
        "PAL" => "Paladin",
        "RNG" => "Ranger",
        "SHD" => "Shadow Knight",
        "DRU" => "Druid",
        "MNK" => "Monk",
        "BRD" => "Bard",
        "ROG" => "Rogue",
        "SHM" => "Shaman",
        "NEC" => "Necromancer",
        "WIZ" => "Wizard",
        "MAG" => "Magician",
        "ENC" => "Enchanter",
        "BST" => "Beastlord",
        "BER" => "Berserker",
        other => other,
    }
}

/// A guide's file as committed, by slug; empty for none.
pub fn text(slug: &str) -> &'static str {
    FILES
        .iter()
        .find(|(f, _)| f.trim_end_matches(".json") == slug)
        .map(|(_, t)| *t)
        .unwrap_or("")
}

pub fn all() -> &'static [Guide] {
    static GUIDES: OnceLock<Vec<Guide>> = OnceLock::new();
    GUIDES.get_or_init(parse)
}

/// The guides a viewer may see: every one for an editor, the released ones
/// for everybody else.
pub fn visible(editor: bool) -> impl Iterator<Item = &'static Guide> {
    all().iter().filter(move |g| shown(g, editor))
}

fn shown(g: &Guide, editor: bool) -> bool {
    editor || g.published
}

/// Every guide's way from Cabilis, generated with all-epics.json by
/// tools/build-all-epics.py on its graph of zone exits and ports.
#[derive(Debug, Deserialize)]
pub struct Travel {
    pub start: String,
    pub guides: std::collections::BTreeMap<String, Route>,
}

#[derive(Debug, Deserialize)]
pub struct Route {
    /// Zone lines crossed and ports cast, start to finish.
    pub moves: u32,
    pub legs: Vec<Leg>,
}

/// One stop: the zone, the way there from the stop before (first element
/// is where it starts; "port to X" for a port), and the steps done there.
#[derive(Debug, Deserialize)]
pub struct Leg {
    pub zone: String,
    pub path: Vec<String>,
    pub moves: u32,
    pub steps: Vec<String>,
}

pub fn travel() -> &'static Travel {
    static TRAVEL: OnceLock<Travel> = OnceLock::new();
    TRAVEL.get_or_init(|| {
        serde_json::from_str(include_str!("../../../assets/guides/travel.json"))
            .expect("assets/guides/travel.json parses")
    })
}

/// A guide's route from Cabilis, if the build has one for it.
pub fn route(slug: &str) -> Option<&'static Route> {
    travel().guides.get(slug)
}

/// The guide a quest page address names, by its name or its file.
pub fn find(name: &str, editor: bool) -> Option<&'static Guide> {
    let want = eqldb_core::slug(name);
    visible(editor).find(|g| eqldb_core::slug(&g.name) == want || g.slug == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guide_parses() {
        assert_eq!(all().len(), FILES.len());
        for g in all() {
            assert!(!g.name.is_empty(), "{}: no name", g.slug);
            assert!(g.steps() > 0, "{}: no steps", g.slug);
            for p in &g.parts {
                for s in &p.steps {
                    assert!(
                        !s.action.trim().is_empty(),
                        "{}: a step with nothing to do",
                        g.slug
                    );
                }
            }
        }
    }

    #[test]
    fn every_guide_file_is_listed() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/guides");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|f| f.ends_with(".json") && f != "travel.json")
            .collect();
        on_disk.sort();
        let mut listed: Vec<String> = FILES.iter().map(|(f, _)| f.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }

    #[test]
    fn no_two_guides_share_an_address() {
        let mut seen = std::collections::BTreeSet::new();
        for g in all() {
            assert!(
                seen.insert(eqldb_core::slug(&g.name)),
                "two guides called {}",
                g.name
            );
        }
    }

    #[test]
    fn a_draft_guide_is_an_editors_alone() {
        // Made up, because every guide on file is released: a test that
        // looked for a draft among them would pass by finding none.
        let draft: Guide = serde_json::from_str(r#"{"name": "Test Epic", "parts": []}"#).unwrap();
        assert!(
            !draft.published,
            "a guide is a draft unless it says otherwise"
        );
        assert!(shown(&draft, true));
        assert!(!shown(&draft, false));
        for g in all().iter().filter(|g| g.published) {
            assert!(
                find(&g.name, false).is_some(),
                "{} is released and not found",
                g.name
            );
        }
    }
}

#[cfg(test)]
mod slug_tests {
    /// Every guide is in the slug index, so `quest_url` gives it a slug
    /// rather than `/quest/Fiery%20Defender`, and the slug leads back to it.
    #[test]
    fn a_guide_is_addressed_by_its_slug() {
        let index = crate::views::slug_index(Vec::new());
        for g in super::all() {
            let slug = eqldb_core::slug(&g.name);
            assert!(!slug.contains('%') && !slug.contains(' '), "{slug}");
            assert_eq!(index.get(&("quest", slug)), Some(&g.name));
            assert!(super::find(&eqldb_core::slug(&g.name), true).is_some());
        }
    }
}

#[cfg(test)]
mod all_epics_tests {
    use super::*;

    /// The combined route is every epic step exactly once, in each epic's
    /// own order, and says the same thing the epic does. Generated by
    /// tools/build-all-epics.py; this is what catches an epic edited and
    /// the route not rebuilt.
    #[test]
    fn the_combined_route_is_every_epic_step_once_in_order() {
        let all = all()
            .iter()
            .find(|g| g.slug == "all-epics")
            .expect("all-epics");
        let mut last: std::collections::HashMap<&str, (usize, usize)> = Default::default();
        let mut seen = 0;
        for p in &all.parts {
            for s in &p.steps {
                let f = s
                    .from
                    .as_ref()
                    .expect("a combined step says where it is from");
                let epic = super::all()
                    .iter()
                    .find(|g| g.slug == f.guide)
                    .expect(&f.guide);
                let (pi, si) = f.step.split_once('.').unwrap();
                let (pi, si): (usize, usize) = (pi.parse().unwrap(), si.parse().unwrap());
                let orig = &epic.parts[pi - 1].steps[si - 1];
                assert_eq!(
                    orig.action, s.action,
                    "{} {} differs from its epic",
                    f.guide, f.step
                );
                let prev = last.insert(&f.guide, (pi, si));
                assert!(
                    prev.is_none_or(|p| p < (pi, si)),
                    "{} {} out of order",
                    f.guide,
                    f.step
                );
                seen += 1;
            }
        }
        let epics: usize = super::all()
            .iter()
            .filter(|g| g.slug.starts_with("epic-"))
            .map(|g| g.steps())
            .sum();
        assert_eq!(seen, epics, "the route is not every epic step once");
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    /// Every guide has a route, it starts in Cabilis, and its stops hold
    /// every step once in the guide's order: the graph on the page is the
    /// guide, not a stale copy of it.
    #[test]
    fn every_guide_has_its_route_from_cabilis() {
        assert_eq!(travel().start, "Cabilis");
        for g in all() {
            let r = route(&g.slug).unwrap_or_else(|| panic!("{}: no route", g.slug));
            assert_eq!(r.legs[0].path[0], "Cabilis", "{}", g.slug);
            let mut ids = Vec::new();
            for (i, p) in g.parts.iter().enumerate() {
                for j in 0..p.steps.len() {
                    ids.push(format!("{}.{}", i + 1, j + 1));
                }
            }
            let legs: Vec<String> = r.legs.iter().flat_map(|l| l.steps.clone()).collect();
            assert_eq!(legs, ids, "{}: route and steps disagree", g.slug);
            assert_eq!(
                r.moves,
                r.legs.iter().map(|l| l.moves).sum::<u32>(),
                "{}",
                g.slug
            );
        }
        assert_eq!(travel().guides.len(), all().len());
    }
}
