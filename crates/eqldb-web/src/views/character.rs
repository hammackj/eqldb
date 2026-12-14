//! Characters: the paper doll and a character's page.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// The same sixteen classes as `CLASSES`, in the same order, as the codes the
/// client writes in `/who` and the parser records in a build.
///
/// Parallel arrays, held together by a test. They line up because the order is
/// the game's own class order in both places, which is also why neither list
/// should be re-sorted for looks.
pub const CLASS_CODES: &[&str] = &[
    "WAR", "CLR", "PAL", "RNG", "SHD", "DRU", "MNK", "BRD", "ROG", "SHM", "NEC", "WIZ", "MAG",
    "ENC", "BST", "BER",
];

/// `WAR` to `Warrior`. `None` for a code this game does not have, which is
/// shown as-is rather than dropped.
pub fn class_named(code: &str) -> Option<&'static str> {
    CLASS_CODES
        .iter()
        .position(|c| c.eq_ignore_ascii_case(code.trim()))
        .and_then(|i| CLASSES.get(i).copied())
}

pub fn character_url(server: &str, name: &str) -> String {
    format!("/character/{}/{}", enc(server), enc(name))
}

/// The equipment slots, in the order the client numbers them.
///
/// `Ear`, `Wrist` and `Fingers` appear twice because a character has two of
/// each and the dump writes the same word for both. Anything worn in a slot
/// not on this list still appears — see `doll`, which adds a cell for it
/// rather than dropping it.
pub(crate) const DOLL_SLOTS: [&str; 23] = [
    // Two `ANY` slots, not a charm and a power source. Legends renamed both,
    // and the name is the rule: anything you can use goes in them, where
    // every other slot takes one kind of thing.
    "ANY",
    "Ear",
    "Head",
    "Face",
    "Ear",
    "Neck",
    "Shoulders",
    "Arms",
    "Back",
    "Wrist",
    "Wrist",
    "Range",
    "Hands",
    "Primary",
    "Secondary",
    "Fingers",
    "Fingers",
    "Chest",
    "Legs",
    "Feet",
    "Waist",
    "Ammo",
    "ANY",
];

/// Where a carried item is stowed, as a reader would name the place.
///
/// The client's own location is kept on every row; this only decides which
/// heap it belongs to, because a dump names four hundred distinct places —
/// `Bank12-Slot7-Slot8` is a bag inside a bank slot — and none of them is a
/// heading anybody wants to read.
///
/// `Equipment`, `Augmentation` and `Activated` are not locations at all. They
/// are the tail of the file, where the client stops writing five columns and
/// writes three: a wardrobe of items registered to the character rather than
/// carried. 183 of the 186 names there appear nowhere else in the dump.
pub(crate) fn stowed_in(slot: &str) -> &'static str {
    match slot {
        "Equipment" | "Augmentation" | "Activated" => "Loadout wardrobe",
        "KeyRing" => "Key ring",
        s if s.starts_with("Bank") => "Bank",
        s if s.starts_with("Personal-Depot") => "Depot",
        s if s.starts_with("General") => "Bags",
        _ => "Elsewhere",
    }
}

/// The carried items, in heaps, biggest first.
pub(crate) fn stowed<'a>(carried: &[&'a GearRow]) -> Vec<(&'static str, Vec<&'a GearRow>)> {
    let mut out: Vec<(&'static str, Vec<&GearRow>)> = Vec::new();
    for g in carried {
        let group = stowed_in(&g.slot);
        match out.iter_mut().find(|(name, _)| *name == group) {
            Some((_, items)) => items.push(g),
            None => out.push((group, vec![g])),
        }
    }
    out.sort_by_key(|(_, items)| std::cmp::Reverse(items.len()));
    out
}

/// Whether a dump's slot belongs in this cell of the grid.
///
/// Exact, except for `ANY`. Legends renamed the charm and power source slots
/// to that, and the client is what writes the column — a real dump says
/// `Any Slot`, and one taken either side of the rename may say `Charm` or
/// `Power Source` and mean the same place. Matching on the name alone would drop the older spellings into
/// the overflow at the bottom of the grid, which is where a slot nobody has
/// heard of goes, and these are not that.
pub(crate) fn slot_is(cell: &str, slot_key: &str) -> bool {
    if cell == "ANY" {
        return matches!(slot_key, "any slot" | "any" | "charm" | "power source");
    }
    key(cell) == slot_key
}

/// One worn item and whatever is socketed into it.
pub(crate) struct Piece<'a> {
    pub(crate) item: &'a GearRow,
    pub(crate) augs: Vec<&'a GearRow>,
}

/// Group a dump's worn rows into pieces.
///
/// An augment says which equipment slot it is in but not *which item* — a
/// character wears two earrings and the client writes `Ear` for both and
/// `Ear-Slot1` for an augment in one of them. What disambiguates it is the
/// order: the client writes an item and then its sockets, so an augment
/// belongs to the last item seen in the same slot. That is the file's own
/// structure rather than a guess, and it is why `seq` is stored.
pub(crate) fn pieces(gear: &[GearRow]) -> Vec<Piece<'_>> {
    let mut out: Vec<Piece> = Vec::new();
    for row in gear.iter().filter(|g| g.worn) {
        if row.aug == 0 {
            out.push(Piece {
                item: row,
                augs: Vec::new(),
            });
        } else if let Some(p) = out
            .iter_mut()
            .rev()
            .find(|p| p.item.slot_key == row.slot_key)
        {
            p.augs.push(row);
        } else {
            // An augment whose item is not in the dump. Shown on its own
            // rather than dropped: a socket with no host is a fact about the
            // file, and hiding it would make the file look tidier than it is.
            out.push(Piece {
                item: row,
                augs: Vec::new(),
            });
        }
    }
    out
}

pub(crate) fn gear_name(g: &GearRow) -> Markup {
    html! {
        @if g.known { (item_link_known(&g.item)) } @else { (g.item) }
        @if g.grade > 0 { " +" (g.grade) }
        @if g.count > 1 { " ×" (g.count) }
    }
}

/// The equipment grid, laid out like the client's own.
pub(crate) fn doll(gear: &[GearRow]) -> Markup {
    let all = pieces(gear);
    let mut used = vec![false; all.len()];
    // Each cell takes the next unused piece from that slot, so the second
    // `Ear` gets the second earring rather than the first one twice.
    let mut cells: Vec<(String, Option<usize>)> = Vec::new();
    for slot in DOLL_SLOTS {
        let found = (0..all.len()).find(|&i| !used[i] && slot_is(slot, &all[i].item.slot_key));
        if let Some(i) = found {
            used[i] = true;
        }
        cells.push((slot.to_string(), found));
    }
    // Worn in a slot the grid does not name. Rare, and the only way to find
    // out this game has a slot the client's numbering did not.
    for (i, p) in all.iter().enumerate() {
        if !used[i] {
            cells.push((p.item.slot.clone(), Some(i)));
        }
    }

    html! {
        .eq-doll {
            @for (label, which) in &cells {
                @match which {
                    Some(i) => {
                        .eq-slot {
                            span.lbl { (label) }
                            span.worn {
                                @if let Some(n) = all[*i].item.icon { (item_icon(n)) " " }
                                (gear_name(all[*i].item))
                            }
                            @for a in &all[*i].augs {
                                span.eq-aug { (gear_name(a)) }
                            }
                            @if all[*i].item.slots > 0 {
                                span.eq-aug.sockets {
                                    (all[*i].augs.len()) " of " (all[*i].item.slots)
                                    " socket" (if all[*i].item.slots == 1 { "" } else { "s" })
                                }
                            }
                        }
                    }
                    None => { .eq-slot.empty { span.lbl { (label) } } }
                }
            }
        }
    }
}

/// A build — `WAR/DRU/BRD` — with each class linked to its spell list.
pub(crate) fn build_classes(build: &str) -> Markup {
    let codes: Vec<&str> = build.split('/').filter(|c| !c.trim().is_empty()).collect();
    html! {
        @for (i, code) in codes.iter().enumerate() {
            @if i > 0 { " / " }
            @match class_named(code) {
                Some(name) => {
                    a href=(format!("/spells?class={}", enc(name))) title=(name) {
                        (code.trim())
                    }
                }
                None => { (code.trim()) }
            }
        }
    }
}

/// How far a looked-up loadout was from the moment it describes.
pub(crate) fn gap(seconds: i64) -> String {
    for (size, unit) in [(86_400, "day"), (3_600, "hour"), (60, "minute")] {
        if seconds >= size {
            let n = seconds / size;
            return format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
        }
    }
    format!("{seconds} seconds")
}

/// One character's inventory, laid out like the client's window.
///
/// The tabs are the character's class loadouts, because that is what a
/// loadout *is* here: the same character wearing different gear for a
/// different three classes. The site holds no class levels of its own — that
/// is progression, which is deliberately out of the bundle — so the loadout on
/// each snapshot came from the parser's history at the moment the dump was
/// written, and the panel says which record it came from.
pub fn character(
    who: &Snapshot,
    builds: &[(String, i64)],
    others: &[Snapshot],
    gear: &[GearRow],
) -> Markup {
    let worn = gear.iter().filter(|g| g.worn).count();
    let carried: Vec<&GearRow> = gear.iter().filter(|g| !g.worn).collect();
    let label = if who.build.is_empty() {
        "Unknown loadout"
    } else {
        &who.build
    };

    html! {
        .eq-win {
            .eq-title {
                "Inventory"
                span.who { (who.character) " · " (who.server) }
            }
            @if builds.len() > 1 {
                nav.eq-tabs aria-label="Loadouts" {
                    @for (build, snap) in builds {
                        @let here = *snap == who.id || build == &who.build;
                        a href=(format!("{}?snapshot={}",
                                        character_url(&who.server, &who.character), snap))
                          aria-current=[here.then_some("page")] {
                            (if build.is_empty() { "Unknown" } else { build })
                        }
                    }
                }
            }
            .eq-body {
                (doll(gear))
                .eq-vitals {
                    h2 { (who.character) }
                    p.build {
                        @if who.level > 0 { (who.level) " " }
                        (build_classes(label))
                    }
                    dl {
                        dt { "Taken" }      dd { (fmt::date(who.taken_at)) }
                        dt { "Worn" }       dd { (worn) }
                        dt { "Carried" }    dd { (carried.len()) }
                        dt { "Server" }     dd { (who.server) }
                    }
                    @if who.build.is_empty() {
                        p.caveat {
                            "No loadout on this snapshot: the parser history had \
                             nothing for the moment it was taken."
                        }
                    } @else if who.build_away > 0 {
                        p.caveat {
                            "Loadout read from the nearest " (who.build_from)
                            @if !who.build_context.is_empty() { " (" (who.build_context) ")" }
                            ", " (gap(who.build_away)) " away. Not one \
                             running at the time."
                        }
                    } @else if !who.build_from.is_empty() {
                        p.caveat {
                            "Loadout from the " (who.build_from) " running when the \
                             snapshot was taken"
                            @if !who.build_context.is_empty() { ", in " (who.build_context) }
                            "."
                        }
                    }
                }
            }
            @if !carried.is_empty() {
                .eq-storage {
                    h3 { "Everything else · " (fmt::count(carried.len() as u64)) }
                    // Grouped and folded away. A real dump is a bank, a
                    // depot, twelve bags and a loadout wardrobe — 467 rows
                    // against 41 worn — and a flat list of it buries the
                    // thing the page is for. The counts are the summary; the
                    // contents are one click away.
                    @for (group, items) in stowed(&carried) {
                        details {
                            summary {
                                (group) " · " (fmt::count(items.len() as u64))
                            }
                            ul {
                                @for g in items {
                                    li {
                                        @if let Some(n) = g.icon { (item_icon(n)) " " }
                                        (gear_name(g))
                                        " " span.where { (g.slot) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        @if !others.is_empty() {
            h2 { "Other snapshots" }
            p.sub {
                "The same character on a different afternoon. Gear is recorded \
                 as it was, not merged forward."
            }
            .wrap {
                table {
                    thead { tr { th { "Taken" } th { "Loadout" } th.num { "Level" } } }
                    tbody {
                        @for s in others {
                            tr {
                                td {
                                    a href=(format!("{}?snapshot={}",
                                                    character_url(&s.server, &s.character), s.id)) {
                                        (fmt::date(s.taken_at))
                                    }
                                }
                                td { @if s.build.is_empty() { span.unknown { "unknown" } }
                                     @else { (s.build) } }
                                td.num { @if s.level > 0 { (s.level) } @else { "—" } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Everyone with a snapshot on file.
pub fn characters(rows: &[CharacterRow]) -> Markup {
    html! {
        h1 { "Characters" }
        p.sub {
            (rows.len()) " character" (if rows.len() == 1 { "" } else { "s" })
            " with an inventory snapshot on file"
        }
        p {
            "A profile is one player's gear at one moment, taken from an \
             inventory dump. Unlike everything else here it is not a fact about \
             the game and no bundle carries it. It is a loadout, kept so it \
             can be shown."
        }
        @if rows.is_empty() {
            p.unknown { "No snapshots yet. tools/import-profile.py writes one." }
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Character" } th { "Server" }
                        th.num { "Level" } th.num { "Snapshots" } th { "Last seen" }
                    } }
                    tbody {
                        @for c in rows {
                            tr {
                                td { (character_link(&c.server, &c.character)) }
                                td { (c.server) }
                                td.num { @if c.level > 0 { (c.level) } @else { "—" } }
                                td.num { (c.snapshots) }
                                td { (fmt::date(c.last_seen)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The hidden field every mutating form on this site carries.
///
/// # Why a type and not a `&str`
///
/// Because `None` is a real state and has to be spelled. A view rendered for
/// somebody with no session has nothing to put in the field, and that is
/// correct rather than a bug: there is then no cookie for a third party to
/// ride, so there is nothing for a token to prove. A bare `&str` would make
/// that case an empty string, which reads as "the token is missing" at every
/// call site instead of "there is no session".
///
/// It is threaded rather than read from somewhere ambient. A task-local
/// would have saved eight signatures and put the one value a form's safety
/// depends on somewhere no reader of the form can see.
/// Where a builder writes what it is given, so the page can say so.
///
/// Two answers, and which one applies is not a preference: a server with
/// accounts has a `site` schema and writes there, live on save. A server
/// without one is the workstation, where the asset is still what the export
/// folds into a bundle -- and a local run that could not write the file would
/// have no way to get a recipe into the next refresh at all.
pub enum Stated<'a> {
    /// A JSON asset beside the binary, named so a person can go and read it.
    Asset(&'a str),
    /// The site's own database, where a save is live immediately.
    Database,
}
