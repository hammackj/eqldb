//! Everything `store` asserts about itself.
//!
//! Split out of store.rs at 14,054 lines, where the tests were 2,450 of
//! them and sat in the middle of the file rather than at the end — a
//! reader scrolling for a query found the fixtures for one instead.
//!
//! `use super::*` still reaches everything, because this is a child of
//! the module it tests.

use super::*;
use crate::bundle::{CreatureSpotRow, DropRow, KillRow};

// The flat tests, by topic. Split out of this file by EQLDB-204. The two
// whose fixtures the others use (`bundle_with`, `recipe`, ...) are
// glob-imported here, which is how a sibling reaches them.
mod capture_and_nav;
mod expansions;
mod gates;
mod icons_and_books;
mod ids_and_spells;
pub(crate) mod ingest;
mod items_and_places;
mod lists;
mod overlay;
mod pages;
mod raids_and_chests;
mod rankings;
mod records;

use ingest::*;
use items_and_places::*;

/// The Lore tab is a reading of one field, and applying it must not throw
/// away the reading of the item beside it.
mod lore_tab_tests;

/// Same-named spell scrolls filed one page per class (EQLDB-74).
mod scroll_splits;

/// A bundle of tooltips is a pile of readings, not a survey.
///
/// `item_facts` and its three detail tables left `INGEST_CLEARS` on 8
/// September 2026. Before that, a bundle declaring `sources: ["item_facts"]`
/// emptied everything its contributor had ever photographed and refilled it
/// from what happened to be in that bundle — so a batch of forty windows
/// deleted four hundred. Measured on 4 September: one tooltip posted as
/// Rowan was about to take 2,706 drops and 3,308 drop_places with it, and to
/// answer `202 stored`.
///
/// What replaces it is not "never delete anything". A re-read window still
/// replaces the row it names, column for column, and still drops the stats,
/// augments and effects that window no longer shows — otherwise a tooltip
/// misread as `STA: 5` could never be corrected. Only the *scope* changed:
/// from everything the contributor ever sent to the items this bundle
/// actually names.
mod additive_item_facts;

/// The other end of the review queue.
///
/// A reading is photographed, posted, corrected and accepted -- and until
/// `promote_item` existed it stopped there. `review_act` published it into
/// `site.content` and nothing carried it into `game`, so 41 readings were
/// accepted and invisible on 8 September 2026, and the only route out went
/// back through the workstation, which is the round trip the queue was built
/// to remove.
mod releasing_a_reading;

/// Both halves of the contract, asserted over every table at once.
///
/// Thirty-nine hand-written tests would each have proved one table and none
/// of them the rule. What is actually being claimed is a property of the
/// *lists*: an incomplete bundle leaves every table exactly as it was, and a
/// complete one replaces every table it is allowed to. So the fixture fills
/// all of them, one bundle of each kind follows, and the counts are compared
/// as a whole -- which also means a table added to the schema next year fails
/// here the moment somebody wires it into the fixture, rather than quietly
/// not being covered.
mod a_bundle_of_everything;

/// Withdrawing one contributor, which is what replaced replay.
///
/// The design this came from restored a frozen genesis baseline into a fresh
/// schema, re-applied every retained bundle in `generated_at` order, verified
/// and swapped -- six checklist items and the hardest thing on the board. It
/// existed to rebuild a total out of increments. A complete bundle states the
/// total, so there is nothing to rebuild, and every one of the thirty-nine
/// primary keys begins with `contributor`.
mod withdrawing;

/// The `site` half of a withdrawal, which is a separate command on purpose.
///
/// `eqldb_ingest` has no rights on `site` and `eqldb_web` has none on most of
/// `game`, so one credential cannot do both -- an importer that could reach
/// accounts and sessions would be a much larger thing to trust than an
/// importer. A withdrawal is therefore two commands, and the failure mode is
/// doing one of them: `eqldb-ingest --withdraw` deletes the rows and the next
/// promote writes them straight back under the same name.
///
/// Measured on eqldb-dev on 8 Sep 2026 by doing exactly that. The item's page
/// went 404 and then 200 again.
mod standing_a_contributor_down;

/// A complete bundle that would take rows away has to be told to.
///
/// The gap this closes: `eqldb-ingest` deleted `WHERE contributor = $1` and
/// wrote what arrived, and the only thing that reported the difference was
/// the summary line printed *afterwards* --- `replaced 37845 existing rows
/// from hammackj` --- which says how many rows went away and nothing about
/// whether that was the intention. By the time it prints, it has happened.
///
/// The measurement behind the shape of the check, from 5 Sep 2026: a complete
/// export from the operator's own live parser history, rehearsed against the
/// published database.
///
/// | table | before | after | removed | added |
/// |---|---|---|---|---|
/// | drops | 5,623 | 7,293 | **3** | 1,673 |
///
/// Three drops deleted, net **+1,681 rows**. Every aggregate count goes up.
/// A guard watching totals sees a healthy bundle, which is why this one
/// compares keys.
mod refusing_a_bundle_that_would_shrink_a_contributor;

/// Counting a bundle against the site, without the importer's credential.
///
/// The inspector's arithmetic is a *second* implementation of "what does this
/// bundle hold" and that is deliberate --- `ingest_dry` needs `INSERT` on
/// thirty-odd tables and `eqldb_web` has it on eight. The price of the second
/// implementation is that it can drift from the first, so the last test here
/// pins them together on a real bundle.
mod previewing_a_bundle;

/// `--read-log` over a log that grows, across the 64 KiB key prefix.
mod reading_a_growing_log;
