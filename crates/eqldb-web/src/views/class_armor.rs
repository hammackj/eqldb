//! Class armour: each class's sets and what they add up to.
//! Moved out of views/item.rs by EQLDB-204.

use super::*;

/// The tooltip's own name for a stat, and the column head to show it under.
///
/// Ordered as a tooltip orders them rather than alphabetically: AC first
/// because it is what armour is judged by, then the pools, then the six
/// attributes, then the saves. A column only appears when something in the
/// table carries it, so a set with no Haste has no Haste column.
pub(crate) const ARMOUR_STATS: &[(&str, &str)] = &[
    ("AC", "AC"),
    ("HP", "HP"),
    ("Mana", "Mana"),
    ("End", "End"),
    ("Haste", "Haste"),
    ("Strength", "STR"),
    ("Stamina", "STA"),
    ("Agility", "AGI"),
    ("Dexterity", "DEX"),
    ("Wisdom", "WIS"),
    ("Intelligence", "INT"),
    ("Charisma", "CHA"),
    ("SV Fire", "aFR"),
    ("SV Cold", "aCR"),
    ("SV Magic", "aMR"),
    ("SV Disease", "aDR"),
    ("SV Poison", "aPR"),
    ("SV Void", "aSV"),
    ("HP Regen", "HPr"),
    ("Mana Regen", "Mr"),
    ("End Regen", "Er"),
];

/// The armour sets, one per class.
///
/// Every stated slot draws a row whether or not anything fills it, because
/// the gaps are the useful part: "which piece am I missing" is the question
/// planar armour is actually tracked by, and a page that lists only what it
/// knows answers a different and easier one.
///
/// The stat cells are why a gap row is drawn cell by cell rather than with a
/// colspan: the sort script reads a column by position, and one short row
/// would sort a different column from the one whose head was clicked.
pub fn class_armor(sets: &[eqldb_core::store::ClassArmorSet], class: &str, slots: usize) -> Markup {
    html! {
        h1 { "Class Armor" }
        p.sub {
            "The planar sets, by class. Each set is "
            (slots) " pieces; how many of them are on file is the second
             number, and a slot nobody has photographed is drawn empty rather
             than left out. Click a column head to sort."
        }
        form.filters method="get" action="/class-armor" {
            label {
                "Class "
                select name="class" {
                    option value="" { "all" }
                    // Every class named by any set, once. Iterating the sets
                    // listed a class per set, which was the same thing while
                    // each set had one class and would now offer Rogue twice
                    // and Druid twice.
                    @let mut seen: Vec<&str> = Vec::new();
                    @for s in sets {
                        @for c in &s.classes {
                            @if !seen.contains(&c.as_str()) {
                                @let _: () = seen.push(c);
                                option value=(c) selected[class == *c] { (c) }
                            }
                        }
                    }
                }
            }
            button type="submit" { "Filter" }
            @if !class.is_empty() { a.clear href="/class-armor" { "clear" } }
        }

        @if sets.is_empty() {
            (empty("No armor sets are stated."))
        }
        @for s in sets {
            // Only the stats something in THIS set carries. A column of
            // nothing but dashes is a column asking to be sorted by, and it
            // would answer nothing.
            @let columns: Vec<(&str, &str)> = ARMOUR_STATS
                .iter()
                .copied()
                .filter(|(name, _)| {
                    s.pieces.iter().any(|p| p.stats.iter().any(|(n, _)| n == name))
                })
                .collect();
            section.armourset {
                // The classes first, then the set, as it always read. A
                // shared set names all of them rather than being drawn once
                // per class: the pieces are the same items, and nine sections
                // of the same table would say there are nine sets.
                h2 { (s.classes.join(" ")) " — " (s.set) }
                p.sub {
                    (s.held) " of " (slots) " on file"
                    @if s.held < slots {
                        " · " (slots - s.held) " never photographed"
                    }
                }
                .wrap {
                    table {
                        thead { tr {
                            th { "Slot" }
                            th { "Piece" }
                            @for (_, head) in &columns { th.num { (head) } }
                            th { "Drops in" }
                        } }
                        tbody {
                            @for p in &s.pieces {
                                tr {
                                    td.slot { (p.slot) }
                                    @if p.item.is_empty() {
                                        td.gap {
                                            span.unknown { "nobody has photographed this slot" }
                                        }
                                    } @else {
                                        td {
                                            (item_link(&p.item))
                                            @if p.graded_only {
                                                " "
                                                span.unknown title="Every reading on file is of an upgraded copy, whose numbers are not the plain item's" {
                                                    "+N only"
                                                }
                                            }
                                        }
                                    }
                                    @for (name, _) in &columns {
                                        @let v = p.stats.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
                                        // An em dash, not a zero. A stat the
                                        // tooltip does not print is absent,
                                        // and zero is a number somebody read.
                                        td.num { @if let Some(v) = v { (v) } @else { "—" } }
                                    }
                                    td.dim {
                                        @if p.item.is_empty() {
                                            ""
                                        } @else if p.places.is_empty() {
                                            span.unknown { "not seen to drop" }
                                        } @else {
                                            (p.places.join(" · "))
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
}
