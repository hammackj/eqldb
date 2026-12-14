//! Skills and abilities.
//! Moved out of store.rs by EQLDB-204.

use super::*;

impl Store {
    /// Every skill the client names, with what this site can say about it.
    ///
    /// Not the wiki's list of 54 and not the decoder's 77 either: the ones
    /// something is actually filed under. A skill with no spell and no weapon
    /// would be a page saying only its own name, which is what these records
    /// were on the wiki and the reason for moving them.
    ///
    /// The two sources name a skill differently — a spell carries the
    /// client's number and a tooltip carries its words — so they are matched
    /// on the decoded name folded to lower case. `1H slashing` and
    /// `1H Slashing` are the same skill written by two hands.
    pub fn skills(&self, live: &[&str]) -> Result<Vec<SkillRow>> {
        let mut by_name: BTreeMap<String, SkillRow> = BTreeMap::new();

        // Nothing is bound before them, so the holes start at $1.
        let holes = holes(1, live.len());
        let filter = if live.is_empty() {
            String::new()
        } else {
            format!(" AND expansion IN ({holes})")
        };
        let mut q = self.conn.prepare(&format!(
            "SELECT skill, COUNT(*) FROM spells
              WHERE class_count > 0 AND obtainable = 1{filter}
              GROUP BY skill"
        ))?;
        let rows = q
            .query_map(&live.iter().map(db::Val::from).collect::<Vec<_>>(), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (code, n) in rows {
            let Some(name) = crate::spells::skill(code) else {
                continue;
            };
            let e = by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| SkillRow {
                    name: name.to_string(),
                    ..Default::default()
                });
            e.spells += n;
        }

        let mut q = self.conn.prepare(
            "SELECT skill, COUNT(DISTINCT base_key) FROM item_facts
              WHERE skill <> '' GROUP BY skill",
        )?;
        let rows = q
            .query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (name, n) in rows {
            let e = by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| SkillRow {
                    name: name.clone(),
                    ..Default::default()
                });
            // The tooltip's spelling wins over the decoder's. `1H Slashing` is
            // what the client prints; `1H slashing` is what this repository
            // typed into a lookup table, and the two side by side in one
            // column look like two different skills.
            e.name = name.clone();
            e.items += n;
        }

        // What anybody has been seen to reach. Folded in last so a skill
        // nobody has cast or swung still gets a row: practising it is enough
        // to prove it exists.
        let mut q = self
            .conn
            .prepare("SELECT MIN(skill), MAX(at_least) FROM skills_seen GROUP BY skill_key")?;
        let rows = q
            .query_map(&[], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (name, high) in rows {
            let e = by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| SkillRow {
                    name: name.clone(),
                    ..Default::default()
                });
            e.name = name.clone();
            e.at_least = e.at_least.max(high);
        }

        // An ability that shares a name with a skill the client knows is that
        // skill, and belongs in this table rather than below it — `Begging`
        // and `Bind Wound` are skills whether or not anybody has practised
        // one. Only where the decoder recognises the name: `Balanced Stance`
        // is an ability and nothing else.
        let mut q = self
            .conn
            .prepare("SELECT MIN(name) FROM abilities GROUP BY name_key")?;
        let rows = q
            .query_map(&[], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for name in rows {
            let known = (0..=76i64)
                .any(|c| crate::spells::skill(c).is_some_and(|n| n.eq_ignore_ascii_case(&name)));
            if !known {
                continue;
            }
            let e = by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| SkillRow {
                    name: name.clone(),
                    ..Default::default()
                });
            // And it supplies the spelling if nothing better has. The two
            // passes above take the client's own words — from a weapon's
            // tooltip and from `eqstr_us.txt` — and leave anything they did
            // not reach holding the decoder's, which is the hand-written
            // table in `spells.rs` and is lower-case throughout. An ability
            // name came out of the client too, so it beats the table.
            //
            // Recognised by the case rather than by tracking provenance: the
            // table is entirely lower-case and every client name is
            // capitalised, so a leading lower-case letter here means nothing
            // better arrived. Narrow on purpose — it cannot overwrite a name
            // either of the other passes supplied.
            if e.name.chars().next().is_some_and(char::is_lowercase) {
                e.name = name.clone();
            }
        }

        let mut out: Vec<SkillRow> = by_name.into_values().collect();
        out.sort_by_key(|a| a.name.to_lowercase());
        Ok(out)
    }

    /// Every ability, whether or not it shares a name with a skill.
    ///
    /// Two sources answer different halves of this and neither answers both.
    ///
    /// The client's own binary holds the sentences its tooltip renders, and
    /// nothing else: no reuse time, no class list, no category, because the
    /// client computes those from tables rather than storing them as text.
    /// A screenshot of the Actions window holds all four — but its wording
    /// has been through a reader's eyes and hands, and that is not free. The
    /// stored `Cleave` says "attacks up to 3" where the binary says "attacks
    /// to up to 3"; the client's phrasing is ungrammatical and a transcriber
    /// quietly fixed it. Both sources are honest. Only one is literal.
    ///
    /// So the fold below is explicit about which wins where. The binary wins
    /// for the text it is the literal source of, and the window wins for
    /// everything the binary does not carry — including the row's own name,
    /// since what the client displays in a tooltip heading and what it calls
    /// the row are different strings (`Defensive Stance` against `Defense
    /// Stance`, `Empowering Invocation` against `Empower`).
    ///
    /// `GROUP BY name_key` stood here before, which let SQLite pick whichever
    /// row it liked from each group. That was harmless while one contributor
    /// had ever been loaded and would have become an arbitrary choice between
    /// two half-complete rows the moment a second one was.
    pub fn abilities(&self) -> Result<Vec<AbilityView>> {
        let mut q = self.conn.prepare(
            "SELECT name_key, contributor, name, tooltip_title, category,
                    classes, reuse_seconds, reuse_text, reuse_column,
                    description, macro_command, note
               FROM abilities ORDER BY name_key, contributor",
        )?;
        let rows = q
            .query_map(&[], |r| {
                let name_key: String = r.get(0)?;
                let is_client = r.get::<_, String>(1)? == CLIENT;
                let description: Vec<String> = r
                    .get::<_, String>(9)?
                    .split('\n')
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect();
                Ok((
                    name_key,
                    is_client,
                    AbilityView {
                        name: r.get(2)?,
                        tooltip_title: r.get(3)?,
                        category: r.get(4)?,
                        // Split, not `split_zones`, which sorts and dedups. The
                        // client writes `WAR CLR PAL SHD` and that order is its
                        // own — alphabetising it would tidy the client's words.
                        classes: r
                            .get::<_, String>(5)?
                            .split('|')
                            .filter(|c| !c.is_empty())
                            .map(str::to_string)
                            .collect(),
                        reuse_seconds: r.get(6)?,
                        reuse_text: r.get(7)?,
                        reuse_column: r.get(8)?,
                        client_text: is_client && !description.is_empty(),
                        description,
                        macro_command: r.get(10)?,
                        note: r.get(11)?,
                        icon: None,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut folded: std::collections::BTreeMap<String, (AbilityView, bool)> =
            std::collections::BTreeMap::new();
        for (name_key, is_client, incoming) in rows {
            match folded.get_mut(&name_key) {
                None => {
                    folded.insert(name_key, (incoming, is_client));
                }
                Some((have, from_client)) => {
                    // Whether the surviving description is the client's has
                    // to be worked out before `prefer` consumes the incoming
                    // one, because the page's account of where its words came
                    // from is only true if it tracks which words won.
                    let theirs_wins = !incoming.description.is_empty()
                        && (have.description.is_empty() || (is_client && !*from_client));
                    if theirs_wins {
                        have.client_text = incoming.client_text;
                    }
                    // The binary is the literal rendering of these three.
                    prefer(
                        &mut have.description,
                        *from_client,
                        incoming.description,
                        is_client,
                        |v: &Vec<String>| v.is_empty(),
                    );
                    prefer(
                        &mut have.tooltip_title,
                        *from_client,
                        incoming.tooltip_title,
                        is_client,
                        |v: &String| v.is_empty(),
                    );
                    prefer(
                        &mut have.macro_command,
                        *from_client,
                        incoming.macro_command,
                        is_client,
                        |v: &String| v.is_empty(),
                    );
                    // Everything the binary does not carry. The window wins,
                    // and the binary fills only a hole.
                    prefer(
                        &mut have.name,
                        !*from_client,
                        incoming.name,
                        !is_client,
                        |v: &String| v.is_empty(),
                    );
                    prefer(
                        &mut have.category,
                        !*from_client,
                        incoming.category,
                        !is_client,
                        |v: &String| v.is_empty(),
                    );
                    prefer(
                        &mut have.classes,
                        !*from_client,
                        incoming.classes,
                        !is_client,
                        |v: &Vec<String>| v.is_empty(),
                    );
                    prefer(
                        &mut have.reuse_text,
                        !*from_client,
                        incoming.reuse_text,
                        !is_client,
                        |v: &String| v.is_empty(),
                    );
                    prefer(
                        &mut have.reuse_column,
                        !*from_client,
                        incoming.reuse_column,
                        !is_client,
                        |v: &String| v.is_empty(),
                    );
                    prefer(
                        &mut have.note,
                        !*from_client,
                        incoming.note,
                        !is_client,
                        |v: &String| v.is_empty(),
                    );
                    if have.reuse_seconds.is_none() {
                        have.reuse_seconds = incoming.reuse_seconds;
                    }
                    if is_client {
                        *from_client = true;
                    }
                }
            }
        }

        let mut out: Vec<AbilityView> = folded.into_values().map(|(v, _)| v).collect();
        out.sort_by_key(|a| a.name.to_lowercase());
        Ok(out)
    }

    /// The ability of the same name, where there is one.
    pub fn ability(&self, name: &str) -> Result<Option<AbilityView>> {
        Ok(self
            .abilities()?
            .into_iter()
            .find(|a| key(&a.name) == key(name)))
    }

    /// One skill: what uses it.
    pub fn skill(&self, name: &str, cap: i64, live: &[&str]) -> Result<Option<SkillPage>> {
        let want = name.trim().to_lowercase();
        let code = (0..=76i64)
            .find(|c| crate::spells::skill(*c).is_some_and(|n| n.to_lowercase() == want));

        // The query below binds the skill code and the cap first, so the
        // expansions it filters on start at $3.
        let holes = holes(3, live.len());
        let filter = if live.is_empty() {
            String::new()
        } else {
            format!(" AND s.expansion IN ({holes})")
        };
        let mut spells = Vec::new();
        if let Some(code) = code {
            let mut q = self.conn.prepare(&format!(
                // In era, the same test the spell list and the search use:
                // `BETWEEN 1 AND cap`, which excludes both the spells above
                // the level this server stops at and the ones carrying no
                // real level at all. Without it this page listed Beguile at
                // level 119 under 1H Blunt — content of the other game that
                // shares this client, on a page about a level-50 game.
                "SELECT s.id, s.name, s.min_level FROM spells s
                  WHERE s.skill = $1 AND s.class_count > 0 AND s.obtainable = 1
                    AND s.min_level BETWEEN 1 AND $2{filter}
                  ORDER BY s.min_level, s.name
                  LIMIT 400"
            ))?;
            let args: Vec<db::Val> = params![code, cap]
                .into_iter()
                .chain(live.iter().map(db::Val::from))
                .collect();
            spells = q
                .query_map(&args, |r| {
                    Ok((
                        r.get::<_, u32>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
        }

        // One row per item, not per grade. `item_facts` holds a reading per
        // grade, so this listed DawnFire, Morning Star of Light beside its
        // +2 and its +3 — three entries for one weapon, and the grades are
        // not different weapons. `base_key` is what the item pages already
        // key on, so the name shown is the ungraded one and the link goes
        // where every other link to that item goes.
        let mut q = self.conn.prepare(
            "SELECT MIN(item), MIN(skill) FROM item_facts
              WHERE lower(skill) = $1 GROUP BY base_key ORDER BY MIN(item), base_key",
        )?;
        let rows = q
            .query_map(&params![want], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let printed = rows.first().map(|(_, skill)| skill.clone());
        // Ungraded for display too. Grouping by `base_key` gets one row per
        // weapon, but `MIN(item)` returns whichever name sorted first — and
        // where only a graded copy was ever photographed that is "Enchanted
        // Fine Steel Morning Star +2". The link already went to the base
        // page; this makes the label agree with it.
        let items: Vec<String> = rows
            .into_iter()
            .map(|(item, _)| split_variant(&item).0)
            .collect();

        // The client's own spelling, and how high it has been seen to go.
        // `eqstr_us.txt` is where this name came from, which outranks both a
        // weapon's tooltip and the table typed into this repository.
        let seen: Option<(String, i64)> = self
            .conn
            .query_row(
                // Ordered and limited rather than aggregated. `MAX()` makes
                // this an aggregate, and an aggregate over no rows returns one
                // row of nulls rather than no rows — so `optional()` saw a row,
                // handed it over, and reading the name out of it failed. Every
                // ability that is not also a skill answered 500.
                "SELECT skill, at_least FROM skills_seen
                  WHERE skill_key = $1 ORDER BY at_least DESC LIMIT 1",
                &params![key(&want)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (client_name, at_least) = match seen {
            Some((n, high)) => (Some(n), high),
            None => (None, 0),
        };

        // What the tradeskill side of the site holds for the same skill.
        //
        // Counted by `tradeskills()`'s own statement, because the two numbers
        // are read one click apart and a page saying "16 made with it" that
        // links to a page saying 12 is worse than saying nothing. It was a
        // copy of that statement, and when the tile learned to fold a bare
        // recipe id away the copy did not: /skill/alchemy said 25 beside a
        // /tradeskills of 24.
        let made: i64 = self.conn.query_row(
            &format!(
                "SELECT COALESCE(CAST(SUM(n) AS BIGINT), 0) FROM ({}) t
                  WHERE skill_key = $1",
                crate::store::keys::tradeskill_rows(&self.recipe_gate())
            ),
            &params![key(&want)],
            |r| r.get(0),
        )?;

        // The ladder, under whichever of the client's two names it is filed.
        //
        // `Jewelcrafting (250)` and `Jewelry Making` are one skill. The
        // achievement window and the skill window disagree about its name and
        // both are the game's own words, so the aliases are stated rather
        // than guessed at by similarity -- `Smithing` and `Blacksmithing`
        // share no prefix a fold would find. Fishing and Tinkering look like
        // the same case and are not: they are skills nobody on file has
        // practised, so there is no second name to reconcile.
        let mut ladder: Vec<(String, i64)> = Vec::new();
        for called in std::iter::once(want.as_str()).chain(
            Self::SKILL_ALSO_CALLED
                .iter()
                .filter(|(s, _)| *s == want)
                .map(|(_, a)| *a),
        ) {
            let mut stmt = self.conn.prepare(
                // Grouped, because `achievements` is keyed on the
                // contributor: Brannoc's log named the Jewelcrafting rungs and
                // hammackj's achievement-window dump lists them too, so every
                // rung was two rows and the ladder printed each twice.
                //
                // `MAX(window_order)` rather than MIN: -1 means "named by a
                // log, and no window has been read for it", so a real
                // position beats it.
                // LIKE and not GLOB. GLOB is SQLite's, and its `[0-9]`
                // class has no LIKE equivalent -- so the digits are checked
                // here instead, where the number is already being read out of
                // the name to sort by. The pattern that reaches SQL is the
                // coarse one, `<skill> (%)`, and `rung` decides what counts.
                "SELECT MIN(name), MAX(window_order) FROM achievements
                  WHERE lower(name) LIKE lower($1) || ' (%)' ESCAPE '\\'
                  GROUP BY name_key",
            )?;
            let rows = stmt
                .query_map(&params![like_literal(called)], |r| {
                    Ok((r.get::<_, String>(0)?, r.get(1)?))
                })?
                .collect::<db::Result<Vec<_>>>()?;
            ladder.extend(rows.into_iter().filter(|(n, _)| rung(n).is_some()));
        }
        // By the number in the name, which is the order the window shows and
        // the order somebody climbs them in. `window_order` is -1 for an
        // achievement a log named and the window has not been read for.
        ladder.sort_by_key(|(n, _)| rung(n).unwrap_or(i64::MAX));

        let ability = self.ability(name)?;
        let has_ability = ability.is_some();
        if code.is_none()
            && items.is_empty()
            && at_least == 0
            && !has_ability
            && made == 0
            && ladder.is_empty()
        {
            return Ok(None);
        }
        Ok(Some(SkillPage {
            // The tooltip's spelling where a weapon supplies one, the
            // decoder's otherwise. Same rule as the list: the client's own
            // words beat a lookup table typed here.
            //
            // The ability sits between them, and has to. `spells::skill` is
            // the hand-written table this file has carried all along, and it
            // is lower-case throughout — so a skill nobody has been seen to
            // practise and no weapon names, but which an ability shares a
            // name with, was published as `backstab`. The ability's name came
            // out of the client, so it belongs above the table for the same
            // reason the other two do.
            name: client_name
                .or(printed)
                .or_else(|| ability.as_ref().map(|a| a.name.clone()))
                .or_else(|| crate::spells::skill(code.unwrap_or(-1)).map(str::to_string))
                .unwrap_or_else(|| name.trim().to_string()),
            code,
            at_least,
            spells,
            items,
            made,
            ladder,
        }))
    }

    /// One skill, two of the game's own names for it.
    ///
    /// Found by asking which achievement ladders name something the skill window
    /// has never called a skill: `Smithing`, `Fishing`, `Jewelcrafting`,
    /// `Tinkering`. Two of those are second names and two are simply skills
    /// nobody on file has practised, which is why this is a stated list and not a
    /// similarity fold -- nothing derivable from the strings separates
    /// `Smithing`/`Blacksmithing` from `Fishing`/nothing.
    const SKILL_ALSO_CALLED: &[(&str, &str)] = &[
        ("jewelry making", "Jewelcrafting"),
        ("blacksmithing", "Smithing"),
    ];
}
