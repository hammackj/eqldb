//! The zone roster: the site's one list of the zones that exist.
//!
//! Out of ingest.rs, which it pushed past the size limit when EQLDB-292 added
//! the guard below.

use super::*;

/// Lay a bundle's roster over the site's, inside the ingest's transaction.
///
/// Replaced wholesale, not merged. The roster is a statement about the game
/// rather than an accumulation of sightings, so a shorter one has to be able
/// to shorten it — the first version merged, and when the source was
/// corrected from the client's table (140 zones, with EverQuest's Kunark and
/// Velious in it) to the achievement window (92, which is what Legends
/// gives), the 48 wrong ones stayed.
///
/// But the roster is one list for the whole site, not one per contributor,
/// so a bundle carrying three zones would leave the site knowing three
/// (EQLDB-292). A replacement that drops any zone the site holds is refused
/// unless the operator says --allow-shrink, the same override every other
/// removal takes; the bundle inspector lists the zones it would drop. The
/// caller's transaction rolls back when the error drops it.
pub(super) fn replace(
    tx: &db::Tx<'_>,
    roster: &[crate::bundle::RosterZone],
    who: &str,
    allow_shrink: bool,
) -> Result<()> {
    if roster.is_empty() {
        return Ok(());
    }
    let keeping: std::collections::HashSet<String> = roster.iter().map(|z| key(&z.zone)).collect();
    let mut stmt = tx.prepare("SELECT zone_key, zone FROM zone_roster ORDER BY zone")?;
    let dropped: Vec<String> = stmt
        .query_map(&[], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<db::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(k, _)| !keeping.contains(k))
        .map(|(_, zone)| zone)
        .collect();
    drop(stmt);
    if !dropped.is_empty() && !allow_shrink {
        anyhow::bail!(
            "this bundle's zone roster would remove {} of the site's zones: {}{}\n\
             The roster is the whole site's list, not {who}'s. If it is \
             right, run it again with --allow-shrink.",
            dropped.len(),
            dropped
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            if dropped.len() > 8 { ", ..." } else { "" },
        );
    }
    tx.execute("DELETE FROM zone_roster", &[])?;
    for z in roster {
        tx.execute(
            "INSERT INTO zone_roster (zone, zone_key, bestiary, continent)
             VALUES ($1,$2,$3,$4)
             ON CONFLICT (zone_key) DO UPDATE SET
                    zone = excluded.zone,
                    bestiary = excluded.bestiary,
                    continent = excluded.continent",
            &params![z.zone, key(&z.zone), z.bestiary as i64, z.continent],
        )?;
    }
    Ok(())
}
