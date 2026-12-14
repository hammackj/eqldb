//! One window read off a screenshot, on its way to a person.
//!
//! # Why the shape is here and not in the handler
//!
//! Because two programs have to agree on it and neither of them can see the
//! other: `ocr/push.py` on the workstation writes it, `POST /api/readings`
//! reads it, and between them is a network and a version skew. `bundle.rs` is
//! the same problem already solved --- a wire format the exporter writes and
//! the ingest reads --- and it lives here for the same reason. A struct in
//! the web crate would be a shape the sender could only learn by reading a
//! handler.
//!
//! # What is checked and what is not
//!
//! `record` is not checked past its name. It holds whatever the item reader
//! read off a window --- stats, effects, a value in copper, a checkbox label
//! --- and the set of those grows every time somebody photographs a kind of
//! item the parser has not seen. A schema here would refuse the first window
//! of a new kind, which is exactly the window most worth looking at. So it
//! travels as JSON and the review page renders whatever is in it.
//!
//! What *is* checked is everything the queue itself stands on: there is a
//! crop name, it is a filename rather than a path, and the record names an
//! item. Without those three the row cannot be listed, its picture cannot be
//! found, and nobody can say what it is a reading of.
//!
//! # `original` is not `record`
//!
//! They start equal and diverge the moment an editor corrects a field. The
//! parser's answer is kept because it is the evidence for every later claim
//! about how often the parser is right --- `ocr/metrics.json` is built from
//! exactly this comparison --- and because a correction that turns out to be
//! the mistake needs something to go back to.

use anyhow::{ensure, Context as _, Result};
use serde::{Deserialize, Serialize};

/// One line of a task's Quest Journal window.
///
/// `done` is the objective's colour rather than a checkbox: the client draws
/// a finished objective green and an unfinished one white, and the Status
/// column beside it — `0/1` — decodes to nothing in this face. So the colour
/// is the whole of it, which is why it is carried from the reader rather than
/// derived here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Objective {
    pub text: String,
    /// The Zone column, where the journal names one.
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub done: bool,
    /// The reader's confidence in the line, where it had one.
    #[serde(default)]
    pub score: Option<f64>,
}

/// What one window said, as the sender posted it.
///
/// `Default` so that a test can build one field at a time; everything
/// optional is optional because the reader genuinely may not have it. A
/// window with no `fields` map is a reading somebody typed rather than one a
/// parser produced, and the page shows it without per-field confidence
/// instead of refusing it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Reading {
    /// The crop's filename, e.g. `ocr_004088_0.png`. The key the sender's own
    /// verdict files use, so it is what a verdict is matched back on.
    pub crop: String,

    /// The item facts, keyed the way `items_to_import.json` keys them.
    #[serde(default)]
    pub record: serde_json::Value,

    /// The parser's answer, before anybody edited it. Filled in from `record`
    /// on the way in when the sender does not supply it, so a row always has
    /// one --- see [`Reading::check`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<serde_json::Value>,

    /// Per-field confidence: `{"item": {"value", "score", "raw", "accept",
    /// "dist", "margin", "line"}}`. Rendered, never interpreted.
    #[serde(default)]
    pub fields: serde_json::Value,

    /// The fields the parser abstained on. What the page sorts worst-first.
    #[serde(default)]
    pub needs_review: Vec<String>,

    /// The decoded lines, in reading order, with their scores. The other half
    /// of the evidence: a field is wrong somewhere, and the line is where.
    #[serde(default)]
    pub lines: serde_json::Value,

    /// The digest `POST /api/shots` answered with, which is where the crop
    /// itself is. Empty means the picture was not sent, and the review page
    /// says so rather than rendering a broken frame.
    #[serde(default)]
    pub shot_key: String,

    /// `png`, `jpg`. Which file under `shots/` the digest names.
    #[serde(default)]
    pub shot_format: String,

    /// Which fields a person has changed, by name. Starts empty and is what
    /// the workstation writes into `ocr_accepted.jsonl`'s `edited`.
    #[serde(default)]
    pub edited: Vec<String>,

    /// What the site was serving for this item when the window was read, as
    /// `ocr/onsite.py` computed it. Carried rather than recomputed: the
    /// comparison is against the bundle's field vocabulary, which the site
    /// does not have in this form, and a diff computed at review time would
    /// be against a site the reading may already have changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onsite: Option<serde_json::Value>,

    /// Whatever identifies the reader that produced this --- its version
    /// fingerprint, in practice. A run of misreadings traced to one build is
    /// only traceable if the build is on the row.
    #[serde(default)]
    pub reader: String,

    /// When it was read, as a unix timestamp. Not when it was received: a
    /// batch pushed a day late is still a day-old reading.
    #[serde(default)]
    pub read_at: i64,

    /// The contributor whose token posted it. Set by the endpoint from the
    /// token, never from the body --- the same rule `Bundle::check_sender`
    /// exists for. A name in the body would let one key speak for everybody.
    #[serde(default)]
    pub contributor: String,

    /// Which sprite the matcher says this window drew.
    ///
    /// The item window contains its own icon, so the crop already holds the
    /// answer --- `pipeline/rank_icons.py` matches it against the client's
    /// sheets on the machine that has them. Carried rather than recomputed,
    /// for the reason `views::review::icon_picker` gives: the ranking needs
    /// numpy, 380 sheets indexed into memory and the crop's pixels, none of
    /// which the web process has or should acquire on a request.
    ///
    /// Absent means the sender did not match one, which is not the same as
    /// matching none: every reading sent before this field existed has no
    /// icon and no opinion about icons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<i64>,

    /// The matcher's confidence and its margin over the runner-up.
    ///
    /// Zero from a sender that did not supply them. `site::icons::Pick` reads
    /// zero as *no score* rather than a bad one, which is the same
    /// distinction and the reason these travel with the number rather than
    /// being dropped.
    #[serde(default, skip_serializing_if = "crate::reading::is_zero")]
    pub icon_score: f64,
    #[serde(default, skip_serializing_if = "crate::reading::is_zero")]
    pub icon_gap: f64,

    /// The runners-up, best first, as `(icon, score)`.
    ///
    /// The matcher ranks every sprite and the top one is often not the
    /// answer: just under half the readings queued on 9 September matched
    /// below the bar, and for those the right sprite is usually a place or
    /// two down rather than absent. Deciding between a dozen is quick;
    /// hunting through 13,680 is not, and that is the choice the picker
    /// offered before this.
    ///
    /// Includes the winner as its first entry, so the list is the ranking
    /// rather than the ranking minus one and there is no off-by-one to get
    /// wrong at the far end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icon_candidates: Vec<(i64, f64)>,
}

/// So a reading sent by a matcher-less sender serialises the way it arrived.
pub(crate) fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The score a lone crop's icon match has to clear to stand on its own.
///
/// `tools/match-item-icons.py --min-score`, which is where this number was
/// settled and against which it was measured. Not restated as a new
/// judgement: a match good enough for the batch importer to write into
/// `assets/item-icons.json` is good enough to write here, and a match the
/// batch would have refused must not become an icon just because it arrived
/// by a different road.
pub const ICON_MIN_SCORE: f64 = 0.80;

/// And the margin over the runner-up. `--min-gap`, for the same reason.
///
/// The floor alone is not enough. Two near-identical sprites both match at
/// 0.95 and the winner is decided by 0.0007, which is not a decision --- and
/// the hedge icons that match everything sit at about 0.70 with a small gap,
/// which is the shape this pair is here to refuse.
pub const ICON_MIN_GAP: f64 = 0.04;

impl Reading {
    /// Whether this reading's icon match can stand without somebody looking.
    ///
    /// A match below the bar is still carried and still shown --- it is a
    /// suggestion for whoever is already looking at the window, which is
    /// worth more than nothing and much less than a fact. Writing it anyway
    /// would put a confident wrong sprite on a page, and a wrong icon that
    /// looks decided is worse than no icon: nobody re-checks it.
    pub fn icon_is_certain(&self) -> bool {
        self.icon.is_some_and(|n| n > 0)
            && self.icon_score >= ICON_MIN_SCORE
            && self.icon_gap >= ICON_MIN_GAP
    }

    /// The item this is a reading of, or `""`.
    pub fn item(&self) -> &str {
        self.record
            .get("item")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
    }

    /// The task this is a reading of, or `""`.
    ///
    /// A Quest Journal window rather than an Item Display one. The two are
    /// photographed by the same person on the same evening and decoded by the
    /// same reader, so they travel the same way; what differs is what the
    /// record names and, therefore, what a person is being asked about. An
    /// item reading asks "did the machine read this window right"; a task
    /// reading asks that and then hands the answer to somebody writing a
    /// walkthrough.
    pub fn task(&self) -> &str {
        self.record
            .get("task")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
    }

    /// Whether this is a task reading, which decides where it is queued.
    ///
    /// On the record naming a task, not on the absence of an item: a window
    /// that names neither is a reading of nothing and is refused outright by
    /// [`Self::check`], and one that somehow named both should be treated as
    /// the more specific thing rather than silently filed as an item.
    pub fn is_task(&self) -> bool {
        !self.task().trim().is_empty()
    }

    /// What the row is queued under: the task, or the item.
    pub fn subject(&self) -> &str {
        if self.is_task() {
            self.task()
        } else {
            self.item()
        }
    }

    /// The objectives, in the order the journal lists them.
    ///
    /// Empty for an item reading, and empty for a task window whose objective
    /// rows did not decode — which is a real state and not an error. The task
    /// row itself reads at a different confidence from the objectives under
    /// it, and a window that names the task and nothing else is still worth
    /// somebody's eyes.
    pub fn objectives(&self) -> Vec<Objective> {
        self.record
            .get("steps")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter()
                    .map(|r| Objective {
                        text: r
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        zone: r
                            .get("zone")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        done: r.get("done").and_then(|v| v.as_bool()).unwrap_or(false),
                        score: r.get("score").and_then(|v| v.as_f64()),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The name the site files this reading under (EQLDB-291).
    ///
    /// The subject, except for a Lore-tab window, which is filed as
    /// `<item> (Lore tab)`. A reading is keyed on what it names and only one
    /// per key can be live, so the two tabs of one item -- one the stats, the
    /// other the lore -- competed, and accepting either stood the other down.
    /// They are two windows saying two different things about one item, and
    /// both belong on its page; the facts already fold a Lore window into the
    /// item's row rather than replacing it.
    ///
    /// The window, not the lore: a Description reading that carries the
    /// lore line as well (some were merged that way by hand) is still the
    /// item's reading, so it is the tab, or a reading of nothing but lore,
    /// that is filed apart -- not [`Self::lore_tab`], which answers whether
    /// any lore was read.
    pub fn content_name(&self) -> String {
        let lore_window = self.record.get("tab").and_then(|v| v.as_str()) == Some("Lore")
            || matches!(self.as_item_facts(), Ok(Some(f)) if f.lore_only());
        if !self.is_task() && lore_window {
            format!("{} (Lore tab)", self.subject())
        } else {
            self.subject().to_string()
        }
    }

    /// Whether this is a reading of the item's **Lore tab**.
    ///
    /// A different kind of thing from every other window in the queue, and
    /// the queue could not tell: the Item Display window has two tabs, the
    /// Description tab carries the stats and the Lore tab carries one field,
    /// and both print the item's name. So a Lore window arrived looking
    /// exactly like a second reading of an item already judged --- which is
    /// what a reviewer would reasonably reject it as.
    ///
    /// The tab, not the text. `parse.py` flags a Lore tab whose text did not
    /// decode rather than dropping it, and that window is the one most worth
    /// a person's eyes; calling it something else on the strength of an
    /// empty field would hide it exactly when it matters. The second arm
    /// catches a window whose tab row was missed but whose lore came out.
    pub fn lore_tab(&self) -> bool {
        self.record.get("tab").and_then(|v| v.as_str()) == Some("Lore")
            || self
                .record
                .get("lore")
                .and_then(|v| v.as_str())
                .is_some_and(|l| !l.trim().is_empty())
    }

    /// This task reading as a quest to open the builder on.
    ///
    /// A journal window is not a walkthrough and this does not pretend to be
    /// one: it fills in the two things the window actually states — what the
    /// task is called and what it asks of you, in order — and leaves the
    /// giver, the reward, the start and the notes for the person, because
    /// nothing in the window says any of them.
    ///
    /// # What is deliberately not carried
    ///
    /// **Whether an objective is done.** [`Objective::done`] is the colour
    /// the client drew the line in, which is a fact about the photographer's
    /// evening. A walkthrough that said "kill six spiders (already done)"
    /// would be publishing one person's progress as a property of the task.
    ///
    /// **A zone the objectives do not agree on.** The journal names a zone
    /// per objective and a quest has one field for it, so it is filled in
    /// only where every objective that names a zone names the same one.
    /// Taking the first would put a five-zone task in whichever zone happened
    /// to be photographed at the top.
    ///
    /// **`ALL`.** That is the client's word for an objective you can complete
    /// anywhere, and it is what the whole of `Curse of the Forest` reads —
    /// eight objectives, every one of them `ALL`. It is not a place, there is
    /// no zone page for it, and a quest filed under it would link to nothing
    /// from a field that means somewhere.
    ///
    /// An objective that decoded as nothing is dropped rather than left as a
    /// blank step — a walkthrough with a hole in it reads as a step somebody
    /// forgot to write, and the crop is on the page for whoever wants to fill
    /// it in.
    pub fn as_quest(&self) -> crate::bundle::Quest {
        let objectives = self.objectives();
        let mut zones = objectives
            .iter()
            .map(|o| o.zone.trim())
            .filter(|z| !z.is_empty() && !z.eq_ignore_ascii_case("all"));
        let first = zones.next().unwrap_or_default();
        let agreed = zones.all(|z| z.eq_ignore_ascii_case(first));
        crate::bundle::Quest {
            name: self.task().trim().to_string(),
            zone: if agreed {
                first.to_string()
            } else {
                String::new()
            },
            steps: objectives
                .into_iter()
                .map(|o| o.text.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            // The window is the client's own task list, so this much is not a
            // guess: it is why the reading exists.
            task: true,
            ..Default::default()
        }
    }

    /// This item reading as the tooltip the site should hold.
    ///
    /// The Rust port of `pipeline/emit_itemfacts.py`, which is the step
    /// between `items_to_import.json` and the contract an export reads. It
    /// has to exist here because the readings accepted on the site never go
    /// back to the workstation to be projected: 41 of them were accepted and
    /// stranded for exactly that reason.
    ///
    /// `Ok(None)` means the reading is *held back*, not that it is bad. See
    /// [`Self::held_as_graded`].
    ///
    /// # Why the fields are not listed
    ///
    /// `emit_itemfacts.py` copies forty-one named fields across in two
    /// allowlists, and its own comment records what that costs: the list is
    /// one of a pair, `finalize_all.py` has the other, and a field added to
    /// one and not the other is dropped in silence. The Champion Arrows
    /// carried `fire_dmg` through finalize and arrived at the export as
    /// nothing, for one build, with nothing to catch it.
    ///
    /// So this deserialises instead. `record` is keyed the way
    /// `items_to_import.json` is keyed, `ItemFacts` names the fields the
    /// bundle has, and serde ignores what it was not told about — which is
    /// the same filter the allowlist implements, expressed once, in the
    /// struct that defines what a tooltip *is*. A field added to `ItemFacts`
    /// is carried from that moment with no second list to remember.
    ///
    /// # What is applied on top
    ///
    /// Only the three rules that are not a field copy: the graded holdback,
    /// the `(Augmented)` suffix coming off the item's name, and
    /// `(Exaltation)` coming off the names of the augments *in* it. The last
    /// two are the same rule pointed at different fields — a socket holds
    /// `Diamond of Ice (Exaltation)` and the page for it is `Diamond of Ice`
    /// — and getting them backwards files the reading under a name no page
    /// has.
    pub fn as_item_facts(&self) -> Result<Option<crate::bundle::ItemFacts>> {
        ensure!(
            !self.is_task(),
            "{} is a reading of a task, not of an item",
            self.crop
        );
        let mut f: crate::bundle::ItemFacts = serde_json::from_value(self.record.clone())
            .with_context(|| {
                format!("{}: the record does not read as an item tooltip", self.crop)
            })?;
        ensure!(
            !f.item.trim().is_empty(),
            "{}: the record names no item",
            self.crop
        );
        if Self::held_as_graded(&f) {
            return Ok(None);
        }
        f.item = strip_marker(&f.item, "(Augmented)");
        // Every reading in this queue came off a screenshot. Stated rather
        // than carried, because the record is the reader's output and the
        // reader has no opinion about what kind of evidence it is.
        f.source = "screenshot".into();
        for a in &mut f.augments {
            a.item = strip_marker(&a.item, "(Exaltation)");
        }
        for g in &mut f.granted_effects {
            g.by = strip_marker(&g.by, "(Exaltation)");
        }
        Ok(Some(f))
    }

    /// Whether the site must not build a base tooltip from this reading.
    ///
    /// A +10 weapon's numbers are the grade rule's *output*, so feeding them
    /// back in as an item's facts publishes an inference as a measurement.
    /// Worse, the window prints how far through a tier an item is and the
    /// stats overshoot within a tier rather than stepping at its end — so a
    /// reading taken at 13 / 16 states numbers belonging to no grade at all.
    ///
    /// An exaltation is exempt. It prints a tier line and is not an
    /// upgradeable item, so the line is not a grade; every reading the other
    /// two tests would otherwise catch is one, and exempting them returned 45
    /// usable readings to the contract when `emit_itemfacts.py` was measured.
    ///
    /// The other two tests are kept even though the rule reduces to the name
    /// suffix today, because an item that is *not* an exaltation and is
    /// caught part-way should be held whether or not one exists yet.
    ///
    /// Held is not discarded. The reading stays where it is, with its tier,
    /// and remains the evidence the grade rule was measured from.
    fn held_as_graded(f: &crate::bundle::ItemFacts) -> bool {
        if f.item.trim_end().ends_with("(Exaltation)") {
            return false;
        }
        f.tier > 0 || f.tier_observed.unwrap_or(0) > 0 || part_way(&f.tier_progress)
    }

    /// Refuse everything the queue could not stand on, and fill in what the
    /// sender may leave out.
    ///
    /// Takes `&mut self` because two of the four things it does are repairs
    /// rather than checks. Splitting them into `check` and `normalise` would
    /// mean a caller could do one and not the other, and the one they would
    /// forget is the one that fills in `original` --- which is silent, and
    /// costs the parser's answer for good.
    pub fn check(&mut self) -> Result<()> {
        self.crop = self.crop.trim().to_string();
        ensure!(
            !self.crop.is_empty(),
            "a reading needs the name of the crop it was read off"
        );
        // A filename, not a path. It is used to name a file in a verdict
        // listing and shown on a page, and `../` in either is somebody else's
        // problem to have.
        ensure!(
            !self.crop.contains('/')
                && !self.crop.contains('\\')
                && self.crop != "."
                && self.crop != ".."
                && self.crop.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | ' ')
                }),
            "{:?} is not a crop filename",
            self.crop
        );
        ensure!(
            self.record.is_object(),
            "a reading's `record` is the item's facts as an object"
        );
        ensure!(
            !self.subject().trim().is_empty(),
            "a reading's `record` has to name the thing it is a reading of — \
             `item` for an Item Display window, `task` for a Quest Journal \
             one. This names neither, so there is nothing to queue it under"
        );
        // Kept from the first version onward, so that a correction always has
        // something to be a correction *of*. A sender that supplies its own
        // is believed --- `push.py` does, because by then the reader has
        // already amended the record from other windows of the same item, and
        // the pre-consensus answer is the one worth keeping.
        if self.original.is_none() {
            self.original = Some(self.record.clone());
        }
        if self.shot_format.is_empty() {
            self.shot_format = "png".into();
        }
        ensure!(
            self.shot_format.chars().all(|c| c.is_ascii_lowercase()) && self.shot_format.len() <= 8,
            "{:?} is not a picture format",
            self.shot_format
        );
        ensure!(
            self.shot_key.chars().all(|c| c.is_ascii_hexdigit()) && self.shot_key.len() <= 128,
            "a shot key is the digest `POST /api/shots` answered with"
        );
        Ok(())
    }

    /// The reading as it goes into `content.payload`.
    pub fn payload(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Read one back out of a `content` row.
    ///
    /// Lossy on purpose: a row whose payload predates a field gets that
    /// field's default rather than an error, because the review queue has to
    /// stay listable across a deploy that adds one. Every field is
    /// `#[serde(default)]` for exactly this.
    pub fn from_payload(v: &serde_json::Value) -> Option<Reading> {
        serde_json::from_value(v.clone()).ok()
    }

    /// The fields worst-first: the ones the parser abstained on, then the
    /// rest by score, then the ones with no score at all.
    ///
    /// The order the local page used, restated here because it is the whole
    /// reason the page is worth looking at --- three fields in five come back
    /// accepted and right 99.85% of the time, and a page that lists fields
    /// alphabetically buries the two in five that are the point.
    pub fn worst_first(&self) -> Vec<FieldRead> {
        let mut out: Vec<FieldRead> = Vec::new();
        if let Some(map) = self.fields.as_object() {
            for (name, v) in map {
                out.push(FieldRead {
                    name: name.clone(),
                    score: v.get("score").and_then(serde_json::Value::as_f64),
                    raw: v
                        .get("raw")
                        .and_then(|r| r.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    line: v.get("line").and_then(serde_json::Value::as_i64),
                    accept: v.get("accept").and_then(serde_json::Value::as_bool),
                    asked: self.needs_review.iter().any(|n| n == name),
                    value: self.record.get(name).cloned(),
                    was: self.original.as_ref().and_then(|o| o.get(name)).cloned(),
                });
            }
        }
        // Anything in the record with no entry in `fields` is still a field a
        // person may want to correct --- `value_copper` is derived rather
        // than decoded, and a reading typed by hand has no `fields` at all.
        if let Some(rec) = self.record.as_object() {
            for (name, v) in rec {
                if !out.iter().any(|f| &f.name == name) {
                    out.push(FieldRead {
                        name: name.clone(),
                        score: None,
                        raw: String::new(),
                        line: None,
                        accept: None,
                        asked: self.needs_review.iter().any(|n| n == name),
                        value: Some(v.clone()),
                        was: self.original.as_ref().and_then(|o| o.get(name)).cloned(),
                    });
                }
            }
        }
        out.sort_by(|a, b| {
            // Asked-for first, then by score ascending, then by name so the
            // order is stable across two renders of the same row.
            b.asked
                .cmp(&a.asked)
                .then_with(|| {
                    a.score
                        .unwrap_or(f64::MAX)
                        .partial_cmp(&b.score.unwrap_or(f64::MAX))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }
}

/// One field as it was read, for the page.
#[derive(Debug, Clone)]
pub struct FieldRead {
    pub name: String,
    /// The decoder's confidence, where there is one.
    pub score: Option<f64>,
    /// What the pixels said before the name registry snapped it to something.
    /// `Chensfa's Fangs` against a value of `Cherista's Fangs` is the single
    /// most useful thing on the page.
    pub raw: String,
    /// Which decoded line it came off.
    pub line: Option<i64>,
    /// Whether the parser was willing to commit to it unattended.
    pub accept: Option<bool>,
    /// Whether it is one of the fields the parser asked about.
    pub asked: bool,
    /// The value now, which is the editor's if anybody has edited it.
    pub value: Option<serde_json::Value>,
    /// The parser's value, when it differs from `value`.
    pub was: Option<serde_json::Value>,
}

impl FieldRead {
    /// Whether a person has changed this away from what the parser said.
    pub fn corrected(&self) -> bool {
        match (&self.value, &self.was) {
            (Some(a), Some(b)) => a != b,
            (Some(_), None) | (None, Some(_)) => true,
            (None, None) => false,
        }
    }

    /// The value as a person would type it, which is also how it comes back
    /// out of a form field.
    ///
    /// A list joins on `, ` because that is what the windows print --- `Class:
    /// MNK BST` is read into `["MNK","BST"]` and shown back as `MNK, BST`.
    /// Numbers keep their own formatting rather than going through a float:
    /// `0.5` weight and `28` delay are both `serde_json::Number`, and
    /// rendering both as f64 turns the second into `28.0`.
    pub fn text(&self) -> String {
        fn one(v: &serde_json::Value) -> String {
            match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                serde_json::Value::Null => String::new(),
                serde_json::Value::Array(xs) => xs.iter().map(one).collect::<Vec<_>>().join(", "),
                // A stat is `{"name":"AC","value":10}`; there is no sensible
                // one-line spelling of a general object, so it keeps its JSON
                // and the form field round-trips it.
                serde_json::Value::Object(_) => v.to_string(),
            }
        }
        self.value.as_ref().map(one).unwrap_or_default()
    }
}

/// Read a form field back into the shape the record held.
///
/// The type of what was there decides how the typed text is read back, which
/// is what keeps `["WAR","CLR"]` a list and `10` a number after a person has
/// edited them. Guessing from the text instead would turn a `slot` of
/// `Primary Secondary` into two things and an `item` of `2` into a number.
///
/// An empty box removes the field rather than setting it to `""`. That is the
/// difference between "this window has no skill line" and "this window prints
/// an empty skill", and the bundle only has a spelling for the first.
/// A reading taken between two grades, so its numbers are neither's.
///
/// `tier_progress` is the window's own "13 / 16" line. Absent means the
/// window did not print one, which is every item that cannot be upgraded;
/// `0 / 16` means the item is at the bottom of its tier, which is exactly
/// where a base reading should be taken. Anything else is part-way.
///
/// The Rust of `re.match(r"^\s*0\s*/", str(p))`, negated. Written out rather
/// than pulled in as a regex because it is four characters of grammar and a
/// dependency would be the larger thing to explain.
fn part_way(progress: &str) -> bool {
    let p = progress.trim();
    if p.is_empty() {
        return false;
    }
    !p.strip_prefix('0')
        .is_some_and(|rest| rest.trim_start().starts_with('/'))
}

/// Take a trailing `(Augmented)` or `(Exaltation)` off a name.
///
/// With the whitespace in front of it, which is the part a plain
/// `strip_suffix` would leave behind — `Diamond of Ice ` is not a name any
/// page has either.
fn strip_marker(name: &str, marker: &str) -> String {
    let n = name.trim();
    match n.strip_suffix(marker) {
        Some(rest) => rest.trim_end().to_string(),
        None => n.to_string(),
    }
}

pub fn parse_like(was: Option<&serde_json::Value>, typed: &str) -> Option<serde_json::Value> {
    let t = typed.trim();
    if t.is_empty() {
        return None;
    }
    match was {
        Some(serde_json::Value::Array(old)) => {
            // Whole-text JSON first, and before anything looks at `old`.
            //
            // A list of objects is typed as one line of JSON --- there is no
            // other way to write `{"name":"AC","value":2}` into a text box ---
            // and comma-splitting that produces `{"name":"AC"` and `"value":2}`,
            // two halves of which neither is anything. The reading then saves,
            // publishes, and is refused by the promoter with
            // `invalid type: string ... expected struct ItemStat`, at which
            // point it is accepted, live nowhere, and not editable from the
            // review page any more. One is on production.
            //
            // This used to be decided from `old.first()`, which asks the
            // previous value what type the field is. An empty array cannot
            // answer that, and an empty array is exactly when the box appears:
            // the row editor renders only for a field that already holds
            // stats, so a reading with none gets the JSON box and the split.
            //
            // Asked of the text instead, so no shape of `old` can lose it.
            // Restricted to arrays *of objects* on purpose: a string list
            // typed as `Attunable, Magic` is not JSON and is unaffected, and
            // one typed as `["Attunable","Magic"]` splits as it always did.
            if let Ok(serde_json::Value::Array(xs)) = serde_json::from_str(t) {
                if !xs.is_empty() && xs.iter().all(serde_json::Value::is_object) {
                    return Some(serde_json::Value::Array(xs));
                }
            }
            let items: Vec<serde_json::Value> = t
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    // A list of objects --- `stats` --- round-trips as JSON,
                    // because there is nothing else it could be.
                    if old
                        .first()
                        .map(serde_json::Value::is_object)
                        .unwrap_or(false)
                    {
                        serde_json::from_str(s).unwrap_or(serde_json::Value::String(s.into()))
                    } else {
                        serde_json::Value::String(s.into())
                    }
                })
                .collect();
            Some(serde_json::Value::Array(items))
        }
        Some(serde_json::Value::Number(_)) => match serde_json::from_str::<serde_json::Number>(t) {
            Ok(n) => Some(serde_json::Value::Number(n)),
            // Not a number any more. Kept as what was typed rather than
            // dropped: an editor who types `4.5 (with pack)` has said
            // something, and losing it silently is worse than a string where
            // a number was.
            Err(_) => Some(serde_json::Value::String(t.into())),
        },
        Some(serde_json::Value::Bool(_)) => Some(serde_json::Value::Bool(matches!(
            t.to_ascii_lowercase().as_str(),
            "true" | "yes" | "on" | "1"
        ))),
        Some(serde_json::Value::Object(_)) => {
            Some(serde_json::from_str(t).unwrap_or(serde_json::Value::String(t.into())))
        }
        _ => Some(serde_json::Value::String(t.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one() -> Reading {
        Reading {
            crop: "ocr_004088_0.png".into(),
            record: json!({"item": "Cherista's Fangs", "classes": ["MNK", "BST"], "weight": 0.5}),
            fields: json!({
                "item": {"value": "Cherista's Fangs", "score": 0.855, "raw": "Chensfa's Fangs",
                         "accept": false, "line": 15},
                "classes": {"value": ["MNK", "BST"], "score": 0.983, "raw": "Class: MNK BST",
                            "accept": true, "line": 99}
            }),
            needs_review: vec!["item".into()],
            ..Default::default()
        }
    }

    /// A hedge icon is not an answer, and the bar is the batch importer's.
    ///
    /// The matcher returns its best candidate whatever that is worth. Three
    /// sprites --- 3802, 7491, 13198 --- match nearly everything at about
    /// 0.70 with a thin margin, and a round of picking by hand overrode them
    /// on a wand, a cloak, three keys, an earring and a page. Writing that
    /// number because it came back first would put a confident wrong sprite
    /// on an item page, which is worse than no sprite: a blank invites a
    /// look and a wrong icon does not.
    ///
    /// The numbers are `tools/match-item-icons.py --min-score/--min-gap`
    /// rather than new ones. A match the batch importer would have refused
    /// must not become an icon because it arrived by a different road.
    #[test]
    fn an_uncertain_icon_match_is_a_suggestion_and_not_a_fact() {
        let with = |icon: Option<i64>, score: f64, gap: f64| Reading {
            icon,
            icon_score: score,
            icon_gap: gap,
            ..one()
        };
        assert!(
            with(Some(886), 0.9429, 0.0883).icon_is_certain(),
            "clear of both bars"
        );
        assert!(
            with(Some(838), 0.80, 0.04).icon_is_certain(),
            "exactly on both bars"
        );

        // A hedge icon: plausible score, and it matches everything.
        assert!(!with(Some(3802), 0.7056, 0.0075).icon_is_certain());
        // Two near-identical sprites. High score, and the winner is decided
        // by seven ten-thousandths, which is not a decision.
        assert!(!with(Some(972), 0.9508, 0.0007).icon_is_certain());
        // A reading from before the matcher travelled with it. No opinion
        // about icons is not the same as an opinion of zero.
        assert!(!with(None, 0.0, 0.0).icon_is_certain());
        assert!(
            !with(Some(0), 0.99, 0.99).icon_is_certain(),
            "zero is not an icon"
        );
    }

    /// The ranking survives the trip, and its first entry is the winner.
    ///
    /// The list includes the top candidate rather than being the runners-up
    /// alone, so it is the ranking rather than the ranking minus one --- and
    /// `icon` is that first entry. A sender that disagreed with itself about
    /// which sprite won would show a shortlist whose first sprite is not the
    /// one the bar was applied to.
    #[test]
    fn the_ranking_leads_with_the_icon_it_chose() {
        let r = Reading {
            icon: Some(886),
            icon_score: 0.9429,
            icon_gap: 0.0883,
            icon_candidates: vec![(886, 0.9429), (3802, 0.8546), (517, 0.8112)],
            ..one()
        };
        assert_eq!(
            r.icon_candidates[0].0,
            r.icon.unwrap(),
            "the list does not lead with the winner"
        );
        let back: Reading = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(back.icon_candidates.len(), 3);
        assert_eq!(back.icon_candidates[1], (3802, 0.8546));

        // And a reading with no ranking does not serialise an empty one: the
        // picker draws nothing for it, which is what every reading sent
        // before today looks like.
        let bare = Reading {
            icon: Some(886),
            ..one()
        };
        let v = serde_json::to_value(&bare).unwrap();
        assert!(v.get("icon_candidates").is_none());
    }

    /// A reading sent before the icon fields existed still parses, and one
    /// sent without them does not grow them.
    #[test]
    fn the_icon_fields_are_optional_in_both_directions() {
        let old: Reading =
            serde_json::from_str(r#"{"crop":"ocr_1_0.png","record":{"item":"Bronze Helm"}}"#)
                .expect("a reading from before the matcher travelled with it");
        assert_eq!(old.icon, None);
        assert_eq!(old.icon_score, 0.0);

        let back = serde_json::to_value(&old).unwrap();
        assert!(
            back.get("icon").is_none(),
            "an absent icon is not serialised as null"
        );
        assert!(
            back.get("icon_score").is_none(),
            "nor a zero score as a score"
        );

        let matched = Reading {
            icon: Some(886),
            icon_score: 0.94,
            icon_gap: 0.09,
            ..one()
        };
        let round: Reading =
            serde_json::from_value(serde_json::to_value(&matched).unwrap()).unwrap();
        assert_eq!(round.icon, Some(886));
        assert_eq!(round.icon_gap, 0.09);
    }

    #[test]
    fn check_fills_in_the_parsers_answer() {
        let mut r = one();
        r.check().unwrap();
        assert_eq!(r.original.as_ref().unwrap(), &r.record);
        assert_eq!(r.shot_format, "png");
    }

    #[test]
    fn a_crop_name_is_a_filename() {
        for bad in ["../etc/passwd", "a/b.png", "", "  "] {
            let mut r = one();
            r.crop = bad.into();
            assert!(r.check().is_err(), "{bad:?} was accepted");
        }
        // The graded crops all carry a `+`, which is 663 of them.
        let mut r = one();
        r.crop = "eql_cloak_of_flames+4.png".into();
        r.check().unwrap();
    }

    #[test]
    fn a_reading_has_to_name_an_item() {
        let mut r = one();
        r.record = json!({"weight": 4});
        assert!(r.check().is_err());
        let mut r = one();
        r.record = json!([1, 2]);
        assert!(r.check().is_err());
    }

    #[test]
    fn the_asked_field_sorts_first_even_when_it_scores_higher() {
        let mut r = one();
        r.fields = json!({
            "item": {"score": 0.99, "raw": "x"},
            "races": {"score": 0.60, "raw": "y"}
        });
        r.check().unwrap();
        let order: Vec<String> = r.worst_first().into_iter().map(|f| f.name).collect();
        assert_eq!(order.first().map(String::as_str), Some("item"));
    }

    #[test]
    fn a_field_only_in_the_record_is_still_offered() {
        let mut r = one();
        r.check().unwrap();
        let names: Vec<String> = r.worst_first().into_iter().map(|f| f.name).collect();
        assert!(names.iter().any(|n| n == "weight"), "{names:?}");
    }

    #[test]
    fn an_edit_reads_back_as_the_type_it_replaced() {
        let list = json!(["MNK", "BST"]);
        assert_eq!(
            parse_like(Some(&list), "MNK, BST, WAR"),
            Some(json!(["MNK", "BST", "WAR"]))
        );
        let n = json!(28);
        assert_eq!(parse_like(Some(&n), "30"), Some(json!(30)));
        // Not turned into 4.0 by a round trip through f64.
        assert_eq!(parse_like(Some(&json!(0.5)), "4"), Some(json!(4)));
        let s = json!("Neck");
        assert_eq!(parse_like(Some(&s), "Ear"), Some(json!("Ear")));
        // An empty box takes the field out rather than blanking it.
        assert_eq!(parse_like(Some(&s), "   "), None);
    }

    #[test]
    fn stats_round_trip_as_json_rather_than_splitting_on_their_commas() {
        let stats = json!([{"name": "AC", "value": 8}]);
        let typed = r#"[{"name": "AC", "value": 8}, {"name": "Wisdom", "value": 9}]"#;
        assert_eq!(
            parse_like(Some(&stats), typed),
            Some(json!([{"name": "AC", "value": 8}, {"name": "Wisdom", "value": 9}]))
        );
    }

    /// The empty list is where this bit, and it bit on production.
    ///
    /// `stat_pairs` renders the row editor only for a field that already
    /// holds stats, so an item read as having none gets a plain text box with
    /// `[]` in it. Typing the stats in split on their commas into
    /// `{"name":"AC"` and `"value":2}`, because the old rule asked
    /// `old.first()` what type the field was and an empty array has no first.
    ///
    /// The reading then saved and published like any other, and only
    /// `--promote-content` refused it --- `invalid type: string
    /// "{\"name\":\"AC\"", expected struct ItemStat` --- by which point it
    /// was accepted, on no page, and locked against further editing because a
    /// published reading is read-only. `diamondine earring` is that reading.
    #[test]
    fn stats_typed_into_an_item_that_had_none_are_not_split_on_their_commas() {
        let none = json!([]);
        let typed = r#"[{"name":"AC","value":2},{"name":"HP","value":12}]"#;
        assert_eq!(
            parse_like(Some(&none), typed),
            Some(json!([{"name": "AC", "value": 2}, {"name": "HP", "value": 12}])),
            "an empty stat list still says nothing about the type, and the \
             typed JSON was split into fragments"
        );
    }

    /// A stat with a heroic half is the other door to the same room.
    ///
    /// `stat_pairs` refuses a stat object with three keys, so an item with one
    /// heroic stat renders as the JSON box too --- and its old value is a
    /// non-empty array of objects, which the old rule *did* handle. Held here
    /// so the fix is known to cover both, rather than only the empty case that
    /// was found.
    #[test]
    fn a_heroic_stat_survives_the_json_box() {
        let was = json!([{"name": "Strength", "value": 10, "heroic": 2}]);
        let typed = r#"[{"name":"Strength","value":10,"heroic":3}]"#;
        assert_eq!(
            parse_like(Some(&was), typed),
            Some(json!([{"name": "Strength", "value": 10, "heroic": 3}]))
        );
    }

    /// And the string lists are untouched, which is the risk in the other
    /// direction: `classes` and `flags` are comma-split by design, and a rule
    /// that reached them would turn `MNK, BST` into one string.
    #[test]
    fn a_string_list_is_still_comma_split() {
        let list = json!(["MNK"]);
        assert_eq!(
            parse_like(Some(&list), "MNK, BST"),
            Some(json!(["MNK", "BST"]))
        );
        // Even written as JSON, because the elements are not objects. This is
        // what it did before and nothing about the fix should change it.
        assert_eq!(
            parse_like(Some(&list), r#"["MNK","BST"]"#),
            Some(json!([r#"["MNK""#, r#""BST"]"#]))
        );
        // And an empty one, which is the case the fix reaches.
        assert_eq!(
            parse_like(Some(&json!([])), "Attunable"),
            Some(json!(["Attunable"]))
        );
    }

    #[test]
    fn a_correction_is_visible_as_one() {
        let mut r = one();
        r.check().unwrap();
        r.record["item"] = json!("Cherista's Fangs of Doom");
        let f = r.worst_first();
        let item = f.iter().find(|f| f.name == "item").unwrap();
        assert!(item.corrected());
        assert_eq!(item.was.as_ref().unwrap(), &json!("Cherista's Fangs"));
    }
    /// A Description window is not a Lore window, however much text it has.
    /// `note` is the Description tab's body and has the same shape as lore.
    #[test]
    fn a_description_reading_is_not_a_lore_tab() {
        assert!(!one().lore_tab());
        let mut with_note = one();
        with_note.record = json!({"item": "Cherista's Fangs", "tab": "Description",
                                  "note": "Worn smooth by handling"});
        assert!(!with_note.lore_tab());
    }

    #[test]
    fn a_lore_tab_is_one_by_its_tab_or_its_text() {
        let mut r = one();
        r.record = json!({"item": "Ancient Rock", "tab": "Lore",
                          "lore": "Ancient piece of earth from Rathe Mountains"});
        assert!(r.lore_tab());

        // The tab, not the text: `parse.py` flags a Lore window whose lore
        // did not decode rather than dropping it, and that is the window
        // most worth a person's eyes.
        r.record = json!({"item": "Ancient Rock", "tab": "Lore"});
        assert!(r.lore_tab(), "a Lore tab that did not decode is still one");

        // A window whose tab row was missed but whose lore came out.
        r.record = json!({"item": "Ancient Rock", "lore": "Ancient piece of earth"});
        assert!(r.lore_tab());

        r.record = json!({"item": "Ancient Rock", "tab": "Lore", "lore": "   "});
        assert!(r.lore_tab(), "still the Lore tab with nothing read off it");
    }

    /// A Quest Journal window, as `push_tasks.py` sends one.
    fn journal() -> Reading {
        Reading {
            crop: "quest_004413_0_obj.png".into(),
            record: json!({
                "task": "Curse of the Forest",
                "steps": [
                    {"text": "Find Scroll for Orator Zikorisy", "zone": "New Sebilis Expedition",
                     "done": true, "score": 0.991},
                    {"text": "Speak with Orator Zikorisy", "zone": "New Sebilis Expedition",
                     "done": false, "score": 0.974},
                ]
            }),
            ..Default::default()
        }
    }

    /// A task reading is a reading, and names what it is a reading of.
    #[test]
    fn a_journal_window_is_queued_under_its_task() {
        let mut r = journal();
        r.check().unwrap();
        assert!(r.is_task());
        assert_eq!(r.subject(), "Curse of the Forest");
        assert_eq!(r.item(), "", "a task window is not a reading of an item");
        assert_eq!(r.objectives().len(), 2);
        assert_eq!(r.objectives()[0].zone, "New Sebilis Expedition");
        assert!(r.objectives()[0].done);

        // And an item reading is unchanged by any of this.
        let mut i = one();
        i.check().unwrap();
        assert!(!i.is_task());
        assert_eq!(i.subject(), "Cherista's Fangs");
    }

    /// A window that names neither is a reading of nothing.
    ///
    /// The check that used to say "has to name an item" and now has two ways
    /// to be satisfied. Loosening it is exactly where a row that cannot be
    /// listed gets in.
    #[test]
    fn a_reading_of_nothing_is_still_refused() {
        let mut r = journal();
        r.record = json!({"steps": [{"text": "Kill six spiders"}]});
        assert!(r.check().is_err(), "a window naming nothing was accepted");

        r.record = json!({"task": "   "});
        assert!(r.check().is_err(), "a blank task name was accepted");
    }

    /// The journal states two things and the person writes the rest.
    #[test]
    fn a_journal_window_opens_the_builder_on_what_it_states() {
        let q = journal().as_quest();
        assert_eq!(q.name, "Curse of the Forest");
        assert_eq!(
            q.steps,
            vec![
                "Find Scroll for Orator Zikorisy",
                "Speak with Orator Zikorisy"
            ]
        );
        assert!(q.task, "the window is the client's own task list");
        // Every objective named the same zone, so the quest gets it.
        assert_eq!(q.zone, "New Sebilis Expedition");
        // Nothing in the window says any of these, and a form that arrived
        // pre-filled with a guess would be inviting somebody to confirm one.
        assert_eq!(q.giver, "");
        assert_eq!(q.reward, "");
        assert_eq!(q.start, "");
        assert!(q.items.is_empty());
    }

    /// The photographer's progress is not a property of the task.
    ///
    /// `done` is the colour the client drew the line in on the evening
    /// somebody took the picture. A walkthrough carrying it would publish one
    /// person's evening as a fact about the quest.
    #[test]
    fn whether_an_objective_was_finished_does_not_reach_the_walkthrough() {
        let q = journal().as_quest();
        for s in &q.steps {
            assert!(!s.to_lowercase().contains("done"), "{s:?}");
        }
        assert_eq!(
            q.steps.len(),
            2,
            "a finished objective was dropped or duplicated"
        );
    }

    /// A task spanning zones has no one zone, and says so by leaving it blank.
    ///
    /// Taking the first would file a five-zone task under whichever zone
    /// happened to be photographed at the top of the window.
    #[test]
    fn objectives_that_disagree_about_the_zone_leave_it_empty() {
        let mut r = journal();
        r.record = json!({
            "task": "Across the Swamp",
            "steps": [
                {"text": "Kill six spiders", "zone": "Innothule Swamp"},
                {"text": "Return to Grobb", "zone": "Grobb"},
            ]
        });
        assert_eq!(r.as_quest().zone, "");

        // One objective naming a zone and one naming none is agreement, not
        // disagreement: the journal leaves the column blank often.
        r.record = json!({
            "task": "Across the Swamp",
            "steps": [
                {"text": "Kill six spiders", "zone": "Innothule Swamp"},
                {"text": "Return to Grobb", "zone": ""},
            ]
        });
        assert_eq!(r.as_quest().zone, "Innothule Swamp");

        // `ALL` is the client's word for "anywhere" and is not a place.
        // Every one of `Curse of the Forest`'s eight objectives reads it.
        r.record = json!({
            "task": "Curse of the Forest",
            "steps": [
                {"text": "Ask Orator Zikorisy what happened here", "zone": "ALL"},
                {"text": "Kill the Abomination of Ro.", "zone": "ALL"},
            ]
        });
        assert_eq!(r.as_quest().zone, "", "ALL is not a zone page");
    }

    /// The body `import-tasks.py push` actually sends, taken from a run of it.
    ///
    /// The other half of a wire format, and the reason `Reading` is in this
    /// crate rather than in the web one: the sender is a Python script on a
    /// workstation and cannot see this type, so the only thing keeping them
    /// in step is a test holding a real body. Trimmed to three objectives;
    /// the shape is what this is about.
    #[test]
    fn the_pushers_json_is_a_task_reading() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{
        "crop": "questt_004417_win.png",
        "record": {
                "task": "Curse of the Forest",
                "steps": [
                        {
                                "text": "Ask Orator Zikorisy [what happened here]",
                                "zone": "ALL",
                                "done": true,
                                "score": 0.975
                        },
                        {
                                "text": "Find a scroll for Orator Zikorisy that helps fill in the gaps.",
                                "zone": "ALL",
                                "done": true,
                                "score": 0.994
                        },
                        {
                                "text": "Tell Orator Zikorisy what you [found].",
                                "zone": "ALL",
                                "done": true,
                                "score": 0.979
                        }
                ]
        },
        "fields": {
                "step0": {
                        "value": "Ask Orator Zikorisy [what happened here]",
                        "score": 0.975,
                        "raw": "Ask Orator Zikorisy jwhat happened herel",
                        "accept": false
                },
                "step1": {
                        "value": "Find a scroll for Orator Zikorisy that helps fill in the gaps.",
                        "score": 0.994,
                        "raw": "Find a scroll for Orator Zikorisy that helps fill in the gaps.",
                        "accept": true
                },
                "step2": {
                        "value": "Tell Orator Zikorisy what you [found].",
                        "score": 0.979,
                        "raw": "Tell Orator Zikorisy what you jfoundI.",
                        "accept": false
                }
        },
        "needs_review": [
                "step0",
                "step2"
        ],
        "shot_key": "a1b2c3",
        "shot_format": "png",
        "read_at": 1788826905
}"#,
        )
        .expect("the sender's body is JSON");
        let mut r: Reading = serde_json::from_value(body).expect("the sender's body is a reading");
        r.check().expect("the endpoint would have accepted it");

        assert!(r.is_task());
        assert_eq!(r.subject(), "Curse of the Forest");
        assert_eq!(r.crop, "questt_004417_win.png");
        assert_eq!(r.shot_key, "a1b2c3");
        let q = r.as_quest();
        assert_eq!(q.steps.len(), 3);
        assert_eq!(q.steps[0], "Ask Orator Zikorisy [what happened here]");
        assert!(q.task);
        // Every objective read `ALL`, which is not a place.
        assert_eq!(q.zone, "");
        // Two of the three lines two photographs disagreed about, which is
        // what the queue would sort them by. Both are bracket repairs.
        assert_eq!(
            r.needs_review,
            vec!["step0".to_string(), "step2".to_string()]
        );
        assert_eq!(r.objectives()[0].score, Some(0.975));
    }

    /// An objective that decoded as nothing is a hole, not a step.
    #[test]
    fn an_objective_that_did_not_decode_is_not_a_blank_step() {
        let mut r = journal();
        r.record = json!({
            "task": "Curse of the Forest",
            "steps": [{"text": "Find the scroll"}, {"text": "   "}, {"text": "Return"}]
        });
        assert_eq!(r.as_quest().steps, vec!["Find the scroll", "Return"]);
    }

    /// The projection, and the three rules that are not a field copy.
    ///
    /// Checked against `pipeline/emit_itemfacts.py` on the real corpus at the
    /// time it was written: 2,737 readings in `items_to_import.json` came out
    /// as 2,280 emitted and 457 held, which is what the python produces, and
    /// every field the python emits held the same value on every entry. That
    /// comparison needs a 2 MB file that lives outside this repository -- see
    /// the screenshot-extraction note -- so what stays here is the rules it
    /// confirmed.
    mod item_projection {
        use super::*;

        fn reading(record: serde_json::Value) -> Reading {
            Reading {
                crop: "ocr_004088_0.png".into(),
                record,
                ..Default::default()
            }
        }

        #[test]
        fn a_plain_reading_comes_across_whole() {
            let r = reading(serde_json::json!({
                "item": "Abalone Gorget",
                "slot": "Neck",
                "size": "SMALL",
                "weight": 0.5,
                "flags": ["Lore", "No Trade"],
                "classes": ["ALL"],
                "stats": [{"name": "AC", "value": 10}],
                "evidence": "EQ002238.jpg",
                // The reader's own bookkeeping. `ItemFacts` does not name it,
                // so it is dropped here rather than by a second allowlist
                // somebody has to remember to update.
                "crops": ["eql_abalone_gorget.png"],
                "captured_first": "2026-08-19"
            }));
            let f = r.as_item_facts().unwrap().expect("not held back");
            assert_eq!(f.item, "Abalone Gorget");
            assert_eq!(f.slot, "Neck");
            assert_eq!(f.weight, Some(0.5));
            assert_eq!(f.flags, vec!["Lore", "No Trade"]);
            assert_eq!(f.stats.len(), 1);
            assert_eq!(f.evidence, "EQ002238.jpg");
            // Stated by the projection, not carried: the reader has no
            // opinion about what kind of evidence a window is.
            assert_eq!(f.source, "screenshot");
            // And absence survives. A reading that names no server names
            // none; filling it in from anywhere is how 504 readings came to
            // assert freeport.
            assert_eq!(f.server, "");
        }

        /// A +N reading is the grade rule's output, not an input to it.
        #[test]
        fn a_graded_reading_is_held_back() {
            for record in [
                serde_json::json!({"item": "Bronze Yari +2", "tier": 2}),
                serde_json::json!({"item": "Bronze Yari", "tier_observed": 3}),
                // The expensive one: the window prints how far through a tier
                // an item is, and the stats overshoot within a tier rather
                // than stepping at its end. 13 / 16 is numbers belonging to
                // neither grade.
                serde_json::json!({"item": "Bronze Yari", "tier_progress": "13 / 16"}),
            ] {
                assert!(
                    reading(record.clone()).as_item_facts().unwrap().is_none(),
                    "{record} was not held back"
                );
            }
        }

        /// The bottom of a tier is where a base reading should be taken.
        #[test]
        fn a_reading_at_the_bottom_of_its_tier_is_not_part_way() {
            for progress in ["0 / 16", "0/16", "  0  /  16", ""] {
                let r = reading(serde_json::json!({
                    "item": "Bronze Yari", "tier_progress": progress
                }));
                assert!(
                    r.as_item_facts().unwrap().is_some(),
                    "{progress:?} was treated as part-way"
                );
            }
        }

        /// An exaltation prints a tier line and is not an upgradeable item.
        ///
        /// Exempting them returned 45 readings to the contract when the rule
        /// was measured. The suffix stays on the name -- it is a different
        /// item, with its own page -- and only `(Augmented)` comes off.
        #[test]
        fn an_exaltation_prints_a_tier_line_and_is_not_a_grade() {
            let r = reading(serde_json::json!({
                "item": "Selo`s Drums of the March (Exaltation)",
                "tier": 4,
                "tier_progress": "13 / 16"
            }));
            let f = r
                .as_item_facts()
                .unwrap()
                .expect("an exaltation is not graded");
            assert_eq!(f.item, "Selo`s Drums of the March (Exaltation)");
        }

        /// The same rule pointed at two fields, and getting it backwards
        /// files the reading under a name no page has.
        #[test]
        fn the_suffixes_come_off_the_right_names() {
            let r = reading(serde_json::json!({
                "item": "Fangol (Augmented)",
                "augments": [{"slot": "Focus", "item": "Diamond of Ice (Exaltation)"}],
                "granted_effects": [
                    {"effect": "Haste", "by": "Diamond of Ice (Exaltation)", "slot": "Focus"}
                ]
            }));
            let f = r.as_item_facts().unwrap().unwrap();
            assert_eq!(f.item, "Fangol", "the item is the item, augmented or not");
            assert_eq!(f.augments[0].item, "Diamond of Ice");
            assert_eq!(f.granted_effects[0].by, "Diamond of Ice");
        }

        /// A Lore tab carries one field and is not held back for carrying
        /// nothing else. It is the shape the queue sends most often.
        #[test]
        fn a_lore_tab_projects_as_a_lore_tab() {
            let r = reading(serde_json::json!({
                "item": "Mote of Potential",
                "tab": "Lore",
                "lore": "Strengthens an item",
                "has_lore_tab": true,
                "evidence": "EQ003000.jpg"
            }));
            let f = r
                .as_item_facts()
                .unwrap()
                .expect("a Lore tab is not graded");
            assert_eq!(f.lore, "Strengthens an item");
            assert_eq!(f.has_lore_tab, Some(true));
            assert!(
                f.lore_only(),
                "the ingest merges this rather than substituting it"
            );
        }

        #[test]
        fn a_task_reading_is_not_an_item_reading() {
            let r = reading(serde_json::json!({"task": "Curse of the Forest"}));
            assert!(r.as_item_facts().is_err());
        }

        #[test]
        fn a_record_that_names_nothing_is_refused() {
            assert!(reading(serde_json::json!({"item": "  "}))
                .as_item_facts()
                .is_err());
            assert!(reading(serde_json::json!({})).as_item_facts().is_err());
        }
    }
}
