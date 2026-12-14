//! Best in slot: the strongest item a class can wear in each slot.
//! Moved out of views/item.rs by EQLDB-204.

use super::*;

/// Best in slot: the top-scoring items for every wearable slot.
///
/// The page has to carry its own caveats, because a ranking looks more certain
/// than the thing behind it. Three of them, and each is printed where the
/// reader is rather than once at the top:
///
///   * the score is the site's own arithmetic and not the game's,
///   * only items with a base tooltip are in it, and every slot says how many
///     that was and how many it had to leave out,
///   * a spell effect is worth nothing to the score, which is the largest way
///     an item that belongs here can be missing from it.
pub fn best_in_slot(
    classes: &[String],
    all_classes: &[String],
    best: &eqldb_core::store::BestInSlot,
    twinked: bool,
    rank: eqldb_core::store::Ranking,
) -> Markup {
    let slots = &best.slots;
    let total = best.scored;
    let left_out = best.graded_only;
    // The figures this ranking scored, for the prose to name. `None` is the
    // whole tooltip, which has no list because it is not a list -- it is
    // whatever the readings happen to hold.
    let figures = rank.figures();
    html! {
        h1 { (ranking_title(rank, twinked)) }
        // The two views answer different questions and each links the other,
        // because a reader on one has no way of knowing the other exists.
        p.sub.wayout {
            @if twinked {
                "Only gear somebody can hand you. "
                a href=(format!("/best-in-slot{}", carried(classes, false, rank))) {
                    "everything you could earn"
                }
            } @else {
                "Everything, earned or given. "
                a href=(format!("/best-in-slot{}", carried(classes, true, rank))) {
                    "twinked — tradeable only"
                }
            }
            // And the other ranking, which is the same question asked of a
            // different set of figures. Reachable only from the items page
            // otherwise, which means from nowhere once a reader is here.
            " · "
            @if figures.is_some() {
                a href=(format!("/best-in-slot{}",
                                carried(classes, twinked, eqldb_core::store::Ranking::Everything))) {
                    "rank on everything"
                }
            } @else {
                a href=(format!("/best-in-slot{}",
                                carried(classes, twinked, eqldb_core::store::Ranking::Stamina))) {
                    "rank on stamina and HP"
                }
            }
        }
        p.sub {
            "The highest-scoring item in each slot, out of the "
            (fmt::count(total as u64))
            @if let Some(f) = figures {
                " with a base tooltip on file carrying " (join_or(f)) "."
            } @else {
                " with a base tooltip on file."
            }
            @if !classes.is_empty() {
                " Narrowed to what a " (classes.join("/")) " can wear."
            }
        }

        @if let Some(f) = figures {
            details.note {
                summary { "How the score is worked out, and what it leaves out" }
                p {
                    "Only " (join_and(f)) " are scored. Each is divided by the
                     best value on file for it, then multiplied by the weight
                     below, and the two are added. Everything else an item
                     carries — its AC, its ratio, its saves — counts nothing
                     here, so this is not a ranking of which item is better."
                }
                p {
                    "It is the ranking to read when the figure is the point:
                     the item with the most Stamina in a slot can sit well
                     down the whole-score list behind items carrying more of
                     everything else, and no way of sorting that list brings
                     it up."
                }
                .wrap {
                    table {
                        thead { tr { th { "Figure" } th.num { "Weight" } th { "Why" } } }
                        tbody {
                            // Through `weight_of`, like the table on the
                            // whole-score view, rather than printing the
                            // constant beside it: what a reader is shown has
                            // to be what the arithmetic applied.
                            @for (name, _, why) in
                                eqldb_core::store::STAT_WEIGHTS.iter()
                                    .filter(|(n, ..)| f.contains(n)) {
                                tr {
                                    td { (name) }
                                    td.num {
                                        (fmt::trim_float(eqldb_core::store::weight_of(
                                            name, false, false, classes))) "×"
                                    }
                                    td.whole { (why) }
                                }
                            }
                        }
                    }
                }
                p {
                    "An item carrying neither is not in the ranking at all
                     rather than at the bottom of it, and the count under each
                     slot is of items that carry one — so the numbers here are
                     smaller than the whole-score page's and are about a
                     different population."
                }
                p {
                    "Scored from the base reading only, like every ranking
                     here: a "
                    span.tag { "+4" }
                    " tooltip beside an ungraded one would rank how far
                     somebody had upgraded theirs."
                }
            }
        } @else {
        details.note {
            summary { "How the score is worked out, and what it is worth" }
            p {
                "Every figure on an item is divided by the best value on file
                 for that figure, and the results added up. The item with the
                 highest AC anywhere scores 1.00 for its AC; one with half
                 that scores 0.50. Ratio counts too, since on a weapon it is
                 most of what matters."
            }
            p {
                strong { "Then these weights, which are the site's opinion
                          rather than the game's." }
                " Everything not listed counts once."
                @if classes.is_empty() {
                    " Three attributes are worth more to the classes they are
                     prime for — pick a class and this table says which."
                } @else {
                    " Shown as applied to a " (classes.join("/")) ": an
                     attribute marked "
                    span.tag { "prime" }
                    " is one this character actually uses."
                }
            }
            .wrap {
                table {
                    thead { tr {
                        th { "Figure" } th.num { "Weight" } th { "Why" }
                    } }
                    tbody {
                        // The two that depend on what kind of thing the item
                        // is, then every figure-specific weight straight out
                        // of `STAT_WEIGHTS`. Read from the constant rather
                        // than listed here, so a weight cannot be changed in
                        // one place and explained in the other — the table is
                        // the site's stated opinion and it has to be the one
                        // the arithmetic uses.
                        tr {
                            td { "AC, on armour" }
                            td.num {
                                (moved(eqldb_core::store::AC_WEIGHT_ON_ARMOUR,
                                       eqldb_core::store::weight_of("AC", false, false, classes)))
                            }
                            td {
                                "The figure armour exists for, and the one scaling
                                 flattens hardest: its ceiling is five times any
                                 attribute's."
                            }
                        }
                        tr {
                            td { "AC, on a shield" }
                            td.num {
                                (moved(eqldb_core::store::AC_WEIGHT_ON_SHIELD,
                                       eqldb_core::store::weight_of("AC", false, true, classes)))
                            }
                            td {
                                "Shield AC is not capped the way armour AC is, so
                                 a large figure keeps being worth having. A
                                 Secondary carries 2.2 times the AC a body slot
                                 does on average, and this is what decides how
                                 far that goes against the stats beside it."
                            }
                        }
                        tr {
                            td { "Ratio, on weapons" }
                            td.num {
                                (moved(eqldb_core::store::RATIO_WEIGHT_ON_WEAPONS,
                                       eqldb_core::store::weight_of("Ratio", true, false, classes)))
                            }
                            td {
                                "Damage over delay is most of what makes one weapon
                                 better than another, and the only weapon figure with
                                 no observer in it."
                            }
                        }
                        @for (figure, base, why) in eqldb_core::store::STAT_WEIGHTS {
                            @let applied =
                                eqldb_core::store::weight_of(figure, false, false, classes);
                            tr {
                                td { (figure) }
                                td.num { (moved(*base, applied)) }
                                td { (why) }
                            }
                        }
                        tr {
                            td { "SV Void" }
                            td.num { "1×" }
                            td {
                                "Reads as a resist and measures as the item's grade —
                                 believed exceptionless at 142 of 142 readings and
                                 found to hold 78% of the time. Weighting it up would
                                 weight every upgraded item up, which is a different
                                 claim."
                            }
                        }
                    }
                }
            }
            p {
                "Anything with a ratio is a weapon; everything else worn in a
                 slot is armour, which puts a shield on the armour side. A
                 weapon does not also collect the AC weight."
            }
            p {
                "Scaling alone ranked the wrong things, and obviously so once
                 seen. The highest Charisma on any item is 20, so a Charisma 20
                 hat scored a full 1.00 for it while AC 13 scored 0.37 against
                 a ceiling of 55 — a minor stat at its maximum beating real
                 armour. On weapons the same shape put a caster's staff at the
                 top of Primary on its Mana."
            }
            p {
                "Every other figure still counts one, and every one of them
                 still adds, so an item with six modest stats can out-score one
                 with a single large stat. What the score still cannot do is
                 know who is reading it: a caster looking at Chest is seeing
                 breastplates ranked on AC they will never use."
            }
            p {
                "Scored from the base reading only. A "
                span.tag { "+4" }
                " tooltip beside an ungraded one would rank how far somebody
                 had upgraded theirs rather than which item is better, so the "
                (fmt::count(left_out as u64))
                " items known only at a grade sit out and are counted per slot
                 below."
            }
            p {
                "A spell effect scores nothing. An item worth wearing for what
                 it casts will rank below one with bigger numbers and no
                 effect, and this cannot see the difference."
            }
        }
        }

        // The same control the item list uses, and the same shape of row.
        // It was a bordered block of sixteen tick boxes here and a folded chip
        // there, which is two answers to one question — and this is the page
        // where the class pick matters most, since it decides the whole
        // ranking rather than narrowing a list.
        form.filters method="get" action="/best-in-slot" {
            @if twinked { input type="hidden" name="twinked" value="1"; }
            // Same reason as `twinked`: a GET form submits its own fields and
            // nothing else, so a setting that lives in the query string has
            // to be a field or picking a class silently changes the question.
            @if !rank.slug().is_empty() {
                input type="hidden" name="rank" value=(rank.slug());
            }
            // Three selects, not a bank of tick boxes. A character here is up
            // to three classes and no more, so the control can say so — and
            // it reads as "I am a Warrior, a Cleric and a Rogue" rather than
            // as sixteen independent questions. The item list keeps its
            // checkboxes, because there a class pick is a filter and any
            // number of them is a sensible thing to ask.
            //
            // Repeated `class` is the same shape the checkboxes submit, so
            // the handler reads one thing either way and an empty select
            // contributes nothing.
            (class_selects(classes, all_classes))
            span.break {}
            button type="submit" { "Rank" }
            @if !classes.is_empty() {
                a.clear href=(format!("/best-in-slot{}",
                                      carried(&[], twinked, rank))) { "clear" }
            }
        }

        // Nothing is ranked until somebody says who they are.
        //
        // The unfiltered list was the page's own worst view: it opened on a
        // ranking led by items no single class can wear, so a Shadow Knight
        // saw a shield they cannot hold at the top of Secondary and their own
        // best one nowhere. Every weight that makes an attribute prime is
        // off too, so it was not merely a superset — it was a different
        // ranking, and the one nobody wants.
        @if classes.is_empty() {
            p.sub { "Pick a class above. A ranking is about a character: which
                     items they can wear, and which attributes are worth more
                     to them." }
        }
        @if !classes.is_empty() && slots.iter().all(|s| s.top.is_empty()) {
            p.sub { "Nothing on file can be ranked for those classes." }
        }

        // What the two hand slots used to be told by a table of their own.
        //
        // They were ranked as the client's two, `Primary` and `Secondary`,
        // and a separate "Both hands" section above re-ranked the same
        // weapons to say the thing two slots could not: that a two-hander
        // leaves no off-hand. Every weapon was then on the page twice, which
        // hammackj called out. Four slots say it once -- the split *is* the
        // point the table was making -- and what is left is the sentence.
        @if !classes.is_empty() && !slots.iter().all(|s| s.top.is_empty()) {
            p.sub {
                "The four hand slots are not four picks. A two-hander fills
                 both hands, so taking one from the first list means nothing
                 from the last two."
                @if eqldb_core::store::two_handed_only(classes) {
                    " A " (classes.join("/")) " swings a two-hander or
                     nothing, so those are the only hands there are."
                } @else if eqldb_core::store::can_dual_wield(classes) {
                    " A " (classes.join("/")) " can dual wield, so a second
                     weapon is a real choice against a shield — and it is a
                     judgement, not a score: damage against mitigation, and
                     nothing here knows how often an off-hand swings."
                } @else {
                    " A " (classes.join("/")) " cannot dual wield, so there
                     is no second-weapon list at all — a second blade is not
                     a worse option there, it is not an option."
                }
            }
        }

        @for s in slots {
            @if !classes.is_empty() && !s.top.is_empty() {
                h2 { (s.slot) }
                @if s.slot == eqldb_core::store::ANY_SLOT {
                    p.sub {
                        "A character has two of these and they take anything,
                         so this is every item the classes above can wear,
                         best first."
                        " "
                        strong { "Lore Equipped is the limit." }
                        " 293 of the 528 wearable items carry it, and one of
                         those can only be worn once — so a Lore Equipped item
                         already at the top of its own slot cannot also go
                         here. Nothing below knows what else you are wearing."
                    }
                }
                p.sub {
                    "Best of the " (s.scored)
                    " " (s.slot) " item" @if s.scored != 1 { "s" }
                    " with a base tooltip"
                    @if s.graded_only > 0 {
                        "; " (s.graded_only) " more "
                        @if s.graded_only == 1 { "is" } @else { "are" }
                        " known only at a grade and left out"
                    }
                    "."
                }
                .wrap {
                    table {
                        // A weapon slot shows the ratio it is ranked by, or
                        // the Score column reads as though the order were
                        // broken -- 4.16 above 6.06 above 2.31 is right and
                        // looks wrong until the figure that decided it is on
                        // the page.
                        @let weaponish = s.top.iter().any(|i| i.weapon);
                        thead { tr {
                            th { "Item" }
                            @if weaponish { th.num { "Ratio" } }
                            th.num { "Score" }
                            th { "What it scored on" }
                            th { "Usable by" }
                        } }
                        tbody {
                            @for i in &s.top {
                                tr {
                                    td {
                                        (item_link(&i.name))
                                        @if i.two_handed {
                                            " " span.tag { "2H" }
                                        }
                                    }
                                    @if weaponish {
                                        td.num {
                                            @if i.weapon { (format!("{:.2}", i.ratio)) }
                                            @else { span.unknown { "—" } }
                                        }
                                    }
                                    td.num { (format!("{:.2}", i.score)) }
                                    td {
                                        // The arithmetic, in the order it
                                        // contributed. A ranking nobody can
                                        // check is a ranking nobody should
                                        // believe, and the four largest parts
                                        // are enough to see why a row is where
                                        // it is.
                                        @for (n, (name, value, share)) in
                                            i.parts.iter().take(4).enumerate() {
                                            @if n > 0 { span.unknown { " · " } }
                                            (name) " "
                                            @if name == "Ratio" {
                                                (format!("{value:.2}"))
                                            } @else {
                                                (format!("{value:.0}"))
                                            }
                                            " " span.unknown {
                                                "(" (format!("{share:.2}")) ")"
                                            }
                                        }
                                        @if i.parts.len() > 4 {
                                            span.unknown {
                                                " · +" (i.parts.len() - 4) " more"
                                            }
                                        }
                                    }
                                    td.whole {
                                        // The game's own word, not ours. The
                                        // window prints `Class: ALL`, 473
                                        // readings carry it that way, and the
                                        // tooltip on this same page shows
                                        // `ALL` — so "anyone" was the one
                                        // place the site translated a term the
                                        // reader already knows into one it
                                        // invented.
                                        @if i.classes.eq_ignore_ascii_case("all") {
                                            "ALL"
                                        } @else {
                                            (i.classes.replace('|', " "))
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
