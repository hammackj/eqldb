//! Every page the site serves.
//!
//! The pages are written to be readable about their own limits. A drop count
//! is shown beside the kills it was drawn from and labelled as a floor; a
//! creature's health median disappears when it cannot honestly be computed;
//! a recipe whose inputs were never recorded says so rather than rendering as
//! a recipe that takes nothing. Wherever a number would look more complete
//! than it is, the page spends a line saying what is missing instead.

use eqldb_core::aa::Agreement;
use eqldb_core::bundle::SITE_GAME;
use eqldb_core::fmt;
use eqldb_core::items;
use eqldb_core::quests;
use eqldb_core::spells;
use eqldb_core::store::GRANT_CEILING;
use eqldb_core::store::{
    expansion_label, AaPage, AaSummary, AbilityView, AchievementView, CatalogueEntry, Census,
    CharacterRow, ContributorRecord, CreaturePage, FactionProfile, FactionRow, FactionStart,
    FactionSummary, GearRow, GrantedAt, Hit, ItemPage, Present, QuestView, RecipeView, Sections,
    SkillPage, SkillRow, Snapshot, SpellPage, SpellRow, SpellSort, TurnInRow, ZonePage,
    ZoneSummary,
};
use eqldb_core::store::{key, quoted, quoted_row};
use maud::{html, Markup, PreEscaped, DOCTYPE};

// Singular, because `eqldb_core::items` and `eqldb_core::spells` are
// already in scope here and a module may not share a name with an import.
mod aa;
mod account;
mod achievement;
mod admin;
mod best_in_slot;
mod book;
mod bundles;
mod card;
mod character;
mod class_armor;
mod client_text;
mod creature;
mod expansion;
mod faction;
mod focus;
mod format;
mod guide;
mod home;
mod item;
mod item_list;
mod layout;
mod leaderboard;
mod links;
mod npc;
mod patches;
mod quest;
mod raids;
mod recipe_builder;
pub mod review;
mod scripts;
mod skill;
mod spell;
mod tokens;
mod tradeskill;
mod urls;
mod zone;

// Re-exported, so `views::item` and the rest still resolve from main.rs.
// The split is about where a page is written, not about which module the
// router reaches for it through. EQLDB-204 split the shared helpers the same
// way; `format` and `client_text` hold only crate-private helpers.
pub use aa::*;
pub use account::*;
pub use achievement::*;
pub use admin::*;
pub use best_in_slot::*;
pub use book::*;
pub use bundles::*;
pub use card::*;
pub use character::*;
pub use class_armor::*;
pub(crate) use client_text::*;
pub use creature::*;
pub use expansion::*;
pub use faction::*;
pub use focus::*;
pub(crate) use format::*;
pub use guide::*;
pub use home::*;
pub use item::*;
pub use item_list::*;
pub use layout::*;
pub use leaderboard::*;
pub use links::*;
pub use npc::*;
pub use patches::*;
pub use quest::*;
pub use raids::*;
pub use recipe_builder::*;
pub use review::*;
pub use scripts::*;
pub use skill::*;
pub use spell::*;
pub use tokens::*;
pub use tradeskill::*;
pub use urls::*;
pub use zone::*;

// ------------------------------------------------------------------- helpers

/// How big a marker should be, in the map's own units.
///
/// The SVG's viewBox is in EQ map coordinates, so a fixed radius would be a
/// speck in Nektulos Forest and cover a room in Befallen. Scaling to the
/// figure keeps a marker the same size *on screen* whatever the zone
/// measures, which is the thing that actually has to stay readable.
fn marker_radius(view_box: &str) -> f64 {
    let span = view_box
        .split_whitespace()
        .skip(2)
        .filter_map(|n| n.parse::<f64>().ok())
        .fold(0.0_f64, f64::max);
    // 1/110th of the long edge lands around 6px on an 800px figure. Floored
    // so a tiny indoor zone still gets something clickable.
    (span / 110.0).max(4.0)
}

fn view_box_of(svg: &str) -> Option<&str> {
    let rest = svg.split_once("viewBox=\"")?.1;
    rest.split_once('"').map(|(v, _)| v)
}

/// The zone list split by landmass, in the order somebody reads a map.
///
/// The grouping is the game's: a `<Continent> Explorer` achievement requires
/// the Traveler of every zone on it, so no geography is typed in here. Kunark
/// and Velious have no Explorer at all and fall to "Other" rather than being
/// assigned a landmass nothing states.
///
/// Ordered deliberately rather than by size: Antonica, Odus and Faydwer are
/// the three a reader is placing a zone against, the Planes are their own
/// thing, and the rooms — guild halls, housing, wedding chapels — sit at the
/// bottom because nobody is looking for them.
fn by_continent(zones: &[ZoneSummary]) -> Vec<(&'static str, Vec<&ZoneSummary>)> {
    // Kunark after the three classic continents: Rulers of Kunark files its
    // zones under it once the game's achievements name them.
    const ORDER: [&str; 9] = [
        "Antonica",
        "Odus",
        "Faydwer",
        "Kunark",
        "The Planes",
        "Other",
        "Special events",
        "Guild halls",
        "Housing",
    ];
    let mut out: Vec<(&'static str, Vec<&ZoneSummary>)> = Vec::new();
    for name in ORDER {
        let rows: Vec<&ZoneSummary> = zones.iter().filter(|z| z.continent == name).collect();
        if !rows.is_empty() {
            out.push((name, rows));
        }
    }
    // A zone somebody has walked into that the roster does not name has no
    // continent at all. Shown rather than dropped — it is on the site, so it
    // belongs in the list that enumerates the site.
    let rest: Vec<&ZoneSummary> = zones
        .iter()
        .filter(|z| !ORDER.contains(&z.continent.as_str()))
        .collect();
    if !rest.is_empty() {
        out.push(("Not on the roster", rest));
    }
    out
}

/// "2 / 4 / 6 / 9", with unestablished ranks shown as a question mark rather
/// than a zero or a blank.
fn cost_line(costs: &[Option<u32>]) -> Markup {
    html! {
        @if costs.is_empty() {
            span.unknown { "—" }
        } @else {
            @for (i, c) in costs.iter().enumerate() {
                @if i > 0 { span.unknown { " / " } }
                @match c {
                    Some(n) => span { (n) },
                    None => span.unknown { "?" },
                }
            }
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    match cut.rfind(' ') {
        Some(i) => format!("{}…", &cut[..i]),
        None => format!("{cut}…"),
    }
}

/// Previous, page N of M, next. Nothing at all for a single page.
fn pager(link: &dyn Fn(usize) -> String, page: usize, last: usize) -> Markup {
    html! {
        @if last > 0 {
            p.sub style="display:flex;gap:14px;align-items:baseline" {
                @if page > 0 {
                    a href=(link(page - 1)) { "← previous" }
                } @else {
                    span.unknown { "← previous" }
                }
                span { "page " (page + 1) " of " (last + 1) }
                @if page < last {
                    a href=(link(page + 1)) { "next →" }
                } @else {
                    span.unknown { "next →" }
                }
            }
        }
    }
}

/// The category tree: each root once, with its own categories under it.
///
/// Keyed on the whole path rather than the leaf. Thirty-three expansions
/// have a category called Exploration and they are thirty-three categories,
/// not one; grouping on the name showed 245 of them as 34.
#[allow(clippy::type_complexity)]
fn by_root(rows: &[AchievementView]) -> Vec<(String, Vec<(String, String, usize)>)> {
    // Insertion order, not sorted order. The store hands these over sorted
    // by the expansion's release, and a BTreeMap here quietly put them back
    // into alphabetical order — Call of the Forsaken first, EverQuest eighth.
    let mut counts: Vec<((String, String), usize)> = Vec::new();
    let mut at: std::collections::HashMap<(String, String), usize> = Default::default();
    for a in rows {
        let root = a.path.first().cloned().unwrap_or_default();
        // An achievement the client files under nothing at all. It has no
        // category to link to, so it stands as itself rather than joining a
        // nameless heap that pointed at the unfiltered list.
        let leaf = if a.path.is_empty() && a.category.is_empty() {
            a.name.clone()
        } else {
            a.path.last().cloned().unwrap_or_else(|| a.category.clone())
        };
        let k = (root, leaf);
        match at.get(&k) {
            Some(i) => counts[*i].1 += 1,
            None => {
                at.insert(k.clone(), counts.len());
                counts.push((k, 1));
            }
        }
    }
    let mut out: Vec<(String, Vec<(String, String, usize)>)> = Vec::new();
    for ((root, leaf), n) in counts {
        // An empty root means the achievement had no path at all, whatever
        // the leaf now says — the leaf is its name in that case, not a
        // category, so there is nothing to filter on.
        let path = if root.is_empty() {
            String::new()
        } else if root == leaf {
            root.clone()
        } else {
            format!("{root}/{leaf}")
        };
        match out.last_mut() {
            Some((r, branches)) if *r == root => branches.push((path, leaf, n)),
            _ => out.push((root.clone(), vec![(path, leaf, n)])),
        }
    }
    out
}

/// Points under one path. Walked rather than carried, since the tree is
/// built from counts and a second map for this would be a second thing to
/// keep in step.
fn points_of(rows: &[AchievementView], path: &str) -> i64 {
    rows.iter()
        .filter(|a| a.path.join("/") == path)
        .map(|a| a.points)
        .sum()
}

/// Achievements in category order, each category once.
///
/// The store already sorts by category, so this only has to find the runs.
fn by_category(rows: &[AchievementView]) -> Vec<(&str, Vec<&AchievementView>)> {
    let mut out: Vec<(&str, Vec<&AchievementView>)> = Vec::new();
    for a in rows {
        match out.last_mut() {
            Some((c, members)) if *c == a.category => members.push(a),
            _ => out.push((&a.category, vec![a])),
        }
    }
    out
}

/// What handing things over is worth.
///
/// `by` says which column is the one the reader already knows, so it can be
/// left out: on a quest or NPC page they know who they are handing to and
/// want the items compared, on an item page they know the item and want to
/// see who wants it, on a faction page they know neither.
///
/// What one hand-in is worth, and nothing about who did it.
///
/// The `Seen` and `Offered` columns are gone. They counted a contributor's
/// hand-ins, not the game's rules: 500 bandages went over in one sitting and
/// the table reported 500, which describes an afternoon of faction grinding
/// and says nothing a reader can use. They were misleading twice over,
/// because the client collapses repeated acknowledgements — four hundred
/// Metal Bits produced sixty — so the two numbers did not even agree with
/// each other, and dividing one by the other measured message throttling.
///
/// The quest page had already dropped them for that reason and every other
/// page kept them; there was no version of the question where the answer
/// differed, so the flag that chose between the two went with the columns.
///
/// The amount is what is left, and it is the durable fact. Where it varies,
/// the value seen most often is shown: the stragglers are the last partial
/// step into a faction ceiling — one +4 against 398 +5s — and printing them
/// beside the ordinary value reads as though the game varies. The full
/// breakdown stays in the title attribute, so nothing is lost.
fn turnin_block(rows: &[TurnInRow], by: TurnInBy) -> Markup {
    turnin_table(rows, by)
}

fn turnin_table(rows: &[TurnInRow], by: TurnInBy) -> Markup {
    html! {
        h2 { "Turn-ins" }
        .wrap {
            table {
                thead { tr {
                    @if by != TurnInBy::Item { th { "Hand in" } }
                    @if by != TurnInBy::Npc { th { "To" } }
                    @if by != TurnInBy::Faction { th { "Faction" } }
                    th.num { "Each" }
                } }
                tbody {
                    @for r in rows {
                        tr {
                            @if by != TurnInBy::Item {
                                td {
                                    @if r.known { (item_link_known(&r.item)) }
                                    @else { (r.item) }
                                }
                            }
                            @if by != TurnInBy::Npc {
                                td { (npc_link(&r.npc)) }
                            }
                            @if by != TurnInBy::Faction {
                                td { (faction_link(&r.faction)) }
                            }
                            td.num {
                                // The value seen most often, where it varies.
                                // The stragglers are real and they are the
                                // last partial step into a faction ceiling;
                                // printing them beside the ordinary value
                                // reads as though the game varies. They stay
                                // in the title so nothing is lost.
                                @if r.varies() {
                                    @let best = r.adjustments.iter()
                                        .max_by_key(|a| a.times);
                                    @if let Some(a) = best {
                                        span title=(r.adjustments.iter()
                                                .map(|x| format!("{:+} ×{}", x.amount, x.times))
                                                .collect::<Vec<_>>().join(", "))
                                             style=(if a.amount < 0 { "color:var(--red)" }
                                                    else { "color:var(--green)" }) {
                                            @if a.amount > 0 { "+" } (a.amount)
                                        }
                                    }
                                } @else {
                                    @for (i, a) in r.adjustments.iter().enumerate() {
                                        @if i > 0 { span.unknown { " / " } }
                                        span style=(if a.amount < 0 { "color:var(--red)" }
                                                    else { "color:var(--green)" }) {
                                            @if a.amount > 0 { "+" } (a.amount)
                                        }
                                        @if r.varies() { span.unknown { " ×" (a.times) } }
                                    }
                                }
                            }

                        }
                    }
                }
            }
        }
    }
}

/// Which column a turn-in table can leave out, because the page is already it.
#[derive(PartialEq, Eq, Clone, Copy)]
enum TurnInBy {
    Npc,
    Item,
    Faction,
}

/// What a locked section says.
pub fn not_released() -> Markup {
    html! {
        h1 { "Not open yet" }
        p { "This part of the site is built but not released. It is held back \
             because the data behind it is still being collected and checked, \
             not because it is broken." }
        p { "What is open is in the menu above." }
        p { a href="/" { "← back to the front" } }
    }
}

pub fn not_found(what: &str) -> Markup {
    html! {
        h1 { "Not on file" }
        p.sub { (what) }
        p {
            "Nothing here is invented, so a name only has a page once a parsed log has \
             mentioned it. It may simply not have been seen yet."
        }
        p { a href="/" { "← back to the front" } }
    }
}

#[cfg(test)]
mod spawn_view_tests {
    use super::*;
    use eqldb_core::bundle::{Lockout, SpawnKind};
    use eqldb_core::store::SpawnView;

    fn text(v: &SpawnView) -> String {
        let html = spawn_note(v).into_string();
        let mut out = String::new();
        let mut skip = false;
        for c in html.chars() {
            match c {
                '<' => skip = true,
                '>' => skip = false,
                c if !skip => out.push(c),
                _ => {}
            }
        }
        out
    }

    fn view(kind: SpawnKind) -> SpawnView {
        SpawnView {
            kind,
            seconds: None,
            seconds_is_default: false,
            lockout: None,
            evidence: String::new(),
            note: String::new(),
        }
    }

    /// The case with no real row behind it yet, and the one that will be
    /// commonest: an ordinary creature taking the game's timer. It has to say
    /// the six minutes is the game's figure, because a reader not told that
    /// will quote it as a measurement of this creature.
    #[test]
    fn a_default_timer_admits_it_is_the_games_and_not_this_creatures() {
        let got = text(&SpawnView {
            seconds: Some(360),
            seconds_is_default: true,
            ..view(SpawnKind::Timed)
        });
        assert!(got.contains("6 minutes"), "{got}");
        assert!(got.contains("ordinary Legends respawn"), "{got}");
        assert!(got.contains("Nobody has timed this one"), "{got}");
    }

    /// And the opposite: a number somebody established says so, so that Djarn
    /// reads as a rebuttal of the wiki's 22 minutes rather than as a default.
    #[test]
    fn a_measured_timer_says_it_was_established() {
        let got = text(&SpawnView {
            seconds: Some(360),
            seconds_is_default: false,
            ..view(SpawnKind::Timed)
        });
        assert!(got.contains("6 minutes"), "{got}");
        assert!(got.contains("Established for this creature"), "{got}");
        assert!(!got.contains("ordinary Legends respawn"), "{got}");
    }

    /// The whole reason for a kind rather than a duration: an instanced
    /// target must never print a number of seconds, however one got into the
    /// row.
    #[test]
    fn an_instanced_target_never_prints_a_duration() {
        let got = text(&SpawnView {
            seconds: Some(1200),
            lockout: Some(Lockout {
                resets_weekday: 2,
                daily_kills: 1,
            }),
            ..view(SpawnKind::Instanced)
        });
        assert!(got.contains("Not on a respawn timer at all"), "{got}");
        assert!(got.contains("Tuesday"), "{got}");
        assert!(got.contains("1 daily kill"), "{got}");
        assert!(
            !got.contains("minute"),
            "a lockout is not a duration: {got}"
        );
        assert!(!got.contains("1200"), "{got}");
    }

    /// Three different absences that must not read alike.
    #[test]
    fn the_three_non_durations_say_different_things() {
        let inst = text(&SpawnView {
            lockout: Some(Lockout {
                resets_weekday: 2,
                daily_kills: 0,
            }),
            ..view(SpawnKind::Instanced)
        });
        let stat = text(&view(SpawnKind::Static));
        let unk = text(&view(SpawnKind::Unknown));
        assert!(stat.contains("Does not respawn"), "{stat}");
        assert!(unk.contains("Not established"), "{unk}");
        for (a, b) in [(&inst, &stat), (&inst, &unk), (&stat, &unk)] {
            assert_ne!(a, b, "two kinds of absence read identically");
        }
        // A lockout with no daily allowance must not claim one.
        assert!(!inst.contains("daily kill"), "{inst}");
    }

    #[test]
    fn a_duration_reads_the_way_somebody_would_say_it() {
        assert_eq!(duration(360), "6 minutes");
        assert_eq!(duration(60), "1 minute");
        assert_eq!(duration(45), "45 seconds");
        assert_eq!(duration(390), "6 min 30 sec");
    }

    #[test]
    fn tuesday_is_the_second_day() {
        assert_eq!(weekday(0), "Sunday");
        assert_eq!(weekday(2), "Tuesday");
        assert_eq!(weekday(6), "Saturday");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two class lists are parallel and stay that way.
    ///
    /// A profile reads `WAR/DRU/BRD` from the parser and links each class to
    /// its spell list, which only works while the codes and the names sit at
    /// the same index. Both are in the game's own class order; re-sorting
    /// either for looks would silently send Warriors to the Cleric page.
    #[test]
    fn every_class_code_names_its_class() {
        assert_eq!(CLASS_CODES.len(), CLASSES.len());
        assert_eq!(class_named("WAR"), Some("Warrior"));
        assert_eq!(class_named("shd"), Some("Shadowknight"));
        assert_eq!(class_named("BER"), Some("Berserker"));
        // A code this game does not have is shown as written, not dropped.
        assert_eq!(class_named("XXX"), None);
    }

    fn row(slot: &str, aug: i64, item: &str) -> GearRow {
        GearRow {
            slot: slot.into(),
            slot_key: key(slot.split("-Slot").next().unwrap()),
            worn: true,
            aug,
            item: item.into(),
            count: 1,
            ..Default::default()
        }
    }

    /// A character wears two earrings and the client writes `Ear` for both,
    /// then `Ear-Slot1` for an augment in one of them. Nothing in the row
    /// says which earring — only the order does, and the order is the file's
    /// own: an item, then its sockets.
    #[test]
    fn an_augment_belongs_to_the_item_it_follows() {
        let gear = [
            row("Ear", 0, "Diamondine Earring"),
            row("Ear-Slot1", 1, "Earthshaker Exaltation"),
            row("Ear", 0, "Golden Hoop"),
            row("Ear-Slot1", 1, "Fangol Exaltation"),
            row("Chest", 0, "Breastplate"),
        ];
        let pieces = pieces(&gear);
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0].item.item, "Diamondine Earring");
        assert_eq!(pieces[0].augs[0].item, "Earthshaker Exaltation");
        assert_eq!(pieces[1].item.item, "Golden Hoop");
        assert_eq!(pieces[1].augs[0].item, "Fangol Exaltation");
        assert!(pieces[2].augs.is_empty());
    }

    /// Two earrings fill the two `Ear` cells rather than one twice.
    #[test]
    fn the_grid_gives_each_pair_slot_its_own_item() {
        let gear = [
            row("Ear", 0, "Diamondine Earring"),
            row("Ear", 0, "Golden Hoop"),
        ];
        let html = doll(&gear).into_string();
        assert!(html.contains("Diamondine Earring"), "{html}");
        assert!(html.contains("Golden Hoop"), "{html}");
    }

    /// Worn in a slot the grid does not name -- a slot this game has and the
    /// client's numbering did not -- still appears.
    #[test]
    fn an_unknown_worn_slot_is_shown_not_dropped() {
        let gear = [row("Power Source", 0, "Mote of Potential")];
        assert!(doll(&gear).into_string().contains("Mote of Potential"));
    }

    /// The client's line break is a line break, not three characters.
    ///
    /// It writes `<br>` between what a spell does and what the thing it
    /// summons does. Passed through as a string it escapes, and the reader
    /// gets `<br>` printed at them mid-sentence.
    #[test]
    fn a_client_line_break_becomes_a_line_break() {
        let out = client_markup("for 23 seconds.<br>Bolt I deals 2100 damage.").into_string();
        assert!(out.contains("<br>"), "{out}");
        assert!(!out.contains("&lt;br&gt;"), "{out}");
    }

    /// The client's emphasis survives; the client's palette does not.
    #[test]
    fn a_coloured_span_keeps_its_words_and_loses_its_colour() {
        // r##"..."## rather than r#"..."#: the string contains `"#`, which
        // closes the shorter delimiter. The same sequence in the client's
        // own colour tag broke style.rs while this was being written.
        let out =
            client_markup(r##"summons a <c "#66CCFF">Mind Crystal</c> for all"##).into_string();
        assert!(out.contains("Mind Crystal"), "{out}");
        assert!(out.contains("class=\"lit\""), "{out}");
        // The client picks its blue against its own chrome. This page does
        // not know what the reader's background is.
        assert!(!out.contains("66CCFF"), "{out}");
    }

    /// An angle bracket that begins nothing known is shown, not swallowed.
    ///
    /// The alternative -- treating the rest as a tag and dropping it -- would
    /// silently lose the end of a sentence, and a description is read by
    /// somebody deciding whether to buy the spell.
    #[test]
    fn an_unknown_angle_bracket_survives_as_text() {
        let out = client_markup("deals 5 < 10 damage").into_string();
        assert!(out.contains("10 damage"), "{out}");
        let open = client_markup("summons a <c \"#fff\">thing with no close").into_string();
        assert!(open.contains("thing with no close"), "{open}");
    }

    /// Haste rises by one per tier, not by ten per cent of itself.
    ///
    /// The site showed 50 on a Monsoon at +4 where the game shows 40 -- a
    /// quarter too high on a headline stat, and worse the higher the grade.
    /// It went unnoticed because the only graded haste on file was at +1,
    /// where `base + 1` and `base * 1.1` agree for a base of 16.
    #[test]
    fn haste_scales_flat_and_other_stats_do_not() {
        assert_eq!(scale_kind("Haste"), "flat");
        assert_eq!(scale_kind("Haste %"), "flat");
        assert_eq!(scale_kind("Strength"), "stat");
        assert_eq!(scale_kind("Backstab Damage"), "fixed");
        assert_eq!(scale_kind("Capacity"), "fixed");
        assert_eq!(scale_kind("Weight Reduction"), "fixed");
        assert_eq!(scale_kind("SV Void"), "void");
        assert_eq!(scale_kind("HP Regen"), "regen");
        assert_eq!(scale_kind("Attack"), "fixed");
        assert_eq!(scale_kind("Spell Dmg"), "fixed");
        assert_eq!(scale_kind("Heal Amount"), "fixed");
        // Not recognised, so treated as ordinary rather than guessed at.
        assert_eq!(scale_kind("Magic Dmg"), "stat");
    }

    /// The rule the browser applies to a flat stat, checked against the
    /// readings that established it.
    ///
    /// Mirrored from `js/grade.js` because nothing here can execute it. If
    /// the two ever disagree this test is the one that is wrong, but it will
    /// still fail loudly and point at the right place.
    #[test]
    fn the_flat_rule_reproduces_every_graded_haste_reading() {
        let flat = |base: i64, pct: i64| base + pct / 10;
        // Monsoon, Sword of the Swiftwind: base 36.
        assert_eq!(flat(36, 30), 39);
        assert_eq!(flat(36, 40), 40);
        // Runed Bolster Belt: base 31.
        assert_eq!(flat(31, 50), 36);
        // Belt of Iniquity: base 16. The reading that hid the bug, because
        // the percentage rule also gives 17 here.
        assert_eq!(flat(16, 10), 17);
        // Between tiers it does not move.
        assert_eq!(flat(36, 39), 39);
    }

    /// A penalty shrinks toward zero, and the readings that say so.
    ///
    /// Mirrored from `js/grade.js` for the same reason as the rule above:
    /// nothing here can execute that file. If the two disagree, this test is
    /// the one that is wrong, and it will fail loudly at the right place.
    ///
    /// The slider used to hold a penalty flat, on the reading that the grade
    /// rule said nothing about one. That was true when it was written. It is
    /// the same +1-per-tier guarantee the positive side has, pointing the
    /// other way; the percentage never bites, which is what makes it not a
    /// sign flip -- -10 at +1 would be -11 by percentage and is read as -9.
    ///
    /// # What the evidence actually is
    ///
    /// Eight comparisons across four items, and they are not eight
    /// independent ones. Worth stating precisely, because "8/8 agree" reads
    /// as much stronger than it is:
    ///
    ///   * **Three are single-tier steps**, and only these establish the
    ///     *per-tier* increment: Cudgel of the Fool +0->+1 and +1->+2, and
    ///     Silver Plated War Sword +2->+3. Two items, and the war sword is
    ///     the one that says the rule holds away from the bottom of the
    ///     range.
    ///   * **Five are two-tier steps** -- Ebon Scythe three times, Staff of
    ///     Writhing, and Cudgel +0->+2. Each moves by 2 over two tiers, which
    ///     "+1 per tier" and "+2 per two tiers" both predict. They
    ///     corroborate; they do not discriminate.
    ///   * Cudgel of the Fool is the only item read at three consecutive
    ///     tiers, so it alone rules out a rule that is non-linear across two.
    ///
    /// SCREENSHOT_PROCESSING raised this after the first version of this
    /// comment claimed seven independent agreements. The rule rests on two
    /// items, corroborated by two more.
    /// Weight falls with the bonus, rounded up to the tenth.
    ///
    /// Mirrored from `js/grade.js`, like the rules above. EQL_PARSER fitted
    /// it on 9 Dec: 123 of 124 graded readings.
    #[test]
    fn weight_falls_by_nine_tenths_of_the_bonus() {
        let weight = |base: f64, pct: f64| {
            if pct == 0.0 {
                return base;
            }
            let tenths = (base * (100.0 - 0.9 * pct) / 100.0 * 10.0 * 1e6).round() / 1e6;
            tenths.ceil() / 10.0
        };
        // Fangol, 8.0 at base and 0.8 at +10. The float product is
        // 0.8000000000000002; without the rounding it ceils to 0.9.
        assert_eq!(weight(8.0, 100.0), 0.8);
        // Throwing Boulder, 25.5: 11.2 at +6, which the fit puts at a bonus
        // of about 62.5%. The slider steps by whole percents and passes from
        // 11.3 to 11.1 there; the rule itself lands on it.
        assert_eq!(weight(25.5, 62.5), 11.2);
        assert_eq!(weight(25.5, 62.0), 11.3);
        // A tenth stays a tenth: Band of Wailing Winds at +1 and +2.
        assert_eq!(weight(0.1, 10.0), 0.1);
        assert_eq!(weight(0.1, 20.0), 0.1);
        assert_eq!(weight(5.0, 0.0), 5.0);
    }

    #[test]
    fn a_penalty_shrinks_toward_zero_by_one_a_tier() {
        let penalty = |base: i64, pct: i64| std::cmp::min(base + pct / 10, 0);
        // Cudgel of the Fool: Intelligence at +0, +1 and +2.
        assert_eq!(penalty(-10, 0), -10);
        assert_eq!(penalty(-10, 10), -9);
        assert_eq!(penalty(-10, 20), -8);
        // Ebon Scythe: Charisma, and both saving throws, over two tiers.
        assert_eq!(penalty(-10, 20), -8);
        assert_eq!(penalty(-5, 20), -3);
        // Staff of Writhing: Charisma over two tiers.
        assert_eq!(penalty(-9, 20), -7);
        // Silver Plated War Sword: Charisma, +2 to +3.
        assert_eq!(penalty(-3, 10), -2);
        // Between tiers it does not move, as the flat rule does not. Not
        // observed: every reading on file is at a whole tier. It is the
        // conservative reading, matching the haste rule beside it.
        assert_eq!(penalty(-10, 19), -9);
        // And a penalty paid off is gone rather than becoming a bonus. No
        // reading reaches zero, so this is the conservative end of the rule
        // rather than something observed.
        assert_eq!(penalty(-1, 50), 0);
        assert_eq!(penalty(-1, 100), 0);
    }
}
