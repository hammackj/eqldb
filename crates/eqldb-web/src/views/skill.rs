//! Skills: the list and a skill's page.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// Every skill something is filed under.
///
/// Not the tradeskills — those are `/tradeskills`, and the two share a word
/// and nothing else. These are the client's own combat and casting skills:
/// the number a spell carries and the words a weapon's tooltip prints.
pub fn skill_list(rows: &[SkillRow], abilities: &[AbilityView]) -> Markup {
    html! {
        h1 { "Skills" }
        p {
            "The skill a spell or a discipline is filed under, and the skill a \
             weapon is swung with. Tradeskills are "
            // Only when there is a page to send them to. This was the one
            // hard-coded href on the site that no section gate stood in front
            // of, so releasing skills without tradeskills put a 404 on the
            // list page itself.
            (section_link("tradeskills", "/tradeskills".into(), "elsewhere"))
            ". The two share a word and nothing else."
        }
        .wrap {
            table {
                thead { tr {
                    th { "Skill" } th.num { "Seen as high as" }
                    th.num { "Weapons" }
                } }
                tbody {
                    @for r in rows {
                        tr {
                            td { (skill_link(&r.name)) }
                            td.num {
                                @if r.at_least == 0 { span.unknown { "—" } }
                                @else { (r.at_least) }
                            }
                            td.num {
                                @if r.items == 0 { span.unknown { "—" } }
                                @else { (fmt::count(r.items as u64)) }
                            }
                        }
                    }
                }
            }
        }

        // Not the abilities themselves. They are their own page now, and a
        // pointer costs one line where the table cost forty-three rows.
        @if !abilities.is_empty() {
            p {
                "The client also lists "
                (section_link("skills", "/abilities".into(), "abilities"))
                ": stances, invocations and commands, which are not skills."
            }
        }
    }
}

/// One skill: what uses it.
pub fn skill(p: &SkillPage, ability: Option<&AbilityView>) -> Markup {
    html! {
        h1 { (p.name) }
        p.sub {
            @if let Some(c) = p.code { "the client calls this skill " (c) }
        }

        // A floor, and said as one. Somebody reached this value, so the game
        // permits at least it; nothing in a log says where the ceiling
        // actually is, and printing this as "cap" would invent one.
        @if p.at_least > 0 {
            p.note { strong { "Seen as high as " (p.at_least) "." } }
        }

        // The client's own words for it, where the Actions window lists an
        // ability of the same name. This is the only place the description
        // and the class list exist at all — they are in no file the client
        // ships and never reach the log.
        @if let Some(a) = ability {
            h2 { "What the game says about it" }
            (ability_block(a))
        }

        // The tradeskill side of the same skill.
        //
        // These were two pages that had never heard of each other:
        // /skill/jewelry_making said "Nothing is filed under this skill yet"
        // while /tradeskill/jewelry_making listed sixteen products and 1,152
        // combines. A reader who arrived at the skill was told the site knew
        // nothing about it.
        @if p.made > 0 {
            h2 { "Made with it" }
            p {
                (fmt::count(p.made as u64))
                @if p.made == 1 { " product is" } @else { " products are" }
                " on file under this skill — "
                (tradeskill_link_labelled(&p.name, "what has been made with it"))
                "."
            }
        }

        // The ladder, under whichever name the achievement window uses. See
        // `SKILL_ALSO_CALLED`: the client calls this skill one thing in the
        // skill window and another in the achievement window, and both are
        // its own words.
        @if !p.ladder.is_empty() {
            h2 { "Ladder" }
            @let called: Vec<&str> = p.ladder.iter()
                .filter_map(|(n, _)| n.rsplit_once(" (").map(|(s, _)| s))
                .collect();
            @if let Some(other) = called.first() {
                @if !other.eq_ignore_ascii_case(&p.name) {
                    p.sub {
                        span.unknown {
                            "The achievement window calls this skill " (other) "."
                        }
                    }
                }
            }
            .wrap {
                ul.cols {
                    @for (name, _) in &p.ladder { li { (achievement_link_labelled(name, name)) } }
                }
            }
        }

        @if p.spells.is_empty() && p.items.is_empty() && ability.is_none()
            && p.made == 0 && p.ladder.is_empty() {
            (empty("Nothing is filed under this skill yet."))
        }

        @if !p.items.is_empty() {
            h2 { "Weapons swung with it" }
            .wrap {
                ul.cols {
                    @for item in &p.items { li { (item_link(item)) } }
                }
            }
        }

        @if !p.spells.is_empty() {
            h2 { "Spells and disciplines that use it" }
            p.sub {
                (fmt::count(p.spells.len() as u64))
                @if p.spells.len() == 400 { " (the first 400)" }
                " · lowest level first, then by name"
            }
            .wrap {
                table {
                    thead { tr { th { "Spell" } th.num { "Level" } } }
                    tbody {
                        @for (id, name, level) in &p.spells {
                            tr {
                                td { (spell_link(*id, name)) }
                                td.num {
                                    @if *level > 0 { (level) } @else { span.unknown { "—" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
