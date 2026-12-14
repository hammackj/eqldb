//! Patches: the list, a patch's notes, and the files a patch changed.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// What tells two patches on the same day apart.
///
/// A label is dated by convention -- `2026-08-25-post-patch-2` -- so the part
/// after the date is the distinguishing half, and the only part worth showing
/// beside a date the reader is already looking at. A label that does not
/// follow the convention is shown whole rather than guessed at.
pub(crate) fn patch_tail<'a>(label: &'a str, date: &str) -> &'a str {
    label
        .strip_prefix(date)
        .map(|rest| rest.trim_start_matches('-'))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(label)
}

/// The dates that more than one patch on this page shares.
///
/// Worked out from what is being drawn rather than asked of the database: a
/// table disambiguates against the rows beside it, and two patches a reader
/// cannot see at once do not need telling apart.
pub(crate) fn repeated_dates<'a>(
    dates: impl Iterator<Item = &'a str>,
) -> std::collections::HashSet<&'a str> {
    let mut seen = std::collections::HashSet::new();
    let mut twice = std::collections::HashSet::new();
    for d in dates {
        if !seen.insert(d) {
            twice.insert(d);
        }
    }
    twice
}

/// A link to one patch.
///
/// Addressed by label, always. Two patches landed on 2026-08-25 and the date
/// stopped being an address that day; the label is the primary key and has
/// been the thing `/patch/{...}` resolves all along.
pub(crate) fn patch_link(label: &str, date: &str, ambiguous: bool) -> Markup {
    html! {
        a href=(format!("/patch/{}", enc(label))) {
            (date)
            @if ambiguous { " " span.unknown { "(" (patch_tail(label, date)) ")" } }
        }
    }
}

/// One patch.
/// Every patch, as a section index.
///
/// The front page has carried this list at its foot since patches were first
/// recorded, and that stays — it is the answer to "what changed lately", which
/// is a front-page question. This is the answer to "what has this site ever
/// compared", which is a different one, and it is the address a reader guesses:
/// `patches` is named in `EQLDB_SECTIONS` beside eleven other sections and was
/// the only one whose name was not also a page.
///
/// It says more than the footer does. A patch here is not a set of notes
/// somebody published — it is a comparison of two copies of the client, taken
/// before and after, so the columns are the four kinds of thing that
/// comparison can see. Strings and achievements are in it because a patch that
/// moved no spell at all can still have renamed a skill, and the footer's five
/// columns would show that patch as five zeroes.
pub fn patches(rows: &[eqldb_core::store::PatchSummary]) -> Markup {
    // Summed from the counts the store returned. This used to add up the
    // lengths of vectors the store had filled row by row — which is what made
    // a page of six numbers per patch read five tables per patch.
    let spells: usize = rows.iter().map(|p| p.spells()).sum();
    let strings: usize = rows.iter().map(|p| p.strings).sum();
    let achievements: usize = rows.iter().map(|p| p.achievements).sum();
    let files: usize = rows.iter().map(|p| p.files()).sum();

    html! {
        h1 { "Patches" }
        p.sub {
            // Two numbers, because every column below is a diff and not
            // every row has one. The patches that predate the client
            // snapshots are here for their announcements; saying "8 patches
            // compared" over three rows nobody compared is the same lie the
            // zeroes in their columns would tell.
            @let compared = rows.iter().filter(|p| p.compared).count();
            (rows.len()) " patch" @if rows.len() != 1 { "es" }
            @if compared != rows.len() {
                ", " (compared) " of them compared against a client snapshot"
            } @else { " compared" }
        }

        @if rows.is_empty() {
            (empty("No patch has been compared yet. A patch appears here once two                     copies of the client, taken either side of it, have been read                     and diffed."))
        } @else {
            .wrap {
                table {
                    thead {
                        tr {
                            th { "Patch" }
                            th { "Client" }
                            th.num { "Spells" }
                            th.num { "Strings" }
                            th.num { "Achievements" }
                            th.num { "Files" }
                        }
                    }
                    tbody {
                        // The same disambiguation the front page does: two
                        // patches landed on 2026-08-25, and a row reading
                        // only the date could be either of them.
                        @let twice = repeated_dates(rows.iter().map(|p| p.date.as_str()));
                        @for p in rows {
                            tr {
                                td {
                                    (patch_link(&p.label, &p.date,
                                                twice.contains(p.date.as_str())))
                                }
                                // What the game called it, where somebody
                                // wrote it down. Most rows have nothing here
                                // and say so rather than leaving a gap.
                                td {
                                    @if p.name.is_empty() { span.unknown { "—" } }
                                    @else { (p.name) }
                                    // Why this row's counts are all dashes.
                                    // Without it the row reads as a patch
                                    // that moved nothing, which is the one
                                    // thing it does not say.
                                    @if !p.compared {
                                        " " span.unknown
                                            title="no client snapshot either side of this patch, so nothing was compared"
                                            { "not compared" }
                                    }
                                    // Says which rows are worth opening. The
                                    // counts beside it are the diff; this is
                                    // the only column that means somebody
                                    // wrote something.
                                    @if p.has_notes {
                                        " " span.tag title="this patch has an announcement" { "notes" }
                                    }
                                }
                                (patch_count(p.spells()))
                                (patch_count(p.strings))
                                (patch_count(p.achievements))
                                (patch_count(p.files()))
                            }
                        }
                    }
                    tfoot {
                        tr {
                            td colspan="2" { "Total" }
                            td.num { (spells) }
                            td.num { (strings) }
                            td.num { (achievements) }
                            td.num { (files) }
                        }
                    }
                }
            }

            h2 { "What a patch here is" }
            p {
                @if rows.iter().any(|p| !p.compared) {
                    "Two different things, and the difference is worth knowing. \
                     Most of these are"
                } @else {
                    "Not the notes the game published. Each of these is"
                }
                " a comparison of two copies of the client, \
                 taken before and after, read by "
                code { "tools/diff-client.py" }
                ". So a column counts what that comparison could see, and a \
                 patch that changed something the client does not keep in a \
                 file — a server-side rate, a loot table — is a row of zeroes \
                 here and was still a patch."
            }
            // Only where there is one. A paragraph explaining a mark that
            // appears nowhere on the page is furniture, and on a list where
            // every row was compared the first paragraph is the whole answer.
            @if rows.iter().any(|p| !p.compared) {
                p {
                    "The rest are marked " span.unknown { "not compared" }
                    ". Those happened before anybody here was keeping client \
                     snapshots, so there is nothing to diff and never will be: \
                     they are on file for the announcement the game published, \
                     which is on each one's own page and is the whole of what \
                     this site knows about them."
                }
            }
            dl.rulesets {
                dt { "Spells" }
                dd { "Added, removed, or a field that moved, out of " code { "spells_us.txt" }
                     ". Each one is linked from the patch's own page, and each \
                      spell page carries the other half of the same history." }
                dt { "Strings" }
                dd { "The client's own wording, out of " code { "eqstr_us.txt" }
                     " and the database strings. Every skill name is in there, \
                      so a rename here is a rename on this site." }
                dt { "Achievements" }
                dd { "What the client's achievement table gained, lost or \
                      changed. That table is not the list of what this game \
                      gives — the window is — so a name here does not always \
                      have a page." }
                dt { "Files" }
                dd { "How many files moved, which answers whether it was a big \
                      patch. Which files, where the names were kept, is on the \
                      patch's own page: an " code { ".eqg" } " is zone art, \
                      " code { "eqgame.exe" } " alone is a client fix nothing \
                      here can see." }
            }
        }
    }
}

/// One count in the index, with nothing printed as nothing.
///
/// A column of zeroes reads as a column of data at a glance, and most rows
/// are zero in most columns — three of the four are usually empty. The dash
/// is the same one the tables elsewhere use for a fact that is absent rather
/// than nil.
pub(crate) fn patch_count(n: usize) -> Markup {
    html! {
        td.num {
            @if n == 0 { span.unknown { "—" } } @else { (n) }
        }
    }
}

/// A patch announcement, rendered as the prose it is.
///
/// Deliberately not Markdown. The text arrives as whatever the game published
/// and somebody pasted, and a full parser on that field would mean a stray
/// underscore in a spell name turning half a paragraph into emphasis --- which
/// is a corruption that reads as a formatting choice. Two rules instead, both
/// of which are true of every patch note anybody actually writes:
///
/// * a blank line starts a paragraph;
/// * a line beginning `-` or `*` is a bullet, and a run of them is a list.
///
/// Everything else is text, escaped by maud on the way out, so an announcement
/// containing `<b>` shows `<b>`.
pub(crate) fn patch_notes(text: &str) -> Markup {
    // Grouped first so a run of bullets becomes one list rather than one list
    // per line. `Block` is the shape of a patch note and not a document model.
    enum Block {
        Para(Vec<String>),
        List(Vec<String>),
    }
    let mut blocks: Vec<Block> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            // A blank line ends whatever was open. Ending rather than
            // starting, so trailing blank lines add nothing.
            if blocks.last().is_some() {
                blocks.push(Block::Para(Vec::new()));
            }
            continue;
        }
        let bullet = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
        match (bullet, blocks.last_mut()) {
            (Some(item), Some(Block::List(items))) => items.push(item.trim().to_string()),
            (Some(item), _) => blocks.push(Block::List(vec![item.trim().to_string()])),
            (None, Some(Block::Para(lines))) if !lines.is_empty() => lines.push(t.to_string()),
            (None, _) => blocks.push(Block::Para(vec![t.to_string()])),
        }
    }
    html! {
        @for b in &blocks {
            @match b {
                Block::Para(lines) if !lines.is_empty() => p { (lines.join(" ")) },
                Block::List(items) => ul {
                    @for it in items { li { (it) } }
                },
                // The empty paragraph a blank line pushed, which exists only
                // to break the run above it.
                Block::Para(_) => {}
            }
        }
    }
}

/// A group of renders on a patch page: `(url, title, note)` each. A wide
/// group is zones, drawn 16:9 and two to a row.
pub struct MediaGroup {
    pub title: String,
    pub wide: bool,
    pub items: Vec<(String, String, String)>,
}

/// One zone's placed objects across a patch, from the patch's
/// `zone-objects.json`: counts on each side, and every model whose count
/// moved as `(model, before, after)`.
pub struct ZoneObjects {
    /// The zone's display name where the database knows its short name, and
    /// the short name where it does not.
    pub zone: String,
    /// Whether it has a page. A zone nobody has logged in has none, and on
    /// 4 Nov 2026 that was Nektropos itself.
    pub linked: bool,
    pub before: Option<u32>,
    pub after: Option<u32>,
    pub models: Vec<(String, u32, u32)>,
}

/// What a patch did inside one file, from `assets/patch-media/<label>/files.json`
/// (`tools/patch-files.py`): its size either side and a sentence or two.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct FileDetail {
    pub path: String,
    #[serde(default)]
    pub size_before: Option<u64>,
    #[serde(default)]
    pub size_after: Option<u64>,
    #[serde(default)]
    pub said: Vec<String>,
    /// A binary's readable strings either side: what the game will now say
    /// that no text table carries. "You must own Rulers of Kunark to
    /// Reincarnate." was only in eqgame.exe.
    #[serde(default)]
    pub text_added: Vec<String>,
    #[serde(default)]
    pub text_removed: Vec<String>,
}

/// A byte count as a reader sizes a file: 6,195,320 is 5.9 MB.
pub(crate) fn file_size(n: u64) -> String {
    match n {
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

/// 40448 as 40,448.
pub(crate) fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A file's row on a patch page: the sentences, then the size either side.
pub(crate) fn file_detail(d: Option<&FileDetail>) -> Markup {
    let Some(d) = d else { return html! {} };
    html! {
        @for (i, line) in d.said.iter().enumerate() {
            @if i > 0 { br; }
            (line)
        }
        @let size = match (d.size_before, d.size_after) {
            (Some(a), Some(b)) if a == b => format!("{}, same size", file_size(b)),
            // The difference in bytes: 19.8 KB either side hides 35 of them.
            (Some(a), Some(b)) => {
                let d = b as i64 - a as i64;
                format!("{}, {}{} bytes", file_size(b), if d > 0 { "+" } else { "−" },
                        group_digits(d.unsigned_abs()))
            }
            (None, Some(b)) => file_size(b),
            (Some(a), None) => format!("was {}", file_size(a)),
            (None, None) => String::new(),
        };
        @if !size.is_empty() {
            @if !d.said.is_empty() { br; }
            span.unknown { (size) }
        }
        @if !d.text_added.is_empty() || !d.text_removed.is_empty() {
            details {
                summary {
                    @let n = d.text_added.len();
                    @let m = d.text_removed.len();
                    @if n > 0 { (n) " line" @if n != 1 { "s" } " of new text" }
                    @if n > 0 && m > 0 { ", " }
                    @if m > 0 { (m) " gone" }
                }
                ul {
                    @for t in &d.text_added { li { "+ " (t) } }
                    @for t in &d.text_removed { li.unknown { "− " (t) } }
                }
            }
        }
    }
}

pub fn patch(
    p: &eqldb_core::store::PatchView,
    // Renders of the creatures its spells use, one per picture with every
    // spell that uses it. Empty where none are on disk.
    models: &[(String, Vec<(u32, String)>)],
    // Renders of the art it added: zones, creatures, items. Empty where
    // none are on disk.
    media: &[MediaGroup],
    // What it did to each zone's placed objects. Empty where nobody counted.
    zones: &[ZoneObjects],
    // Whether `assets/reincarnation.json` names this patch in `shown_on`.
    reincarnation: bool,
    // The same, for `assets/artes.json`.
    artes: bool,
    // What it did inside each file. Empty where nobody wrote it down.
    files: &[FileDetail],
) -> Markup {
    html! {
        // The name the game gave it where somebody wrote one down, and the
        // date otherwise. `Hotfix 09/02/2026` is what a reader searching for
        // this patch has in hand; the date is what the site can always say.
        h1 { @if p.name.is_empty() { "Patch " (p.date) } @else { (p.name) } }
        p.sub {
            // The label first, because on a day with two patches the heading
            // above is the same on both pages and this is the line that says
            // which one you are looking at.
            // The label, unless it is the date over again. A row from before
            // the client snapshots is labelled by its date alone -- there is
            // no snapshot pair to name it after -- and both halves of this
            // line then print `2026-09-09 · 2026-09-09`.
            @let mut parts: Vec<Markup> = if p.label == p.date {
                Vec::new()
            } else {
                vec![html! { span.unknown { (p.label) } }]
            };
            // Only where a comparison was made. `previous` names the snapshot
            // this one was diffed against, and a row without it was never
            // diffed at all --- so "0 file(s) moved" would be a measurement
            // nobody took, printed in the same words as one they did.
            @if !p.previous.is_empty() {
                @let _: () = parts.push(html! { (p.files_changed) " file(s) moved" });
                @if p.files_removed > 0 {
                    @let _: () = parts.push(html! { (p.files_removed) " removed" });
                }
                @let _: () = parts.push(html! { span.unknown { "against " (p.previous) } });
            } @else {
                @let _: () = parts.push(html! { span.unknown { "announcement only" } });
            }
            // Kept in the line below when the heading took the name, so the
            // date is still on the page and still sortable by eye.
            @if !p.name.is_empty() {
                @let _: () = parts.insert(0, html! { (p.date) });
            }
            (dotted(parts))
        }

        // The announcement, above the diff.
        //
        // Everything below this is what changed in the client's files; this
        // is what the change was *for*, and it is the only part a reader can
        // act on. So it goes first, and it is the one thing on the page
        // nothing derives -- somebody typed it.
        @if !p.notes.is_empty() {
            .notes { (patch_notes(&p.notes)) }
        }
        @if reincarnation {
            p { a href="/reincarnation" { "Every Reincarnation ability, in one table" } }
        }
        @if artes {
            p { a href="/artes" { "Every stance, invocation and arte, in one table" } }
        }

        // What the patch added to the art, drawn from the client's files.
        // After the announcement and before the diff: it is the part of the
        // diff a reader can see. Each picture opens full size.
        @for g in media {
            h2 { (g.title) }
            div class=(if g.wide { "models wide" } else { "models" }) {
                @for (src, title, note) in &g.items {
                    figure.model {
                        a href=(src) { img src=(src) alt=(title) loading="lazy"; }
                        figcaption {
                            (title)
                            @if !note.is_empty() { " " span.unknown { (note) } }
                        }
                    }
                }
            }
        }

        // What moved in the zones' placements, counted on both sides of the
        // patch by tools/zone-objects.py. A zone file can move without one
        // object moving -- lighting, regions -- and then it has no rows.
        @if !zones.is_empty() {
            h2 { "Zone objects" }
            @for z in zones {
                h3 {
                    @if z.linked { (zone_link(&z.zone)) } @else { (z.zone) }
                    " "
                    span.unknown {
                        @match (z.before, z.after) {
                            (Some(b), Some(a)) => { (b) " → " (a) " objects placed" }
                            (None, Some(a)) => { "new, " (a) " objects placed" }
                            (Some(b), None) => { "gone, " (b) " objects placed before" }
                            (None, None) => { "not readable" }
                        }
                    }
                }
                @if z.models.is_empty() {
                    p.unknown { "The same models in the same numbers; their placements moved." }
                } @else {
                    .wrap {
                        table {
                            thead { tr { th { "Model" } th.num { "Before" } th.num { "After" } } }
                            tbody {
                                @for (model, before, after) in &z.models {
                                    tr { td { code { (model) } } td.num { (before) } td.num { (after) } }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Below here is the diff, and there is only a diff where two client
        // trees were kept. The patches from before the snapshots began are on
        // file for their announcements: they say what the game said, and
        // nothing about what moved in the files, which is a gap and not a
        // finding of nothing.
        @if p.previous.is_empty() {
            (empty("No copy of the client was kept either side of this patch, so \
                    nothing below the announcement was ever compared. What the \
                    game said is the whole of the record here."))
        } @else {
            // Spells that did not exist before this patch, first and tagged:
            // a new spell is the news, and below a long Changed table it was
            // easy to miss (hammackj, 1 Dec 2026).
            @if !p.added.is_empty() {
                h2 { "New spells" }
                ul.plain {
                    @for (id, name) in &p.added {
                        li { span.tag.new { "NEW" } (spell_link(*id as u32, name)) }
                    }
                }
            }
            @if !p.changed.is_empty() {
                h2 { "Changed" }
                .wrap {
                    table {
                        thead { tr { th { "Spell" } th { "What moved" } } }
                        tbody {
                            @for (id, name, changes) in &p.changed {
                                tr {
                                    td { (spell_link(*id as u32, name)) }
                                    td {
                                        @for (i, (field, said)) in changes.iter().enumerate() {
                                            @if i > 0 { br; }
                                            span.unknown { (field) " " }
                                            (said)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            @if !p.removed.is_empty() {
                h2 { "Removed" }
                ul.plain {
                    // Still linked: a spell the game withdrew has a page here for
                    // as long as the client file that described it was read, and
                    // that is exactly when somebody wants to look it up.
                    @for (id, name) in &p.removed { li { (spell_link(*id as u32, name)) } }
                }
            }
            @if p.changed.is_empty() && p.added.is_empty() && p.removed.is_empty() {
                (empty("No spell changed in a way this site reads."))
            }
            @if !models.is_empty() {
                h2 { "What they look like" }
                .models {
                    @for (src, spells) in models {
                        figure.model {
                            img src=(src) alt=(spells[0].1) loading="lazy";
                            figcaption {
                                @for (i, (id, name)) in spells.iter().enumerate() {
                                    @if i > 0 { br; }
                                    (spell_link(*id, name))
                                }
                            }
                        }
                    }
                }
            }

            // The files. A count answers "was this a big patch"; the names
            // answer "was it my kind of patch", which is the question a reader
            // arrives with -- an `.eqg` is zone art, `spells_us.txt` is balance,
            // and `eqgame.exe` alone is a client fix nothing here can see.
            @let named = p.files.changed.len() + p.files.added.len()
                + p.files.removed.len();
            @let counted = (p.files_changed + p.files_added + p.files_removed) as usize;
            @if named > 0 {
                h2 { "Files" }
                .wrap {
                    table {
                        thead { tr {
                            th { "File" } th { "What happened" }
                            @if !files.is_empty() { th { "What changed in it" } }
                        } }
                        tbody {
                            @for (verb, paths) in [("changed", &p.files.changed),
                                                   ("added", &p.files.added),
                                                   ("removed", &p.files.removed)] {
                                @for path in paths {
                                    tr {
                                        td { code { (path) } }
                                        td.num { (verb) }
                                        @if !files.is_empty() {
                                            td { (file_detail(files.iter().find(|d| &d.path == path))) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } @else if counted > 0 {
                h2 { "Files" }
                (empty("This patch was recorded before the names were kept. \
                        The snapshots it names can still say which files moved."))
            }

            // The locally written files were listed here, in a disclosure
            // below the table. They are not recorded at all now --
            // `tools/diff-client.py` sets them aside and prints how many --
            // because `eqclient.ini` moving tells a reader that somebody changed
            // a video setting, and this page is about what the patch shipped.
            // hammackj, 26 Aug 2026.

            // What the game calls things. `eqstr_us.txt` is the client's own
            // wording for everything it prints -- the name of every skill among
            // them -- so a rename here is a rename on this site, and it is worth
            // more than a file name saying the table moved.
            @let strings = p.strings_changed.len() + p.strings_added.len()
                + p.strings_removed.len();
            @if strings > 0 {
                h2 { "Strings" }
                .wrap {
                    table {
                        thead { tr {
                            th { "String" } th { "What happened" } th { "What it says" }
                        } }
                        tbody {
                            @for (id, was, now) in &p.strings_changed {
                                tr {
                                    td.num { (id) }
                                    td.num { "changed" }
                                    td { span.unknown { (was) } " → " (now) }
                                }
                            }
                            @for (id, text) in &p.strings_added {
                                tr { td.num { (id) } td.num { "added" } td { (text) } }
                            }
                            @for (id, text) in &p.strings_removed {
                                tr {
                                    td.num { (id) }
                                    td.num { "removed" }
                                    td { span.unknown { (text) } }
                                }
                            }
                        }
                    }
                }
            } @else if p.files.changed.iter().any(|f| f == "eqstr_us.txt") {
                // The blind case, said out loud rather than left as an absence.
                // The string table was fingerprinted and not kept until 25 Aug
                // 2026, so a patch before that can say the file moved and nothing
                // about what moved inside it. Saying so beats a missing section,
                // which reads as "nothing changed".
                h2 { "Strings" }
                (empty("The string table changed and there is no record of what in it \
                        did — the snapshot before this patch kept only the file's \
                        fingerprint, not its bytes."))
            }

            // What the game's own list of achievements did.
            //
            // Its own section and above the strings, because it is the part of a
            // patch a reader cares about: an achievement withdrawn is content
            // taken away, and a requirement turned optional is a route that just
            // opened. Both were invisible here until 1 Sep 2026 — the page said
            // four files under Resources/Achievements changed and not one word
            // about what was in them.
            @let ach = p.achievements_added.len() + p.achievements_removed.len()
                + p.achievements_changed.len();
            @if ach > 0 {
                h2 { "Achievements" }
                .wrap {
                    table {
                        thead { tr {
                            th { "Achievement" } th { "What happened" } th { "Detail" }
                        } }
                        tbody {
                            @for (name, points) in &p.achievements_removed {
                                tr {
                                    td { (achievement_link_labelled(name, name)) }
                                    td.num {
                                        span.tag style="border-color:var(--red);color:var(--red)" {
                                            "withdrawn"
                                        }
                                    }
                                    td.whole {
                                        @if *points > 0 {
                                            span.unknown { "was worth " (points) " points" }
                                        }
                                    }
                                }
                            }
                            @for (name, points) in &p.achievements_added {
                                tr {
                                    td { (achievement_link_labelled(name, name)) }
                                    td.num {
                                        span.tag style="border-color:var(--green);color:var(--green)" {
                                            "added"
                                        }
                                    }
                                    td.whole {
                                        @if *points > 0 {
                                            span.unknown { (points) " points" }
                                        }
                                    }
                                }
                            }
                            @for (name, field, was, now) in &p.achievements_changed {
                                tr {
                                    td { (achievement_link_labelled(name, name)) }
                                    td.num { (field) }
                                    td.whole {
                                        // A requirement that only changed status
                                        // reads once. Printing "x -> x" for the
                                        // 53 that turned optional would be a
                                        // column of the same sentence twice.
                                        @if was == now { (was) }
                                        @else if was.is_empty() { (now) }
                                        @else if now.is_empty() { span.unknown { (was) } }
                                        @else { span.unknown { (was) } " → " (now) }
                                    }
                                }
                            }
                        }
                    }
                }
            } @else if p.files.changed.iter()
                .any(|f| f.starts_with("Resources/Achievements/")) {
                h2 { "Achievements" }
                (empty("The achievement table changed and there is no record of what \
                        in it did. Until 1 Sep 2026 the diff did not read these \
                        files, so a patch before that says they moved and nothing \
                        about what moved inside them."))
            }

            // The other string table, and its own section rather than more rows
            // in the one above. `dbstr_us.txt` holds what the game's *data* says
            // — a spell's description, an item's lore, the wording of a
            // promotion — and a reader looking at a changed line wants to know
            // which of the two files it came from.
            @let dbstrings = p.dbstrings_changed.len() + p.dbstrings_added.len()
                + p.dbstrings_removed.len();
            @if dbstrings > 0 {
                h2 { "Database strings" }
                .wrap {
                    table {
                        thead { tr {
                            th { "String" } th { "What happened" } th { "What it says" }
                        } }
                        tbody {
                            @for (id, sub, was, now) in &p.dbstrings_changed {
                                tr {
                                    td.num { (id) span.unknown { "." (sub) } }
                                    td.num { "changed" }
                                    td { span.unknown { (was) } " → " (now) }
                                }
                            }
                            @for (id, sub, text) in &p.dbstrings_added {
                                tr {
                                    td.num { (id) span.unknown { "." (sub) } }
                                    td.num { "added" }
                                    td { (text) }
                                }
                            }
                            @for (id, sub, text) in &p.dbstrings_removed {
                                tr {
                                    td.num { (id) span.unknown { "." (sub) } }
                                    td.num { "removed" }
                                    td { span.unknown { (text) } }
                                }
                            }
                        }
                    }
                }
            } @else if p.files.changed.iter().any(|f| f == "dbstr_us.txt") {
                h2 { "Database strings" }
                (empty("dbstr_us.txt changed and there is no record of what in it did. \
                        Until 1 Sep 2026 the diff read only eqstr_us.txt, so a patch \
                        before that says the file moved and nothing about the lines \
                        inside it."))
            }
        }
    }
}

#[cfg(test)]
mod patch_notes_tests {
    use super::patch_notes;

    /// A spell the patch brought into being is tagged NEW, and listed ahead
    /// of the spells it only changed.
    #[test]
    fn new_spells_are_tagged_and_come_first() {
        let p = eqldb_core::store::PatchView {
            label: "2026-12-01-post-patch".into(),
            date: "2026-12-01".into(),
            previous: "2026-12-01-pre-patch".into(),
            added: vec![(74150, "Bloodbound".into())],
            changed: vec![(
                243,
                "Illusion: Iksar".into(),
                vec![(
                    "expansion".into(),
                    "Ruins of Kunark -> Rulers of Kunark".into(),
                )],
            )],
            ..Default::default()
        };
        let html = super::patch(&p, &[], &[], &[], false, false, &[]).into_string();
        let tag = html
            .find("<span class=\"tag new\">NEW</span>")
            .unwrap_or_else(|| panic!("no NEW tag: {html}"));
        assert!(html[tag..].contains("Bloodbound"), "{html}");
        let changed = html.find(">Changed<").unwrap();
        assert!(
            tag < changed,
            "new spells come before the changed table: {html}"
        );
        assert!(!html[changed..].contains("Bloodbound"), "{html}");
    }

    /// A patch nobody compared does not report a comparison.
    ///
    /// Seven announcements were folded in on 9 Sep 2026 and four of them
    /// predate anybody keeping client snapshots, so their rows have no
    /// `previous` and every count on them is zero. Every zero on this page is
    /// the *result of a diff*, and printing them for a row that was never
    /// diffed says the patch moved no files and changed no spell --- which is
    /// a finding, and nobody made it.
    ///
    /// The discriminator is `previous`: it names the snapshot this one was
    /// compared against, and a row without one was never compared.
    /// The art renders sit between the announcement and the diff, each
    /// linking to itself full size, and a zone group is drawn wide.
    #[test]
    fn patch_media_sits_after_the_notes() {
        let p = eqldb_core::store::PatchView {
            label: "2026-10-22-post-patch".into(),
            date: "2026-10-22".into(),
            previous: "2026-09-25-post-patch".into(),
            notes: "- Halloween.".into(),
            ..Default::default()
        };
        let src = "/static/patch-media/2026-10-22-post-patch/nektropos.png";
        let media = [super::MediaGroup {
            title: "Zones".into(),
            wide: true,
            items: vec![(src.into(), "Nektropos".into(), "new".into())],
        }];
        let zones = [super::ZoneObjects {
            zone: "nektropos".into(),
            linked: false,
            before: Some(174),
            after: Some(207),
            models: vec![
                ("obj_winecellar.mod".into(), 0, 1),
                ("obj_mausoleumw.mod".into(), 1, 0),
            ],
        }];
        let html = super::patch(&p, &[], &media, &zones, true, true, &[]).into_string();
        let (notes, zones) = (
            html.find("Halloween").unwrap(),
            html.find(">Zones<").unwrap(),
        );
        assert!(notes < zones, "the announcement comes first: {html}");
        assert!(
            html.contains(&format!("<a href=\"{src}\"><img src=\"{src}\"")),
            "{html}"
        );
        assert!(html.contains("class=\"models wide\""), "{html}");
        assert!(
            html.contains("Nektropos <span class=\"unknown\">new</span>"),
            "{html}"
        );
        assert!(html.contains("href=\"/reincarnation\""), "{html}");
        assert!(html.contains("href=\"/artes\""), "{html}");
        // The zone table: its counts, and each model that moved either way.
        assert!(html.contains("174 → 207 objects placed"), "{html}");
        assert!(
            html.contains("<h3>nektropos "),
            "a zone with no page is not a link: {html}"
        );
        assert!(html.contains("<code>obj_winecellar.mod</code></td><td class=\"num\">0</td><td class=\"num\">1</td>"), "{html}");
        assert!(html.contains("<code>obj_mausoleumw.mod</code></td><td class=\"num\">1</td><td class=\"num\">0</td>"), "{html}");
        assert!(
            zones_after(&html, ">Zones<"),
            "objects follow the renders: {html}"
        );
    }

    fn zones_after(html: &str, before: &str) -> bool {
        html.find(before)
            .zip(html.find(">Zone objects<"))
            .is_some_and(|(a, b)| a < b)
    }

    /// A rank value reads as a letter, not `#1`; a class with no ability
    /// says so; and the release links to its patch by label.
    #[test]
    fn reincarnation_names_the_rank_values() {
        let classes = [
            super::ReincarnationClass {
                class: "Wizard".into(),
                ability: Some("Rune of Twinning".into()),
                spell: Some(74139),
                passive: "reduces the mana cost of direct damage spells by #1%.".into(),
                activated: "twincast the next 2 direct damage spells.".into(),
                released: Some("2026-10-27-post-patch".into()),
                page: None,
                ranks: None,
            },
            super::ReincarnationClass {
                class: "Bard".into(),
                ability: None,
                spell: None,
                passive: String::new(),
                activated: String::new(),
                released: None,
                page: None,
                ranks: None,
            },
        ];
        let races = [super::ReincarnationRace {
            race: "Iksar".into(),
            passive: "regeneration by #1 and your base armor class by #3.".into(),
            added: Some("2026-10-22-post-patch".into()),
            changed: None,
            ranks: None,
        }];
        let html = super::reincarnation(&classes, &[], &races, None).into_string();
        assert!(
            !html.contains("Requires"),
            "no requirement until the client names one: {html}"
        );
        let kunark = super::ReincarnationRequirement {
            expansion: "Rulers of Kunark".into(),
            message: "You must own Rulers of Kunark to Reincarnate.".into(),
            added: Some("2026-11-10-post-patch".into()),
        };
        let html = super::reincarnation(&classes, &[], &races, Some(&kunark)).into_string();
        assert!(
            html.contains(
                "<p>Requires <strong>Rulers of Kunark</strong>. Without it the client \
                               says <q>You must own Rulers of Kunark to Reincarnate.</q> (since \
                               <a href=\"/patch/2026-11-10-post-patch\">2026-11-10</a>).</p>"
            ),
            "{html}"
        );
        assert!(!html.contains('#'), "{html}");
        assert!(
            html.contains("by <var title=\"set by the AA's rank\">X</var>%."),
            "{html}"
        );
        assert!(
            html.contains("class by <var title=\"set by the AA's rank\">Z</var>."),
            "{html}"
        );
        assert!(html.contains("not yet named"), "{html}");
        assert!(
            html.contains("<a href=\"/patch/2026-10-27-post-patch\">2026-10-27</a>"),
            "{html}"
        );
    }

    /// A figure the AA window showed fills its placeholder and says which
    /// rank it is; a placeholder nobody read stays a letter; several ranks
    /// read are written in rank order.
    #[test]
    fn reincarnation_fills_the_figures_the_window_showed() {
        let read = |max, ranks: &[(u32, &[(u8, i64)])]| {
            Some(super::RankValues {
                max,
                ranks: ranks
                    .iter()
                    .map(|(r, v)| (*r, v.iter().copied().collect()))
                    .collect(),
            })
        };
        let races = [
            super::ReincarnationRace {
                race: "Iksar".into(),
                passive: "regeneration by #1 and your base armor class by #3.".into(),
                added: None,
                changed: None,
                ranks: read(3, &[(1, &[(1, 2), (3, 5)])]),
            },
            super::ReincarnationRace {
                race: "Kerran".into(),
                passive: "endurance regeneration by #1 and #2 points to Safe Fall.".into(),
                added: None,
                changed: None,
                ranks: read(3, &[(1, &[(1, 2)]), (2, &[(1, 4)])]),
            },
            super::ReincarnationRace {
                race: "Drakkin".into(),
                passive: "resists by #1.".into(),
                added: None,
                changed: None,
                ranks: None,
            },
        ];
        let html = super::reincarnation(&[], &[], &races, None).into_string();
        assert!(
            html.contains(
                "regeneration by <strong title=\"rank 1 of 3\">2</strong> and your base \
                 armor class by <strong title=\"rank 1 of 3\">5</strong>.</td>\
                 <td class=\"num\">3</td>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "regeneration by <strong title=\"ranks 1, 2 of 3\">2/4</strong> and \
                 <var title=\"set by the AA's rank\">Y</var> points"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "resists by <var title=\"set by the AA's rank\">X</var>.</td>\
                 <td class=\"num\"><span class=\"unknown\">—</span></td>"
            ),
            "{html}"
        );
    }

    /// The front page leads to /reincarnation with its AA count once there is
    /// one, and never to /artes, which only the patch pages link.
    #[test]
    fn the_front_page_has_a_reincarnation_card_and_no_artes() {
        let sections = eqldb_core::store::Sections {
            spells: 9,
            ..Default::default()
        };
        let html = super::game_home(&sections, &[], &[], &[], 35).into_string();
        assert!(
            html.contains(
                "<a class=\"card\" href=\"/reincarnation\"><div class=\"n\">35</div>\
                               <div class=\"l\">Reincarnation AAs</div></a>"
            ),
            "{html}"
        );
        assert!(!html.contains("/artes"), "{html}");
        let html = super::game_home(&sections, &[], &[], &[], 0).into_string();
        assert!(!html.contains("/reincarnation"), "{html}");
    }

    /// An AA that is no class's or race's -- Completionist -- gets a table of
    /// its own, with the class rows' columns and its spell linked.
    #[test]
    fn reincarnation_lists_the_completionist() {
        let others = [super::ReincarnationClass {
            class: "Completionist".into(),
            ability: Some("Improved Ranger Gate".into()),
            spell: Some(74147),
            passive: "increases the damage of your melee by #1%.".into(),
            activated: "instantly return you to your bind point.... with a twist.".into(),
            released: Some("2026-11-10-post-patch".into()),
            page: None,
            ranks: None,
        }];
        let html = super::reincarnation(&[], &[], &[], None).into_string();
        assert!(!html.contains("Completionist"), "{html}");
        let html = super::reincarnation(&[], &others, &[], None).into_string();
        assert!(html.contains("<h2>Completionist</h2>"), "{html}");
        assert!(html.contains("<th>AA</th><th>Ability</th>"), "{html}");
        assert!(
            html.contains(
                "<td>Completionist</td><td>Improved Ranger Gate</td>\
                               <td>instantly return you to your bind point.... with a twist.</td>"
            ),
            "{html}"
        );
        assert!(
            html.contains("melee by <var title=\"set by the AA's rank\">X</var>%."),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"/patch/2026-11-10-post-patch\">2026-11-10</a>"),
            "{html}"
        );
    }

    /// The Files table says what each file's change was, not only that it
    /// moved, and its size either side; a file with no detail keeps its row.
    #[test]
    fn patch_files_say_what_changed_in_each() {
        let mut p = eqldb_core::store::PatchView {
            label: "2026-11-10-post-patch".into(),
            date: "2026-11-10".into(),
            previous: "2026-11-04-post-patch".into(),
            files_changed: 3,
            ..Default::default()
        };
        p.files.changed = vec![
            "Resources/ZoneNames.txt".into(),
            "eqgame.exe".into(),
            "OptionsEditor.exe".into(),
        ];
        let files = [
            super::FileDetail {
                path: "Resources/ZoneNames.txt".into(),
                size_before: Some(20231),
                size_after: Some(20266),
                said: vec![
                    "zone 888 added: Permafrost Keep".into(),
                    "zone 84 renamed Firiona Vie → Tomar's Terrorfields".into(),
                ],
                ..Default::default()
            },
            super::FileDetail {
                path: "OptionsEditor.exe".into(),
                size_before: Some(2860152),
                size_after: Some(2860152),
                said: vec![],
                ..Default::default()
            },
        ];
        let html = super::patch(&p, &[], &[], &[], false, false, &files).into_string();
        assert!(html.contains("<th>What changed in it</th>"), "{html}");
        assert!(
            html.contains("zone 888 added: Permafrost Keep<br>zone 84 renamed Firiona Vie → "),
            "{html}"
        );
        assert!(
            html.contains("Terrorfields<br><span class=\"unknown\">19.8 KB, +35 bytes</span>"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"unknown\">2.7 MB, same size</span>"),
            "{html}"
        );
        assert!(
            html.contains("<code>eqgame.exe</code></td><td class=\"num\">changed</td><td></td>"),
            "a file with no detail keeps its row: {html}"
        );
        let mut exe = files.to_vec();
        exe.push(super::FileDetail {
            path: "eqgame.exe".into(),
            text_added: vec!["You must own Rulers of Kunark to Reincarnate.".into()],
            text_removed: vec!["Resist Fire".into()],
            ..Default::default()
        });
        let html = super::patch(&p, &[], &[], &[], false, false, &exe).into_string();
        assert!(
            html.contains(
                "<summary>1 line of new text, 1 gone</summary>\
                               <ul><li>+ You must own Rulers of Kunark to Reincarnate.</li>\
                               <li class=\"unknown\">− Resist Fire</li></ul>"
            ),
            "{html}"
        );
        let bare = super::patch(&p, &[], &[], &[], false, false, &[]).into_string();
        assert!(
            !bare.contains("What changed in it"),
            "and a patch with none has no column: {bare}"
        );
    }

    /// An effect that triggers another spell names it. Denon's Desperate
    /// Dirge's slot 2 is "trigger spell", 100% of Denon's Desperate Echo;
    /// before 10 Nov 2026 the page said "trigger spell" and nothing else.
    #[test]
    fn an_effect_names_the_spell_it_triggers() {
        use eqldb_core::spells::{Effect, SpellRef};
        let refs = [
            SpellRef {
                id: 74148,
                name: "Denon's Desperate Echo".into(),
                ..Default::default()
            },
            SpellRef {
                id: 100,
                name: "Not The Chance".into(),
                ..Default::default()
            },
        ];
        let trigger = Effect {
            slot: 2,
            spa: 374,
            base: 100,
            base2: 74148,
            ..Default::default()
        };
        let got = super::spell::affect_cell(&trigger, &refs).into_string();
        assert!(got.starts_with("trigger spell: "), "{got}");
        assert!(got.contains("/spell/74148"), "links the echo: {got}");
        assert!(!got.contains("Not The Chance"), "and not the chance: {got}");

        let damage = Effect {
            slot: 1,
            spa: 0,
            base: 100,
            base2: 74148,
            ..Default::default()
        };
        assert_eq!(
            super::spell::affect_cell(&damage, &refs).into_string(),
            "hit points",
            "a slot that triggers nothing names nothing"
        );
    }

    /// Artes first, newest kind first; each row's message as the client
    /// prints it and what it does, paragraph by paragraph; a release links
    /// its patch, and one from before the first kept strings reads as a dash.
    #[test]
    fn artes_lists_each_kind_with_its_message() {
        let e = |kind: &str, name: &str, message: &str, added: Option<&str>| super::Arte {
            kind: kind.into(),
            name: name.into(),
            message: message.into(),
            added: added.map(Into::into),
            description: vec![],
            icon: None,
            description_changed: None,
        };
        let mut ranged = e(
            "stance",
            "Ranged Stance",
            "You assume a ranged stance.",
            None,
        );
        ranged.description = vec![
            "Outgoing ranged damage is increased by 100%.".into(),
            "Bonus damage does not cost endurance.".into(),
        ];
        ranged.icon = Some(2247);
        ranged.description_changed = Some("2026-09-22-post-patch".into());
        let entries = [
            e(
                "stance",
                "Offense Stance",
                "You assume an offensive stance.",
                None,
            ),
            ranged,
            e(
                "arte",
                "Triumvirate",
                "You enact the triumvirate arte.",
                Some("2026-11-04-post-patch"),
            ),
        ];
        let mut rules = std::collections::BTreeMap::new();
        rules.insert(
            "arte".to_string(),
            vec![super::ArteRule {
                text: "You cannot change artes yet.".into(),
            }],
        );
        let html = super::artes(&entries, &rules).into_string();
        assert!(
            html.find(">Artes<").unwrap() < html.find(">Stances<").unwrap(),
            "{html}"
        );
        assert!(
            !html.contains(">Invocations<"),
            "an empty kind has no heading: {html}"
        );
        assert!(
            html.contains("<td>You enact the triumvirate arte.</td>"),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"/patch/2026-11-04-post-patch\">2026-11-04</a>"),
            "{html}"
        );
        assert!(
            html.contains("<li>You cannot change artes yet.</li>"),
            "{html}"
        );
        assert!(
            html.contains("2 stances, 0 invocations and 1 artes"),
            "{html}"
        );
        assert!(
            html.contains(
                "<td>Outgoing ranged damage is increased by 100%.<br><br>\
                               Bonus damage does not cost endurance.</td>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"/patch/2026-09-22-post-patch\">2026-09-22</a>"),
            "{html}"
        );
        // Icon 2247 is sheet 63, slot 15: row 2, column 3.
        assert!(
            html.contains("spells/63.png);background-position:-120px -80px"),
            "{html}"
        );
        assert_eq!(
            html.matches("class=\"icon\"").count(),
            1,
            "no icon, no hole: {html}"
        );
    }

    #[test]
    fn a_patch_with_no_snapshot_reports_no_diff() {
        let mut p = eqldb_core::store::PatchView {
            label: "2026-08-04".into(),
            date: "2026-08-04".into(),
            notes: "- Fixed an issue that was causing instances to close.".into(),
            ..Default::default()
        };
        let html = super::patch(&p, &[], &[], &[], false, false, &[]).into_string();
        assert!(
            !html.contains("/artes") && !html.contains("Zone objects"),
            "{html}"
        );
        assert!(
            html.contains("Fixed an issue"),
            "the announcement is the page: {html}"
        );
        assert!(
            !html.contains("file(s) moved"),
            "no file count was ever taken here: {html}"
        );
        assert!(
            !html.contains("No spell changed"),
            "that sentence is the result of a comparison nobody ran: {html}"
        );
        assert!(
            html.contains("No copy of the client was kept"),
            "the page has to say why it is empty: {html}"
        );

        // And the same page, once a comparison exists, says all of it again.
        p.previous = "2026-08-02-pre-patch".into();
        p.files_changed = 3;
        let html = super::patch(&p, &[], &[], &[], false, false, &[]).into_string();
        assert!(html.contains("3 file(s) moved"), "{html}");
        assert!(html.contains("No spell changed"), "{html}");
        assert!(!html.contains("No copy of the client was kept"), "{html}");
    }

    /// The index says how many of its rows are a comparison.
    #[test]
    fn the_index_counts_the_compared_separately() {
        let rows = vec![
            eqldb_core::store::PatchSummary {
                label: "2026-08-04".into(),
                date: "2026-08-04".into(),
                has_notes: true,
                compared: false,
                ..Default::default()
            },
            eqldb_core::store::PatchSummary {
                label: "2026-09-01-post-patch".into(),
                date: "2026-09-01".into(),
                compared: true,
                ..Default::default()
            },
        ];
        let html = super::patches(&rows).into_string();
        assert!(
            html.contains("2 patches, 1 of them compared against a client snapshot"),
            "{html}"
        );
        assert!(
            html.contains("not compared"),
            "the row says which it is: {html}"
        );

        // With nothing announcement-only in it, the line reads as it always did.
        let all: Vec<_> = rows
            .iter()
            .cloned()
            .map(|mut r| {
                r.compared = true;
                r
            })
            .collect();
        let html = super::patches(&all).into_string();
        assert!(html.contains("2 patches compared"), "{html}");
        assert!(!html.contains("not compared"), "{html}");
    }

    /// A patch note is prose, and it renders as prose.
    #[test]
    fn paragraphs_and_bullets() {
        let html = patch_notes(
            "Servers are up.\n\nChanges this build:\n- Fixed a crash in the bazaar\n             * Corrected Bind Sight's mana cost\n\nThanks for your patience.",
        )
        .into_string();
        assert!(html.contains("<p>Servers are up.</p>"), "{html}");
        assert!(
            html.contains("<li>Fixed a crash in the bazaar</li>"),
            "{html}"
        );
        // Both bullet characters, and one list rather than two.
        assert!(
            html.contains("<li>Corrected Bind Sight's mana cost</li>"),
            "{html}"
        );
        assert_eq!(
            html.matches("<ul>").count(),
            1,
            "a run of bullets is one list: {html}"
        );
        assert!(html.contains("<p>Thanks for your patience.</p>"), "{html}");
    }

    /// Wrapped lines are one paragraph, not one per line.
    ///
    /// Patch notes are pasted from an announcement, and an announcement is
    /// hard-wrapped. Rendering each line as its own paragraph would double the
    /// height of every note on the site.
    #[test]
    fn a_hard_wrapped_paragraph_is_one_paragraph() {
        let html = patch_notes("The bazaar has been\nreopened after maintenance.").into_string();
        assert_eq!(html.matches("<p>").count(), 1, "{html}");
        assert!(
            html.contains("The bazaar has been reopened after maintenance."),
            "{html}"
        );
    }

    /// The text is somebody else's, so it is escaped.
    ///
    /// Not Markdown, on purpose: a stray underscore in a spell name must not
    /// turn half a paragraph into emphasis, and an announcement containing
    /// markup must show that markup rather than run it.
    #[test]
    fn the_announcement_is_text_and_not_markup() {
        let html = patch_notes("<script>alert(1)</script> and *not italics*").into_string();
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        // A lone `*` mid-line is not a bullet and not emphasis.
        assert!(html.contains("*not italics*"), "{html}");
    }

    /// Nothing written is nothing rendered — no empty paragraph, no rule.
    #[test]
    fn an_unwritten_note_renders_nothing() {
        assert_eq!(patch_notes("").into_string(), "");
        assert_eq!(patch_notes("\n\n   \n").into_string(), "");
    }
}
