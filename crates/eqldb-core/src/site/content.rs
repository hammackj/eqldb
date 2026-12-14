//! Authored content: what somebody wrote, what is waiting to be looked at,
//! and what is live.
//!
//! # What this replaces
//!
//! `assets/recipes.json` and `assets/raids.json`, which were the source for
//! stated recipes and raids and reached the site the long way round: the
//! builder wrote the file, `eqldb-export --game-recipes` folded it into a
//! bundle, `eqldb-ingest` built a database from the bundle, and a publish
//! replaced the live schema with it. That works exactly as long as the person
//! writing the file is sitting at the machine the file is on.
//!
//! It stopped working the moment the builders became reachable in production,
//! which was the day accounts landed. `$EQLDB_ASSETS` on the droplet is
//! `/srv/eqldb/assets`, `deploy.sh` has never shipped either file there, and
//! `Store::state_recipe` opens the file for reading before it appends -- so
//! stating a recipe on the live site failed with "No such file or directory".
//! Loudly, which was luck rather than design.
//!
//! # The model
//!
//! A row is a version of one thing, in one state. `key` says which thing --
//! folded, so two spellings of a name are one recipe -- and `state` says
//! whether it is live. Publishing is a state change and nothing else, which
//! is what makes "mark it good and it shows up" a single write rather than a
//! deploy.

use anyhow::{Context, Result};

use crate::db_params as params;
use crate::store::db::Optional as _;
use crate::store::key;

use super::{now, random, Site};

/// Where a piece of content is in its life.
///
/// Ordered by how far along it is, which is not the same as a privilege
/// order and is not used as one -- `Rejected` sorts last because it is the
/// end of the road, not because it outranks anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Being written. Visible to whoever wrote it and to editors, nobody else.
    Draft,
    /// Submitted, waiting for somebody to look. What the OCR reader's
    /// submissions arrive as, and what the review queue lists.
    Review,
    /// Live. At most one row per (kind, key) may be in this state, and the
    /// database enforces it -- see `STEP_2`.
    Published,
    /// Looked at and declined. Kept rather than deleted, because "we already
    /// decided about this one" is the answer to a resubmission, and a deleted
    /// row cannot give it.
    Rejected,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Draft => "draft",
            State::Review => "review",
            State::Published => "published",
            State::Rejected => "rejected",
        }
    }

    /// Read a state back.
    ///
    /// Unrecognised is `Draft`, which is the state that shows nobody
    /// anything. Same reasoning as [`super::Role::parse`]: a row this code
    /// cannot understand must not be resolved in the permissive direction,
    /// and for content the permissive direction is being published.
    pub fn parse(s: &str) -> State {
        match s.trim().to_lowercase().as_str() {
            "review" => State::Review,
            "published" => State::Published,
            "rejected" => State::Rejected,
            _ => State::Draft,
        }
    }

    /// Whether a reader who is not an editor may see this.
    pub fn public(self) -> bool {
        self == State::Published
    }
}

/// Where a piece of content came from.
///
/// Not decoration: the review queue shows it, and a reading a machine took
/// off a screenshot deserves a different amount of suspicion from a recipe a
/// person typed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Typed into one of the builders.
    Web,
    /// Read off a screenshot by the item reader and posted to the API.
    Ocr,
    /// Carried over from the JSON assets by `--import-stated`.
    Import,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Web => "web",
            Source::Ocr => "ocr",
            Source::Import => "import",
        }
    }
    pub fn parse(s: &str) -> Source {
        match s.trim().to_lowercase().as_str() {
            "ocr" => Source::Ocr,
            "import" => Source::Import,
            _ => Source::Web,
        }
    }
}

/// The kinds this understands. A `&str` rather than an enum, so that adding
/// one is a constant and a match arm in the promoter rather than a migration.
pub const RECIPE: &str = "recipe";
pub const RAID: &str = "raid";
pub const QUEST: &str = "quest";
pub const ITEM: &str = "item";
/// A Quest Journal window, photographed and decoded, waiting for somebody to
/// write the walkthrough it describes.
///
/// Not `QUEST`, which is the walkthrough itself. The two are the ends of one
/// job: a `TASK` row is evidence that arrived, a `QUEST` row is what somebody
/// wrote from it, and the quest builder is where one becomes the other.
pub const TASK: &str = "task";
/// What an editor says about a creature: its subtitle, where it stands, and
/// the pictures of it. See [`crate::store::types::NpcNote`].
pub const NPC: &str = "npc";
/// An editor's correction to one numbered page of a book. See
/// [`crate::store::BookPageEdit`].
pub const BOOK_PAGE: &str = "book_page";
/// What an editor says a book is. See [`crate::store::BookTags`].
pub const BOOK: &str = "book";
/// A recipe an editor attributed to a book. See
/// [`crate::store::BookRecipeEdit`].
pub const BOOK_RECIPE: &str = "book_recipe";

/// Every kind, for the review queue's filter and for validating a submission.
pub const KINDS: [&str; 9] = [
    RECIPE,
    RAID,
    QUEST,
    ITEM,
    TASK,
    NPC,
    BOOK_PAGE,
    BOOK,
    BOOK_RECIPE,
];

/// One version of one thing.
#[derive(Debug, Clone)]
pub struct Content {
    pub id: String,
    pub kind: String,
    pub key: String,
    pub state: State,
    /// The kind's own shape. Parsed by whoever knows the kind, not here.
    pub payload: serde_json::Value,
    pub source: Source,
    pub author_id: String,
    pub created: i64,
    pub updated: i64,
    pub decider_id: String,
    pub decided: i64,
    pub note: String,
}

const COLS: &str = "id, kind, key, state, payload, source, author_id, \
                    created, updated, decider_id, decided, note";

fn row(r: &crate::store::db::DbRow<'_>) -> crate::store::db::Result<Content> {
    let raw: String = r.get(4)?;
    Ok(Content {
        id: r.get(0)?,
        kind: r.get(1)?,
        key: r.get(2)?,
        state: State::parse(&r.get::<_, String>(3)?),
        // A payload that will not parse is `null` rather than an error. The
        // row still has to be listable -- an unreadable draft that makes the
        // review queue 500 is worse than one shown as empty and deletable.
        payload: serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null),
        source: Source::parse(&r.get::<_, String>(5)?),
        author_id: r.get(6)?,
        created: r.get(7)?,
        updated: r.get(8)?,
        decider_id: r.get(9)?,
        decided: r.get(10)?,
        note: r.get(11)?,
    })
}

/// What [`Site::verdicts_after`] returns.
#[derive(Debug)]
pub struct VerdictPage {
    pub rows: Vec<Content>,
    /// The cursor to pass back: the last row's `(decided, id)`, or the one
    /// given when this page was empty.
    pub next: Option<(i64, String)>,
    /// Whether at least one more verdict lies past `next`.
    pub more: bool,
}

impl Site {
    /// Write a new version of something.
    ///
    /// Always a new row, never an update of an existing one: the previous
    /// version is the history, and on a site where one person states a recipe
    /// and another corrects it, "what did it say before" is a question worth
    /// being able to answer. `publish` is what makes one of them live.
    pub fn put_content(
        &self,
        kind: &str,
        name: &str,
        payload: &serde_json::Value,
        state: State,
        source: Source,
        author_id: &str,
    ) -> Result<Content> {
        anyhow::ensure!(KINDS.contains(&kind), "{kind:?} is not a kind of content");
        let key = key(name);
        anyhow::ensure!(!key.is_empty(), "content needs a name");
        anyhow::ensure!(
            state != State::Published,
            "publishing is `publish`, not a state passed to `put_content` -- \
             it has to move the previous live version aside, and this does not"
        );
        let id = random(16)?;
        let at = now();
        self.conn.execute(
            &format!(
                "INSERT INTO content ({COLS})
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, '', 0, '')"
            ),
            &params![
                id,
                kind,
                key,
                state.as_str(),
                payload.to_string(),
                source.as_str(),
                author_id,
                at,
                at
            ],
        )?;
        Ok(Content {
            id,
            kind: kind.to_string(),
            key,
            state,
            payload: payload.clone(),
            source,
            author_id: author_id.to_string(),
            created: at,
            updated: at,
            decider_id: String::new(),
            decided: 0,
            note: String::new(),
        })
    }

    pub fn content(&self, id: &str) -> Result<Option<Content>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLS} FROM content WHERE id = $1"),
                &params![id],
                row,
            )
            .optional()?)
    }

    /// The live version of one thing, or `None`.
    pub fn live(&self, kind: &str, name: &str) -> Result<Option<Content>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {COLS} FROM content
                      WHERE kind = $1 AND key = $2 AND state = 'published'"
                ),
                &params![kind, key(name)],
                row,
            )
            .optional()?)
    }

    /// Every live thing of a kind, oldest first.
    pub fn live_of_kind(&self, kind: &str) -> Result<Vec<Content>> {
        self.list(
            &format!(
                "SELECT {COLS} FROM content
              WHERE kind = $1 AND state = 'published' ORDER BY key"
            ),
            &params![kind],
        )
    }

    /// The review queue: everything waiting, oldest first, because the thing
    /// that has waited longest is the thing to look at.
    pub fn queue(&self, kind: Option<&str>) -> Result<Vec<Content>> {
        match kind {
            Some(k) => self.list(
                &format!(
                    "SELECT {COLS} FROM content
                      WHERE state = 'review' AND kind = $1 ORDER BY created"
                ),
                &params![k],
            ),
            None => self.list(
                &format!("SELECT {COLS} FROM content WHERE state = 'review' ORDER BY created"),
                &[],
            ),
        }
    }

    /// Every version of one thing, newest first. The history.
    pub fn versions(&self, kind: &str, name: &str) -> Result<Vec<Content>> {
        self.list(
            &format!(
                "SELECT {COLS} FROM content WHERE kind = $1 AND key = $2 ORDER BY created DESC"
            ),
            &params![kind, key(name)],
        )
    }

    /// What one person has written, newest first.
    pub fn content_by(&self, author_id: &str) -> Result<Vec<Content>> {
        self.list(
            &format!("SELECT {COLS} FROM content WHERE author_id = $1 ORDER BY created DESC"),
            &params![author_id],
        )
    }

    fn list(&self, sql: &str, p: &[crate::store::db::Val]) -> Result<Vec<Content>> {
        let mut st = self.conn.prepare(sql)?;
        let rows = st.query_map(p, row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Make one version live, and stand the previous one down.
    ///
    /// Both halves in one transaction, because the partial unique index makes
    /// the order matter: publishing while another row of the same (kind, key)
    /// is still published is refused by the database. That refusal is the
    /// point -- it means there is no window, not even a failed one, in which
    /// the site has two answers to what a recipe is.
    ///
    /// Returns the version that was live before, if there was one.
    pub fn publish(&mut self, id: &str, decider_id: &str) -> Result<Option<Content>> {
        self.publish_retiring(id, decider_id, None)
    }

    /// `publish`, also standing down `retire` in the same transaction.
    ///
    /// For a correction that moved a reading to another name (EQLDB-269):
    /// the live version under the corrected name comes down as usual, and so
    /// does the version under the old name, which `publish` alone would leave
    /// standing because it looks only at the new key. Both, or neither.
    pub fn publish_retiring(
        &mut self,
        id: &str,
        decider_id: &str,
        retire: Option<&str>,
    ) -> Result<Option<Content>> {
        let it = self
            .content(id)?
            .ok_or_else(|| anyhow::anyhow!("no content {id}"))?;
        anyhow::ensure!(
            it.state != State::Published,
            "{} is already the live version of {}",
            &it.id[..8],
            it.key
        );
        let previous = self.live(&it.kind, &it.key)?;
        let at = now();

        let tx = self.conn.transaction()?;
        if let Some(p) = &previous {
            // Stood down rather than deleted, and to Draft rather than
            // Rejected: it was good enough to be live, and "rejected" would
            // be a lie about what happened to it.
            tx.execute(
                "UPDATE content SET state = 'draft', updated = $1 WHERE id = $2",
                &params![at, p.id.clone()],
            )?;
        }
        if let Some(r) = retire.filter(|r| *r != id) {
            tx.execute(
                "UPDATE content SET state = 'draft', updated = $1, decider_id = $2, decided = $1
                  WHERE id = $3 AND state = 'published'",
                &params![at, decider_id, r],
            )?;
        }
        tx.execute(
            "UPDATE content SET state = 'published', updated = $1,
                                decider_id = $2, decided = $1
              WHERE id = $3",
            &params![at, decider_id, id],
        )?;
        tx.commit()?;
        Ok(previous)
    }

    /// Write something and make it live in one go -- what an editor pressing
    /// **State it** does.
    ///
    /// The user's model, in their words: "like pages on a CMS -- when I mark
    /// it good it shows up right away." An editor is the person who decides,
    /// so there is nobody left to wait for. A contributor's submission goes
    /// through `put_content` with `State::Review` instead, and an editor
    /// publishes it from the queue.
    ///
    /// `was` is the key this replaces, when the editor opened an existing
    /// entry to correct it. Given, and different from the new key, the old
    /// live version comes down -- otherwise fixing a typo in a component
    /// would leave the old recipe standing beside the new one, because the
    /// components are part of a recipe's identity. Not given, this only adds.
    /// Returns the new live version and whatever it took down -- which the
    /// caller needs, because a version that came down here also has to come
    /// down from wherever the site copied it to.
    pub fn state_content(
        &mut self,
        kind: &str,
        name: &str,
        payload: &serde_json::Value,
        source: Source,
        author_id: &str,
        was: Option<&str>,
    ) -> Result<(Content, Vec<Content>)> {
        let mut down = Vec::new();
        // The same thing stated twice is not two versions of it: take the
        // standing one down first so the unique index has room.
        if let Some(live) = self.live(kind, name)? {
            self.unpublish(&live.id, author_id)?;
            down.push(live);
        }
        if let Some(w) = was.map(str::trim).filter(|w| !w.is_empty()) {
            if crate::store::key(w) != crate::store::key(name) {
                if let Some(old) = self.live(kind, w)? {
                    self.unpublish(&old.id, author_id)?;
                    down.push(old);
                }
            }
        }
        let it = self.put_content(kind, name, payload, State::Draft, source, author_id)?;
        self.publish(&it.id, author_id)?;
        let live = self
            .content(&it.id)?
            .ok_or_else(|| anyhow::anyhow!("the row just written is not there"))?;
        Ok((live, down))
    }

    /// Take the live version down. There is then no live version, which is
    /// different from there never having been one and is what the history is
    /// for.
    pub fn unpublish(&self, id: &str, decider_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE content SET state = 'draft', updated = $1, decider_id = $2, decided = $1
              WHERE id = $3 AND state = 'published'",
            &params![now(), decider_id, id],
        )?;
        Ok(())
    }

    /// Decline something, with a reason.
    ///
    /// The reason is not optional in spirit and is not enforced here, because
    /// the place to insist is the form -- a handler can say "why?" and a
    /// store cannot.
    pub fn reject(&self, id: &str, decider_id: &str, note: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE content SET state = 'rejected', updated = $1,
                                decider_id = $2, decided = $1, note = $3
              WHERE id = $4",
            &params![now(), decider_id, note, id],
        )?;
        Ok(())
    }

    /// Correct a row in place, without minting a version.
    ///
    /// # Why this one is not `put_content`
    ///
    /// Everything else that changes content writes a new row, because "what
    /// did it say before" is a question worth answering and a version is how
    /// it gets answered. A reading under review is the case where that model
    /// costs more than it gives: an editor fixes `Chensfa` to `Cherista` and
    /// then a class and then a weight, and each keystroke-sized correction
    /// would be a row with its own id, none of them live, all of them in the
    /// queue --- the queue would fill with drafts of the thing it is asking
    /// about.
    ///
    /// The history that matters here is kept inside the payload instead:
    /// `Reading::original` is the parser's answer and is never written over,
    /// and `edited` names every field a person changed. That is a smaller
    /// history than a row per version and it is the one anybody asks for,
    /// because the question about a reading is always "what did the machine
    /// say and what did we change it to".
    ///
    /// Refuses to touch a published row. A correction to something already
    /// live is a new version and a re-publish, which is `state_content` --
    /// editing the live row underneath the site would change what is served
    /// with nothing recording that it changed.
    /// `amend_content`, and refile the row under `name` (EQLDB-269).
    ///
    /// A reading is keyed on its item, so an editor correcting the item's
    /// name is correcting the row's identity too. Amending the payload alone
    /// left the key naming the wrong item, and `publish` then stood down the
    /// wrong live version -- or none, leaving two live readings of the
    /// corrected item.
    pub fn amend_content_as(
        &self,
        id: &str,
        name: &str,
        payload: &serde_json::Value,
    ) -> Result<bool> {
        let k = key(name);
        anyhow::ensure!(!k.is_empty(), "content needs a name");
        let n = self.conn.execute(
            "UPDATE content SET payload = $1, updated = $2, key = $3
              WHERE id = $4 AND state <> 'published'",
            &params![payload.to_string(), now(), k, id],
        )?;
        Ok(n > 0)
    }

    /// Amend an OCR reading for the contributor who sent it, while nobody
    /// has decided it.
    ///
    /// Both conditions are in the UPDATE rather than checked before it, so a
    /// verdict or a different sender between the read and the write changes
    /// nothing (EQLDB-293). The sender is the one the reading was filed
    /// under, which the endpoint took from the token, never from a body.
    /// False when no row qualified.
    ///
    /// `seen` is the payload the caller read and built on. The row is
    /// replaced only if it still holds that payload, so an editor's
    /// correction saved in between is not silently thrown away (EQLDB-304);
    /// compared as JSON, so a difference in spacing is not a difference.
    pub fn amend_reading_for(
        &self,
        id: &str,
        who: &str,
        seen: &serde_json::Value,
        payload: &serde_json::Value,
    ) -> Result<bool> {
        anyhow::ensure!(!who.trim().is_empty(), "an amendment needs a sender");
        let n = self.conn.execute(
            "UPDATE content SET payload = $1, updated = $2
              WHERE id = $3 AND source = 'ocr'
                AND state IN ('draft', 'review')
                AND (CAST(payload AS jsonb) ->> 'contributor') = $4
                AND CAST(payload AS jsonb) = CAST(CAST($5 AS TEXT) AS jsonb)",
            &params![payload.to_string(), now(), id, who, seen.to_string()],
        )?;
        Ok(n > 0)
    }

    /// Set a pending reading's icon fields and nothing else, for its sender.
    ///
    /// Merged into the stored payload by the database rather than written
    /// from a copy the caller read, so an editor's correction to any other
    /// field in the meantime stays (EQLDB-304). Only the four icon keys are
    /// taken from `fields`.
    pub fn amend_reading_icon_for(
        &self,
        id: &str,
        who: &str,
        fields: &serde_json::Value,
    ) -> Result<bool> {
        anyhow::ensure!(!who.trim().is_empty(), "an amendment needs a sender");
        // A key absent from `fields` is removed, not kept: a Reading leaves
        // a zero score out of its payload, and keeping the stored one would
        // pair the new icon with the old icon's score.
        let mut patch = serde_json::Map::new();
        let mut gone = Vec::new();
        for k in ["icon", "icon_score", "icon_gap", "icon_candidates"] {
            match fields.get(k) {
                Some(v) => {
                    patch.insert(k.to_string(), v.clone());
                }
                None => gone.push(k),
            }
        }
        anyhow::ensure!(
            patch.contains_key("icon"),
            "an icon amendment needs an icon"
        );
        let mut stripped = "CAST(payload AS jsonb)".to_string();
        for k in &gone {
            // Constant keys from the list above, never caller text.
            stripped = format!("({stripped} - '{k}')");
        }
        let sql = format!(
            "UPDATE content
                SET payload = CAST({stripped} || CAST(CAST($1 AS TEXT) AS jsonb) AS TEXT),
                    updated = $2
              WHERE id = $3 AND source = 'ocr'
                AND state IN ('draft', 'review')
                AND (CAST(payload AS jsonb) ->> 'contributor') = $4"
        );
        let n = self.conn.execute(
            &sql,
            &params![serde_json::Value::Object(patch).to_string(), now(), id, who],
        )?;
        Ok(n > 0)
    }

    pub fn amend_content(&self, id: &str, payload: &serde_json::Value) -> Result<bool> {
        let body = payload.to_string();
        let n = self.conn.execute(
            "UPDATE content SET payload = $1, updated = $2
              WHERE id = $3 AND state <> 'published'",
            &params![body, now(), id],
        )?;
        Ok(n > 0)
    }

    /// Everything of a kind that has been decided since a moment, oldest
    /// decision first.
    ///
    /// What the workstation pulls back down. Ordered by `decided` and not by
    /// `updated` for a reason that only shows up on the second run: `updated`
    /// moves every time an editor touches a field, so a puller that paged on
    /// it would re-fetch a row each time somebody edited it and could skip
    /// one decided while the page was being built. `decided` is set once, by
    /// the decision, and never moves again.
    ///
    /// Inclusive of `since`, so the caller passes the last timestamp it saw
    /// rather than that plus one --- two rows decided in the same second are
    /// ordinary, and exclusive paging would drop the second of them.
    pub fn decided_since(&self, kind: &str, since: i64, limit: i64) -> Result<Vec<Content>> {
        self.list(
            &format!(
                "SELECT {COLS} FROM content
                  WHERE kind = $1 AND decided >= $2
                    AND state IN ('published', 'rejected')
                  ORDER BY decided, id LIMIT $3"
            ),
            &params![kind, since, limit.clamp(1, 5000)],
        )
    }

    /// One page of verdicts, strictly after a `(decided, id)` cursor
    /// (EQLDB-270).
    ///
    /// [`Site::decided_since`] pages on the timestamp alone, inclusive so a
    /// second verdict in the same second is not stepped over -- but then a
    /// page that is full of one second hands back that second as the next
    /// cursor, and the next page is the same page, for ever. `limit` verdicts
    /// decided in one second were a wall nothing could page past.
    ///
    /// The cursor here is the last row's `(decided, id)`, which is the sort
    /// order and is unique, so "after it" is exact: no row twice, none
    /// skipped, however many share a second. `since` still applies as a
    /// floor, for a caller that only remembers a timestamp. One row more
    /// than `limit` is fetched to say whether another page exists, rather
    /// than guessing from a full page.
    ///
    /// `next` is the last row *returned*, whatever its payload holds: a caller
    /// that cannot read a row must still be able to step past it.
    pub fn verdicts_after(
        &self,
        kind: &str,
        since: i64,
        after: Option<(i64, &str)>,
        limit: i64,
    ) -> Result<VerdictPage> {
        let limit = limit.clamp(1, 5000);
        let (at, id) = after.unwrap_or((i64::MIN, ""));
        let mut rows = self.list(
            &format!(
                "SELECT {COLS} FROM content
                  WHERE kind = $1 AND decided >= $2
                    AND state IN ('published', 'rejected')
                    AND (decided > $3 OR (decided = $3 AND id > $4))
                  ORDER BY decided, id LIMIT $5"
            ),
            &params![kind, since, at, id, limit + 1],
        )?;
        let more = rows.len() as i64 > limit;
        rows.truncate(limit as usize);
        let next = rows
            .last()
            .map(|r| (r.decided, r.id.clone()))
            .or_else(|| after.map(|(at, id)| (at, id.to_string())));
        Ok(VerdictPage { rows, next, more })
    }

    /// Whether this crop already has a row, whatever state it is in.
    ///
    /// The queue is fed by a program that does not remember what it sent ---
    /// `push.py` is run again over the same batch when the parser improves,
    /// and its watcher rebuilds the queue from the whole stream every cycle.
    /// Without this, a second push would put a window a person has already
    /// judged back in front of them. The local page had exactly this bug and
    /// it handed back 129 of 344 windows that already had a verdict.
    ///
    /// Keyed on the crop rather than on the item, because one item is
    /// photographed many times and each window is its own reading.
    ///
    /// Across every kind a reading can be filed under, not just [`ITEM`]. A
    /// Quest Journal window is filed under [`TASK`] and comes off the same
    /// workstation through the same endpoint, so a lookup that named one kind
    /// would let the other push the same crop twice — which is precisely the
    /// bug in the paragraph above, reintroduced for half the crops.
    ///
    /// # The `LIKE` is a narrowing, not the test
    ///
    /// The crop lives inside a JSON payload, so there is no column to index
    /// and no way to seek. What the `LIKE` does is cut the rows that have to
    /// be parsed down to the handful whose text contains the name; the answer
    /// is then decided by parsing, which is exact and cannot be fooled by the
    /// name appearing somewhere else in the JSON.
    ///
    /// `ESCAPE` is not optional. PostgreSQL treats a backslash as the escape
    /// in `LIKE` by default and SQLite has no default escape at all, so
    /// without naming one here the same needle means two different things on
    /// the two engines --- and every crop name contains an underscore, which
    /// is the wildcard being escaped.
    ///
    /// The scan is paid once per accepted push, on the path that is about to
    /// write anyway. A sender pushing a batch should ask [`Self::ocr_crops`]
    /// first and not send what is already held; this is the safety net under
    /// that, not the thing that makes a batch cheap.
    pub fn reading_for_crop(&self, crop: &str) -> Result<Option<Content>> {
        Ok(self
            .list(
                &format!(
                    "SELECT {COLS} FROM content
                      WHERE source = 'ocr'
                        AND payload LIKE $1 ESCAPE '\\'
                      ORDER BY created DESC"
                ),
                &params![format!("%{}%", json_needle(crop))],
            )?
            .into_iter()
            .find(|c| {
                crate::reading::Reading::from_payload(&c.payload)
                    .map(|r| r.crop == crop)
                    .unwrap_or(false)
            }))
    }

    /// Every crop this site already holds a reading for, and what became of
    /// it.
    ///
    /// One scan, answering the question a whole batch asks, instead of the
    /// per-window lookup that would ask it a hundred times. `push.py` fetches
    /// this once at the start of a run and sends only what is missing --- the
    /// same shape as the local `already_done()`, which reads two files rather
    /// than asking per crop for the same reason.
    ///
    /// Every kind, for the reason [`Self::reading_for_crop`] gives: the
    /// sender asks this once and then trusts it, so a crop missing from the
    /// answer is a window somebody is handed a second time.
    pub fn ocr_crops(&self) -> Result<Vec<(String, String, State)>> {
        let rows = self.list(
            &format!("SELECT {COLS} FROM content WHERE source = 'ocr' ORDER BY created"),
            &[],
        )?;
        Ok(rows
            .into_iter()
            .filter_map(|c| {
                crate::reading::Reading::from_payload(&c.payload)
                    .filter(|r| !r.crop.is_empty())
                    .map(|r| (r.crop, c.id, c.state))
            })
            .collect())
    }

    /// Put something back in the queue -- a rejection reconsidered, or a
    /// draft finished.
    pub fn submit(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE content SET state = 'review', updated = $1 WHERE id = $2 AND state <> 'published'",
            &params![now(), id],
        )?;
        Ok(())
    }

    /// Throw a version away. For a draft nobody wants, not for history.
    pub fn forget_content(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM content WHERE id = $1", &params![id])?;
        Ok(())
    }

    /// How many of each state there are, for the queue's badge and for
    /// `--content`.
    pub fn content_counts(&self) -> Result<Vec<(String, String, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT kind, state, COUNT(*) FROM content GROUP BY kind, state ORDER BY kind, state",
        )?;
        let rows = st.query_map(&[], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

/// Read the stated JSON assets into the content store, once.
///
/// # Why this is `Import` and not `Web`
///
/// Because nobody submitted them through the site, and the review queue
/// should not fill up with 30 recipes that have already been live for weeks.
/// They arrive `Published`, which is what they are.
///
/// Idempotent by key: a second run does not duplicate a recipe that is
/// already live. That matters because the obvious way to check the import
/// worked is to run it again.
pub fn import_stated(
    site: &mut Site,
    recipes: Option<&std::path::Path>,
    raids: Option<&std::path::Path>,
) -> Result<(usize, usize)> {
    let mut counts = (0, 0);
    if let Some(p) = recipes {
        // `StatedRecipe::key`, not the product: three entries in the asset
        // agree on product *and* skill and differ only in components, so a
        // key built from the name alone would import one of them, skip two,
        // and report a success.
        counts.0 = import_file(site, p, "recipes", RECIPE, |v| {
            serde_json::from_value::<crate::store::StatedRecipe>(v.clone())
                .ok()
                .filter(|r| !r.product.trim().is_empty())
                .map(|r| r.key())
        })?;
    }
    if let Some(p) = raids {
        counts.1 = import_file(site, p, "raids", RAID, |v| {
            serde_json::from_value::<crate::store::StatedRaid>(v.clone())
                .ok()
                .filter(|r| !r.raid.trim().is_empty())
                .map(|r| r.key())
        })?;
    }
    Ok(counts)
}

fn import_file(
    site: &mut Site,
    path: &std::path::Path,
    array: &str,
    kind: &str,
    key_of: impl Fn(&serde_json::Value) -> Option<String>,
) -> Result<usize> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let doc: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let list = doc
        .get(array)
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("{} has no {array} array", path.display()))?;

    let mut n = 0;
    for entry in list {
        let Some(name) = key_of(entry) else {
            // Named rather than skipped silently: an entry this cannot find a
            // name in is one the export could not have used either, and the
            // person running the import should hear about it.
            eprintln!(
                "  skipping an entry in {} with no name: {entry}",
                path.display()
            );
            continue;
        };
        if site.live(kind, &name)?.is_some() {
            continue;
        }
        let it = site.put_content(kind, &name, entry, State::Draft, Source::Import, "")?;
        site.publish(&it.id, "")?;
        n += 1;
    }
    Ok(n)
}

/// The crop name as it appears inside a serialised payload, so a `LIKE` can
/// look for it.
///
/// Put through serde first, so the needle is spelled the way the stored
/// payload spells it: a name holding a quote or a backslash is escaped in the
/// JSON and a needle built by concatenation would not match it. `%` and `_`
/// are then neutralised, because they are wildcards to `LIKE` and ordinary
/// characters in a filename --- and every crop name this queue sees contains
/// an underscore, so without this the filter narrows nothing.
pub(crate) fn json_needle(crop: &str) -> String {
    let quoted = serde_json::to_string(crop).unwrap_or_default();
    let inner = quoted.trim_matches('"');
    inner
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl Site {
    /// Stand down every live reading one contributor's screenshots produced.
    ///
    /// The `site` half of a withdrawal, and it is a separate command from the
    /// `game` half for a reason that is not organisational: `eqldb_ingest` has
    /// no rights on this schema and `eqldb_web` has none on most of `game`.
    /// One credential cannot do both, deliberately -- an importer that could
    /// reach accounts and sessions would be a much larger thing to trust than
    /// an importer.
    ///
    /// So a withdrawal is two commands, and each one names the other. Without
    /// this half, `eqldb-ingest --withdraw` deletes the rows and the next
    /// `--promote-content` writes them straight back under the same name:
    /// measured on eqldb-dev on 8 Sep 2026 by doing exactly that, and the
    /// item's page went 404 and then 200 again.
    ///
    /// # Down, not deleted
    ///
    /// The readings become drafts. They are somebody's photographs and the
    /// record that they were reviewed is worth keeping -- a rejection carries
    /// a reason and this is not one, and an editor who withdraws the wrong
    /// person wants the readings back rather than re-photographed. What
    /// changes is that nothing live points at them, so no promote can carry
    /// them into `game`.
    pub fn stand_down_contributor(&self, who: &str, decider_id: &str, dry: bool) -> Result<usize> {
        let who = who.trim();
        anyhow::ensure!(!who.is_empty(), "a withdrawal needs somebody to withdraw");

        // Matched on the reading's own `contributor`, parsed out of the
        // payload rather than read off a column, because there is no column:
        // `content` is keyed on the thing being said, not on who saw it, and
        // the contributor is inside the reading. Filtered in Rust for the
        // same reason -- a LIKE against the JSON text would also match an
        // item whose *name* contained the contributor's.
        let mut n = 0;
        for kind in [crate::site::content::ITEM, crate::site::content::TASK] {
            for c in self.live_of_kind(kind)? {
                let Some(r) = crate::reading::Reading::from_payload(&c.payload) else {
                    continue;
                };
                if r.contributor.trim() != who {
                    continue;
                }
                if !dry {
                    self.unpublish(&c.id, decider_id)?;
                }
                n += 1;
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{Role, Site};

    fn site() -> Site {
        Site::scratch().unwrap()
    }

    fn payload(product: &str) -> serde_json::Value {
        serde_json::json!({
            "product": product,
            "skill": "Baking",
            "components": [{"item": "Flour", "qty": 1}],
        })
    }

    fn put(s: &Site, product: &str, state: State) -> Content {
        s.put_content(RECIPE, product, &payload(product), state, Source::Web, "")
            .expect("a draft")
    }

    #[test]
    fn the_content_tables_are_there_however_far_the_migration_has_gone() {
        // Was `== 2`, which is a claim about the *last* step rather than about
        // this one -- adding a third broke it while nothing about content had
        // changed. What this actually wants to know is that content's own
        // step ran.
        let s = site();
        assert!(s.schema_version().unwrap() >= 2);
        assert!(
            s.live_of_kind(RECIPE).is_ok(),
            "the content table is not there"
        );
    }

    #[test]
    fn publishing_stands_the_previous_version_down() {
        let mut s = site();
        let first = put(&s, "Bread", State::Draft);
        assert!(
            s.publish(&first.id, "").unwrap().is_none(),
            "there was no previous version"
        );
        assert_eq!(s.live(RECIPE, "Bread").unwrap().unwrap().id, first.id);

        let second = put(&s, "Bread", State::Draft);
        let stood_down = s
            .publish(&second.id, "")
            .unwrap()
            .expect("the first was standing");
        assert_eq!(stood_down.id, first.id);
        assert_eq!(s.live(RECIPE, "Bread").unwrap().unwrap().id, second.id);
        // Stood down, not thrown away: the history is the point.
        assert_eq!(s.content(&first.id).unwrap().unwrap().state, State::Draft);
        assert_eq!(s.versions(RECIPE, "Bread").unwrap().len(), 2);
    }

    #[test]
    fn the_database_refuses_two_live_versions_of_one_thing() {
        // The partial unique index, reached past the API that maintains it.
        // Without this the whole model rests on `publish` being written
        // correctly, and the site could hold two answers to what a recipe is.
        let mut s = site();
        let first = put(&s, "Bread", State::Draft);
        s.publish(&first.id, "").unwrap();
        let second = put(&s, "Bread", State::Draft);

        let forced = s.conn.execute(
            "UPDATE content SET state = 'published' WHERE id = $1",
            &params![second.id.clone()],
        );
        assert!(
            forced.is_err(),
            "the database allowed two published versions of one recipe"
        );
        assert_eq!(s.live(RECIPE, "Bread").unwrap().unwrap().id, first.id);
    }

    #[test]
    fn two_spellings_of_a_name_are_one_thing() {
        let mut s = site();
        let a = put(&s, "Fish Scales", State::Draft);
        s.publish(&a.id, "").unwrap();
        // The same recipe, typed by somebody who did not capitalise.
        let b = put(&s, "fish scales", State::Draft);
        let stood = s.publish(&b.id, "").unwrap();
        assert_eq!(
            stood.map(|c| c.id),
            Some(a.id),
            "the two spellings did not meet"
        );
        assert_eq!(s.live(RECIPE, "FISH SCALES").unwrap().unwrap().id, b.id);
        assert_eq!(
            s.versions(RECIPE, "fish   scales").unwrap().len(),
            0,
            "unfolded whitespace"
        );
    }

    #[test]
    fn the_queue_holds_what_is_waiting_and_nothing_else() {
        let mut s = site();
        let waiting = put(&s, "Bread", State::Review);
        let drafting = put(&s, "Cake", State::Draft);
        let live = put(&s, "Pie", State::Draft);
        s.publish(&live.id, "").unwrap();
        let declined = put(&s, "Gruel", State::Review);
        s.reject(&declined.id, "", "that is not a recipe").unwrap();

        let q = s.queue(None).unwrap();
        assert_eq!(
            q.len(),
            1,
            "the queue held {:?}",
            q.iter().map(|c| &c.key).collect::<Vec<_>>()
        );
        assert_eq!(q[0].id, waiting.id);
        assert_eq!(
            s.content(&drafting.id).unwrap().unwrap().state,
            State::Draft
        );
        assert_eq!(
            s.content(&declined.id).unwrap().unwrap().note,
            "that is not a recipe"
        );
    }

    #[test]
    fn the_queue_is_oldest_first_because_that_is_what_a_queue_means() {
        let s = site();
        let mut ids = Vec::new();
        for n in ["one", "two", "three"] {
            let c = put(&s, n, State::Review);
            // The clock has one-second resolution, so nudge them apart rather
            // than sleep -- a three-second test to prove an ORDER BY is not a
            // trade worth making.
            s.conn
                .execute(
                    "UPDATE content SET created = $1 WHERE id = $2",
                    &params![1_700_000_000i64 + ids.len() as i64, c.id.clone()],
                )
                .unwrap();
            ids.push(c.id);
        }
        let q: Vec<String> = s.queue(None).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(q, ids);
    }

    #[test]
    fn an_unreadable_state_is_not_published() {
        // Same direction as Role::parse, and for content the permissive
        // answer is being live.
        assert_eq!(State::parse("publish"), State::Draft);
        assert_eq!(State::parse("PUBLISHED"), State::Published);
        assert_eq!(State::parse(""), State::Draft);
        assert!(!State::parse("nonsense").public());

        let s = site();
        let c = put(&s, "Bread", State::Draft);
        s.conn
            .execute(
                "UPDATE content SET state = 'live' WHERE id = $1",
                &params![c.id.clone()],
            )
            .unwrap();
        assert_eq!(s.content(&c.id).unwrap().unwrap().state, State::Draft);
        assert!(s.live(RECIPE, "Bread").unwrap().is_none());
    }

    #[test]
    fn put_content_will_not_publish() {
        // Because publishing has to move the previous version aside, and an
        // INSERT cannot. Left to `put_content` it would hit the unique index
        // as a raw database error on the second recipe.
        let s = site();
        let e = s
            .put_content(
                RECIPE,
                "Bread",
                &payload("Bread"),
                State::Published,
                Source::Web,
                "",
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains("publishing is `publish`"), "{e}");
    }

    #[test]
    fn a_kind_this_does_not_know_is_refused() {
        let s = site();
        assert!(s
            .put_content(
                "spell",
                "Fireball",
                &payload("x"),
                State::Draft,
                Source::Web,
                ""
            )
            .is_err());
        assert!(s
            .put_content(RECIPE, "  ", &payload("x"), State::Draft, Source::Web, "")
            .is_err());
    }

    #[test]
    fn a_payload_that_will_not_parse_still_lists() {
        // The review queue must survive a bad row. One that 500s the page is
        // a row nobody can delete, because deleting it means loading the page.
        let s = site();
        let c = put(&s, "Bread", State::Review);
        s.conn
            .execute(
                "UPDATE content SET payload = '{not json' WHERE id = $1",
                &params![c.id.clone()],
            )
            .unwrap();
        let q = s.queue(None).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].payload, serde_json::Value::Null);
        s.forget_content(&c.id).unwrap();
        assert!(s.content(&c.id).unwrap().is_none());
    }

    #[test]
    fn who_decided_is_recorded() {
        // The last open item on EQLDB-190: `published` in the game schema has
        // never been able to say who, because until now there was no who.
        let mut s = site();
        let editor = s
            .create_account("Hammackj", "correct horse battery staple", Role::Editor)
            .unwrap();
        let c = put(&s, "Bread", State::Review);
        s.publish(&c.id, &editor.id).unwrap();
        let back = s.content(&c.id).unwrap().unwrap();
        assert_eq!(back.decider_id, editor.id);
        assert!(back.decided > 0);

        let bad = put(&s, "Gruel", State::Review);
        s.reject(&bad.id, &editor.id, "not a recipe").unwrap();
        assert_eq!(s.content(&bad.id).unwrap().unwrap().decider_id, editor.id);
    }

    #[test]
    fn unpublishing_leaves_nothing_live_and_keeps_the_row() {
        let mut s = site();
        let c = put(&s, "Bread", State::Draft);
        s.publish(&c.id, "").unwrap();
        s.unpublish(&c.id, "").unwrap();
        assert!(s.live(RECIPE, "Bread").unwrap().is_none());
        assert_eq!(s.content(&c.id).unwrap().unwrap().state, State::Draft);
        // And it can go live again, which is what makes it different from
        // rejecting.
        s.publish(&c.id, "").unwrap();
        assert!(s.live(RECIPE, "Bread").unwrap().is_some());
    }

    #[test]
    fn submitting_cannot_take_a_live_version_out_of_service() {
        let mut s = site();
        let c = put(&s, "Bread", State::Draft);
        s.publish(&c.id, "").unwrap();
        s.submit(&c.id).unwrap();
        assert_eq!(
            s.content(&c.id).unwrap().unwrap().state,
            State::Published,
            "submitting a live version pulled the site's answer out from under it"
        );
    }

    #[test]
    fn importing_the_assets_twice_imports_them_once() {
        let dir = std::env::temp_dir().join(format!("eqldb-content-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("recipes.json");
        std::fs::write(
            &path,
            r#"{"recipes":[
                 {"product":"Bread","skill":"Baking","components":[{"item":"Flour","qty":1}]},
                 {"product":"Cake","skill":"Baking","components":[{"item":"Egg","qty":2}]},
                 {"skill":"Baking","components":[]}
               ]}"#,
        )
        .unwrap();

        let bread = "Bread | Baking | flour x1";

        let mut s = site();
        let (n, _) = import_stated(&mut s, Some(&path), None).unwrap();
        assert_eq!(
            n, 2,
            "the nameless entry should have been skipped, not imported"
        );
        assert_eq!(s.live_of_kind(RECIPE).unwrap().len(), 2);
        assert_eq!(
            s.live(RECIPE, bread).unwrap().unwrap().source,
            Source::Import
        );

        let (again, _) = import_stated(&mut s, Some(&path), None).unwrap();
        assert_eq!(again, 0, "a second import duplicated the recipes");
        assert_eq!(s.live_of_kind(RECIPE).unwrap().len(), 2);
        assert_eq!(s.versions(RECIPE, bread).unwrap().len(), 1);

        // The payload came across whole, which is what makes it a copy rather
        // than a translation -- the export reads these fields by name.
        let p = &s.live(RECIPE, bread).unwrap().unwrap().payload;
        assert_eq!(p["product"], "Bread");
        assert_eq!(p["components"][0]["item"], "Flour");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_imported_row_is_live_and_not_in_anybodys_queue() {
        // 30 recipes that have been live for weeks must not arrive as 30
        // things somebody has to click through.
        let dir = std::env::temp_dir().join(format!("eqldb-content-q-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("recipes.json");
        std::fs::write(
            &path,
            r#"{"recipes":[{"product":"Bread","skill":"Baking"}]}"#,
        )
        .unwrap();
        let mut s = site();
        import_stated(&mut s, Some(&path), None).unwrap();
        assert!(
            s.queue(None).unwrap().is_empty(),
            "the import filled the review queue"
        );
        // No components, which the asset has one of and which parses only
        // because every field of `StatedRecipe` defaults.
        assert!(s.live(RECIPE, "Bread | Baking | ").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The three that share a product *and* a skill.
    ///
    /// Verbatim from `assets/recipes.json`, because this is the case that
    /// made the key what it is: a key built from the name alone imports one
    /// of these, skips two, and reports a success. The count is what proves
    /// it -- an assertion that the first one is live passes either way.
    #[test]
    fn three_recipes_that_agree_on_product_and_skill_are_three_recipes() {
        let dir = std::env::temp_dir().join(format!("eqldb-content-3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("recipes.json");
        std::fs::write(
            &path,
            r#"{"recipes":[
             {"product":"Small Brick of High Quality Ore","skill":"Blacksmithing","trivial":29,
              "components":[{"item":"Large Brick of High Quality Ore","qty":1},
                            {"item":"Smithing Chisel","qty":1}]},
             {"product":"Small Brick of High Quality Ore","skill":"Blacksmithing","trivial":21,
              "components":[{"item":"Fine Steel Long Sword","qty":1},
                            {"item":"Water Flask","qty":1}]},
             {"product":"Small Brick of High Quality Ore","skill":"Blacksmithing","trivial":21,
              "components":[{"item":"Fine Steel Rapier","qty":1},
                            {"item":"Water Flask","qty":1}]}
           ]}"#,
        )
        .unwrap();

        let mut s = site();
        let (n, _) = import_stated(&mut s, Some(&path), None).unwrap();
        assert_eq!(
            n, 3,
            "the salvage recipes were folded into the forge recipe"
        );
        assert_eq!(s.live_of_kind(RECIPE).unwrap().len(), 3);

        // And the three are told apart by what goes in, which is the whole
        // claim: the rapier one is reachable by name.
        let it = s
            .live(
                RECIPE,
                "Small Brick of High Quality Ore | Blacksmithing | \
                           fine steel rapier x1, water flask x1",
            )
            .unwrap()
            .expect("the rapier recipe");
        assert_eq!(it.payload["components"][0]["item"], "Fine Steel Rapier");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Correcting a component replaces the entry rather than adding one.
    #[test]
    fn stating_a_correction_takes_the_old_version_down() {
        let mut s = site();
        let one = eqldb_core_recipe("Bread", &[("Flour", 1)]);
        let (first, down) = s
            .state_content(RECIPE, &one.0, &one.1, Source::Web, "ed", None)
            .unwrap();
        assert!(down.is_empty(), "the first statement took something down");
        assert_eq!(s.live_of_kind(RECIPE).unwrap().len(), 1);

        // Two flour, not one -- a different key, so without `was` this is a
        // second recipe standing beside the first.
        let two = eqldb_core_recipe("Bread", &[("Flour", 2)]);
        let (second, down) = s
            .state_content(RECIPE, &two.0, &two.1, Source::Web, "ed", Some(&one.0))
            .unwrap();
        assert_ne!(first.id, second.id);
        // Named, because the caller has to take the same version down from
        // the game schema it was copied into.
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].id, first.id);
        let live = s.live_of_kind(RECIPE).unwrap();
        assert_eq!(
            live.len(),
            1,
            "the corrected recipe stands beside the old one"
        );
        assert_eq!(live[0].id, second.id);
        // Kept, not thrown away.
        assert_eq!(s.content(&first.id).unwrap().unwrap().state, State::Draft);
    }

    /// The real assets, imported whole.
    ///
    /// The counts are the point, and they are counted from the files rather
    /// than typed here: an assertion against a number I wrote down passes
    /// when the import drops four recipes and I write down the smaller
    /// number. `assets/recipes.json` has four entries with no `trivial` and
    /// one with no `components`, and every one of them is a recipe the site
    /// shows -- so "every entry in the file arrived" is the claim, and a
    /// parser that quietly dropped the odd ones would fail this.
    #[test]
    fn every_entry_in_the_assets_survives_the_import() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let (rp, dp) = (assets.join("recipes.json"), assets.join("raids.json"));
        let count = |path: &std::path::Path, array: &str| -> usize {
            let text = std::fs::read_to_string(path).expect("the asset is in the repository");
            let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
            doc[array].as_array().expect("the array").len()
        };
        let (want_r, want_d) = (count(&rp, "recipes"), count(&dp, "raids"));
        assert!(
            want_r > 100 && want_d > 0,
            "the assets are empty, so this checks nothing"
        );

        let mut s = site();
        let (got_r, got_d) = import_stated(&mut s, Some(&rp), Some(&dp)).unwrap();
        assert_eq!(
            got_r, want_r,
            "recipes were dropped between the file and the database"
        );
        assert_eq!(
            got_d, want_d,
            "raids were dropped between the file and the database"
        );
        assert_eq!(s.live_of_kind(RECIPE).unwrap().len(), want_r);
        assert_eq!(s.live_of_kind(RAID).unwrap().len(), want_d);
    }

    /// A recipe's key and payload, built the way the builder builds them.
    fn eqldb_core_recipe(product: &str, comps: &[(&str, u32)]) -> (String, serde_json::Value) {
        let r = crate::store::StatedRecipe {
            product: product.to_string(),
            skill: "Baking".to_string(),
            trivial: None,
            components: comps
                .iter()
                .map(|(i, q)| crate::store::StatedComponent {
                    item: i.to_string(),
                    qty: *q,
                })
                .collect(),
            ..Default::default()
        };
        (r.key(), r.entry())
    }
}
