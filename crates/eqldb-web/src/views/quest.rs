//! The quest page and the quest list.
//!
//! Two marks decide whether a quest is here at all, and they mean
//! different things: `published` is usually set from a log completion,
//! which proves the quest was *done*; `verified` means somebody sat
//! down with the page and the game. Release needs both, and `draft` is
//! the third state — written from a transcript and not walked through.
//!
//! `prose_links` is here because a walkthrough is prose and the names
//! in it are the only place a creature or a zone gets linked from a
//! sentence. It links exact page keys only, longest first.

use super::*;

/// Whether the game tracks this quest as a task.
///
/// A quest and a task are the same thing; the task system is how the modern
/// client tracks one. Older quests are driven entirely by talking to
/// somebody and never appear in it, so this is a note about the quest's
/// vintage and how you follow it, not two different kinds of content.
/// Whether anybody has run this walkthrough and found it right.
///
/// A different claim from `tracking_tag` beside it, which says whether the
/// *game* tracks the quest. This says whether a *person* has checked what is
/// written underneath — and the two are independent: a quest lifted from the
/// client's task window is accurate about what the game tracks and says
/// nothing about whether the steps work.
///
/// On the page, only shown when there is something to say: an absent tag is
/// the ordinary state of a page nobody has got round to checking. The list's
/// Status column says it outright, through [`status_cell`].
pub(super) fn verified_tag(q: &QuestView) -> Markup {
    html! {
        @match QuestStatus::of(q) {
            QuestStatus::Unverified => {}
            s => (s.tag()),
        }
    }
}

/// Where a walkthrough stands: one status, where the list had a Verified
/// column and a draft tag that were really two answers to the same question.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum QuestStatus {
    /// Somebody ran it and found it right.
    Verified,
    /// Written up and not yet walked: the ordinary state.
    Unverified,
    /// Written from sources rather than from anybody's log: the class
    /// quest guides.
    Researched,
    /// Written from a log or a transcript and not finished: closer to notes
    /// than to a walkthrough.
    InProgress,
}

impl QuestStatus {
    /// Unfinished beats verified: Key of Veeshan was checked as far as it
    /// goes and still stops partway, and "verified" on it read as done.
    pub fn of(q: &QuestView) -> Self {
        if q.draft {
            Self::InProgress
        } else if q.verified {
            Self::Verified
        } else {
            Self::Unverified
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Unverified => "unverified",
            Self::Researched => "researched",
            Self::InProgress => "in progress",
        }
    }

    pub fn tag(self) -> Markup {
        let colour = match self {
            Self::Verified => "var(--green)",
            Self::InProgress | Self::Researched => "var(--gold)",
            Self::Unverified => "var(--dim)",
        };
        html! {
            span.tag style={ "border-color:" (colour) ";color:" (colour) } { (self.label()) }
        }
    }
}

/// The list's Status cell. Unverified is plain text rather than a tag: it is
/// most of the list, and a column of identical boxes would bury the others.
pub fn status_cell(s: QuestStatus) -> Markup {
    html! {
        @if s == QuestStatus::Unverified { span.unknown { (s.label()) } } @else { (s.tag()) }
    }
}
/// That the game tracks this quest as a task, where it does.
///
/// Nothing where it does not. Most of the quests here predate the task system
/// and are driven entirely by talking to somebody, so "no task" was a tag on
/// almost every page saying what the page already showed — a walkthrough made
/// of hails and keywords is visibly not a tracked task. Same rule as the
/// verified mark beside it: the tag is worth printing when it is true.
/// Only the weekly tag survives, because only it says something true.
///
/// `task` means a log recorded a task being assigned for this quest. It does
/// not mean the other 103 are not tasks — most of them are, and their flag is
/// clear because nobody was running a log when they took it. So a page
/// showing "task" was reading as a distinction between this quest and the
/// rest when it only marked which one happened to be watched. One quest in
/// 104 carried it.
///
/// `weekly` is different: the five Void quests reset weekly, the client says
/// so, and it changes what a reader does with the page.
pub(super) fn tracking_tag(q: &QuestView) -> Markup {
    html! {
        @if q.weekly {
            span.tag style="border-color:var(--gold);color:var(--gold)" { "weekly task" }
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub fn quest_list(
    quests: &[QuestView],
    total: usize,
    picked: &[String],
    all_classes: &[String],
    q: &str,
    sort: &str,
    desc: bool,
    page: usize,
    per_page: usize,
    item_pages: &std::collections::BTreeSet<String>,
    npc_pages: &std::collections::BTreeSet<String>,
    zone_pages: &std::collections::BTreeSet<String>,
    // Release state per quest, on a server that may change it. Empty in
    // production, which is what keeps the column out of a reader's way — every
    // quest they can see is released by definition, so the column would say
    // the same thing on every row.
    marks: &std::collections::HashMap<String, eqldb_core::store::QuestMarks>,
    // Narrowed to the drafts, from the editor's page. Carried through every
    // link this builds, or paging out of page one would silently drop the
    // filter and hand back the whole list under a heading that says
    // otherwise.
    drafts_only: bool,
    // The researched class quest lines (guides.rs), already narrowed to what
    // this viewer may see and the filters ask for. Shown above the logged
    // quests because they are the long ones people come looking for.
    guides: Markup,
) -> Markup {
    let base = "/quests";
    let mut carried: String = picked
        .iter()
        .map(|c| format!("&class={}", enc(c)))
        .collect();
    if drafts_only {
        carried.push_str("&draft=1");
    }
    let link = |p: usize| -> String {
        let mut s = format!("{base}?page={p}");
        if !q.is_empty() {
            s.push_str(&format!("&q={}", enc(q)));
        }
        if !sort.is_empty() {
            s.push_str(&format!(
                "&sort={}&dir={}",
                enc(sort),
                if desc { "desc" } else { "asc" }
            ));
        }
        s.push_str(&carried);
        s
    };
    // Reorders all 104, not the 40 on the page. See the item list.
    let head = |col: &str, label: &str| -> Markup {
        let on = sort == col;
        let next = if on && !desc { "desc" } else { "asc" };
        let mut href = format!("{base}?page=0&sort={}&dir={next}", enc(col));
        if !q.is_empty() {
            href.push_str(&format!("&q={}", enc(q)));
        }
        if drafts_only {
            href.push_str("&draft=1");
        }
        href.push_str(&carried);
        html! {
            th { a href=(href) { (label) @if on { @if desc { " ▼" } @else { " ▲" } } } }
        }
    };
    let last = if total == 0 {
        0
    } else {
        (total - 1) / per_page
    };
    html! {
        h1 { @if drafts_only { "Draft quests" } @else { "Quests" } }
        p.sub {
             (total) " on file"
            @if !picked.is_empty() || !q.is_empty() { " matching" }
            @if drafts_only {
                " — written from a log and not yet walked. "
                a href="/quests" { "All quests" }
                " · "
                a href="/admin" { "Editing" }
            }
        }

        form.filters action=(base) method="get" {
            @if drafts_only { input type="hidden" name="draft" value="1"; }
            input type="search" name="q" value=(q)
                  placeholder="quest, giver or reward…";
            // The same folded control the item list and the bestiary use.
            @if !all_classes.is_empty() {
                (pick("Classes", "class", picked, all_classes))
            }
            span.break {}
            button type="submit" { "Search" }
            @if !picked.is_empty() || !q.is_empty() {
                a.clear href=(base) { "clear" }
            }
        }

        (guides)

        @if quests.is_empty() {
            (empty("No quest walkthroughs on file for this game. These are written by hand \
                    rather than parsed, so they appear only where somebody has recorded one."))
        } @else {
            .wrap {
                table {
                    thead data-sorted="server" { tr {
                        // No "Tracking" column. Whether the game tracks a
                        // quest as a task is a fact about the quest and it is
                        // on the quest's own page; in a list it was a tag on
                        // every row saying "task" or "no task", which is not
                        // what anybody is scanning the list for.
                        (head("name", "Quest"))
                        @if !marks.is_empty() { th { "Release" } }
                        (head("status", "Status"))
                        (head("giver", "Given by"))
                        (head("zone", "Where"))
                        (head("reward", "Reward"))
                    } }
                    tbody {
                        @for q in quests {
                            tr {
                                td {
                                    @let n = quests::split_unless_task(&q.name, q.task);
                                    (quest_link(&q.name, &n.title))
                                    @if let Some(series) = &n.series {
                                        span.unknown { " · " (series) }
                                    }
                                }
                                // Said before the status, because it is the
                                // question that decides whether anybody sees
                                // the page at all -- and because verified
                                // without published is the state that looks
                                // finished and is not.
                                @if !marks.is_empty() {
                                    td.whole {
                                        @match marks.get(&eqldb_core::store::key(&q.name)) {
                                            Some(m) if m.released() => {
                                                span.tag style="border-color:var(--green);color:var(--green)" { "released" }
                                            }
                                            Some(m) if m.verified && !m.published => {
                                                span.tag style="border-color:var(--red);color:var(--red)" { "not published" }
                                            }
                                            Some(m) if m.published => {
                                                span.unknown { "needs verifying" }
                                            }
                                            // Neither mark. Said rather than
                                            // dashed: a dash is what a column
                                            // prints when it has nothing to
                                            // say, and this has something.
                                            Some(_) => span.unknown { "not published" }
                                            None => span.unknown { "—" },
                                        }
                                    }
                                }
                                td.whole { (status_cell(QuestStatus::of(q))) }
                                // Linked where there is somewhere to go, the
                                // same rule the quest page uses. A giver
                                // written up from a test server has no page,
                                // and linking one anyway is how Brother Hayle
                                // and Inte Akera became 404s on the released
                                // site.
                                td.whole { @if q.giver.is_empty() { span.unknown { "—" } }
                                     @else { (prose_links(&q.giver, npc_pages, zone_pages, item_pages)) } }
                                td.whole {
                                    @if q.zone.is_empty() { span.unknown { "—" } }
                                    @else { (prose_links(&q.zone, npc_pages, zone_pages, item_pages)) }
                                }
                                // Linked where the reward is an item with a
                                // page, exactly as the quest's own page does
                                // it — and where it is a prose reward that
                                // grants an achievement, "Unlocks the Iksar
                                // race" leads to the achievement it unlocks.
                                td {
                                    @if q.reward.is_empty() { span.unknown { "—" } }
                                    @else if let Some(parts) =
                                        reward_parts(&q.reward, item_pages) {
                                        // Inline rather than a list: a table
                                        // cell with a bulleted list in it
                                        // makes every other row taller.
                                        @for (i, p) in parts.iter().enumerate() {
                                            @if i > 0 { span.unknown { " · " } }
                                            (quest_item(p, &q.name, item_pages))
                                        }
                                    } @else if let Some(ach) =
                                        reward_link(q, item_pages) {
                                        (achievement_link_labelled(ach, &q.reward))
                                    } @else { (quest_item(&q.reward, &q.name, item_pages)) }
                                }
                            }
                        }
                    }
                }
            }

            // Pagination, in the same shape the item list uses. The filter
            // rides on every link or turning the page would quietly widen it.
            @if last > 0 {
                p.sub style="margin-top:14px" {
                    @if page > 0 {
                        a href=(link(page - 1)) { "← previous" }
                        " · "
                    }
                    "page " (page + 1) " of " (last + 1)
                    @if page < last {
                        " · "
                        a href=(link(page + 1)) { "next →" }
                    }
                }
            }
        }
    }
}
/// A reward that names more than one item, where it really does.
///
/// "Windhowl, Spirit Render" is a choice of two weapons and "Aldryn, Blade of
/// the Ocean" is one sword, and nothing in the string tells them apart. So
/// the split is only taken when *every* piece is an item with a page — which
/// Windhowl and Spirit Render both are, and Aldryn is not.
///
/// Shared rather than decided twice: the quest page split it and the quest
/// list did not, so one showed two links and the other showed a single
/// unlinked string. That is the same shape as the item name that was trimmed
/// in the view and not in the ingest.
pub(super) fn reward_parts<'a>(
    reward: &'a str,
    item_pages: &std::collections::BTreeSet<String>,
) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = reward.split(',').map(str::trim).collect();
    let every = parts.len() > 1
        && parts.iter().all(|p| {
            item_pages.contains(&eqldb_core::store::base_key(
                eqldb_core::store::trim_quest_item(p),
            ))
        });
    every.then_some(parts)
}
/// How many words a name may run to. "Innoruuk, the Prince of Hate" is five;
/// the longest creature on file is eight.
const LONGEST: usize = 8;

/// Byte ranges of the words in `text`, so a candidate can span the
/// punctuation between two of them — the comma in the god's name is part of
/// it.
///
/// Shared by the linker and by [`prose_candidates`], which has to produce a
/// superset of what the linker will look up. Two copies of this walk would be
/// two answers to "what could this text name", and the one that came up short
/// would silently drop links rather than fail.
fn words(text: &str) -> Vec<(usize, usize)> {
    fn wordish(c: char) -> bool {
        c.is_alphanumeric() || c == '\'' || c == '`' || c == '-'
    }
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut at: Option<usize> = None;
    for (i, c) in text.char_indices() {
        match (at, wordish(c)) {
            (None, true) => at = Some(i),
            (Some(s), false) => {
                words.push((s, i));
                at = None;
            }
            _ => {}
        }
    }
    if let Some(s) = at {
        words.push((s, text.len()));
    }
    words
}

/// Every page key a render of these quests could ask about.
///
/// # Why this exists, and what makes it dangerous
///
/// `quest_list` and `quest_page` used to be handed *every* item, creature and
/// zone key on the site so they could ask, a few hundred times, whether a
/// name has a page. Building those three sets is three unions over the whole
/// corpus: 54 ms of an 80 ms `/quests`. Asking only about the names actually
/// on the page is 4x cheaper and reaches an index --- see
/// [`Store::item_pages_among`](eqldb_core::store::Store::item_pages_among).
///
/// The danger is that this is an *enumeration* of what the renderers look up,
/// and a lookup added there and not here is a link that quietly is not drawn.
/// Nothing errors; the page just has one fewer anchor on it. So the two are
/// held together by a test that renders both pages with the full sets and
/// with these, and asserts the HTML is byte-identical --- see
/// `narrowing_the_page_keys_draws_the_same_page`.
///
/// Every lookup is one of five shapes, and they are listed here in the order
/// the renderers make them.
pub struct WantedKeys {
    pub items: std::collections::BTreeSet<String>,
    pub npcs: std::collections::BTreeSet<String>,
    pub zones: std::collections::BTreeSet<String>,
}

/// Which of the two pages is asking.
///
/// They render different fields, and the difference is most of the cost: the
/// list draws a giver and a zone per row, and the page draws a whole
/// walkthrough. Collecting the walkthrough's candidates for the list would
/// be fifty quests' worth of steps in an `IN` list that nothing looks at ---
/// and the parameters are not free, because PostgreSQL plans the statement at
/// bind time and the plan grows with them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rendered {
    /// `quest_list`: the giver and zone columns, and the reward.
    List,
    /// `quest`: those, plus how it starts, its steps and what it asks for.
    Page,
}

pub fn quest_wanted_keys(quests: &[QuestView], shown: Rendered) -> WantedKeys {
    let mut prose: std::collections::BTreeSet<String> = Default::default();
    let mut items: std::collections::BTreeSet<String> = Default::default();

    for q in quests {
        // 1. `prose_links`, on every field the page in question runs it over.
        prose_candidates(&q.giver, &mut prose);
        prose_candidates(&q.zone, &mut prose);
        if shown == Rendered::Page {
            prose_candidates(&q.start, &mut prose);
            for step in &q.steps {
                prose_candidates(step, &mut prose);
            }
        }

        // 2. `reward_parts`, which asks about each comma-separated piece
        //    before it decides whether the reward is a list at all.
        for part in q.reward.split(',').map(str::trim) {
            items.insert(eqldb_core::store::base_key(
                eqldb_core::store::trim_quest_item(part),
            ));
            // 3. `quest_item` on each part, which asks under the split name.
            //    `Bixie Stinger` and `Bixie Stinger (Sky)` are two keys and
            //    the quest decides which it means.
            items.insert(quest_item_key(part, &q.name));
        }
        // 4. `quest_item` on the whole reward, and --- on the page only ---
        //    on everything the quest asks the reader to carry.
        items.insert(quest_item_key(&q.reward, &q.name));
        if shown == Rendered::Page {
            for entry in &q.items {
                items.insert(quest_item_key(entry, &q.name));
            }
        }
        // 5. `reward_link`, which asks whether the reward is an item before
        //    it offers the achievement instead.
        items.insert(eqldb_core::store::base_key(
            eqldb_core::store::trim_quest_item(&q.reward),
        ));
    }

    // Prose can name any of the three, and the linker tries them in that
    // order, so every candidate goes to every set.
    items.extend(prose.iter().cloned());
    WantedKeys {
        npcs: prose.clone(),
        zones: prose,
        items,
    }
}

/// The key `quest_item` will look an entry up under.
///
/// The same three calls it makes, in the same order, rather than an
/// approximation of them: trim the count and the parenthetical off, let the
/// quest choose between two items of one name, then key it.
fn quest_item_key(entry: &str, quest: &str) -> String {
    let name = eqldb_core::store::trim_quest_item(entry);
    eqldb_core::store::base_key(&eqldb_core::store::split_quest_item(name, quest))
}

/// Every key [`prose_links`] could look up while rendering `text`.
///
/// A superset, deliberately: the linker stops at the first candidate that
/// hits and this does not, so it names spans the linker would never reach.
/// An extra key costs one more value in an `IN` list; a missing one is a link
/// that quietly is not drawn, which is the failure this whole narrowing has
/// to be safe against.
///
/// Both spellings of each span, because the linker tries both — the plain key
/// and the article-folded creature key.
pub(crate) fn prose_candidates(text: &str, out: &mut std::collections::BTreeSet<String>) {
    let words = words(text);
    for i in 0..words.len() {
        let (start, _) = words[i];
        if !text[start..].chars().next().is_some_and(char::is_uppercase) {
            continue;
        }
        for j in i..words.len().min(i + LONGEST) {
            let cand = &text[start..words[j].1];
            out.insert(eqldb_core::store::key(cand));
            out.insert(eqldb_core::store::creature_key(cand));
        }
    }
}

/// What a walkthrough's prose names, linked where the name has a page.
///
/// "Kill Cazic-Thule in The Plane of Fear" is four facts and was four pieces
/// of plain text. The reader who wants to know what they are walking into has
/// to go and search for it, which is the one thing this site exists to save
/// them.
///
/// The rule is deliberately narrow, because prose is not a field and a wrong
/// link here invents a claim the walkthrough did not make:
///
///   * A candidate must begin a word and begin with a capital. Names in this
///     game are capitalised and the words around them are not, which throws
///     out almost everything on its own.
///   * It must match a page key exactly, so nothing is guessed. `npc_pages`
///     and `zone_pages` are what `creature()` and `zone()` will actually
///     answer to, so a link drawn here cannot 404.
///   * Longest wins, and creatures beat zones at the same length. Otherwise
///     "Innoruuk, the Prince of Hate" links as far as "Innoruuk" and stops,
///     and the rest of the god's name trails after the link as loose text.
///
/// A sentence-initial word is the weak spot — it is capitalised for grammar
/// rather than because it is a name — and it is left in rather than special
/// cased, since the page keys are the real filter and "Kill" is not a
/// creature.
pub(super) fn prose_links(
    text: &str,
    npc_pages: &std::collections::BTreeSet<String>,
    zone_pages: &std::collections::BTreeSet<String>,
    item_pages: &std::collections::BTreeSet<String>,
) -> Markup {
    let words = words(text);

    enum Seg<'a> {
        Text(&'a str),
        Npc(&'a str),
        Zone(&'a str),
        Item(&'a str),
    }
    let mut out: Vec<Seg> = Vec::new();
    let mut done = 0usize; // bytes already emitted
    let mut i = 0usize;
    while i < words.len() {
        let (start, _) = words[i];
        if !text[start..].chars().next().is_some_and(char::is_uppercase) {
            i += 1;
            continue;
        }
        let mut hit = None;
        for j in (i..words.len().min(i + LONGEST)).rev() {
            let end = words[j].1;
            let cand = &text[start..end];
            let k = eqldb_core::store::key(cand);
            // Or the same name with its article off. A candidate has to
            // start with a capital — otherwise every word of prose is a
            // candidate — so "undead knight" inside "An undead knight" is
            // never tried on its own, and the bestiary holds the folded
            // form because the parser strips the article when it records
            // one. Without this the Darkforge quest could not link to its
            // own giver, whose page exists and whose name it prints.
            let folded = eqldb_core::store::creature_key(cand);
            if npc_pages.contains(&k) || npc_pages.contains(&folded) {
                hit = Some((j, Seg::Npc(cand)));
                break;
            }
            if zone_pages.contains(&k) {
                hit = Some((j, Seg::Zone(cand)));
                break;
            }
            // Items last. A step naming what to carry is the reader's next
            // click, and "Buy or loot Bandages" had no way to reach the
            // item it names. Tried after the other two so a creature or a
            // zone sharing a name keeps the link it already had, and still
            // only where the candidate starts with a capital -- which is
            // what keeps `ale`, `jade` and `topaz` in ordinary prose from
            // becoming links.
            if item_pages.contains(&k) {
                hit = Some((j, Seg::Item(cand)));
                break;
            }
        }
        match hit {
            Some((j, seg)) => {
                if done < start {
                    out.push(Seg::Text(&text[done..start]));
                }
                out.push(seg);
                done = words[j].1;
                i = j + 1;
            }
            None => i += 1,
        }
    }
    if done < text.len() {
        out.push(Seg::Text(&text[done..]));
    }

    html! {
        @for seg in &out {
            @match seg {
                Seg::Text(t) => (t),
                Seg::Npc(n) => (npc_link(n)),
                Seg::Zone(z) => (zone_link(z)),
                Seg::Item(i) => (item_link(i)),
            }
        }
    }
}

/// The operator's controls, on a server that is allowed to have them.
///
/// Deciding a quest is ready means reading it, so the decision happens on this
/// page. Before this the action happened in a terminal with the name copied
/// across, which is how two marks landed on `druid_test_of_wolf` while the
/// quest is `druid test of wolf` — matching nothing, and reported as success.
///
/// It says what the quest is before it offers to change it, and it says what
/// each state means, because "verified" and "published" are different
/// questions and the pair of them decides whether anybody can see the page.
fn quest_marks_block(csrf: &Csrf, marks: Option<&eqldb_core::store::QuestMarks>) -> Markup {
    let Some(m) = marks else { return html! {} };
    let url = |action: &str| format!("/quest/{}/{action}", eqldb_core::slug(&m.key));
    html! {
        .marks {
            p.sub style="margin:0 0 8px" {
                strong { "Operator" }
                " — this server shows unreleased quests, so it can mark them."
            }
            p style="margin:0 0 10px" {
                @if m.released() {
                    span.tag { "released" }
                    " Published and verified: a reader can see this page."
                } @else if m.published && !m.verified {
                    span.tag { "not released" }
                    " Published, but nobody has said they ran it. Still hidden."
                } @else if !m.published && m.verified {
                    span.tag { "not released" }
                    " Verified and not published. Still hidden — this is the \
                     pair that is easy to leave half done."
                } @else {
                    span.tag { "not released" }
                    " Neither published nor verified."
                }
                @if m.draft { " " span.tag { "draft" } }
            }
            .rows {
                form method="post" action=(url(if m.published { "unpublish" } else { "publish" })) {
                    (csrf.field())
                    button { @if m.published { "Hold back" } @else { "Publish" } }
                    span.sub { " — is this worth showing at all" }
                }
                form method="post" action=(url(if m.verified { "unverify" } else { "verify" })) {
                    (csrf.field())
                    button { @if m.verified { "Un-verify" } @else { "Verify" } }
                    span.sub { " — has somebody actually run it" }
                }
                form method="post" action=(url(if m.draft { "undraft" } else { "draft" })) {
                    (csrf.field())
                    button { @if m.draft { "Not a draft" } @else { "Mark draft" } }
                    span.sub { " — written from a log, not walked" }
                }
            }
        }
    }
}

/// What the coin came to, as the two ends of what was actually paid.
///
/// A range rather than a figure, because the point of the reading is that the
/// payment varies. One number here would be read as the price -- which is
/// exactly the mistake a single completion invites -- and an average of five
/// payments is an amount the game paid on none of them.
///
/// Where every payment matched there is no range, and it prints the one
/// figure rather than "x to x". `seen` is not shown; the range is the claim.
fn coin_reward(c: &eqldb_core::bundle::CoinReward) -> Markup {
    html! {
        p {
            "Coin: "
            @if c.high > c.low {
                (fmt::copper(c.low)) " to " (fmt::copper(c.high))
            } @else {
                (fmt::copper(c.low))
            }
        }
    }
}

// Each argument is a separate thing the page shows; a struct holding them
// would be this signature under another name.
#[allow(clippy::too_many_arguments)]
pub fn quest(
    csrf: &Csrf,
    q: &QuestView,
    turnins: &[TurnInRow],
    item_pages: &std::collections::BTreeSet<String>,
    npc_pages: &std::collections::BTreeSet<String>,
    zone_pages: &std::collections::BTreeSet<String>,
    // `map`: the zone's geometry and the markers to draw on it — the giver,
    // where somebody has walked to them. None when the zone has no map
    // installed or nobody has written the giver's position down.
    map: Option<(&str, &[eqldb_core::store::ZoneMarkerView])>,
    // What the `published` table says, and only on a server that may change
    // it. `None` in production, which is what makes the controls absent there
    // rather than merely disabled.
    marks: Option<&eqldb_core::store::QuestMarks>,
) -> Markup {
    let name = quests::split_unless_task(&q.name, q.task);
    html! {
        (quest_marks_block(csrf, marks))
        @if let Some(series) = &name.series {
            p.sub.series { (series) }
        }
        h1 { (name.title) }
        p.sub {
            @let mut parts: Vec<Markup> = Vec::new();
            // Linked only where there is somewhere to go. A walkthrough
            // names its giver whether or not anybody has met them with a log
            // running, and Brother Hayle and Inte Akera were both a link to
            // a 404 on the released site for exactly that reason: they were
            // written up from a test server and never walked up to here.
            @if !q.giver.is_empty() {
                @let _: () = parts.push(html! {
                    (prose_links(&q.giver, npc_pages, zone_pages, item_pages))
                });
            }
            @if !q.zone.is_empty() {
                @let _: () = parts.push(html! {
                    (prose_links(&q.zone, npc_pages, zone_pages, item_pages))
                });
            }
            (dotted(parts))
            @for c in &q.classes { " " span.tag { (c) } }
            " " (tracking_tag(q)) " " (verified_tag(q))
        }

        // A draft that has been released anyway: the walkthrough is as far
        // as anybody has got, and the reader is told so before the steps.
        @if q.draft {
            p.note.ok.in-progress {
                strong { "In progress." }
                " This quest is not finished yet; steps and rewards may be missing."
            }
        }

        // The tracking note and the hand-written note both lived here. The
        // first restated the tag beside the title — "no task" and then a
        // paragraph explaining what no task means — and the second explained
        // where the walkthrough came from on every page that had one. Both
        // are still facts; `source` and `task` are on the row and the tag is
        // in the header. Neither needed a paragraph.

        // What finishing it completes. Only shown when the client's own table
        // has exactly one achievement by that name — see QuestView — so this
        // never links into nothing.
        //
        // It used to point at the list with the name searched for, because
        // there was no achievement page. There is one now, so it goes
        // straight there and degrades to plain text when achievements are
        // held back.
        @if !q.achievement.is_empty() {
            h2 { "Counts towards" }
            p {
                (achievement_link_labelled(&q.achievement, &q.achievement))
                @if q.achievement_points > 0 {
                    " " span.unknown { (q.achievement_points) " pts" }
                }
            }
        }

        @if !q.start.is_empty() {
            h2 { "Starting it" }
            p { (prose_links(&q.start, npc_pages, zone_pages, item_pages)) }
        }

        // Where to stand. A walkthrough that opens "hail the Emissary" is
        // asking you to find somebody in a zone, and the position is already
        // on file — somebody walked there and wrote it down.
        // Closed by default, unlike the zone page's. Here the map is an
        // aside to the walkthrough rather than the thing being read, and a
        // full zone's geometry between "Starting it" and the steps pushes
        // the steps off the screen.
        @if let Some((svg, markers)) = map {
            @if !markers.is_empty() {
                details.mapfold {
                    summary {
                        "Where to find "
                        (if q.giver.is_empty() { "them" } else { &q.giver })
                    }
                    (zone_map(markers, svg, &q.zone))
                }
            }
        }

        @if !q.steps.is_empty() {
            h2 { "Steps" }
            ol { @for s in &q.steps { li { (prose_links(s, npc_pages, zone_pages, item_pages)) } } }
        }

        @if !q.items.is_empty() {
            h2 { "What it wants" }
            ul {
                // Only linked where the item has a page. A quest naming an
                // item is not evidence the item exists — the walkthrough is
                // somebody's prose, and Small Piece of High Quality Ore is
                // asked for by name and dropped by nothing on file.
                @for i in &q.items {
                    li { (quest_item(i, &q.name, item_pages)) }
                }
            }
        }

        @if !q.reward.is_empty() || q.reward_coin.is_some() || !q.reward_one_of.is_empty() {
            h2 { "Reward" }
            // A reward naming two items is written with a comma, and so is a
            // single item whose name has one: "Windhowl, Spirit Render" is a
            // choice of two weapons and "Aldryn, Blade of the Ocean" is one
            // sword. Nothing in the string tells them apart, so the split is
            // only taken when *every* piece is an item with a page — which
            // Windhowl and Spirit Render both are, and Aldryn is not.
            @if let Some(parts) = reward_parts(&q.reward, item_pages) {
                ul { @for p in &parts { li { (quest_item(p, &q.name, item_pages)) } } }
            } @else if let Some(ach) = reward_link(q, item_pages) {
                p { (achievement_link_labelled(ach, &q.reward)) }
            } @else {
                // 76 of the 97 named rewards are items this site has a page
                // for, and none of them linked. It is the thing a reader came
                // to see.
                p { (quest_item(&q.reward, &q.name, item_pages)) }
            }

            // The two parts of a reward a sentence states badly: coin that
            // is different every time, and a piece the game rolls for.
            @if let Some(c) = &q.reward_coin { (coin_reward(c)) }
            @if !q.reward_one_of.is_empty() {
                p { "One piece at random:" }
                ul {
                    @for i in &q.reward_one_of { li { (quest_item(i, &q.name, item_pages)) } }
                }
            }
        }

        // What the walkthrough above cannot tell you: which of the accepted
        // items is actually worth carrying back.
        @if !turnins.is_empty() { (turnin_table(turnins, TurnInBy::Npc)) }

        @if !q.notes.is_empty() {
            h2 { "Notes" }
            @for para in q.notes.split("\n\n") {
                @if !para.trim().is_empty() { p { (para.trim()) } }
            }
        }

        @if !q.dialogue.is_empty() {
            h2 { "What was said" }
            .wrap {
                table {
                    thead { tr { th { "Speaker" } th { "Line" } } }
                    tbody {
                        @for l in &q.dialogue {
                            tr {
                                td { strong { (l.speaker) } }
                                td { (l.text) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How many walkthrough steps, item slots and one-of rows the builder offers.
///
/// Sized from the quests already on file rather than guessed: the longest
/// walkthrough has 6 steps, the greediest quest asks for 10 items, and the
/// biggest random-reward set is 7. Headroom on the steps because that is the
/// column this page exists to fill -- 600 of the 622 quests have none.
///
/// Numbered rows rather than a repeated field name, for the reason the recipe
/// builder gives: a flat HTML form sends `step=a&step=b` and
/// `serde_urlencoded` keeps only the last, so a five-step walkthrough would
/// silently save as a one-step one.
pub const QUEST_STEP_ROWS: usize = 10;
pub const QUEST_ITEM_ROWS: usize = 10;
pub const QUEST_ONEOF_ROWS: usize = 8;

/// A photographed task waiting for somebody to write it up.
///
/// The handler's summary of one `site.content` row of kind `task`, because
/// the view has no business parsing a payload.
pub struct TaskShot {
    /// The content id, which is what the form sends back and what the handler
    /// marks written-up.
    pub id: String,
    pub name: String,
    pub objectives: usize,
    /// The lowest score any objective line carries, or `None` where the
    /// reader gave none. What the list sorts a reader's attention by.
    pub worst: Option<f64>,
}

/// What the builder shows when the Quest Journal has been photographed.
///
/// Two separate things, and the second is the reason the first is here:
/// `waiting` is a list of windows nobody has written up, and `opened` is the
/// one this form was opened on — its crops go above the form so that the
/// steps can be checked against the pixels they were read off. The reader is
/// good at this face and not perfect at it, and a wrong glyph in a step reads
/// as a typo rather than as a misreading.
#[derive(Default)]
pub struct FromTask<'a> {
    pub waiting: &'a [TaskShot],
    /// The content id this form was opened on, or `""`.
    pub opened: &'a str,
    /// Where to fetch that window's crops. Empty when the picture never
    /// arrived, which the page says rather than drawing a broken frame.
    pub crops: &'a [String],
}

/// The quest builder.
///
/// # What this form does not take, and why
///
/// **Dialogue.** `dialogue` is quest text as the client printed it, captured
/// from a log with a timestamp and a speaker. A text box here would invite
/// somebody to write down what they remember the NPC saying, and a
/// remembered line is indistinguishable on the page from a captured one. 601
/// of the 622 quests have dialogue and every line of it came out of a log.
///
/// **The coin reward.** `reward_coin` is the two ends and the count they came
/// from -- Tiam Khonsir paid five different amounts for five identical
/// hand-ins. That is a thing somebody watched happen more than once, not a
/// thing somebody states, and one figure typed into a box would read on the
/// page as the price. The prose `Reward` field takes "a few gold" perfectly
/// well.
///
/// Both are left to the parser, which is where the evidence is.
pub fn quest_builder(
    csrf: &Csrf,
    store: &Stated,
    stated: &[eqldb_core::bundle::Quest],
    npcs: &[String],
    zones: &[String],
    prefill: Option<&eqldb_core::bundle::Quest>,
    shot: &FromTask<'_>,
) -> Markup {
    let step = |n: usize| prefill.and_then(|q| q.steps.get(n)).map(String::as_str);
    let item = |n: usize| prefill.and_then(|q| q.items.get(n)).map(String::as_str);
    let oneof = |n: usize| {
        prefill
            .and_then(|q| q.reward_one_of.get(n))
            .map(String::as_str)
    };
    let txt = |f: fn(&eqldb_core::bundle::Quest) -> &str| prefill.map(f).unwrap_or("");
    html! {
        h1 { "Quest builder" }
        p.sub {
            "600 of the 622 quests on file have no walkthrough. A log can say a
             quest was completed, who gave it and what came back; the steps
             between are the part somebody has to write down."
        }
        (stated_note(store, "quest"))

        // The pictures the steps below were read off, above the form rather
        // than under it: a person checking a decoded line against the window
        // it came from should not have to scroll past the thing they are
        // checking to see it.
        @if !shot.opened.is_empty() {
            .sub {
                @if shot.crops.is_empty() {
                    "Opened from a photographed Quest Journal. The picture did
                     not arrive with the reading, so the steps below are the
                     reader's word alone — check them harder than usual."
                } @else {
                    "Opened from a photographed Quest Journal. The steps below
                     were read off this, and the reader is good at this face
                     rather than perfect at it: a wrong glyph reads as a typo."
                }
            }
            @for src in shot.crops {
                p { img src=(src) alt="the Quest Journal window this was read off"
                        loading="lazy" style="max-width:100%"; }
            }
        }

        datalist #npc-names { @for n in npcs { option value=(n); } }
        datalist #zone-names { @for z in zones { option value=(z); } }
        form.filters method="post" action="/admin/quest-builder" {
            (csrf.field())
            // The name the form opened on. A quest is keyed on its name, so
            // renaming one without this would leave the old one standing
            // beside the new -- see `demote_quest`.
            input type="hidden" name="was" value=(txt(|q| &q.name));
            // Which photograph this was written from, so that stating the
            // quest takes the window off the waiting list. Empty when nobody
            // opened it from one, and the handler does nothing with it then.
            input type="hidden" name="from_task" value=(shot.opened);
            label {
                "Quest "
                input type="text" name="name" required style="min-width:28ch"
                      value=(txt(|q| &q.name))
                      placeholder="what the journal calls it";
            }
            label {
                "Giver "
                input type="text" name="giver" list="npc-names" style="min-width:22ch"
                      value=(txt(|q| &q.giver));
            }
            label {
                "Zone "
                input type="text" name="zone" list="zone-names" style="min-width:18ch"
                      value=(txt(|q| &q.zone));
            }
            label {
                "Classes "
                input type="text" name="classes" style="min-width:16ch"
                      value=(prefill.map(|q| q.classes.join(", ")).unwrap_or_default())
                      placeholder="blank means anyone";
            }
            span.break {}
            label {
                "How it starts "
                input type="text" name="start" style="min-width:44ch"
                      value=(txt(|q| &q.start))
                      placeholder="the hail, the keyword, the prerequisite";
            }
            span.break {}
            label {
                "Achievement "
                input type="text" name="achievement" style="min-width:26ch"
                      value=(txt(|q| &q.achievement))
                      placeholder="exact name, or blank";
            }
            label {
                input type="checkbox" name="task" value="1"
                      checked[prefill.is_some_and(|q| q.task)];
                " the game tracks it as a task"
            }
            label {
                input type="checkbox" name="weekly" value="1"
                      checked[prefill.is_some_and(|q| q.weekly)];
                " and it resets weekly"
            }
            span.break {}
            .wrap {
                table {
                    thead { tr { th { "Steps, in the order you do them" } } }
                    tbody {
                        @for n in 0..QUEST_STEP_ROWS {
                            tr { td {
                                input type="text" name=(format!("step{}", n + 1))
                                      value=(step(n).unwrap_or(""))
                                      style="min-width:60ch";
                            } }
                        }
                    }
                }
            }
            span.break {}
            .wrap {
                table {
                    thead { tr { th { "What it asks for" } } }
                    tbody {
                        @for n in 0..QUEST_ITEM_ROWS {
                            tr { td {
                                input type="text" name=(format!("item{}", n + 1))
                                      value=(item(n).unwrap_or(""))
                                      style="min-width:34ch"
                                      placeholder=(if n == 0 { "Brass Ingot x4" } else { "" });
                            } }
                        }
                    }
                }
            }
            span.break {}
            label {
                "Reward "
                input type="text" name="reward" style="min-width:44ch"
                      value=(txt(|q| &q.reward))
                      placeholder="in words — a few gold, a Brass Medallion";
            }
            span.break {}
            .wrap {
                table {
                    thead { tr { th {
                        "One of these, picked by the game"
                    } } }
                    tbody {
                        @for n in 0..QUEST_ONEOF_ROWS {
                            tr { td {
                                input type="text" name=(format!("oneof{}", n + 1))
                                      value=(oneof(n).unwrap_or(""))
                                      style="min-width:34ch";
                            } }
                        }
                    }
                }
            }
            span.break {}
            label {
                "Notes "
                textarea name="notes" rows="3" style="min-width:60ch" {
                    (txt(|q| &q.notes))
                }
            }
            span.break {}
            button type="submit" { "State it" }
        }
        p.sub {
            "Stating a quest releases it: the gate wants a release mark and a
             verified mark, and writing the walkthrough down is what both of
             them mean. The dialogue and the coin figures stay with the
             parser — see the note on this page's code for why."
        }

        @if !shot.waiting.is_empty() {
            h2 { "Photographed, not yet written up" }
            p.sub {
                "Quest Journal windows somebody photographed and the reader
                 decoded. Opening one fills the form in with the task's name
                 and its objectives in order, and puts the picture above it.
                 The giver, the reward and how it starts are not in that
                 window — those are still yours to write."
            }
            .wrap {
                table {
                    thead { tr {
                        th { "Task" } th { "Objectives" } th { "Worst line" } th { }
                    } }
                    tbody {
                        @for t in shot.waiting {
                            tr {
                                td { (t.name) }
                                td { (t.objectives.to_string()) }
                                td {
                                    @match t.worst {
                                        // A percentage, not a bare fraction:
                                        // the number is the reader's own
                                        // confidence and reads as one.
                                        Some(w) => (format!("{:.1}%", w * 100.0)),
                                        None => span.unknown { "not scored" },
                                    }
                                }
                                td {
                                    a href=(format!("/admin/quest-builder?task={}", enc(&t.id))) {
                                        "write it up"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        h2 { "Stated so far" }
        @if stated.is_empty() {
            (empty("No quests stated yet."))
        } @else {
            .wrap {
                table {
                    thead { tr {
                        th { "Quest" } th { "Giver" } th { "Zone" }
                        th { "Steps" } th { }
                    } }
                    tbody {
                        @for q in stated {
                            tr {
                                td { (q.name) }
                                td { (npc_link(&q.giver)) }
                                td { (zone_link(&q.zone)) }
                                td { (q.steps.len().to_string()) }
                                td {
                                    a href=(format!("/admin/quest-builder?quest={}",
                                                    enc(&q.name))) { "edit" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod task_tests {
    use super::*;

    /// The rendered page with its runs of whitespace flattened.
    ///
    /// `maud` keeps the newlines and indentation of a multi-line string
    /// literal, so a sentence in the markup arrives with a line break and
    /// twenty spaces in the middle of it. Asserting on the source's own
    /// wording without this passes or fails on where the line happened to
    /// wrap.
    fn built(shot: &FromTask<'_>, prefill: Option<&eqldb_core::bundle::Quest>) -> String {
        let raw = rendered(shot, prefill);
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The same page, untouched, for assertions about the markup itself.
    fn rendered(shot: &FromTask<'_>, prefill: Option<&eqldb_core::bundle::Quest>) -> String {
        quest_builder(&Csrf(None), &Stated::Database, &[], &[], &[], prefill, shot).into_string()
    }

    /// The builder opened from a photograph shows the photograph.
    ///
    /// The whole reason the window travels: the reader is good at this face
    /// and not perfect at it, and a wrong glyph in a step reads as a typo
    /// rather than as a misreading. A form that showed the decoded steps
    /// alone would be asking somebody to confirm the machine's answer.
    #[test]
    fn a_form_opened_from_a_photograph_shows_it() {
        let quest = eqldb_core::bundle::Quest {
            name: "Curse of the Forest".into(),
            steps: vec!["Ask Orator Zikorisy [what happened here]".into()],
            task: true,
            ..Default::default()
        };
        let crops = vec!["/admin/reviews/abc123/crop".to_string()];
        let html = built(
            &FromTask {
                waiting: &[],
                opened: "row-1",
                crops: &crops,
            },
            Some(&quest),
        );
        assert!(
            html.contains("/admin/reviews/abc123/crop"),
            "the window is not on the page"
        );
        // And the form carries which window it was, so stating the quest
        // takes it off the waiting list.
        assert!(rendered(
            &FromTask {
                waiting: &[],
                opened: "row-1",
                crops: &crops
            },
            Some(&quest)
        )
        .contains(r#"name="from_task" value="row-1""#));
        assert!(html.contains("Ask Orator Zikorisy"));
        assert!(
            html.contains(r#"name="task" value="1" checked"#),
            "the journal window is the client's own task list"
        );
    }

    /// A reading whose picture never arrived says so.
    ///
    /// Rather than drawing a broken frame, and rather than saying nothing:
    /// steps with no window behind them are the reader's word alone, and
    /// somebody about to publish them should be told which case they are in.
    #[test]
    fn a_reading_with_no_picture_says_so_rather_than_drawing_a_hole() {
        let html = built(
            &FromTask {
                waiting: &[],
                opened: "row-1",
                crops: &[],
            },
            None,
        );
        assert!(
            html.contains("picture did not arrive with the reading"),
            "{html}"
        );
        assert!(
            !html.contains("<img"),
            "a frame was drawn for a picture that is not there"
        );
    }

    /// Nothing photographed, nothing said about photographs.
    ///
    /// The ordinary case: somebody writing a walkthrough from a log has no
    /// journal window and should not be shown an empty section implying they
    /// are missing one.
    #[test]
    fn the_builder_says_nothing_about_tasks_when_none_are_waiting() {
        let html = built(&FromTask::default(), None);
        assert!(!html.contains("Photographed"), "{html}");
        assert!(html.contains(r#"name="from_task" value="""#));
    }

    /// The list puts the badly-read window first, and the unscored last.
    ///
    /// Same order the item queue uses and for the same reason: the window
    /// that needs eyes is the one the machine was unsure about. An unscored
    /// reading is unmeasured rather than perfect, so it sorts after
    /// everything scored — a claim either way would be a lie about it.
    #[test]
    fn the_waiting_list_shows_what_the_reader_was_unsure_of() {
        let waiting = vec![
            TaskShot {
                id: "a".into(),
                name: "Curse of the Forest".into(),
                objectives: 8,
                worst: Some(0.9412),
            },
            TaskShot {
                id: "b".into(),
                name: "Typed By Hand".into(),
                objectives: 2,
                worst: None,
            },
        ];
        let html = built(
            &FromTask {
                waiting: &waiting,
                opened: "",
                crops: &[],
            },
            None,
        );
        assert!(html.contains("Photographed, not yet written up"));
        assert!(html.contains("94.1%"), "{html}");
        assert!(html.contains("not scored"));
        assert!(html.contains("/admin/quest-builder?task=a"));
        assert!(
            html.find("Curse of the Forest") < html.find("Typed By Hand"),
            "an unscored reading sorted above one the reader doubted"
        );
    }
}

#[cfg(test)]
mod narrowing_tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| eqldb_core::store::key(n)).collect()
    }

    /// A quest touching every shape of lookup the two pages make.
    fn a_quest(name: &str, giver: &str, zone: &str, reward: &str, achievement: &str) -> QuestView {
        QuestView {
            name: name.into(),
            giver: giver.into(),
            zone: zone.into(),
            classes: vec!["Paladin".into()],
            start: "Speak to Kaz N`Dek about the Soulfire".into(),
            steps: vec![
                "Kill Cazic-Thule in The Plane of Fear".into(),
                "Bring the Bone Chips back".into(),
            ],
            items: vec!["Bone Chips x4".into()],
            reward: reward.into(),
            reward_coin: None,
            reward_one_of: Vec::new(),
            notes: String::new(),
            dialogue: Vec::new(),
            source: "manual".into(),
            achievement: achievement.into(),
            achievement_points: 0,
            updated: 0,
            contributors: 1,
            task: false,
            weekly: false,
            verified: true,
            draft: false,
        }
    }

    fn quests() -> Vec<QuestView> {
        vec![
            // Prose naming a creature and a zone, a carried item, and a
            // single-item reward.
            a_quest(
                "Paladin — Soulfire",
                "Kaz N`Dek in Befallen",
                "Befallen",
                "Soulfire",
                "",
            ),
            // A reward that is a list of two items, which is the shape
            // `reward_parts` exists for.
            a_quest(
                "Sky — Windhowl",
                "Gorgalosk",
                "The Plane of Sky",
                "Windhowl, Spirit Render",
                "",
            ),
            // A reward that is not an item at all, which is the shape
            // `reward_link` exists for -- and it asks about the reward's key
            // before it decides that.
            a_quest(
                "Race Unlock",
                "a mysterious Emissary",
                "Qeynos Hills",
                "Unlocks the Iksar race",
                "Race Unlock - Iksar",
            ),
            // A name that is both a creature and an item, which is what makes
            // the *creature* half of the narrowing testable at all.
            //
            // `npc_link` asks the slug index rather than these sets, and the
            // index is empty in every unit test, so a creature renders as
            // plain text here whether or not its key was passed in. A name in
            // both sets does not: `prose_links` tries creatures first, so
            // holding the key renders plain text and dropping it falls
            // through to an item link. The bytes differ, and a `wanted_keys`
            // that forgot the creature set would fail.
            a_quest(
                "Both — Sonic Wolf",
                "Sonic Wolf",
                "Blackburrow",
                "Soulfire",
                "",
            ),
        ]
    }

    /// Everything on this imaginary site that has a page.
    ///
    /// Decoys included on purpose: if the narrowing did nothing, the sets
    /// below would come back the same size and the assertion that they
    /// shrink would fail, and this test would be comparing a page against
    /// itself.
    fn full() -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        let items = keys(&[
            "Soulfire",
            "Windhowl",
            "Spirit Render",
            "Bone Chips",
            // Both a creature and an item, deliberately -- see `quests`.
            "Sonic Wolf",
            "Rusty Dagger",
            "Bronze Sword",
            "Cracked Staff",
        ]);
        let npcs = keys(&[
            "Kaz N`Dek",
            "Cazic-Thule",
            "Gorgalosk",
            "a mysterious Emissary",
            "Sonic Wolf",
            "a decaying skeleton",
            "an orc pawn",
        ]);
        let zones = keys(&[
            "Befallen",
            "The Plane of Fear",
            "The Plane of Sky",
            "Qeynos Hills",
            "Lower Guk",
            "Blackburrow",
        ]);
        (items, npcs, zones)
    }

    fn narrowed(qs: &[QuestView]) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        let (items, npcs, zones) = full();
        let w = quest_wanted_keys(qs, Rendered::List);
        (
            items.intersection(&w.items).cloned().collect(),
            npcs.intersection(&w.npcs).cloned().collect(),
            zones.intersection(&w.zones).cloned().collect(),
        )
    }

    fn list(i: &BTreeSet<String>, n: &BTreeSet<String>, z: &BTreeSet<String>) -> String {
        let qs = quests();
        let total = qs.len();
        quest_list(
            &qs,
            total,
            &[],
            &["Paladin".to_string()],
            "",
            "",
            false,
            1,
            50,
            i,
            n,
            z,
            &Default::default(),
            false,
            html! {},
        )
        .into_string()
    }

    fn page(
        q: &QuestView,
        i: &BTreeSet<String>,
        n: &BTreeSet<String>,
        z: &BTreeSet<String>,
    ) -> String {
        super::quest(&Csrf(None), q, &[], i, n, z, None, None).into_string()
    }

    /// The narrowed sets draw the same page as the whole corpus does.
    ///
    /// This is the only thing standing between `wanted_keys` and a silent
    /// loss. It is an *enumeration* of what the renderers look up, and a
    /// lookup added to `quest_list` or `quest` and not to it does not fail,
    /// error or warn -- the page simply comes back with one fewer anchor on
    /// it, on a name that used to be a link.
    ///
    /// So the assertion is on the bytes, not on a count of links: any
    /// difference at all, anywhere on either page, fails it.
    #[test]
    fn narrowing_the_page_keys_draws_the_same_page() {
        let qs = quests();
        let (fi, fn_, fz) = full();
        let (ni, nn, nz) = narrowed(&qs);

        // The narrowing has to actually narrow, or this compares a page with
        // itself and would pass with `wanted_keys` returning everything.
        assert!(
            ni.len() < fi.len() && nn.len() < fn_.len() && nz.len() < fz.len(),
            "nothing was narrowed away: items {}/{}, npcs {}/{}, zones {}/{}",
            ni.len(),
            fi.len(),
            nn.len(),
            fn_.len(),
            nz.len(),
            fz.len(),
        );

        assert_eq!(
            list(&fi, &fn_, &fz),
            list(&ni, &nn, &nz),
            "the quest list draws differently when the page keys are narrowed \
             to the names on it -- `wanted_keys` is missing a lookup that \
             `quest_list` makes"
        );

        for q in &qs {
            let one = quest_wanted_keys(std::slice::from_ref(q), Rendered::Page);
            let (fi, fn_, fz) = full();
            let (i, n, z) = (
                fi.intersection(&one.items)
                    .cloned()
                    .collect::<BTreeSet<_>>(),
                fn_.intersection(&one.npcs)
                    .cloned()
                    .collect::<BTreeSet<_>>(),
                fz.intersection(&one.zones)
                    .cloned()
                    .collect::<BTreeSet<_>>(),
            );
            assert_eq!(
                page(q, &fi, &fn_, &fz),
                page(q, &i, &n, &z),
                "{} draws differently when its page keys are narrowed",
                q.name
            );
        }
    }

    /// And the pages are not blank: they really do draw the links.
    ///
    /// Without this the test above would hold just as well for two renders
    /// that link nothing, which is the state it exists to detect.
    #[test]
    fn the_fixture_actually_draws_the_links_it_is_narrowing() {
        let (fi, fn_, fz) = full();
        let html = list(&fi, &fn_, &fz);
        for expected in ["/item/soulfire", "/item/windhowl", "/zone/Befallen"] {
            assert!(
                html.contains(expected),
                "the list draws no {expected} link: {html}"
            );
        }
        let qs = quests();
        let page_html = page(&qs[0], &fi, &fn_, &fz);
        assert!(
            page_html.contains("/item/bone%20chips") || page_html.contains("/item/bone_chips"),
            "the carried item is not linked: {page_html}"
        );
    }

    /// What the render test cannot reach, asked of `wanted_keys` directly.
    ///
    /// A creature named in prose renders as plain text in every unit test,
    /// and so does an item named in prose: both go through `is_page`, which
    /// reads the slug index, and the index is deliberately empty here --
    /// "answers false before `learn_slugs` has run, which is every unit
    /// test". Only zone links and the ungated `item_link_known` behind
    /// `quest_item` actually draw, so a creature key dropped from
    /// `wanted_keys` would not change a byte of the rendered page *in a
    /// test*, while changing it on the site.
    ///
    /// So the creature and prose-item halves are held here instead, by
    /// naming the keys rather than by re-deriving them: a list computed the
    /// same way the code under test computes it would agree with any bug it
    /// had.
    #[test]
    fn the_keys_a_quest_wants_are_the_names_it_prints() {
        let w = quest_wanted_keys(&quests(), Rendered::Page);

        // Prose can name any of the three, so every span goes to every set.
        for name in [
            "Kaz N`Dek",         // the giver, and again in `start`
            "Befallen",          // the zone column
            "Cazic-Thule",       // a step's creature
            "The Plane of Fear", // a step's zone
            "Gorgalosk",
            "Sonic Wolf",
        ] {
            let k = eqldb_core::store::key(name);
            assert!(w.npcs.contains(&k), "{name} is not in the creature keys");
            assert!(w.zones.contains(&k), "{name} is not in the zone keys");
            assert!(w.items.contains(&k), "{name} is not in the item keys");
        }

        // And what only the item lookups ask about: the reward, both halves
        // of a two-item reward, and what the quest asks the reader to carry
        // -- which is `Bone Chips x4` in the field and `bone chips` as a key.
        for name in ["Soulfire", "Windhowl", "Spirit Render", "Bone Chips"] {
            let k = eqldb_core::store::base_key(name);
            assert!(w.items.contains(&k), "{name} is not in the item keys");
        }

        // The narrowing is a narrowing: nothing on the imaginary site that
        // these quests do not mention comes along.
        let (fi, fn_, fz) = full();
        for (what, wanted, whole) in [
            ("items", &w.items, &fi),
            ("creatures", &w.npcs, &fn_),
            ("zones", &w.zones, &fz),
        ] {
            let kept = whole.intersection(wanted).count();
            assert!(
                kept < whole.len(),
                "{what}: every key on the site survived the narrowing"
            );
        }
    }

    /// One Status column, saying each quest's state outright: verified, in
    /// progress, and unverified rather than a blank.
    #[test]
    fn the_list_has_a_status_column() {
        let mut qs = vec![
            a_quest("Walked", "", "", "", ""),
            a_quest("Half Done", "", "", "", ""),
            a_quest("Written Up", "", "", "", ""),
        ];
        // Checked as far as it goes, and unfinished: in progress.
        qs[1].draft = true;
        qs[2].verified = false;
        let none = BTreeSet::new();
        let page = quest_list(
            &qs,
            3,
            &[],
            &[],
            "",
            "",
            false,
            0,
            50,
            &none,
            &none,
            &none,
            &Default::default(),
            false,
            html! {},
        )
        .into_string();
        assert!(page.contains(">Status"), "no Status heading");
        assert!(
            !page.contains(">Verified"),
            "the Verified column is still there"
        );
        for label in ["verified", "in progress", "unverified"] {
            assert!(
                page.contains(&format!(">{label}</span>")),
                "no {label} status"
            );
        }
    }
}
