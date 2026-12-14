//! Items you can click, and what clicking one costs.
//!
//! A click effect is the one item property people shop for by the *effect*
//! rather than by the item. "What can I click for a port, a gate, a heal, an
//! illusion" is the question, and until this page there was no answer to it:
//! the effect was a line inside a tooltip on an item page you had to already
//! know to visit.
//!
//! # Why the detail is parsed here and not stored parsed
//!
//! `item_effects.detail` is what the tooltip printed after the spell name,
//! verbatim, and its own column comment says so. That is the record, and a
//! reading is worth keeping in the words the game used --- when a
//! transcription and a screenshot disagree, the string is the evidence.
//!
//! Parsing it into columns at ingest would need a hand `ALTER` on production
//! *and* on eqldb-dev, because `schema.pg.sql` has no migration path. Sixty
//! items is nothing to read on the way out, and doing it here means the page
//! can gain a column without either database being touched. If this ever
//! grows to thousands of rows the trade goes the other way.
//!
//! The parse is deliberately incurious. Every field is optional and an
//! unrecognised clause is left in `rest` rather than dropped, so a tooltip
//! shape nobody has seen yet reaches the page as text instead of vanishing.

use super::*;

/// One clickable effect, as the tooltip states it and as it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct ClickEffect {
    /// The spell's id where the site has a page for it, so the name can be a
    /// link. `None` is a real case and not an error: the item does carry the
    /// effect whether or not a spell page answers to it.
    pub spell_id: Option<u32>,
    pub spell: String,
    /// The tooltip's own words, kept whole. Shown when nothing parsed out of
    /// it, so a shape this module does not know still reaches the reader.
    pub detail: String,
    pub read: ClickDetail,
}

/// Whether the item has to be worn for the click to work.
///
/// This is the distinction the page exists to show, and the one a reader
/// acts on: `CanEquip` is something you carry in a bag and click, `MustEquip`
/// is something you have to be wearing, which costs you the slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Equip {
    /// `(Must Equip)` --- worn, or it does nothing.
    Must,
    /// `(Can Equip)` --- clickable from a bag.
    Can,
    /// The tooltip said neither. Not the same as `Can`: three items on file
    /// print no clause at all, and reading silence as permission would put
    /// `Journeyman Boots` in a list of things you can click unworn on no
    /// evidence.
    Unsaid,
}

impl Equip {
    pub fn label(self) -> &'static str {
        match self {
            Equip::Must => "must equip",
            Equip::Can => "can equip",
            Equip::Unsaid => "",
        }
    }

    /// The value this appears as in a query string.
    pub fn slug(self) -> &'static str {
        match self {
            Equip::Must => "must",
            Equip::Can => "can",
            Equip::Unsaid => "unsaid",
        }
    }
}

/// What a click's detail line says, once read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClickDetail {
    pub equip: Option<Equip>,
    /// `Instant`, or `2.5 seconds`. Kept as the tooltip's words rather than a
    /// number, because "Instant" is not zero seconds --- it is a different
    /// thing the client says, and the two sort together only by accident.
    pub cast: String,
    /// Seconds of cast time where the tooltip gave a figure, for sorting.
    /// `Instant` is `Some(0.0)`: it really is the fastest, and a page that
    /// sorted it to the bottom as "unknown" would be wrong about the one
    /// thing this column is for.
    pub cast_seconds: Option<f64>,
    pub level: Option<i64>,
    pub cooldown: Option<i64>,
    /// The shared timer a click belongs to, where it names one. Two items in
    /// the same group cannot be clicked one after the other.
    pub cooldown_group: Option<i64>,
    /// Clauses this parse did not recognise, in the order they appeared.
    pub rest: Vec<String>,
}

/// Read a click's detail line.
///
/// The clauses are comma-separated and each is `Name: value`, except the
/// equip requirement, which is a bare parenthesised word and always first
/// when it appears at all. Nothing here assumes an order beyond that, and
/// nothing assumes a clause is present.
pub fn read_click(detail: &str) -> ClickDetail {
    let mut out = ClickDetail::default();
    for part in detail.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part {
            "(Must Equip)" => {
                out.equip = Some(Equip::Must);
                continue;
            }
            "(Can Equip)" => {
                out.equip = Some(Equip::Can);
                continue;
            }
            _ => {}
        }
        let Some((name, value)) = part.split_once(':') else {
            out.rest.push(part.to_string());
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "Cast Time" => {
                out.cast = value.to_string();
                out.cast_seconds = if value.eq_ignore_ascii_case("instant") {
                    Some(0.0)
                } else {
                    value
                        .strip_suffix(" seconds")
                        .or_else(|| value.strip_suffix(" second"))
                        .and_then(|n| n.trim().parse::<f64>().ok())
                };
            }
            "Required Level" => out.level = value.parse().ok(),
            "Cooldown" => {
                out.cooldown = value
                    .strip_suffix(" seconds")
                    .or_else(|| value.strip_suffix(" second"))
                    .unwrap_or(value)
                    .trim()
                    .parse()
                    .ok();
            }
            "Cooldown Group" => out.cooldown_group = value.parse().ok(),
            // Kept whole, so it is visible on the page rather than lost. The
            // whole clause and not just the value, because a name this does
            // not know is the half worth reading.
            _ => out.rest.push(part.to_string()),
        }
    }
    out
}

/// An item with a click on it.
pub struct ClickItem {
    pub item: String,
    /// The client's slot string, or empty where no base reading exists.
    pub slot: String,
    pub classes: String,
    pub effects: Vec<ClickEffect>,
    /// Whether this is an exaltation augment rather than a worn item --- by
    /// the name, which is the rule `focus_items` already uses and the item
    /// page before it.
    pub augment: bool,
    /// Whether a base reading exists at all. False means the item is known
    /// only from a graded copy, so its slot and classes are unread, which is
    /// not the same as it having none.
    pub base_reading: bool,
}

/// A click somebody photographed that the item does not have.
///
/// `item_facts.granted_effects` records an effect that arrived from an
/// augment socketed into the item, and names the augment in `by`. That is a
/// fact about the copy in front of the camera, not about the item --- the
/// same category as a buffed stat or an attuned flag --- so these are kept
/// off the list proper and shown apart, named for what they are.
pub struct GrantedClick {
    pub item: String,
    /// The augment the effect came from.
    pub by: String,
    /// The whole `Click Effect: ...` line, as recorded.
    pub effect: String,
}

impl Store {
    /// Every item with a click effect of its own.
    ///
    /// Folded to the base item, for the reason the focus page folds:
    /// `Bloodmoon +3` and `Bloodmoon (Exaltation)` are two rows and one item,
    /// except that the second genuinely is a different item. `base_key` is
    /// the identity the page shows and so is the identity this groups on.
    pub fn click_items(
        &self,
        spell: &str,
        equip: &str,
        classes: &[String],
    ) -> Result<Vec<ClickItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.base_key,
                    MIN(e.item),
                    COALESCE((SELECT MAX(f.slot) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0), ''),
                    COALESCE((SELECT MAX(f.classes) FROM item_facts f
                               WHERE f.base_key = e.base_key AND f.tier = 0), ''),
                    EXISTS (SELECT 1 FROM item_facts f
                             WHERE f.base_key = e.base_key AND f.tier = 0)
               FROM item_effects e
              WHERE e.kind = 'click'
              GROUP BY e.base_key
              ORDER BY MIN(e.item), e.base_key",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })?
            .collect::<db::Result<Vec<_>>>()?;

        let mut out = Vec::new();
        for (base, item, slot, class_str, base_reading) in rows {
            if !super::items::wearable_by(&class_str, classes) {
                continue;
            }
            let mut effects: Vec<ClickEffect> = self
                .conn
                .prepare(
                    "SELECT (SELECT MIN(s.id) FROM spells s
                              WHERE s.name_key = e.spell_key),
                            MIN(e.spell), MIN(e.detail)
                       FROM item_effects e
                      WHERE e.base_key = $1 AND e.kind = 'click'
                      GROUP BY e.spell_key",
                )?
                .query_map(&params![base], |r| {
                    let detail: String = r.get(2)?;
                    Ok(ClickEffect {
                        spell_id: r.get::<_, Option<i64>>(0)?.map(|v| v.max(0) as u32),
                        spell: r.get(1)?,
                        read: read_click(&detail),
                        detail,
                    })
                })?
                .collect::<db::Result<Vec<_>>>()?;

            if !spell.is_empty() {
                effects.retain(|e| e.spell.eq_ignore_ascii_case(spell));
            }
            if !equip.is_empty() {
                effects.retain(|e| {
                    e.read
                        .equip
                        .map(Equip::slug)
                        .unwrap_or(Equip::Unsaid.slug())
                        == equip
                });
            }
            if effects.is_empty() {
                continue;
            }
            // Cheapest to use first: an instant click beats a four-second one
            // on an item that carries both, and that is the one a reader is
            // deciding about.
            effects.sort_by(|a, b| {
                a.read
                    .cast_seconds
                    .unwrap_or(f64::MAX)
                    .partial_cmp(&b.read.cast_seconds.unwrap_or(f64::MAX))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.spell.cmp(&b.spell))
            });
            out.push(ClickItem {
                augment: item.ends_with("(Exaltation)"),
                item,
                slot,
                classes: class_str,
                effects,
                base_reading,
            });
        }
        Ok(out)
    }

    /// Every click effect on file, for the filter. Sorted, deduplicated.
    pub fn click_effects(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(spell) FROM item_effects
              WHERE kind = 'click' AND spell <> ''
              GROUP BY spell_key ORDER BY MIN(spell)",
        )?;
        let v = stmt
            .query_map(&[], |r| r.get(0))?
            .collect::<db::Result<Vec<String>>>()?;
        Ok(v)
    }

    /// The clicks that came out of somebody's augment rather than the item.
    ///
    /// Read out of the JSON in `item_facts.granted_effects`, which is where
    /// the reading put them. Parsed here rather than queried, because the
    /// column is a document and there are three of them.
    pub fn granted_clicks(&self) -> Result<Vec<GrantedClick>> {
        let mut stmt = self.conn.prepare(
            "SELECT item, granted_effects FROM item_facts
              WHERE granted_effects <> '' AND granted_effects <> '[]'
              ORDER BY item",
        )?;
        let rows = stmt
            .query_map(&[], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<db::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for (item, doc) in rows {
            let granted: Vec<crate::bundle::GrantedEffect> =
                serde_json::from_str(&doc).unwrap_or_default();
            for g in granted {
                if !g.effect.starts_with("Click Effect:") {
                    continue;
                }
                out.push(GrantedClick {
                    item: split_variant(&item).0,
                    by: g.by,
                    effect: g
                        .effect
                        .strip_prefix("Click Effect:")
                        .unwrap_or(&g.effect)
                        .trim()
                        .to_string(),
                });
            }
        }
        out.sort_by(|a, b| a.item.cmp(&b.item).then_with(|| a.effect.cmp(&b.effect)));
        out.dedup_by(|a, b| a.item == b.item && a.effect == b.effect && a.by == b.by);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_line_reads() {
        let d = read_click(
            "(Must Equip), Cast Time: Instant, Required Level: 40, Cooldown: 900 seconds",
        );
        assert_eq!(d.equip, Some(Equip::Must));
        assert_eq!(d.cast, "Instant");
        assert_eq!(d.cast_seconds, Some(0.0));
        assert_eq!(d.level, Some(40));
        assert_eq!(d.cooldown, Some(900));
        assert!(d.rest.is_empty());
    }

    /// Instant is the fastest cast, not an unknown one.
    ///
    /// Sorted as `None` it would fall to the bottom of a column headed "Cast",
    /// which is exactly backwards: the instant clicks are the ones worth
    /// carrying.
    #[test]
    fn instant_sorts_as_the_fastest_and_not_as_a_blank() {
        assert_eq!(read_click("Cast Time: Instant").cast_seconds, Some(0.0));
        assert_eq!(read_click("Cast Time: 2.5 seconds").cast_seconds, Some(2.5));
        assert_eq!(read_click("Cast Time: 7.3 seconds").cast_seconds, Some(7.3));
        // And the words are kept, because "Instant" is what the client says
        // and "0.0 seconds" is not.
        assert_eq!(read_click("Cast Time: Instant").cast, "Instant");
    }

    /// Every clause is optional and nothing infers a missing one.
    ///
    /// `Reclaim Energy` on one item is the whole line `(Can Equip)` --- no
    /// cast time at all --- and `Journeyman Boots` is `Cast Time: Instant`
    /// with no equip clause. Neither is a defective reading and neither may
    /// acquire a value it did not state.
    #[test]
    fn a_clause_that_is_absent_stays_absent() {
        let bare = read_click("(Can Equip)");
        assert_eq!(bare.equip, Some(Equip::Can));
        assert_eq!(bare.cast, "");
        assert_eq!(bare.cast_seconds, None);
        assert_eq!(bare.level, None);

        let boots = read_click("Cast Time: Instant");
        assert_eq!(
            boots.equip, None,
            "silence is not permission to click unworn"
        );
        assert_eq!(boots.cast_seconds, Some(0.0));

        assert_eq!(read_click(""), ClickDetail::default());
    }

    /// A clause this parse does not know reaches the page as text.
    ///
    /// The alternative is dropping it, which is the failure this project
    /// keeps arriving at: a field that was read, stored, and then silently
    /// not shown is indistinguishable from one that was never there.
    #[test]
    fn an_unrecognised_clause_is_carried_rather_than_dropped() {
        let d = read_click("(Must Equip), Cast Time: Instant, Recourse: Blessing of Steel");
        assert_eq!(d.equip, Some(Equip::Must));
        assert_eq!(d.rest, vec!["Recourse: Blessing of Steel".to_string()]);

        // Including one with no colon in it at all.
        let odd = read_click("Cast Time: Instant, Reuse Timer Shared");
        assert_eq!(odd.rest, vec!["Reuse Timer Shared".to_string()]);
    }

    #[test]
    fn the_cooldown_group_is_read_as_a_group_and_not_as_a_cooldown() {
        let d = read_click("Cast Time: Instant, Cooldown: 1 seconds, Cooldown Group: 50");
        assert_eq!(d.cooldown, Some(1));
        assert_eq!(d.cooldown_group, Some(50));
        assert!(d.rest.is_empty(), "neither clause fell through to rest");
    }
}
