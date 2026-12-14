//! The item review queue: what the reader was not sure about.
//!
//! # What this page is for
//!
//! Roughly three fields in five come out of `ocr/parse.py` accepted, and
//! those are right 99.85% of the time. This page exists for the other two in
//! five. That is not a formatting nicety: the decoder's mistakes are
//! confusions between glyphs a pixel apart and they arrive at high
//! confidence, so the only honest way to run the reader unattended is to let
//! it abstain often and put everything it abstains on in front of a person.
//!
//! So the page is built around one rule: **the picture and what was read off
//! it, side by side, worst field first**. Everything else here --- the
//! decoded lines, the site's current answer, the parser's raw text before the
//! name registry snapped it --- is evidence for the same question, which is
//! whether the machine read the window correctly.
//!
//! # Why the raw text is shown beside every value
//!
//! `Chensfa's Fangs` snapped to `Cherista's Fangs` is a correct read. The
//! same snap applied to a name the registry does not hold produces a
//! confident wrong answer, and the only way to tell those two apart from a
//! desk is to see what the pixels actually said. A page that showed the
//! tidied value alone would be asking a person to confirm the parser's
//! conclusion rather than to check its work.

use super::*;
use eqldb_core::reading::{FieldRead, Reading};
use eqldb_core::site::content::{Content, State};

/// One row of the queue, as the handler assembles it.
pub struct Waiting<'a> {
    pub row: &'a Content,
    pub reading: Reading,
}

impl Waiting<'_> {
    /// The lowest score any field carries, which is what the queue sorts on.
    ///
    /// `None` where nothing has a score --- a reading with no `fields` map is
    /// one somebody typed, and it sorts with the unscored rather than at
    /// either end.
    pub fn worst(&self) -> Option<f64> {
        self.reading
            .worst_first()
            .iter()
            .filter_map(|f| f.score)
            .fold(None, |acc: Option<f64>, s| {
                Some(acc.map_or(s, |a: f64| a.min(s)))
            })
    }
}

/// Where a waiting reading sorts. Lower is more urgent.
///
/// A total order over something that is partly missing, which is the whole
/// difficulty: a reading with no score at all is not "perfect" and is not
/// "terrible", it is unmeasured, and either extreme would be a lie about it.
/// So it sorts *after* everything scored and before nothing --- 1.0 is a
/// score no real field reaches, and `f64::NAN` in a comparator is what makes
/// a sort silently do nothing at all.
pub fn queue_rank(w: &Waiting<'_>) -> f64 {
    w.worst().unwrap_or(1.0)
}

/// A score as a percentage, coloured by how much it should worry somebody.
///
/// The thresholds are the reader's own: it commits above 0.99 and abstains
/// below, and the middle band is where the confusions live. Bands rather
/// than a gradient because the question is "does this need my eyes", which
/// has three answers.
fn score(s: Option<f64>) -> Markup {
    html! {
        @match s {
            None => span.unknown { "—" },
            Some(v) if v >= 0.99 => span.ok { (format!("{:.0}%", v * 100.0)) },
            Some(v) if v >= 0.90 => span.mid { (format!("{:.1}%", v * 100.0)) },
            Some(v) => span.bad { (format!("{:.1}%", v * 100.0)) },
        }
    }
}

/// How long ago, in the coarsest unit that is still true.
fn ago(then: i64, now: i64) -> String {
    let d = (now - then).max(0);
    match d {
        0..=90 => "just now".into(),
        91..=5399 => format!("{} min", d / 60),
        5400..=172_799 => format!("{} h", d / 3600),
        _ => format!("{} d", d / 86_400),
    }
}

/// The queue.
///
/// Sorted worst-first for the same reason the fields inside one reading are:
/// the window the parser was least sure about is the one a person adds the
/// most by looking at, and a queue sorted by arrival buries it under
/// whatever was photographed most recently.
pub fn review_queue(
    rows: &[Waiting<'_>],
    counts: (i64, i64, i64),
    now: i64,
    uploads_open: bool,
    csrf: &Csrf,
    // Items with no icon that the matcher has ranked a crop for, clear ones
    // first. Approving one writes the icon, and the row leaves.
    // Each with the URL of the window it was ranked off, where the site has it.
    icons: &[(
        eqldb_core::store::IconWantRow,
        eqldb_core::site::icons::Suggestion,
        Option<String>,
    )],
) -> Markup {
    let (waiting, accepted, rejected) = counts;
    let clear = icons.iter().filter(|(_, s, _)| s.is_certain()).count();
    html! {
        h1 { "Item review" }
        p.sub {
            "Windows the item reader photographed and would not commit to. Three
             fields in five come back accepted and those are right 99.85% of the
             time — this queue is the other two in five. The reader's mistakes
             are confusions between glyphs a pixel apart and they arrive "
            em { "confident" } ", so the abstentions are where a person is worth
             more than another pass of the decoder."
        }
        .cards {
            .card { .n { (fmt::count(waiting.max(0) as u64)) } .l { "waiting" } }
            .card { .n { (fmt::count(accepted.max(0) as u64)) } .l { "accepted" } }
            .card { .n { (fmt::count(rejected.max(0) as u64)) } .l { "rejected" } }
            @if !icons.is_empty() {
                a.card href="#icons" { .n { (fmt::count(icons.len() as u64)) } .l { "icons to approve" } }
            }
        }
        p.sub {
            "Accepting records the verdict and the corrected reading. It does
             not move the item pages on its own: the workstation pulls verdicts
             back with "
            code { "python3 ocr/verdicts.py" }
            ", appends them to "
            code { "pipeline/ocr_accepted.jsonl" }
            ", and the usual publish carries them here. So the dataset still has
             one source, and a verdict made on this site survives every publish
             — it lives in "
            code { "site.content" } ", which a publish cannot reach."
        }
        p.sub {
            "A row tagged " span.tag { "lore" } " is the item's Lore tab rather
             than its Description tab: one field, photographed separately, for
             an item the site usually already holds. Accepting one adds its
             lore to the reading on file instead of standing in for it, so an
             item can gain lore without any of its stats being re-photographed."
        }
        @if rejected > 0 {
            p.sub {
                a href="/admin/reviews/prompt" { "→ The fix-list for the rejections" }
                " — one block to paste at the reader, naming every window that
                  was declined and why."
            }
        }

        @if rows.is_empty() {
            (empty(if uploads_open {
                "Nothing is waiting. The reader posts here with `python3 ocr/push.py`."
            } else {
                "Nothing is waiting, and this server takes no uploads, so nothing can arrive."
            }))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Item" }
                        th { "Asked about" }
                        th { "Worst" }
                        th { "Crop" }
                        th { "From" }
                        th { "Waited" }
                    } }
                    tbody {
                        @for w in rows {
                            tr {
                                td {
                                    a href=(format!("/admin/reviews/{}", w.row.id)) {
                                        (w.reading.item())
                                    }
                                    // Both tabs of the Item Display window
                                    // print the item's name, so without this
                                    // a Lore tab is indistinguishable in this
                                    // column from a second reading of an item
                                    // already judged --- and reads like one
                                    // to reject.
                                    @if w.reading.lore_tab() {
                                        " " span.tag { "lore" }
                                    }
                                    @if !w.reading.edited.is_empty() {
                                        " " span.tag { "edited" }
                                    }
                                }
                                td {
                                    @if w.reading.needs_review.is_empty() {
                                        span.unknown { "nothing — sent for a second pair of eyes" }
                                    } @else {
                                        @for (i, f) in w.reading.needs_review.iter().enumerate() {
                                            @if i > 0 { ", " }
                                            span.bad { (f) }
                                        }
                                    }
                                }
                                td { (score(w.worst())) }
                                td { code.crop { (w.reading.crop) } }
                                td {
                                    @if w.reading.contributor.is_empty() {
                                        span.unknown { "—" }
                                    } @else { (w.reading.contributor) }
                                }
                                td { (ago(w.row.created, now)) }
                            }
                        }
                    }
                }
            }
        }

        // The matcher's answers for items that still have no icon. One click
        // takes the sprite, as on /admin/item-icons; a row below the bar
        // offers the runners-up beside it, and "choose…" opens the item's
        // own picker.
        @if !icons.is_empty() {
            h2 id="icons" { "Icons" }
            p.sub {
                (fmt::count(icons.len() as u64)) " items with no icon have a ranked crop, "
                (fmt::count(clear as u64)) " of them clear of the bar. Approving one "
                "gives the item its icon."
            }
            .wrap {
                table {
                    thead { tr { th { "Item" } th { "The matcher says" } th { "Window" } } }
                    tbody {
                        @for (row, s, url) in icons {
                            tr {
                                td { (item_link_known(&row.item)) }
                                td { (suggestion_cell(csrf, row, Some(s), "/admin/reviews#icons")) }
                                td {
                                    // The window itself, icon in its corner, so
                                    // the sprite can be checked against it at a
                                    // glance; a click opens it full size.
                                    @match url {
                                        Some(u) => a href=(u) {
                                            img src=(u) loading="lazy"
                                                style="max-width:220px;max-height:160px;object-fit:contain;object-position:top left"
                                                alt=(format!("the window {} was ranked off", row.item));
                                        },
                                        None => span.unknown title=(s.evidence) { "no picture on the site" },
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

/// One reading: the picture, and every field beside what the pixels said.
///
/// `shot` is the URL the crop is at, or `None` when the picture never
/// arrived. That case is rendered rather than hidden, because a reading with
/// no picture is one nobody can check and the page should say so instead of
/// looking like a reading somebody could judge.
/// One item tag as the review page needs it: the kind `/item-tags` knows it
/// by, the word a person reads, and whether this item carries it.
pub type Tag = (&'static str, &'static str, bool);

/// The spell a scroll teaches, and what the spell database says it does.
///
/// # Why the review page wants this
///
/// `Spell: Assiduous Vision` is a scroll, and its tooltip's Description is
/// the spell's own sentence --- word for word, as the two tables show:
///
/// ```text
/// item_facts  Shifts your vision to your target's eyes, as well as ...
/// spells      Shifts your vision to your target's eyes, as well as ...
/// ```
///
/// So for 443 items on this site there is a *known-correct* description
/// sitting in a table the review page can read, and until now a reviewer
/// looking at a mis-decoded one had to retype it. The site already knows
/// which spell a scroll teaches --- `spells::scroll_of` takes it off the name
/// and the item page has linked it for a long time --- and this puts the same
/// answer where the correction is being made.
///
/// # It is rendered, not raw
///
/// `description` here is what [`eqldb_core::spells::render_full`] produces,
/// which is what the spell's own page shows and what the client puts in the
/// tooltip: `%z` filled in as `0:01:00`, `#1` and `@1` as the slot's numbers.
/// The stored text is a template, and pasting a template into an item's
/// description would replace a bad reading with a wrong one.
///
/// A placeholder with no slot behind it survives that rendering on purpose,
/// so a description still showing `#3` is visibly one the site could not
/// fill. Said on the page rather than hidden, because it is the one case
/// where this should not be pasted.
pub struct Scroll {
    pub id: u32,
    pub spell: String,
    /// Rendered, with the placeholders filled.
    pub description: String,
}

impl Scroll {
    /// Whether the rendered text still holds a placeholder nothing filled.
    ///
    /// `render_full` leaves one exactly as written when its slot does not
    /// exist, which is the better failure --- but it means the text is not
    /// what the client would show, and it is not what belongs in the box.
    pub fn unfilled(&self) -> bool {
        self.description.contains('#')
            || self.description.contains('@')
            || self.description.contains('%')
    }
}

/// What the picker needs to know about this item's icon.
///
/// Two numbers rather than one, because "what the page draws" and "what a
/// person decided" are different questions and the form has to distinguish
/// them. An item can show a photographed icon that nobody has ever confirmed,
/// and the picker offering to *replace* that is right where offering to
/// *change your choice* would be a lie.
#[derive(Debug, Clone, Copy, Default)]
pub struct Icons {
    /// What the page draws today: a pick if there is one, otherwise the best
    /// thing anybody photographed. `None` for an item with no icon at all,
    /// which is most of what reaches this queue.
    pub on_file: Option<i64>,
    /// What somebody chose here, if anybody has.
    pub chosen: Option<i64>,
    /// How many sheets are installed, so the grid covers all of them and no
    /// more. Zero where the sheets are not deployed, and the picker then says
    /// so rather than rendering a wall of broken images.
    pub sheets: u32,
    /// What the matcher made of this crop, and how sure it was.
    ///
    /// Only shown when it is *not* sure enough to have been used: a certain
    /// match is written on accept and turns up as `chosen`, so repeating it
    /// here would be the page telling you twice. What is worth a person's
    /// attention is the other case --- a suggestion sitting below the bar,
    /// which today is invisible and therefore costs the icon entirely.
    pub suggested: Option<(i64, f64)>,
}

/// The matcher's ranking for this window, best first, as `(icon, score)`.
///
/// Passed beside [`Icons`] rather than inside it because it comes off the
/// reading and everything in `Icons` comes off the game store --- one is what
/// this photograph says and the other is what the site holds.
pub type IconRanking<'a> = &'a [(i64, f64)];

/// Choose which sprite this item shows, off the window in front of you.
///
/// # Why the site can pick at all
///
/// The window in the crop contains the item's own icon, so the answer is on
/// the page already --- somebody looking at it can see which sprite it is,
/// and until now had nowhere to say so. `item_icons` was written by importers
/// only, which meant an icon matched wrongly could be *seen* to be wrong on
/// this exact page and corrected nowhere.
///
/// # Why there is no ranked shortlist
///
/// `ocr/icons.py` ranks candidates by matching the crop against every sprite,
/// and that is the better control by a distance. It needs numpy, the 380
/// sheets indexed into memory (about nine seconds), and the crop's pixels ---
/// none of which the web process has or should acquire on a request. The
/// ranking belongs where the matcher already runs, and reaches here on the
/// reading rather than being recomputed. Until it does, this is the number
/// and the sheets, which is what the picker in `ocr/verify.html` had before
/// the matcher was wired into it.
///
/// # Why one image per sheet
///
/// 380 sheets hold 13,680 icons and a cell each would be 13,680 elements.
/// The sheets are drawn whole and lazily, and `pick.js` works out which cell
/// the pointer landed on from the same arithmetic `IconSlot` lays them out
/// with. Without script the number box still works and the sheets are still
/// pictures to read a position off, which is the fallback the rest of the
/// site holds to.
pub fn icon_picker(
    csrf: &Csrf,
    item: &str,
    icons: Icons,
    ranked: IconRanking<'_>,
    // Where the handler should send the browser once the pick is written, as
    // a whole URL. It used to be a review id this function pasted into
    // `/admin/reviews/{}`, which quietly made the picker a thing only the
    // review queue could draw --- and the review queue only ever holds items
    // somebody has photographed, so the 1,476 items with no window at all had
    // nowhere to be given an icon. The handler has always taken any `back`.
    back: &str,
) -> Markup {
    use eqldb_core::items::{FIRST_ICON, ICONS_PER_COLUMN, ICONS_PER_SHEET, ICON_PIXELS};
    let last = FIRST_ICON + icons.sheets * ICONS_PER_SHEET - 1;
    // Open where there is nothing on file, and addressable either way.
    //
    // A collapsed `<details>` most of the way down a long item page is a
    // control nobody finds: the worklist at `/admin/item-icons` sends people
    // here to choose an icon and the summary line they landed on said "Icon
    // none on file" in small grey text, so the page looked like it had no
    // picker at all. An item that already has one is a different case --- the
    // picker is then a correction rather than the errand, and staying folded
    // keeps it out of the way of reading the page.
    let unset = icons.chosen.is_none() && icons.on_file.is_none();
    html! {
        details.picker #icon open[unset] {
            summary {
                "Icon"
                " "
                @match (icons.chosen, icons.on_file) {
                    (Some(n), _) => span.sub { "chosen: " (n) },
                    (None, Some(n)) => span.sub { "from a photograph: " (n) },
                    (None, None) => span.sub { "none on file" },
                }
                // The matcher's guess, where it was not clear enough to
                // stand on its own. Said rather than used: below the bar it
                // is a place to start looking, and the person reading this
                // has the window open in front of them.
                @if let Some((n, score)) = icons.suggested {
                    " "
                    span.sub {
                        "· the matcher suggests " (n)
                        " (" (format!("{score:.2}")) ", not clear enough to use)"
                    }
                }
            }
            @if icons.sheets == 0 {
                p.sub {
                    "The icon sheets are not installed on this server, so there is
                     nothing to pick from. They live in "
                    code { "assets/items/" } "."
                }
            } @else {
                form.filters.iconpick method="post" action="/admin/item-icon" {
                    (csrf.field())
                    input type="hidden" name="item" value=(item);
                    input type="hidden" name="back" value=(back);
                    span.preview.icon data-preview {}
                    " "
                    label {
                        span.sub { "icon" }
                        " "
                        input type="number" name="icon" min=(FIRST_ICON) max=(last)
                              value=(icons.chosen.or(icons.on_file).map(|n| n.to_string())
                                          .unwrap_or_default())
                              data-icon-input
                              data-first=(FIRST_ICON)
                              data-px=(ICON_PIXELS)
                              data-percol=(ICONS_PER_COLUMN)
                              data-per=(ICONS_PER_SHEET);
                    }
                    " "
                    button type="submit" { "Use this icon" }
                    " "
                    // Clearing sends 0, which `pick_icon` refuses and the
                    // handler reads as "take the pick back" before it gets
                    // there. Only offered where there is a pick to take back:
                    // a button that un-picks nothing is a button that looks
                    // like it removes the photographed icon, which it cannot.
                    @if icons.chosen.is_some() {
                        button type="submit" name="icon" value="0" { "Clear the pick" }
                    }
                }
                // The matcher's own shortlist, which is the whole reason
                // the ranking travels. The top candidate is often not the
                // answer --- just under half the readings queued on 9
                // September matched below the bar --- and for those the
                // right sprite is usually a place or two down. Deciding
                // between a dozen is quick; hunting through 13,680 is not,
                // and that was the only offer before this.
                //
                // Each one submits the same form as the number box, so there
                // is one write and one place for it to be wrong.
                @if !ranked.is_empty() {
                    p.sub { "What the matcher ranked, best first:" }
                    .shortlist {
                        @for (n, score) in ranked.iter().take(12) {
                            form.pickone method="post" action="/admin/item-icon" {
                                (csrf.field())
                                input type="hidden" name="item" value=(item);
                                input type="hidden" name="back"
                                      value=(back);
                                input type="hidden" name="icon" value=(n);
                                button type="submit"
                                       title=(format!("icon {n} — {score:.4}")) {
                                    (super::item_icon(*n))
                                    span.sub { (format!("{score:.2}")) }
                                }
                            }
                        }
                    }
                }
                p.sub {
                    "Click a sheet where the icon is. "
                    (icons.sheets) " sheets, icons "
                    (FIRST_ICON) "–" (last) "."
                }
                .sheets data-sheets {
                    @for n in 1..=icons.sheets {
                        img.sheet src=(format!("/static/items/{n:03}.png"))
                            width="256" height="256" loading="lazy"
                            alt=(format!("icon sheet {n}"))
                            data-sheet=(n);
                    }
                }
                script { (maud::PreEscaped(PICK_JS)) }
            }
        }
    }
}

// Each argument is a separate thing the page shows; a struct holding them
// would be this signature under another name.
#[allow(clippy::too_many_arguments)]
pub fn review_one(
    csrf: &Csrf,
    row: &Content,
    reading: &Reading,
    shot: Option<&str>,
    // `icons` is the catalogue's picture and the picker's state; see
    // [`Icons`]. `tags` is empty where the item is not in the catalogue at
    // all: there is nothing for a tag to hang on, and drawing the buttons
    // would offer a write that fails.
    icons: Icons,
    tags: &[Tag],
    // The spell a `Spell:` or `Song:` scroll teaches, where the site knows
    // it. `None` for every other item, and for a scroll naming a spell this
    // site has never had --- 8 of 308 in the test data, per `scroll_of`.
    scroll: Option<&Scroll>,
    now: i64,
) -> Markup {
    let fields = reading.worst_first();
    let decided = row.state == State::Published || row.state == State::Rejected;
    // What the boxes can still change. A rejected reading is finished; a
    // published one can be *corrected* -- the edits become a new reading that
    // replaces it -- so its boxes stay open and only the buttons differ.
    let locked = row.state == State::Rejected;
    html! {
        h1 {
            // The catalogue's picture of the item, which is the fastest way
            // to tell that the window in the crop is the item it was filed
            // under. Absent for an item the site has never had an icon for.
            @if let Some(n) = icons.on_file { span.h1icon { (crate::views::item_icon(n)) } }
            (reading.item())
            @if reading.lore_tab() { " " span.tag { "Lore tab" } }
        }
        @if reading.lore_tab() {
            p.sub {
                "The item's Lore tab, which carries one field. Accepting it adds
                 that lore to the reading already on file for this item rather
                 than replacing it — the stats on the page come off the
                 Description tab, a different photograph, and are left alone.
                 Where the item has no reading at all, this becomes its first."
            }
        }
        p.sub {
            code.crop { (reading.crop) }
            " · read " (ago(reading.read_at.max(row.created), now)) " ago"
            @if !reading.contributor.is_empty() { " · from " (reading.contributor) }
            @if !reading.reader.is_empty() { " · reader " code { (reading.reader) } }
        }

        // Tagging the *item*, not the reading. A separate form because a
        // form cannot nest inside the review one below, and it posts to
        // `/item-tags` rather than growing a second meaning for this page's
        // own action: what is being said is "this item is faction turn-in",
        // which stays true whatever becomes of this photograph.
        //
        // Shown after a verdict as well as before. The reading is finished;
        // the item is not, and the moment somebody is looking at the picture
        // is the moment they can tell what it is for.
        @if !tags.is_empty() {
            form.filters.itemtags method="post" action="/admin/item-tags" {
                (csrf.field())
                span.sub { "Tags" }
                " "
                @for (kind, label, on) in tags {
                    button type="submit" name="tag" value=(kind)
                           class=(if *on { "on" } else { "" }) {
                        @if *on { "✓ " } (label)
                    }
                    " "
                }
                input type="hidden" name="item" value=(reading.item());
                // No `mark` field: every button in this form would send the
                // same hidden value, so each says which tag and the handler
                // toggles from what the item currently carries.
                input type="hidden" name="back" value=(format!("/admin/reviews/{}", row.id));
            }
        }

        (icon_picker(csrf, reading.item(), icons, &reading.icon_candidates,
                     &format!("/admin/reviews/{}", row.id)))

        // What the spell database says this scroll does.
        //
        // Above the form rather than inside it: this is not a field and
        // nothing here is submitted. It is the answer sheet --- the same
        // sentence, from a table that was never photographed --- placed
        // where somebody comparing it to the pixels can see both.
        @if let Some(sc) = scroll {
            section.scrolltext {
                h2 { "This scroll teaches " (super::spell_link(sc.id, &sc.spell)) }
                @if sc.description.is_empty() {
                    p.sub {
                        "The site has the spell and no description for it, so
                         there is nothing to check the reading against here."
                    }
                } @else {
                    p.sub {
                        "The client writes a scroll's Description straight off the
                         spell, so this is what the tooltip in the crop should say.
                         It came out of "
                        code { "game.spells" } ", not out of a photograph."
                    }
                    p.spelltext { (sc.description) }
                    @if sc.unfilled() {
                        p.note.bad {
                            strong { "Do not paste this one." }
                            " It still holds a placeholder the site could not fill —
                             a " code { "#1" } ", " code { "@1" } " or " code { "%z" }
                            " with no slot behind it — so it is a template rather
                             than this spell's sentence, and the client would have
                             shown a number where that is."
                        }
                    } @else if !locked {
                        p.fillrow {
                            // Straight into the box, and onto the clipboard,
                            // as two buttons: one gesture each. js/copy.js
                            // handles both attributes and is on every page.
                            button.copy type="button"
                                   data-into="f.description"
                                   data-fill=(sc.description)
                                   title="put this in the description box" {
                                "use this"
                            }
                            " "
                            button.copy type="button" data-copy=(sc.description)
                                   title="copy it to the clipboard" { "copy" }
                            " "
                            span.sub {
                                "\u{201c}use this\u{201d} replaces whatever is in the
                                 description box. Nothing is written until you press
                                 Accept or Save edits."
                            }
                        }
                    }
                }
            }
        }

        @match row.state {
            State::Published => p.verdict.good {
                strong { "Accepted." }
                " The workstation takes this with "
                code { "python3 ocr/verdicts.py" } "."
            },
            State::Rejected => p.verdict.bad {
                strong { "Rejected." }
                @if !row.note.is_empty() { " " (row.note) }
            },
            _ => {}
        }

        .reviewgrid {
            .shot {
                @match shot {
                    Some(url) => {
                        // Drawn at a multiple of its own size, and the choice
                        // is the reader's: a crop is 640px wide and the
                        // column was 416, so the page had been *shrinking*
                        // the one thing on it that has to be legible --- and
                        // shrinking it with nearest-neighbour, which drops
                        // whole pixel rows out of the glyphs this page exists
                        // to tell apart. Radios rather than script, because
                        // the page's CSP hashes every script it carries and
                        // a zoom control is not worth a hash.
                        //
                        // 1x by default, which is the crop as it was cut.
                        //
                        // 3x was tried first and is far too big to judge
                        // from: a window at 1920px is wider than the eye
                        // wants to travel between a value and the pixels it
                        // came off, which is the movement this layout exists
                        // to keep short. 2x was the answer to the column
                        // being narrower than the crop, and it is not any
                        // more --- the readout stopped competing for the
                        // width when a field became two rows, so the picture
                        // fits at its own size and enlarging it only pushes
                        // the fields further down the page. The control is
                        // still there for a window that will not resolve.
                        input type="radio" name="zoom" id="z1" class="z" checked;
                        input type="radio" name="zoom" id="z2" class="z";
                        input type="radio" name="zoom" id="z3" class="z";
                        .zoom {
                            span.sub { "size" }
                            label for="z1" { "1×" }
                            label for="z2" { "2×" }
                            label for="z3" { "3×" }
                        }
                        .shotwrap {
                            img src=(url)
                                alt=(format!("the window {} was read off", reading.item()));
                        }
                    },
                    None => p.sub {
                        span.unknown {
                            "The picture did not arrive with this reading, so there
                             is nothing here to check it against. Judging it would
                             be taking the reader's word for it, which is the one
                             thing this page exists not to do."
                        }
                    },
                }
            }

            .readout {
                form.review method="post" action=(format!("/admin/reviews/{}", row.id)) {
                    (csrf.field())
                    // Two rows to a field, not four columns to a row.
                    //
                    // The value and the pixels are the same sentence twice,
                    // and side by side each got half a narrow column: a
                    // description is 90 characters and the box showed about
                    // fifteen of them, so correcting one meant scrolling
                    // inside an input. Stacked, the box is the width of the
                    // readout and the raw text sits directly under it, which
                    // is also the comparison a reviewer is actually making —
                    // the eye moves down one line rather than across a
                    // column boundary.
                    .wrap {
                        table.fields {
                            thead { tr {
                                th { "Field" }
                                th { "Value, over what the pixels said" }
                                th.num { "Score" }
                            } }
                            @for f in &fields {
                                // A tbody per field, so the two rows are one
                                // group to CSS and the red edge on an
                                // abstained field marks both.
                                tbody.field.asked[f.asked] {
                                    tr.val {
                                        td.fname {
                                            (f.name)
                                            @if f.asked { " " span.bad title="the reader abstained on this" { "?" } }
                                            @if f.corrected() { " " span.tag { "edited" } }
                                        }
                                        td colspan="2" {
                                            @if let Some(pairs) =
                                                f.value.as_ref().and_then(stat_pairs)
                                            {
                                                (stat_rows(&f.name, &pairs, locked))
                                            } @else {
                                                input type="text"
                                                      name=(format!("f.{}", f.name))
                                                      value=(f.text())
                                                      disabled[locked]
                                                      autocomplete="off"
                                                      spellcheck="false";
                                            }
                                            @if f.corrected() {
                                                @if let Some(was) = &f.was {
                                                    .sub.was {
                                                        "the reader said "
                                                        code { (crate::views::review::one_line(was)) }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    tr.pixels {
                                        td.fname {}
                                        td.fraw {
                                            @if f.raw.is_empty() {
                                                span.unknown { "derived, not decoded" }
                                            } @else {
                                                // Copies the reader's text,
                                                // not the box's: the box may
                                                // already be half-corrected,
                                                // and what is worth pasting
                                                // is the untouched reading.
                                                // `data-copy` is the whole
                                                // contract with js/copy.js,
                                                // which every page already
                                                // carries.
                                                button.copy type="button"
                                                       data-copy=(f.raw)
                                                       title="copy what the reader read" { "copy" }
                                                " "
                                                code.raw { (f.raw) }
                                                @if let Some(l) = f.line { " " span.unknown { "line " (l) } }
                                            }
                                        }
                                        td.num { (score(f.score)) }
                                    }
                                }
                            }
                        }
                    }

                    @if !locked {
                        // A field the window has and the record does not. Every
                        // other row on this page corrects something that was
                        // read; this is the one that adds something that was
                        // missed, which is the other half of what a person can
                        // see and the parser cannot.
                        details.builder {
                            summary { "Add a field the reader missed" }
                            p.sub {
                                "The field's name as the bundle spells it —
                                 " code { "lore" } ", " code { "skill" } ",
                                 " code { "checkbox_label" } ". A list is typed
                                 comma-separated, and JSON is read as JSON. A
                                 " code { "stats" } " list the reader already
                                 found is edited row by row above; this is for
                                 a field it produced no value for at all."
                            }
                            .addrow {
                                input type="text" name="add.name" placeholder="field"
                                      autocomplete="off" spellcheck="false";
                                input type="text" name="add.value" placeholder="value"
                                      autocomplete="off" spellcheck="false";
                            }
                        }

                    }
                    @if row.state == State::Published {
                        .verdicts {
                            button.accept name="action" value="correct" { "Correct" }
                        }
                        p.sub {
                            strong { "Correct" } " makes the boxes above a new reading of
                             this window and accepts it. This one is stood down to a
                             draft rather than overwritten, so what was live before
                             stays on record."
                        }
                    }
                    @if !decided {
                        .verdicts {
                            button.accept name="action" value="accept" {
                                "Accept" }
                            button name="action" value="save" { "Save edits" }
                            .reject {
                                input type="text" name="why" placeholder="why it is wrong"
                                      autocomplete="off";
                                button.decline name="action" value="reject" { "Reject" }
                            }
                        }
                        p.sub {
                            strong { "Accept" } " keeps whatever is in the boxes above,
                             including your corrections. "
                            strong { "Reject" } " needs a reason, because the reason "
                            em { "is" } " the fix: it becomes the line the reader is
                             given to work from, and “wrong” is not a line anybody can act on."
                        }
                    }
                }

                @if decided && !reading.edited.is_empty() {
                    p.sub {
                        "Corrected before the verdict: "
                        @for (i, f) in reading.edited.iter().enumerate() {
                            @if i > 0 { ", " }
                            code { (f) }
                        }
                    }
                }
            }
        }

        @if let Some(diff) = onsite_block(reading) { (diff) }
        (lines_block(reading))

        @if row.state == State::Rejected {
            h2 { "For the reader" }
            p.sub {
                "Paste this where the reader is worked on. It names the window, what
                 was read off it, and what a person said was wrong — which is
                 everything needed to reproduce the misread from the crop that is
                 still on that machine."
            }
            pre.prompt { (fix_prompt(std::slice::from_ref(&(row, reading.clone())))) }
        }
    }
}

/// A `stats`-shaped value, as the pairs a person would type.
///
/// `stats` is the one field whose value is a list of objects, and the JSON
/// spelling of it --- `{"name":"HP","value":30}, {"name":"Mana","value":30}`
/// and ten more --- was being put in a single-line text box. Eighteen of the
/// thirty-four windows in the first real batch carried one, several with a
/// dozen entries, and a reviewer cannot check a number they cannot find.
///
/// `None` for anything that is not exactly a list of `{name, value}`, which
/// is what stops this from mangling a list the reader spells some other way:
/// an object carrying a third key is not a stat as far as this is concerned,
/// and it keeps the JSON box, which round-trips it faithfully.
///
/// An empty list is `None` too, deliberately: an empty array is not evidence
/// of a stat list, and `flags: []` would otherwise be drawn as one.
pub fn stat_pairs(v: &serde_json::Value) -> Option<Vec<(String, String)>> {
    let xs = v.as_array()?;
    if xs.is_empty() {
        return None;
    }
    let one = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    let mut out = Vec::with_capacity(xs.len());
    for x in xs {
        let o = x.as_object()?;
        if o.len() != 2 {
            return None;
        }
        out.push((one(o.get("name")?), one(o.get("value")?)));
    }
    Some(out)
}

/// One row per stat, name beside value.
///
/// The names are `s.<field>.<index>.name` and `.value` rather than
/// `f.<field>`, so the handler can tell "this field was edited as rows" from
/// "this field was edited as text" without guessing from the shape of what
/// came back. The blank row at the end is how a stat the reader missed gets
/// added; there is no delete button because emptying a row is what deleting
/// one means, and a button that did the same thing would be a second way to
/// say it.
fn stat_rows(field: &str, pairs: &[(String, String)], decided: bool) -> Markup {
    html! {
        .stats {
            @for (i, (name, value)) in pairs.iter().enumerate() {
                input.sname type="text" name=(format!("s.{field}.{i}.name"))
                      value=(name) disabled[decided]
                      autocomplete="off" spellcheck="false";
                input.sval type="text" name=(format!("s.{field}.{i}.value"))
                      value=(value) disabled[decided]
                      autocomplete="off" spellcheck="false";
            }
            @if !decided {
                @let n = pairs.len();
                input.sname type="text" name=(format!("s.{field}.{n}.name"))
                      placeholder="stat" autocomplete="off" spellcheck="false";
                input.sval type="text" name=(format!("s.{field}.{n}.value"))
                      placeholder="value" autocomplete="off" spellcheck="false";
            }
        }
    }
}

/// One value on a line, for showing what a field used to say.
pub fn one_line(v: &serde_json::Value) -> String {
    // The same reason the boxes are rows: `the reader said {"name":"HP",...}`
    // is not something a person can read at a glance either.
    if let Some(pairs) = stat_pairs(v) {
        return pairs
            .iter()
            .map(|(n, x)| format!("{n} {x}"))
            .collect::<Vec<_>>()
            .join(", ");
    }
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(xs) => xs
            .iter()
            .map(|x| match x {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

/// What the site is already serving for this item, as the reader computed it
/// at the moment the window was read.
///
/// Carried on the reading rather than recomputed here, and the page says so:
/// the comparison is against the bundle's field vocabulary, and a diff
/// computed now would be against a site this very reading may already have
/// changed.
fn onsite_block(reading: &Reading) -> Option<Markup> {
    let os = reading.onsite.as_ref()?;
    let differs = os.get("differs").and_then(|d| d.as_object());
    let known = os
        .get("known")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let err = os.get("error").and_then(|e| e.as_str());
    if err.is_none() && known && differs.map(|d| d.is_empty()).unwrap_or(true) {
        // Agrees field for field and the sender queued it anyway, which
        // means it carries something the site holds no value for. Nothing to
        // draw.
        return None;
    }
    // What was compared, where the sender narrowed it. Every other block on
    // this page is `ocr/onsite.py`'s, computed over the whole field
    // vocabulary, so silence here reads as "everything agreed except what is
    // listed" -- which for a Lore tab would be a claim about stats nothing
    // looked at.
    let only: Vec<&str> = os
        .get("only")
        .and_then(|o| o.as_array())
        .map(|a| a.iter().filter_map(|f| f.as_str()).collect())
        .unwrap_or_default();
    Some(html! {
        h2 { "Against the site" }
        @if !only.is_empty() {
            p.sub {
                span.unknown {
                    @if only.len() == 1 {
                        "Only " code { (only[0]) } " was compared."
                    } @else {
                        "Only "
                        @for (i, f) in only.iter().enumerate() {
                            @if i > 0 { ", " }
                            code { (f) }
                        }
                        " were compared."
                    }
                    " This window is one tab of the Item Display window and the
                     rest of the item comes off the other, which is a different
                     photograph — so nothing here says the fields not listed
                     agree, only that they were not looked at."
                }
            }
        }
        @match err {
            Some(e) => p.sub {
                span.unknown {
                    "The site went unanswered when this was read (" (e) "), so there
                     is no comparison. Silence is not agreement."
                }
            },
            None if !known => p.sub {
                "The site has never served this item. Every field here is new."
            },
            None => {
                @if let Some(d) = differs {
                    .wrap {
                        table {
                            thead { tr { th { "Field" } th { "On the site" } th { "This window" } } }
                            tbody {
                                @for (f, v) in d {
                                    tr {
                                        td { (f) }
                                        td {
                                            @if let Some(on) = v.get("on_file") {
                                                code { (one_line(on)) }
                                            }
                                        }
                                        td {
                                            @if let Some(now) = v.get("now") {
                                                code { (one_line(now)) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        @if os.get("untiered").and_then(serde_json::Value::as_bool).unwrap_or(false) {
            p.sub { "The site holds this item but has never seen it at this grade." }
        }
        @if let Some(a) = os.get("ambiguous").and_then(|a| a.as_array()).filter(|a| !a.is_empty()) {
            p.sub {
                span.unknown {
                    "Two items print this name ("
                    @for (i, id) in a.iter().enumerate() {
                        @if i > 0 { ", " }
                        (one_line(id))
                    }
                    "), so the site's page for it is the two merged. A field that
                     looks like agreement here may be the other item's."
                }
            }
        }
    })
}

/// Every decoded line with its score, closed by default.
///
/// The field table says a value is doubtful; this says where in the window
/// the doubt is. Kept behind a `<details>` because it is forty lines and is
/// wanted on the readings that are actually wrong, which is a minority.
fn lines_block(reading: &Reading) -> Markup {
    let lines = reading.lines.as_array().cloned().unwrap_or_default();
    html! {
        @if !lines.is_empty() {
            details.builder {
                summary { "The window as it was decoded (" (lines.len()) " lines)" }
                .wrap {
                    table {
                        thead { tr { th { "y" } th { "Colour" } th { "Text" } th { "Worst glyph" } } }
                        tbody {
                            @for l in &lines {
                                tr {
                                    td { (l.get("y").map(one_line).unwrap_or_default()) }
                                    td { (l.get("colour").map(one_line).unwrap_or_default()) }
                                    td { code.raw { (l.get("text").map(one_line).unwrap_or_default()) } }
                                    td { (score(l.get("worst").and_then(serde_json::Value::as_f64))) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The fix-list page: every rejection, as one block to hand to the reader.
pub fn review_prompt(rows: &[(&Content, Reading)]) -> Markup {
    html! {
        h1 { "The fix-list" }
        p.sub {
            "Every reading that was declined, as one block. Paste it where the
             item reader is worked on: each entry names the crop — which is
             still on that machine — what the parser read off it, what a person
             corrected, and why it was declined anyway."
        }
        p.sub {
            "A rejection is about the "
            em { "reader" } ", not the row. Nothing here is re-typed into the
             dataset; the window is read again once the reader can read it."
        }
        @if rows.is_empty() {
            (empty("Nothing has been rejected."))
        } @else {
            pre.prompt { (fix_prompt(rows)) }
        }
    }
}

/// The text of the fix-list.
///
/// Plain text and not JSON, because it is written to be read by something
/// that reads prose: it says what to do first, then gives one entry per
/// window with the evidence in the order somebody would want it — what the
/// pixels said, what the parser made of it, what a person said instead.
///
/// The crop path is relative to the reader's own tree (`crops/…`), which is
/// where the file is on the machine this will be pasted into. An absolute
/// path from this server would name a directory that does not exist there.
pub fn fix_prompt(rows: &[(&Content, Reading)]) -> String {
    let mut out = String::new();
    let one = rows.len() == 1;
    out.push_str(&format!(
        "{} reading{} from the item review queue on the site {} rejected.\n\
         Each is a window ocr/parse.py read and a person declined. Fix the\n\
         reader rather than the row: {} read again from the crop, which is\n\
         still in crops/ on this machine.\n\n",
        rows.len(),
        if one { "" } else { "s" },
        if one { "was" } else { "were" },
        if one { "it is" } else { "these windows are" }
    ));
    for (row, r) in rows {
        out.push_str(&format!("--- {}   ({})\n", r.crop, r.item()));
        if !row.note.trim().is_empty() {
            out.push_str(&format!("    why: {}\n", row.note.trim()));
        }
        out.push_str(&format!("    crop: crops/{}\n", r.crop));
        let fields = r.worst_first();
        let asked: Vec<&FieldRead> = fields.iter().filter(|f| f.asked || f.corrected()).collect();
        // The fields that were asked about or changed, and nothing else. A
        // dump of all twenty is a dump nobody reads; these are the ones the
        // rejection is about.
        if !asked.is_empty() {
            out.push_str("    the reader said:\n");
            for f in asked {
                let was = f.was.as_ref().map(one_line).unwrap_or_default();
                out.push_str(&format!(
                    "      {:<16} {}\n",
                    f.name,
                    if was.is_empty() {
                        "(nothing)".to_string()
                    } else {
                        format!("{was:?}")
                    }
                ));
                if !f.raw.is_empty() {
                    out.push_str(&format!(
                        "      {:<16} off the pixels: {:?}{}{}\n",
                        "",
                        f.raw,
                        f.score
                            .map(|s| format!("  score {s:.3}"))
                            .unwrap_or_default(),
                        f.line.map(|l| format!("  line {l}")).unwrap_or_default()
                    ));
                }
                if f.corrected() {
                    out.push_str(&format!(
                        "      {:<16} a person made it: {:?}\n",
                        "",
                        f.text()
                    ));
                }
            }
        }
        out.push('\n');
    }
    out.push_str(
        "For each one: read the crop, work out why the decoder landed where it\n\
         did, and fix that. A change that only makes these windows pass is not\n\
         a fix -- run the gold set afterwards (python3 ocr/gold_eval.py) so a\n\
         repair to one confusion is not a regression somewhere else.\n",
    );
    out
}

#[cfg(test)]
mod stat_shape_tests {
    use super::stat_pairs;

    /// The shape the reader actually produces.
    #[test]
    fn a_stat_list_is_recognised_and_read_out_in_order() {
        let v = serde_json::json!([
            {"name": "HP", "value": 30},
            {"name": "SV Magic", "value": 5}
        ]);
        assert_eq!(
            stat_pairs(&v),
            Some(vec![
                ("HP".to_string(), "30".to_string()),
                ("SV Magic".to_string(), "5".to_string()),
            ])
        );
    }

    /// Everything that is *not* a stat list keeps the JSON box, which is the
    /// only thing that round-trips an arbitrary value faithfully. An empty
    /// list is in here on purpose: `flags: []` is not evidence of a stat
    /// list, and drawing it as one would offer a stat editor on a field that
    /// has never held a stat.
    #[test]
    fn nothing_else_is_mistaken_for_one() {
        for v in [
            serde_json::json!([]),
            serde_json::json!(["Lore", "No Trade"]),
            serde_json::json!("Hand to Hand"),
            serde_json::json!(30),
            serde_json::json!({"name": "HP", "value": 30}),
            // A third key is a shape this editor would silently drop.
            serde_json::json!([{"name": "HP", "value": 30, "from": "aug"}]),
            serde_json::json!([{"name": "HP"}]),
            serde_json::json!([{"name": "HP", "value": 30}, "Lore"]),
        ] {
            assert_eq!(stat_pairs(&v), None, "took {v} for a stat list");
        }
    }

    /// A stat whose value is missing on one row does not make the whole list
    /// unreadable -- but a null reads as an empty box, not as "null".
    #[test]
    fn a_null_value_reads_as_an_empty_box() {
        let v = serde_json::json!([{"name": "Haste", "value": null}]);
        assert_eq!(
            stat_pairs(&v),
            Some(vec![("Haste".to_string(), String::new())])
        );
    }
}

#[cfg(test)]
mod review_page_tests {
    use super::*;
    use eqldb_core::site::content::{Content, Source, State};

    fn waiting_row() -> (Content, Reading) {
        let mut reading = Reading {
            crop: "ocr_004128_0.png".into(),
            record: serde_json::json!({
                "item": "Chestplate of the Dark Flame",
                "stats": [
                    {"name": "HP", "value": 30},
                    {"name": "SV Magic", "value": 5}
                ]
            }),
            ..Default::default()
        };
        reading.check().unwrap();
        let row = Content {
            id: "c1".into(),
            kind: "item".into(),
            key: "ocr_004128_0.png".into(),
            state: State::Review,
            payload: serde_json::json!({}),
            source: Source::Ocr,
            author_id: "a1".into(),
            created: 1_788_560_000,
            updated: 1_788_560_000,
            decider_id: String::new(),
            decided: 0,
            note: String::new(),
        };
        (row, reading)
    }

    /// Every stat gets its own pair of boxes, and the JSON box that used to
    /// hold all of them is gone. Both halves matter: two editors for one
    /// field would both submit, and the handler would take whichever it
    /// happened to read last.
    #[test]
    fn a_stat_list_is_drawn_as_rows_and_not_also_as_json() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        for want in [
            r#"name="s.stats.0.name""#,
            r#"value="HP""#,
            r#"name="s.stats.0.value""#,
            r#"name="s.stats.1.name""#,
            r#"value="SV Magic""#,
            // The blank row that adds one the reader missed.
            r#"name="s.stats.2.name""#,
        ] {
            assert!(html.contains(want), "missing {want}");
        }
        assert!(
            !html.contains(r#"name="f.stats""#),
            "the stat list is still being submitted as JSON as well"
        );
    }

    /// A rejected reading is read-only, rows included -- the boxes are still
    /// the readable spelling, they just cannot be typed into.
    ///
    /// Rejected and not Published: a published reading stays editable,
    /// because it can be corrected (see the test after this one).
    #[test]
    fn the_rows_are_disabled_once_a_verdict_is_in() {
        let (mut row, reading) = waiting_row();
        row.state = State::Rejected;
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(html.contains(r#"name="s.stats.0.name""#));
        assert!(html.contains("disabled"));
        // No blank row: there is nothing left to add to.
        assert!(
            !html.contains(r#"name="s.stats.2.name""#),
            "a decided reading offered an add row"
        );
    }

    /// A published reading is offered one thing, Correct, and its boxes are
    /// open for it.
    ///
    /// Asserted from both sides: the boxes and the add row are live, the
    /// button says `correct`, and none of the three buttons a waiting reading
    /// has is drawn -- Accept on a published row would be a second accept of
    /// the same row, and Reject would un-publish it with nothing to replace it.
    #[test]
    fn a_published_reading_is_offered_a_correction() {
        let (mut row, reading) = waiting_row();
        row.state = State::Published;
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            html.contains(r#"name="action" value="correct""#),
            "no Correct button: {html}"
        );
        assert!(
            !html.contains(r#"value="accept""#),
            "a published reading offered Accept"
        );
        assert!(
            !html.contains(r#"value="reject""#),
            "a published reading offered Reject"
        );
        assert!(
            !html.contains(r#"value="save""#),
            "a published reading offered Save"
        );
        assert!(
            !html.contains("disabled"),
            "a published reading's boxes are locked"
        );
        assert!(
            html.contains(r#"name="s.stats.2.name""#),
            "no add row on a published reading"
        );
        assert!(
            html.contains(r#"name="add.name""#),
            "no add-a-field box on a published reading"
        );
    }

    /// A field is two rows, and the raw text is under the box rather than
    /// beside it.
    ///
    /// The old layout gave a description an input a third of the readout
    /// wide, which is about fifteen characters of ninety. Both halves are
    /// asserted: the stacking is what buys the width, and the `colspan` is
    /// what makes the value cell take the rest of the table.
    #[test]
    fn a_field_is_drawn_as_two_rows_with_the_pixels_under_the_value() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            html.contains("<tbody class=\"field"),
            "a field is not its own tbody"
        );
        assert!(html.contains("class=\"val\""), "no value row");
        assert!(html.contains("class=\"pixels\""), "no pixels row");
        assert!(
            html.contains("colspan=\"2\""),
            "the value cell does not span the table"
        );
    }

    /// The copy button carries the reader's text, not the box's.
    ///
    /// What is worth pasting is the untouched reading: by the time somebody
    /// reaches for this the box may already be half-corrected, and copying
    /// that back over itself would be a no-op dressed as a shortcut.
    #[test]
    fn the_copy_button_carries_the_raw_reading() {
        let mut reading = Reading {
            crop: "c.png".into(),
            record: serde_json::json!({"item": "Chestplate of the Dark Flame"}),
            ..Default::default()
        };
        reading.fields = serde_json::json!({
            "item": {"value": "Chestplate of the Dark Flame",
                     "raw": "Chesfplate ot the Dark Flame", "score": 0.71, "line": 23}
        });
        reading.check().unwrap();
        let (row, _) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/s.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            html.contains(r#"data-copy="Chesfplate ot the Dark Flame""#),
            "the copy button does not carry the raw text: {html}"
        );
        // js/copy.js is on every page already, so the button needs no script
        // of its own. The page does carry one -- the icon picker's -- and
        // this fixture has no sheets, so it is not rendered here. The check
        // is that the copy button did not bring a second.
        assert!(
            !html.contains("<script"),
            "the copy button grew a script; js/copy.js already does this on every page"
        );
    }

    fn scroll_of(description: &str) -> Scroll {
        Scroll {
            id: 384,
            spell: "Assiduous Vision".into(),
            description: description.into(),
        }
    }

    /// A scroll's description arrives from a table, with one click to use it.
    ///
    /// `Spell: Assiduous Vision` is a scroll and its Description is the
    /// spell's own sentence, word for word --- so for 443 items on this site
    /// the correct text is sitting in `game.spells` and a reviewer looking at
    /// a mis-decoded one was retyping it.
    #[test]
    fn a_scroll_offers_the_spell_databases_own_words() {
        let (row, reading) = waiting_row();
        let text = "Shifts your vision to your target's eyes.";
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            Some(&scroll_of(text)),
            1_788_560_100,
        )
        .into_string();

        assert!(html.contains("This scroll teaches"), "{html}");
        assert!(html.contains("Assiduous Vision"), "{html}");
        assert!(
            html.contains(text),
            "the description is on the page: {html}"
        );
        // The two gestures, each on its own button: one fills the box, one
        // reaches the clipboard. `js/copy.js` reads both attributes.
        assert!(html.contains(r#"data-into="f.description""#), "{html}");
        assert!(html.contains(&format!(r#"data-fill="{text}""#)), "{html}");
        assert!(html.contains(&format!(r#"data-copy="{text}""#)), "{html}");
        // And still no script of its own.
        assert!(!html.contains("<script"), "{html}");

        // Every other item draws none of it.
        let plain = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(!plain.contains("This scroll teaches"), "{plain}");
        assert!(!plain.contains("data-into"), "{plain}");
    }

    /// A template is shown and refused, not offered.
    ///
    /// `render_full` leaves a placeholder exactly as written when its slot
    /// does not exist --- `Creeping Vision` renders as "see farther for %z"
    /// where the spell's own row has no duration to fill it with. Pasting
    /// that into an item's description replaces a bad reading with a wrong
    /// one, so the button is not drawn and the page says why.
    #[test]
    fn an_unfilled_placeholder_is_not_offered_for_pasting() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            Some(&scroll_of("Improves your visual range for %z.")),
            1_788_560_100,
        )
        .into_string();
        assert!(html.contains("Do not paste this one"), "{html}");
        assert!(
            !html.contains("data-into"),
            "no fill button on a template: {html}"
        );
        // The text is still shown --- a reviewer can see what the site has,
        // and that it is not what the client would print.
        assert!(html.contains("Improves your visual range"), "{html}");
    }

    /// A decided reading is read-only, and that includes the fill button.
    ///
    /// Its boxes are drawn `disabled`, so a button that writes into one would
    /// be an offer the page cannot honour. `js/copy.js` refuses a disabled
    /// box as well, which is the second half of the same rule; this is the
    /// half that does not need a browser to hold.
    #[test]
    fn a_decided_reading_is_not_offered_the_fill_button() {
        let (mut row, reading) = waiting_row();
        row.state = State::Rejected;
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            Some(&scroll_of("Shifts your vision.")),
            1_788_560_100,
        )
        .into_string();
        assert!(html.contains("This scroll teaches"), "still shown: {html}");
        assert!(!html.contains("data-into"), "{html}");
        assert!(
            !html.contains("data-copy=\"Shifts your vision.\""),
            "{html}"
        );
    }

    /// The item's icon is drawn beside its name where the catalogue has one,
    /// and nothing is drawn where it does not.
    #[test]
    fn the_icon_is_drawn_only_when_there_is_one() {
        let (row, reading) = waiting_row();
        let without = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            !without.contains("h1icon"),
            "an icon was drawn for an item with none"
        );
        let with = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons {
                on_file: Some(838),
                ..Icons::default()
            },
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            with.contains("h1icon"),
            "no icon was drawn for an item that has one"
        );
    }

    /// The tags post to `/item-tags`, say which tag, and show what is set.
    ///
    /// They are about the *item*, so they stay on the page after a verdict:
    /// the reading is finished and the item is not, and the moment somebody
    /// is looking at the picture is the moment they can tell what it is for.
    #[test]
    fn the_item_tags_are_offered_and_show_their_state() {
        let (mut row, reading) = waiting_row();
        let tags: &[Tag] = &[
            ("cash-loot", "Cash loot", false),
            ("tradeskill", "Tradeskill", true),
            ("faction", "Faction", false),
        ];
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            tags,
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            html.contains(r#"action="/admin/item-tags""#),
            "the tags post nowhere"
        );
        assert!(
            html.contains(r#"name="tag" value="tradeskill""#),
            "no tradeskill button"
        );
        assert!(
            html.contains(r#"class="on""#),
            "the set tag is not marked as set"
        );
        assert!(
            html.contains(r#"name="back" value="/admin/reviews/c1""#),
            "no way back to this page"
        );
        // A decided reading still offers them.
        row.state = State::Published;
        let after = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            tags,
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            after.contains(r#"action="/admin/item-tags""#),
            "tags vanished after a verdict"
        );
    }

    /// An item the catalogue has never heard of gets no buttons: there is
    /// nothing for a tag to hang on, and `mark_item_tag` would refuse it.
    #[test]
    fn an_unknown_item_is_offered_no_tags() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            !html.contains(r#"action="/admin/item-tags""#),
            "tags offered for an unknown item"
        );
    }

    /// Turning the zoom up must not be able to move the layout.
    ///
    /// The first version of this sized the crop's column with `max-content`,
    /// which is the *zoomed* picture's width: at 3x the track went to 1920px
    /// whatever `max-width` the panel inside it carried, the readout was
    /// pushed off the side, and the page scrolled horizontally. It read as
    /// the page being broken rather than as the picture being large, which is
    /// what it was reported as.
    ///
    /// So: the column takes its width from the viewport, and the panel
    /// scrolls inside itself. Both halves are the fix and either alone is not.
    #[test]
    fn the_zoom_cannot_resize_the_layout() {
        // The declarations, not the rule blocks: the blocks carry comments
        // saying what `max-content` did here, and the first spelling of this
        // test failed on its own explanation.
        let css = crate::style::css();
        let decl = |sheet: &str, prop: &str| -> String {
            let at = sheet
                .find(prop)
                .unwrap_or_else(|| panic!("no {prop} declaration"));
            let end = sheet[at..].find(';').expect("its semicolon") + at;
            sheet[at..=end].to_string()
        };
        let at = css.find(".reviewgrid {").expect("the review grid rule");
        let cols = decl(&css[at..], "grid-template-columns:");
        assert!(
            !cols.contains("max-content"),
            "the crop's column is sized by the crop again: {cols}"
        );
        assert!(
            cols.contains("vw"),
            "the column is not sized by the viewport: {cols}"
        );

        let at = css
            .find(".reviewgrid .shot {")
            .expect("the crop panel rule");
        let panel = &css[at..at + css[at..].find('}').expect("its closing brace")];
        assert!(
            panel.contains("overflow: auto;"),
            "the crop panel does not scroll, so a zoomed picture has to grow: {panel}"
        );
    }

    /// The sheet the page links is the sheet the server would hand back.
    ///
    /// `/static/*` carries a day of `max-age` from the proxy, so a rule added
    /// today reaches a reader who was here yesterday only if the URL moved.
    /// The failure is silent and looks like the deploy not having happened:
    /// new markup, old rules.
    #[test]
    fn the_stylesheet_url_moves_with_the_stylesheet() {
        use sha2::{Digest, Sha256};
        let url = crate::style::css_url();
        let want =
            eqldb_core::hex(&Sha256::digest(crate::style::css().as_bytes()))[..8].to_string();
        assert!(
            url.ends_with(&want),
            "{url} does not name the sheet it links"
        );

        // The head, which is where the link actually is: asserting this
        // against `review_one` -- which renders a body -- would pass whatever
        // the head said, which is how the first draft of this test read.
        let sections = crate::views::Present::default();
        let chrome = crate::views::Chrome {
            section: "",
            sections: &sections,
        };
        let head = crate::views::layout("t", &chrome, None, maud::html! {}).into_string();
        assert!(head.contains(url), "the head does not link {url}");
        assert!(
            !head.contains(r#"href="/static/app.css""#),
            "an unversioned stylesheet link is still in the head"
        );
    }

    /// The crop is drawn at its own size unless the reviewer says otherwise.
    ///
    /// It was 2x, which answered a column narrower than the picture. The
    /// readout stopped competing for that width when a field became two rows,
    /// so the crop fits as cut and enlarging it only pushes the fields down
    /// the page. Not 3x either: that was the first default and it is wider
    /// than the eye wants to travel between a value and the pixels it came
    /// off.
    #[test]
    fn the_crop_carries_a_zoom_and_starts_at_one() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        // The whole tag, not "the page says `checked` somewhere": the first
        // spelling of this test passed with the default moved back to 1x,
        // because *some* radio is always checked.
        let tag = |id: &str| -> String {
            let at = html
                .find(&format!(r#"id="{id}""#))
                .unwrap_or_else(|| panic!("no {id} control"));
            let open = html[..at].rfind('<').expect("an opening bracket");
            let close = html[at..].find('>').expect("a closing bracket") + at;
            html[open..=close].to_string()
        };
        assert!(
            tag("z1").contains("checked"),
            "1x is not the default: {}",
            tag("z1")
        );
        for id in ["z2", "z3"] {
            assert!(
                !tag(id).contains("checked"),
                "{id} is checked as well: {}",
                tag(id)
            );
        }
        // The rule that does the work lives in the sheet, so it is checked
        // there rather than guessed at from the markup.
        assert!(
            crate::style::css().contains("#z3:checked ~ .shotwrap img { zoom: 3; }"),
            "the sheet has no rule for the 3x control the page renders"
        );
    }

    /// The shortlist is drawn, in the matcher's order, in front of the grid.
    ///
    /// The whole value of carrying the ranking is these twelve buttons. If
    /// they do not render, a reading whose match sits below the bar is back
    /// to a number box and 380 sheets --- which is where 105 of the 217
    /// readings queued on 9 September were, and is invisible from the
    /// outside because the page still looks complete.
    #[test]
    fn the_matchers_shortlist_is_offered_before_the_sheet_grid() {
        let (row, mut reading) = waiting_row();
        reading.icon = Some(886);
        reading.icon_score = 0.7;
        reading.icon_gap = 0.01;
        reading.icon_candidates = vec![(886, 0.7014), (3802, 0.6981), (517, 0.6602)];
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            Some("/shot.png"),
            Icons {
                on_file: None,
                chosen: None,
                sheets: 2,
                suggested: Some((886, 0.7)),
            },
            &[],
            None,
            1_788_560_100,
        )
        .into_string();

        let list = html.find("shortlist").expect("no shortlist on the page");
        let grid = html.find("data-sheets").expect("no sheet grid on the page");
        assert!(
            list < grid,
            "the shortlist is drawn after the grid it is meant to spare you"
        );
        // One submittable form per candidate, carrying the number, so a
        // click is a write and needs no script.
        for n in [886, 3802, 517] {
            assert!(
                html.contains(&format!(r#"name="icon" value="{n}""#)),
                "candidate {n} is ranked and has no button"
            );
        }
        // And in the matcher's order, which is the only thing that makes a
        // shortlist quicker than a grid.
        let at = |n: i64| html.find(&format!(r#"name="icon" value="{n}""#)).unwrap();
        assert!(
            at(886) < at(3802) && at(3802) < at(517),
            "the ranking was not kept"
        );

        // A reading from before the matcher travelled draws none of it,
        // rather than an empty box where the answer should be.
        let (row2, plain) = waiting_row();
        let bare = review_one(
            &Csrf(Some("t")),
            &row2,
            &plain,
            Some("/shot.png"),
            Icons {
                on_file: None,
                chosen: None,
                sheets: 2,
                suggested: None,
            },
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(
            !bare.contains("shortlist"),
            "an empty ranking still drew a shortlist"
        );
    }

    /// The picker offers every installed sheet and no more.
    ///
    /// A grid that offers a sheet the server does not have is 36 icons
    /// somebody can choose and nobody can see, and the failure is invisible
    /// from here -- the pick saves, the page draws a blank square.
    #[test]
    fn the_picker_covers_the_sheets_that_are_installed() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons {
                on_file: None,
                chosen: None,
                sheets: 3,
                suggested: None,
            },
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        for n in ["001.png", "002.png", "003.png"] {
            assert!(html.contains(n), "sheet {n} is installed and not offered");
        }
        assert!(
            !html.contains("004.png"),
            "a sheet that is not installed was offered"
        );
        // 500 + 3 * 36 - 1
        assert!(
            html.contains("max=\"607\""),
            "the number box lets somebody type past the last icon"
        );
    }

    /// Folded is invisible when the picker is the errand.
    ///
    /// `/admin/item-icons` sends people to the item page to choose an icon,
    /// and what they landed on was a grey summary line partway down a long
    /// page --- so the page read as having no picker at all. An item that
    /// already has an icon is the other case: there the picker is a
    /// correction, and staying folded keeps it out of the way.
    #[test]
    fn the_picker_is_open_when_there_is_nothing_on_file() {
        let (row, reading) = waiting_row();
        let shot = |i: Icons| {
            review_one(
                &Csrf(Some("t")),
                &row,
                &reading,
                None,
                i,
                &[],
                None,
                1_788_560_100,
            )
            .into_string()
        };
        let none = shot(Icons {
            on_file: None,
            chosen: None,
            sheets: 2,
            suggested: None,
        });
        assert!(
            none.contains("<details class=\"picker\" id=\"icon\" open>"),
            "{none}"
        );

        for have in [
            Icons {
                on_file: Some(838),
                chosen: None,
                sheets: 2,
                suggested: None,
            },
            Icons {
                on_file: None,
                chosen: Some(838),
                sheets: 2,
                suggested: None,
            },
        ] {
            let html = shot(have);
            assert!(
                html.contains("id=\"icon\""),
                "the picker is not addressable"
            );
            assert!(
                !html.contains("open>"),
                "an item that has an icon opened the picker anyway"
            );
        }
    }

    /// Told apart on the page, because they are different claims.
    #[test]
    fn the_picker_says_whether_the_icon_was_chosen_or_photographed() {
        let (row, reading) = waiting_row();
        let shot = |i: Icons| {
            review_one(
                &Csrf(Some("t")),
                &row,
                &reading,
                None,
                i,
                &[],
                None,
                1_788_560_100,
            )
            .into_string()
        };
        let photo = shot(Icons {
            on_file: Some(838),
            chosen: None,
            sheets: 1,
            suggested: None,
        });
        assert!(
            photo.contains("from a photograph"),
            "an unconfirmed icon claimed to be a choice"
        );
        assert!(
            !photo.contains("Clear the pick"),
            "offered to clear a pick that does not exist, which reads as removing the photograph"
        );

        let picked = shot(Icons {
            on_file: Some(838),
            chosen: Some(838),
            sheets: 1,
            suggested: None,
        });
        assert!(picked.contains("chosen: 838"));
        assert!(picked.contains("Clear the pick"));

        let none = shot(Icons::default());
        assert!(none.contains("none on file"));
    }

    /// A server without the sheets says so instead of drawing 380 broken images.
    #[test]
    fn the_picker_refuses_to_draw_sheets_it_does_not_have() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons::default(),
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        assert!(html.contains("not installed on this server"));
        assert!(
            !html.contains("/static/items/"),
            "a sheet was offered with none on disk"
        );
        assert!(
            !html.contains("action=\"/item-icon\""),
            "a form was offered that cannot be honoured"
        );
    }

    /// `pick.js` runs the client's own layout arithmetic backwards, and gets
    /// the four numbers off the page rather than repeating them. If the
    /// attributes stop being emitted the script silently picks the wrong
    /// cell, which is a wrong icon and not an error.
    #[test]
    fn the_script_is_given_the_geometry_it_needs() {
        let (row, reading) = waiting_row();
        let html = review_one(
            &Csrf(Some("t")),
            &row,
            &reading,
            None,
            Icons {
                on_file: None,
                chosen: None,
                sheets: 2,
                suggested: None,
            },
            &[],
            None,
            1_788_560_100,
        )
        .into_string();
        for a in [
            "data-first=\"500\"",
            "data-px=\"40\"",
            "data-percol=\"6\"",
            "data-per=\"36\"",
        ] {
            assert!(html.contains(a), "the picker did not tell its script {a}");
        }
        for a in [
            "data-icon-input",
            "data-preview",
            "data-sheets",
            "data-sheet=\"1\"",
        ] {
            assert!(
                html.contains(a),
                "pick.js reaches for {a} and the page has none"
            );
        }
        assert!(
            html.contains(crate::views::PICK_JS),
            "the picker rendered without its script"
        );
    }
}

/// The "Against the site" block, which is the half of the page that says a
/// window is an *addition* to an item rather than a rival reading of it.
#[cfg(test)]
mod onsite_tests {
    use super::*;
    use serde_json::json;

    fn with(onsite: serde_json::Value) -> Reading {
        Reading {
            record: json!({"item": "Ancient Rock", "tab": "Lore", "lore": "Ancient earth"}),
            onsite: Some(onsite),
            ..Default::default()
        }
    }

    /// What `eqlparserd` sends for a Lore window: the site's lore beside this
    /// window's, with the site's side empty. This is the whole point --- a
    /// reviewer can see that accepting adds a field rather than replacing a
    /// reading.
    #[test]
    fn a_lore_window_draws_the_field_it_would_add() {
        let m = onsite_block(&with(json!({
            "known": true, "only": ["lore"],
            "differs": {"lore": {"on_file": "", "now": "Ancient earth"}}
        })))
        .expect("a block")
        .into_string();
        assert!(m.contains("Against the site"));
        assert!(
            m.contains("Ancient earth"),
            "the lore this window would add"
        );
        assert!(m.contains("Only "), "and that only that field was compared");
        assert!(m.contains("<code>lore</code>"));
    }

    /// The caveat is the reason `only` exists. Without it the block reads the
    /// way every other block on this page does --- computed over the whole
    /// field vocabulary --- so one difference listed and nothing else said
    /// means "the rest agreed". For a Lore tab the rest was never looked at:
    /// it comes off the Description tab, a different photograph.
    #[test]
    fn a_block_without_only_makes_no_claim_about_what_was_compared() {
        let m = onsite_block(&with(json!({
            "known": true,
            "differs": {"slot": {"on_file": "Neck", "now": "Ear"}}
        })))
        .expect("a block")
        .into_string();
        assert!(!m.contains("Only "), "ocr/onsite.py compared everything");
    }

    /// A Lore tab whose text did not decode still has to draw, because it is
    /// the window most in need of a person. `differs` carrying an empty `now`
    /// is what keeps it off `onsite_block`'s nothing-to-draw path.
    #[test]
    fn a_lore_window_that_did_not_decode_still_draws_its_caveat() {
        let m = onsite_block(&with(json!({
            "known": true, "only": ["lore"],
            "differs": {"lore": {"on_file": "", "now": ""}}
        })))
        .expect("a block")
        .into_string();
        assert!(m.contains("Only "));
    }

    /// And the path that must stay quiet: agreed field for field, nothing
    /// narrowed, nothing to say.
    #[test]
    fn a_reading_that_agrees_draws_nothing() {
        assert!(onsite_block(&with(json!({"known": true, "differs": {}}))).is_none());
    }
}
