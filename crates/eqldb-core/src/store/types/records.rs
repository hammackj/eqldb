//! What the ingest and the upload endpoints record: logs read, contributors,
//! bundles, and uploaded files.
//! Moved out of store/types.rs by EQLDB-204.

use super::*;

/// What one pass of [`Store::read_log`] did.
#[derive(Debug, Clone, Default)]
pub struct LogRead {
    pub name: String,
    pub log_key: String,
    /// Bytes taken off the disk this run.
    pub read: usize,
    /// How many of them the reader could place, and so recorded progress to.
    /// Less than `read` when the span ended mid-level-up.
    pub settled: usize,
    pub grants: usize,
    /// The character's level as of the settled mark.
    pub level: i64,
}

/// Whether a name the parser called a zone is actually one.
///
/// The client prints "You have entered <zone>." when you zone and "You have
/// entered an area where <rule> is allowed." when you cross an invisible
/// boundary inside one. Both begin the same way and the parser read the
/// second as a zone, so "an area where Bind Affinity is allowed" became a
/// place with 57 drops and ten creatures in it — all of them Commonlands
/// mobs, filed away from the zone they were actually killed in.
///
/// The notice is distinguishable three ways and this uses the plainest. It
/// comes as a matched pair, "entered" and then "exited the area where", which
/// no zone does. It is not capitalised, and zone names are. And eqstr_us.txt
/// keeps the two apart by message: 12357 is "You have entered %1." with the
/// zone substituted, while the fixed notices — 6372 for levitation, 12009 for
/// an Arena — carry no substitution at all and are their own strings.
///
/// Rejected here rather than in the parser because a bad zone name should not
/// reach the database whatever sent it. The parser should stop emitting it
/// too; that is a separate fix in a separate repository.
pub fn not_a_zone(name: &str) -> bool {
    let n = name.trim();
    n.is_empty()
        || n.starts_with("an area where")
        || n.starts_with("an Arena")
        || n.starts_with("the area where")
}

pub(crate) fn split_zones(joined: &str) -> Vec<String> {
    let mut v: Vec<String> = joined
        .split('|')
        .map(str::trim)
        .filter(|z| !z.is_empty())
        .map(str::to_string)
        .collect();
    v.sort();
    v.dedup();
    v
}

// --------------------------------------------------------------------- views

/// One table a complete bundle would leave holding fewer of this
/// contributor's rows than it found.
///
/// Compared on the primary key and not on totals, because the measurement
/// that prompted this had totals going *up*: a complete export from the
/// operator's own live parser history added 1,673 drops and removed 3, so
/// every count in sight rose and three rows quietly went away. A guard that
/// watches sizes sees a healthy bundle.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Shrink {
    pub table: String,
    /// This contributor's rows in the table before the bundle was applied.
    pub held: usize,
    /// How many of those the bundle does not re-state.
    pub removed: usize,
    /// A few of the removed keys, so a refusal names rows rather than only
    /// counting them. Capped: the point is to be recognisable, not complete.
    pub sample: Vec<String>,
}

impl Shrink {
    /// The removed share, which is what the threshold is on. Three rows of
    /// 5,623 is noise and three of four is not, and only a share can tell
    /// those apart.
    pub fn share(&self) -> f64 {
        if self.held == 0 {
            0.0
        } else {
            self.removed as f64 / self.held as f64
        }
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct IngestStats {
    /// Rows removed to make room for this contributor's new statement.
    pub replaced: usize,
    /// Tables this bundle leaves smaller than it found them, by key.
    ///
    /// Filled only for a complete bundle, because only a complete bundle
    /// removes anything. Populated whether or not the ingest was allowed to
    /// proceed: a permitted shrink is still worth printing.
    pub shrank: Vec<Shrink>,
    /// Tables left alone because the bundle did not consult their source,
    /// and how many rows each still holds.
    ///
    /// Not an error, and often the right outcome — an export run without the
    /// achievement dump should not be able to delete the achievements. It is
    /// reported because the alternative to deleting silently is keeping
    /// silently, and a reader of the run output should be told that part of
    /// what is now in the database did not come from the bundle they just
    /// loaded.
    pub kept: Vec<(String, usize)>,
    /// The newer bundle this one was let replace, under --allow-rollback.
    ///
    /// None in every ordinary ingest; a complete bundle older than one
    /// already in is refused unless the operator asked to go back
    /// (EQLDB-274), and then this says what was gone back over.
    pub rolled_back_from: Option<String>,
    /// Drops that named a zone but carried no place breakdown.
    ///
    /// The shape a bundle has when it was exported from a `history.db`
    /// written before `drop_places` existed -- `eqldb-export` reads that
    /// table only `if has_table`, so an old history yields `zones` with an
    /// empty `places`. It used to be stored in `drop_zones`; since that table
    /// was retired the zone attribution for such a drop comes from
    /// `drops.zones`, which every reader that needs it already falls back to.
    ///
    /// Counted rather than assumed to be zero: it is zero for all six
    /// contributors on file today, and a non-zero number here means somebody
    /// re-exported from an archived history and should re-parse instead.
    pub drops_without_places: usize,
    pub logs: usize,
    pub drops: usize,
    pub kills: usize,
    pub vendors: usize,
    pub creatures: usize,
    pub recipes: usize,
    pub quests: usize,
    pub aa: usize,
    /// What folding the observations into the AA catalogue came to.
    pub aa_filled: AaFold,
    pub observed_recipes: usize,
    pub achievements: usize,
    pub item_facts: usize,
    pub faction_hits: usize,
    pub turnins: usize,
    pub considers: usize,
    /// Rows written to `forage`: one per (zone, item), plus one per zone that
    /// recorded a failure.
    pub forage: usize,
    pub spawn_rules: usize,
    pub item_icons: usize,
    pub item_ids: usize,
    pub markers: usize,
    /// Kill positions, which are raw where `markers` is curated.
    pub spots: usize,
    /// Pages, not books: a bundle carrying one book of forty pages has done
    /// forty pages of work, and counting the book would report it as one.
    pub book_pages: usize,
    /// Bestiary rows this contributor held that are not creatures -- a
    /// summoned pet with nothing to say otherwise, or a character one of the
    /// logs on file belongs to. See `Store::cull_bestiary`.
    pub culled: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Census {
    pub items: i64,
    pub creatures: i64,
    pub zones: i64,
    pub recipes: i64,
    pub drop_sightings: i64,
    pub kills: i64,
    pub quests: i64,
    pub contributors: i64,
    pub logs: i64,
    /// Zero from `Store::census` alone, and filled by the web layer.
    ///
    /// Both counts depend on which expansions the server runs, which is
    /// configuration rather than data: an achievement whose root is an
    /// expansion this server does not have is not shown, and the card must
    /// not promise it. The store cannot know that without being told, so the
    /// layer that is told fills these in from the same `Sections` the front
    /// page's cards are drawn from.
    ///
    /// They are here because they were nowhere. `/achievements` and
    /// `/factions` used to state their own totals and stopped on 2 Sep, which
    /// left the cards' numbers with nothing to be checked against —
    /// check-counts compares card to census to page, and for these two the
    /// middle term did not exist.
    #[serde(default)]
    pub achievements: i64,
    #[serde(default)]
    pub factions: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContributorRecord {
    pub contributor: String,
    /// How many bundles they have sent. Not shown as a headline — a bundle is
    /// replaced wholesale on every export, so 115 of them is one person
    /// refreshing, not 115 contributions.
    pub bundles: u64,
    pub first_at: i64,
    pub last_at: i64,
    /// The game's own files rather than a person. See [`CLIENT`].
    pub is_client: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BundleRecord {
    pub id: String,
    pub contributor: String,
    pub generator: String,
    pub generated_at: i64,
    pub ingested_at: i64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub kind: String,
    pub name: String,
    pub weight: i64,
    /// The spell's id, and nothing else's.
    ///
    /// Items, creatures and zones are reached by name — that is what their
    /// URLs carry — but two spells can share a name and the page is
    /// `/spell/{id}`, so a name alone cannot open one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
}

/// A token, as it is stored. Never the token itself.
pub fn token_digest(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"eqldb-token-v1\0");
    h.update(token.trim().as_bytes());
    crate::hex(&h.finalize())
}

/// How much of one uploaded log eqldb holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadedLog {
    /// Hash of the first 64 KiB. Identity, not location.
    pub log_key: String,
    /// What the contributor called it, for reading back in a list.
    pub name: String,
    pub bytes: u64,
    /// SHA-256 of the whole stored content.
    pub digest: String,
    pub received: i64,
    /// When its facts were last folded in, or zero.
    pub parsed_at: i64,
    /// Who says they sent it, if they said.
    ///
    /// A label and not an identity. The contributor is the token, and the
    /// token decides whose facts an ingest replaces; this is free text from a
    /// form. Making it identity would let a key posted in a public channel
    /// overwrite somebody else's contribution by typing their name.
    #[serde(default)]
    pub sent_by: String,
    /// When a person decided its facts should go in, or zero.
    ///
    /// The gate the worker reads. An upload is inert until this is set: it is
    /// stored, listed and backed up, and nothing parses it or ingests it.
    ///
    /// Set by `eqldb-web --attribute`, which moves a log to the contributor it
    /// belongs to, and by `--admit`, which is the same decision about a log
    /// already filed under the right name. Both are a person at a terminal on
    /// the server; neither is reachable over HTTP.
    #[serde(default)]
    pub admitted_at: i64,
}

/// One uploaded picture.
///
/// A separate type from [`UploadedLog`], and a separate table behind it,
/// because the worker reads uploaded logs and hands each one to a log parser.
/// A screenshot in that list would be read as a log, recognise nothing, and be
/// marked parsed -- quietly, since a log the parser makes nothing of is not an
/// error. Keeping them apart makes that impossible rather than depending on
/// somebody remembering a `WHERE kind = 'log'`.
#[derive(Debug, Clone, Serialize)]
pub struct UploadedShot {
    /// SHA-256 of the whole file. A picture has no prefix identity: two files
    /// are the same picture or they are two pictures.
    pub shot_key: String,
    /// What it was called when it was sent. Load-bearing here in a way a
    /// log's name is not: a transcribed reading cites its evidence by this
    /// exact string, so `EQ000098.jpg` is the link between a stat on the site
    /// and the picture somebody read it off.
    pub name: String,
    /// Taken from the bytes, never from the name.
    pub format: String,
    pub bytes: u64,
    pub received: i64,
    pub sent_by: String,
}

/// One contribution bundle that arrived over the API and is waiting to be
/// ingested.
///
/// Deliberately not [`UploadedLog`]'s shape. A log is raw evidence that the
/// server may parse whenever it likes; a bundle is a finished *statement*
/// whose ingest replaces everything its contributor has ever said. The one
/// carries `parsed_at`, a machine-local fact, and the other carries
/// `ingested_at`, which is a change to the live site -- so they are two
/// tables and two types, and no query can mistake one for the other.
#[derive(Debug, Clone, Serialize)]
pub struct UploadedBundle {
    /// The digest of the bytes, which is what the ingest will call it too.
    pub bundle_id: String,
    /// Of the expanded JSON, not of whatever arrived on the wire.
    pub bytes: u64,
    pub received: i64,
    /// What wrote it, out of the document itself.
    pub generator: String,
    pub generated_at: i64,
    /// Who says they sent it. A label, not an identity -- the identity is the
    /// token, and the contributor it names is this row's key.
    pub sent_by: String,
    /// 0 until an ingest has actually folded it in. This is the column that
    /// makes the two-step design legible: a bundle on disk with 0 here has
    /// arrived and changed nothing.
    pub ingested_at: i64,
}

/// Whether eqldb has met an item itself, as a SQL condition on `key`.
///
/// The whole of the catalogue gate, in one function so there is one place to
/// read and one place to change. `$1` is the game. An item is met when
/// something eqldb collected *itself* mentions it: an inventory dump gave its
/// id, a tooltip was transcribed, a log saw it drop, or a merchant sold it.
///
/// Recipes used to be on this list and are deliberately not. They come from
/// EQTraders' published lists, which is a catalogue rather than an
/// observation, and once the item catalogue arrived that turned the gate into
/// one catalogue vouching for another: 3,527 items were being published on
/// the strength of appearing in somebody else's recipe list and nothing else,
/// against 1,515 from inventory dumps. A recipe still names its product on
/// the recipe page — that is eqldb repeating a list it credits. It is not
/// grounds for publishing the item's stats.
pub(crate) fn met(key: &str) -> String {
    format!(
        "EXISTS (
             SELECT 1 FROM item_ids   WHERE base_key = {key}
             UNION ALL
             SELECT 1 FROM item_facts WHERE base_key = {key}
             UNION ALL
             SELECT 1 FROM drops      WHERE base_key = {key}
             UNION ALL
             SELECT 1 FROM vendors    WHERE base_key = {key}
         )"
    )
}
