//! Everything else the bundle is built from: the client's tables, the item-id
//! record, icons, spawn rules, AA dumps and recipe books.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Achievement names, without when anybody earned them.
pub(crate) fn achievements(path: &Path) -> Result<Vec<Achievement>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: TaskReport = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} as a task report", path.display()))?;

    let mut seen = std::collections::HashSet::new();
    Ok(report
        .achievements
        .iter()
        .filter(|a| !a.name.trim().is_empty())
        .filter(|a| seen.insert(a.name.to_lowercase()))
        .map(|a| Achievement {
            name: a.name.clone(),
            // A log line is a name and nothing else. The achievement window
            // supplies the rest, and ingest only ever adds detail.
            category: String::new(),
            requirements: Vec::new(),
            // No category means no place in the window either.
            window_order: -1,
        })
        .collect())
}

/// Recipes reconstructed from combines the log described.
///
/// The parser has already done the hard part; this reads its report and keeps
/// the parts that describe the *recipe* rather than the crafter. What is not
/// carried is the money — `unit_copper` and `total_copper` are what this
/// player paid their merchants, which belongs to the price data already
/// travelling per vendor, not to a recipe.
///
/// A product with no components observed at all still travels, and says so.
///
/// It used to be skipped, on the argument that a row with an empty component
/// list asserts a recipe that takes nothing. The argument is right about
/// recipes and was applied to the wrong thing: a combine is not a recipe.
/// Brannoc's log holds 27 crafts and 2 costed products, so 25 were dropped at
/// that line -- among them every one of the sixteen Jewelcrafting products,
/// 1,152 made and 94 failed, which took Jewelry Making from 2 to past 250 and
/// left the site holding nothing.
///
/// The client never states what went into a combine. It says only
///
///     You have fashioned the items together to create something new: ...
///
/// so "no components" is the *ordinary* case for a log and not a gap in one.
/// What a combine does establish on its own is what a skill produces and how
/// often the attempt fails, which is the question a person asks before
/// spending an evening on it -- and it is established exactly the way a drop
/// rate is.
///
/// So the row carries `basis: "combines"`, distinct from the "observed" and
/// "recipe" the costed rows carry, and `costed: 0` says plainly that no
/// attempt revealed its inputs. `views::observed_block` already draws an
/// empty component list as "Nothing was seen going in." rather than as a
/// recipe; that sentence is now load-bearing rather than an edge case.
pub(crate) fn observed_recipes(path: &Path) -> Result<Vec<ObservedRecipe>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: TradeskillReport = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} as a tradeskill report", path.display()))?;

    // Successes, failures and skill-ups live on the craft records. Keyed by
    // product *and skill*: Water Flask comes out of Brewing and out of
    // Pottery, and one key would file both under whichever was read last.
    let mut attempts: HashMap<(String, String), (u64, u64, u64)> = HashMap::new();
    // `skill` is optional on a craft record. Empty is a key like any other:
    // a combine the log never attributed to a skill is still one product's
    // combine, and it stays separate from the same product under a named
    // skill rather than being folded into it.
    let craft_skill =
        |c: &eqlparser_core::tradeskill::CraftRecord| c.skill.clone().unwrap_or_default();
    for c in &report.crafts {
        let e = attempts
            .entry((c.item.to_lowercase(), craft_skill(c).to_lowercase()))
            .or_default();
        e.0 += c.successes as u64;
        e.1 += c.failures as u64;
        e.2 += c.skill_ups as u64;
    }

    let mut out = Vec::new();
    let mut costed_pairs: std::collections::HashSet<(String, String)> = Default::default();
    for c in &report.costs {
        if c.components.is_empty() {
            // Nothing was seen going in, so there is nothing here a craft
            // record does not already say. It becomes a combines row below,
            // once, rather than an empty costed row and a combines row.
            continue;
        }
        let skill = c.skill.clone().unwrap_or_default();
        let pair = (c.item.to_lowercase(), skill.to_lowercase());
        let (successes, failures, skill_ups) = attempts.get(&pair).copied().unwrap_or((0, 0, 0));
        costed_pairs.insert(pair);
        out.push(ObservedRecipe {
            product: c.item.clone(),
            skill,
            basis: format!("{:?}", c.basis).to_lowercase(),
            combines: c.combines,
            costed: c.costed,
            successes,
            failures,
            skill_ups,
            components: c
                .components
                .iter()
                .map(|x| ObservedComponent {
                    item: x.item.clone(),
                    per_combine: x.per_combine,
                    seen_in: x.seen_in,
                })
                .collect(),
            unpriced: c.unpriced.clone(),
        });
    }

    // And everything else that was watched being made.
    let mut plain: Vec<&_> = report
        .crafts
        .iter()
        .filter(|c| !costed_pairs.contains(&(c.item.to_lowercase(), craft_skill(c).to_lowercase())))
        .collect();
    // A stable order, because a bundle written twice from one log should be
    // the same bundle: `crafts` comes out of a map.
    plain.sort_by(|a, b| {
        craft_skill(a)
            .cmp(&craft_skill(b))
            .then(a.item.cmp(&b.item))
    });
    for c in plain {
        if c.item.trim().is_empty() {
            continue;
        }
        out.push(ObservedRecipe {
            product: c.item.clone(),
            skill: craft_skill(c),
            basis: "combines".into(),
            // Every attempt, which is what the counts are. `costed` is zero
            // and means it: not one of them revealed an input.
            combines: c.successes as u64 + c.failures as u64,
            costed: 0,
            successes: c.successes as u64,
            failures: c.failures as u64,
            skill_ups: c.skill_ups as u64,
            components: Vec::new(),
            unpriced: Vec::new(),
        });
    }
    Ok(out)
}

/// The Plane of Sky chain, as quest walkthroughs.
///
/// The parser tracks Sky to answer "what do I still need", so every entry is
/// soaked in one character's progress: how many of each item they have
/// looted, turned in, and are holding. None of that is a fact about the
/// quest. What is left after dropping it — who gives it, the word that starts
/// it, what it wants, what it pays, and the giver's own words — is a
/// walkthrough, and slots into the same shape as a hand-written one.
pub(crate) fn sky_quests(path: &Path) -> Result<Vec<Quest>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: SkyReport = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} as a sky report", path.display()))?;

    Ok(report
        .quests
        .iter()
        .map(|q| Quest {
            name: q.name.clone(),
            giver: q.giver.clone(),
            zone: "The Plane of Sky".to_string(),
            // The Sky chain is read from the client's own task window, which
            // does not say which achievement a task completes.
            achievement: String::new(),
            // Never derived. The Sky completions were used for this and the
            // argument was wrong: the parser watching the runes handed over
            // proves the quest was *finished*, and says nothing about whether
            // the walkthrough on the page is right, which is what the mark
            // means. It is editorial now — `eqldb-ingest --verify` — and
            // lives outside the bundle so a re-export cannot rewrite it.
            verified: false,
            classes: if q.class.is_empty() {
                vec![]
            } else {
                vec![q.class.clone()]
            },
            start: if q.phrase.is_empty() {
                format!("Hail {} and ask about the test.", q.giver)
            } else {
                format!("Hail {}, then say \"{}\".", q.giver, q.phrase)
            },
            steps: Vec::new(),
            // Where an item comes from is part of the quest; how many this
            // character happens to be holding is not.
            items: q
                .items
                .iter()
                .map(|i| match i.source.as_deref().filter(|s| !s.is_empty()) {
                    Some(src) => format!("{} ({src})", i.name),
                    None => i.name.clone(),
                })
                .collect(),
            reward: q.reward.clone(),
            // The task window states a reward as one line of text and never
            // says what the coin came to or whether a piece was rolled for.
            reward_coin: None,
            reward_one_of: Vec::new(),
            notes: String::new(),
            // Only this quest's own conversation.
            //
            // `giver_text` is everything the NPC said, and a Sky giver gives
            // six tests, so all six carried all six answers plus his greeting
            // to every passer-by. Cilin Spellsinger's Bard tests showed 21
            // lines each and only one of them was the test you were reading.
            //
            // The chain the player actually walks is: hail him, say the word
            // he offers, say the word for the test you want. Two rules keep
            // exactly that and nothing else:
            //
            //   * **A line offering a keyword in brackets** is a step on the
            //     way in — "[ready to be tested]", then "[pitch], [voice],
            //     [tone], [brass], [wind], or above all, [harmony]". Shared
            //     by every quest this giver gives, because reaching any of
            //     them goes through it.
            //   * **A line naming one of this quest's items** is its answer.
            //     Exact in practice: each test asks for its own Wind Rune, so
            //     "a wind rune fana" belongs to Brass and to nothing else.
            //
            // Matching the *phrase* was tried first and it is too loose — the
            // Wind test's word is "wind" and every one of the six asks for a
            // wind rune, so it claimed all of them.
            dialogue: {
                let wanted: Vec<String> = q.items.iter().map(|i| i.name.to_lowercase()).collect();
                let mut kept: Vec<&eqlparser_core::skyquest::GiverLine> = q
                    .giver_text
                    .iter()
                    .filter(|l| {
                        let low = l.text.to_lowercase();
                        !l.keywords.is_empty() || wanted.iter().any(|i| low.contains(i))
                    })
                    .collect();

                // And it ends at the answer. The two rules above pick the way
                // in and the reply, but a giver's transcript is one long
                // conversation and the player keeps talking afterwards — so
                // whatever they asked next arrived here as well, because it
                // also offers keywords.
                //
                // Dason Goldblade is the case: every Paladin test carried his
                // hand-off to the Fiery Avenger chain — "[true hero]",
                // "[Inte Akera]", "[generosity]" — which is a different quest
                // and one this site writes up separately.
                //
                // The reply naming this quest's items is where this quest's
                // conversation stops. Anything after it is the next one.
                if let Some(end) = kept.iter().position(|l| {
                    let low = l.text.to_lowercase();
                    wanted.iter().any(|i| low.contains(i))
                }) {
                    kept.truncate(end + 1);
                }

                // The player's half, so the page says what to type.
                //
                // Not a transcript — the parser keeps only what the NPC said —
                // but not a guess either. Every word here is the game's own:
                // the keyword comes out of the brackets in the line before it,
                // and the last one is the quest's own phrase. Checked against
                // the log, which has `You say, 'ready to be tested'` and
                // `You say, 'pitch'` exactly where this puts them.
                //
                // Reconstructing beats transcribing for this one: it gives the
                // keyword the giver offers rather than whatever spelling the
                // contributor happened to type at the time.
                let mut out: Vec<QuestLine> = Vec::new();
                for (i, l) in kept.iter().enumerate() {
                    let say = if i == 0 {
                        Some(format!("Hail, {}", q.giver))
                    } else {
                        let low = l.text.to_lowercase();
                        let answers = wanted.iter().any(|it| low.contains(it));
                        if answers && !q.phrase.trim().is_empty() {
                            Some(q.phrase.trim().to_string())
                        } else {
                            // The step before offered exactly one way on, so
                            // that is the way you came. More than one and
                            // there is no telling which, so nothing is said.
                            let offered = &kept[i - 1].keywords;
                            (offered.len() == 1).then(|| offered[0].clone())
                        }
                    };
                    if let Some(text) = say {
                        out.push(QuestLine {
                            at: l.at - 1,
                            speaker: "You".into(),
                            text,
                        });
                    }
                    out.push(QuestLine {
                        at: l.at,
                        speaker: q.giver.clone(),
                        text: l.text.clone(),
                    });
                }
                out
            },
            source: "sky".to_string(),
            // The Sky chain predates the task system and is driven entirely
            // by hailing the giver, so none of it is tracked as a task.
            task: false,
            weekly: false,
            updated: 0,
        })
        .collect())
}

/// Quest walkthroughs, minus the part that is about the player.
///
/// Read from a file eqldb owns rather than out of the parser's database, which
/// is where they used to live. A walkthrough is transcribed by hand — nothing
/// in a log states a quest's giver, its steps or its reward — so it is
/// reference data of exactly the kind this exporter already takes as files:
/// item tooltips, faction pairs, consider levels, map labels. It sat in
/// `history.db` only because the parser happened to own the editor, which made
/// a combat parser the sole home of knowledge it never derived.
///
/// Fields that describe the player rather than the quest are dropped on the
/// way in, as they always were: `status` is whether *this* character has
/// finished it, which is progress, not reference. Serde ignores it along with
/// anything else this build has not heard of.
///
/// A record that will not parse is skipped with a warning rather than failing
/// the export: one malformed quest should not cost a contributor their drops.
/// Icon numbers read off the item windows.
///
/// The file records every match with the score it earned and how far clear of
/// the runner-up it was, including the ones too weak to act on. Only the ones
/// the matcher itself accepted are carried: `unmatched` stays in the file
/// because a near miss is worth keeping — it says an item was looked at — but
/// a guessed icon on a page is the site asserting something nobody checked.
/// Fold `eqlparserd`'s item-id record into the bundle: the ids, and the icons
/// the client's loot filter stated along with them.
///
/// This replaces three Python folds — one dump at a time from the config, an
/// accumulating asset, and a loot-filter reader — with the one record the
/// daemon keeps by watching the game folder itself. What it does *not* change
/// is which claim outranks which: an icon the client wrote in its own file
/// beats one matched against the icon sheets from a screenshot, because a
/// match is an inference from pixels and three items once collapsed onto a
/// single icon each scoring above 0.82.
///
/// # One id, several names
///
/// The record is keyed on the id, because that is what is unique about a line
/// in those files. The site is keyed on the name, because that is what a
/// reader looks an item up by. So an id carrying an Exaltation augment as
/// well as the item lands as two rows here, one per name — and the icon the
/// filter states against the id reaches both, since a family draws one
/// sprite. It deliberately does not go the other way: an id the filter says
/// nothing about gets no icon from anywhere.
pub(crate) fn read_item_ids(path: &Path, bundle: &mut Bundle) -> Result<()> {
    use eqlparser_core::itemids::Registry;

    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let reg: Registry = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} as an item-id record", path.display()))?;

    // Not a filter, a refusal. The record carries one game for every row in
    // it, so a tag this build cannot read would silently drop every id — and
    // an id table declared as a source and delivered empty is not a quiet
    // no-op at the far end, it is a delete.
    let Some(game) = eqlparser_core::game::Game::parse(&reg.game) else {
        anyhow::bail!(
            "{}: describes game {:?}, which this build does not recognise.              Refusing rather than sending an empty item id table, which would              delete the ids already on the site",
            path.display(),
            reg.game
        );
    };
    if game != eqldb_core::bundle::SITE_GAME {
        eprintln!(
            "eqldb-export: {} describes {}, and this bundle describes {} — no item ids taken",
            path.display(),
            game.label(),
            eqldb_core::bundle::SITE_GAME.label(),
        );
        return Ok(());
    }

    let mut ids = Vec::new();
    // Whichever id states an icon for a name first wins it, and the record is
    // ordered by id — so this is stable across runs rather than a race
    // between two items the game gives the same name. `Illegible Scroll` is
    // two different items, 12719 with icon 860 and 13225 with 863, and the
    // site can hold one icon per name.
    let mut stated: std::collections::BTreeMap<String, ItemIcon> = Default::default();
    for e in &reg.items {
        // Both lists. `grades_held` is somebody carrying one and `grades_seen`
        // is a loot filter finding one on a corpse; the site's question is
        // which grades an item is known to exist at, and both answer it. They
        // are kept apart in the record because only one of them is evidence
        // that anybody held it.
        let mut grades: Vec<u8> = e
            .grades_held
            .iter()
            .chain(e.grades_seen.iter())
            .filter_map(|g| u8::try_from(*g).ok())
            .collect();
        grades.sort_unstable();
        grades.dedup();

        let filters: Vec<&str> = e
            .sources
            .iter()
            .filter(|s| {
                eqlparser_core::itemids::Source::of_filename(s)
                    == Some(eqlparser_core::itemids::Source::LootFilter)
            })
            .map(String::as_str)
            .collect();

        for name in e.names() {
            ids.push(ItemId {
                item: name.to_string(),
                item_id: e.item_id,
                grades_held: grades.clone(),
            });
            let Some(icon) = e.icon_id else { continue };
            if filters.is_empty() {
                // No inventory dump carries an icon, so this cannot happen
                // from a fold — but a hand-edited record could, and an
                // evidence string naming no file is worse than no row.
                continue;
            }
            stated
                .entry(eqldb_core::store::base_key(name).to_string())
                .or_insert(ItemIcon {
                    item: name.to_string(),
                    icon,
                    // Not a match, so not a match's confidence. These two numbers
                    // exist to say how sure a *comparison* was, and a stated fact
                    // is not a comparison.
                    score: 1.0,
                    gap: 1.0,
                    evidence: filters.join(", "),
                });
        }
    }

    // Only a row that was *matched* counts as corrected. A row already
    // carrying loot-filter evidence is the same claim arriving by a shorter
    // route, and calling that a correction would report a thousand fixes on
    // every run and mean nothing by any of them.
    let mut corrected = 0;
    let mut kept: Vec<ItemIcon> = bundle
        .item_icons
        .drain(..)
        .filter(|r| {
            if !stated.contains_key(&*eqldb_core::store::base_key(&r.item)) {
                return true;
            }
            corrected += usize::from(!r.evidence.starts_with("LF_"));
            false
        })
        .collect();
    kept.extend(stated.into_values());
    kept.sort_by_key(|a| a.item.to_lowercase());
    let icons = kept.len();
    bundle.item_icons = kept;

    eprintln!(
        "eqldb-export: {} item id(s) under {} name(s) from {}; {icons} icon(s), \
         {corrected} of them the client correcting one matched from a screenshot",
        reg.items.len(),
        ids.len(),
        path.display(),
    );
    bundle.item_ids = ids;
    Ok(())
}

pub(crate) fn item_icons(path: &Path) -> Result<Vec<ItemIcon>> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        items: Vec<ItemIcon>,
    }
    // Absent is a state this file is legitimately in: it is produced by a run
    // of tools/match-item-icons.py over the screenshot crops, which live
    // outside the tree and are not always there. Said out loud rather than
    // skipped quietly, because a build that silently drops a source is the
    // failure this pipeline keeps having.
    if !path.exists() {
        eprintln!(
            "eqldb-export: no item icons at {} — items will render without one. \
             Run tools/match-item-icons.py to produce it",
            path.display()
        );
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let file: File =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    for r in &file.items {
        if r.item.trim().is_empty() {
            anyhow::bail!("{}: an icon row names no item", path.display());
        }
        if r.icon == 0 {
            anyhow::bail!(
                "{}: {} has icon 0, which is not one",
                path.display(),
                r.item
            );
        }
    }
    Ok(file.items)
}

/// The spawn registry: the game's ordinary timer, and how creatures differ.
///
/// Two things come out of one file because they are one statement. The
/// default is a fact about the game and the rows are exceptions to it, and a
/// row that says `timed` with no seconds is *deferring* to the default rather
/// than admitting ignorance — so reading the rows without the header would
/// silently turn every ordinary creature into an unknown.
///
/// Rows are refused rather than repaired. A creature named twice, a kind the
/// registry does not define, a duration on an instanced target: each is a
/// statement somebody has to fix, and guessing which half they meant is how a
/// classic EverQuest respawn ends up on a Legends page.
pub(crate) fn spawn_rules(path: &Path) -> Result<(Option<u32>, Vec<SpawnRule>)> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        default_seconds: Option<u32>,
        #[serde(default)]
        creatures: Vec<serde_json::Value>,
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let file: File =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;

    let mut out: Vec<SpawnRule> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for v in file.creatures {
        let name = v
            .get("creature")
            .and_then(|n| n.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let name = name.as_str();
        if name.is_empty() {
            anyhow::bail!("{}: a spawn rule has no creature", path.display());
        }
        let kind_text = v.get("kind").and_then(|k| k.as_str()).unwrap_or("").trim();
        let kind = SpawnKind::parse(kind_text);
        if kind == SpawnKind::Unknown && !kind_text.eq_ignore_ascii_case("unknown") {
            anyhow::bail!(
                "{}: {name} has kind {kind_text:?}, which is not one of \
                 timed, instanced, static or unknown",
                path.display()
            );
        }
        if !seen.insert(name.to_lowercase()) {
            anyhow::bail!("{}: {name} appears twice", path.display());
        }
        let rule: SpawnRule = serde_json::from_value(v)
            .with_context(|| format!("{}: reading the rule for {name}", path.display()))?;
        // A duration on something that is not on a timer is not a typo to
        // round off: it means whoever wrote it believed the wrong mechanism
        // applied, and the rest of the row is suspect too.
        if rule.kind != SpawnKind::Timed && rule.seconds.is_some() {
            anyhow::bail!(
                "{}: {name} is {} and carries a duration. A lockout is not a \
                 number of seconds; drop the field or change the kind",
                path.display(),
                rule.kind.as_str()
            );
        }
        if rule.kind == SpawnKind::Instanced && rule.lockout.is_none() {
            anyhow::bail!(
                "{}: {name} is instanced but says nothing about its lockout",
                path.display()
            );
        }
        out.push(rule);
    }
    Ok((file.default_seconds, out))
}

pub(crate) fn quests(path: &Path) -> Result<Vec<Quest>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    // A bare array, or an object with a `quests` key — the parser's own export
    // endpoint emits the array, so a file taken straight from it works as-is.
    let values: Vec<serde_json::Value> = match serde_json::from_str(&text) {
        Ok(serde_json::Value::Array(v)) => v,
        Ok(serde_json::Value::Object(mut o)) => match o.remove("quests") {
            Some(serde_json::Value::Array(v)) => v,
            _ => anyhow::bail!("{}: object has no `quests` array", path.display()),
        },
        Ok(_) => anyhow::bail!("{}: expected an array of quests", path.display()),
        Err(e) => anyhow::bail!("parsing {}: {e}", path.display()),
    };

    let mut out = Vec::new();
    for v in values {
        let name = v
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or_default()
            .to_string();
        match serde_json::from_value::<Quest>(v) {
            Ok(mut q) => {
                if q.name.trim().is_empty() {
                    q.name = name;
                }
                out.push(q);
            }
            Err(e) => eprintln!("eqldb-export: skipping quest {name:?}: {e}"),
        }
    }
    Ok(out)
}

/// AA purchases, aggregated past the player.
///
/// `aa_purchases` records who bought what and when. None of that leaves here:
/// the grouping drops the character, the server and the timestamp, keeping
/// only the ability, the rank, the running total invested, and how many
/// characters reported that figure. A public reference needs the figure; it
/// does not need to know whose character it was.
///
/// Grouping *includes* `spent`, so two characters reporting different totals
/// for the same rank produce two rows rather than one averaged one. That
/// disagreement is real information and the site shows it unresolved.
pub(crate) fn aa_observed(conn: &Connection) -> Result<Vec<AaObserved>> {
    if !has_table(conn, "aa_purchases")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT ability, rank, spent, COUNT(*)
         FROM aa_purchases WHERE {NOT_EXCLUDED} AND {THIS_GAMES_CHARACTER}
         GROUP BY ability, rank, spent ORDER BY ability, rank, spent"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok(AaObserved {
            ability: r.get(0)?,
            rank: r.get::<_, i64>(1)?.max(0) as u32,
            invested: r.get::<_, i64>(2)?.max(0) as u32,
            observations: r.get::<_, i64>(3)?.max(0) as u32,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// What each rank of an ability cost, where a purchase line says so (EQLDB-56).
///
/// `aa_observed` cannot place a price: it carries the running total a
/// character was seen to spend, with the character dropped, and two logs
/// that began at different ranks give totals with different baselines. Here
/// the character is still on the row, so the price is placed before it goes:
///
/// * a character's rank 1 row is that rank's price -- nothing precedes it,
///   so the log cannot have missed any of it;
/// * where one character holds rank `r - 1` and rank `r`, the difference is
///   rank `r`'s price, because only one purchase lies between them.
///
/// Nothing else is placed. A rank whose predecessor this character was never
/// seen buying could carry any number of unlogged ranks inside its total.
///
/// Characters who disagree about a rank leave it unplaced, and an ability
/// whose ranks somebody numbered past the catalogue's count is left out of
/// [`merge_aa_prices`] altogether: Symphonic Aura counts its Enabled and
/// Disabled halves as rungs, so its numbers are not this ladder's.
///
/// Measured before it was written, against the history on 13 Nov 2026: of
/// 179 placed prices the wiki also states, 176 agreed. The three that did
/// not were Symphonic Aura's toggles and one Master of All rank the client
/// counts four of and the wiki one.
pub(crate) fn aa_rank_prices(conn: &Connection) -> Result<AaPrices> {
    let mut out = AaPrices::default();
    if !has_table(conn, "aa_purchases")? {
        return Ok(out);
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT character, server, ability, rank, spent
           FROM aa_purchases WHERE {NOT_EXCLUDED} AND {THIS_GAMES_CHARACTER}"
    ))?;
    type Ladder = std::collections::BTreeMap<u32, i64>;
    let mut by: std::collections::HashMap<(String, String, String), Ladder> = Default::default();
    for r in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })? {
        let (who, server, ability, rank, spent) = r?;
        let Ok(rank) = u32::try_from(rank) else {
            continue;
        };
        let key = eqldb_core::aa::aa_key(&ability);
        let top = out.top.entry(key.clone()).or_default();
        *top = (*top).max(rank);
        by.entry((who, server, key))
            .or_default()
            .insert(rank, spent);
    }
    let mut seen: std::collections::HashMap<(String, u32), std::collections::BTreeSet<i64>> =
        Default::default();
    for ((_, _, key), ladder) in &by {
        for (&rank, &spent) in ladder {
            let price = match rank {
                1 => spent,
                _ => match ladder.get(&(rank - 1)) {
                    Some(before) => spent - before,
                    None => continue,
                },
            };
            seen.entry((key.clone(), rank)).or_default().insert(price);
        }
    }
    for (k, prices) in seen {
        match prices.iter().collect::<Vec<_>>().as_slice() {
            [p] if **p >= 0 => {
                out.prices.insert(k, **p as u32);
            }
            _ => out.disputed += 1,
        }
    }
    Ok(out)
}

/// Fill the catalogue's unknown rank prices from [`aa_rank_prices`].
///
/// Never over a stated price -- the same rule as [`merge_aa_dump`], for the
/// same reason: a wiki figure that is wrong and a purchase this misread look
/// identical from here, so a disagreement is counted and the wiki kept.
pub(crate) fn merge_aa_prices(catalogue: &mut [AaAbility], prices: &AaPrices) -> AaPriceMerge {
    let mut out = AaPriceMerge::default();
    for a in catalogue.iter_mut() {
        let key = eqldb_core::aa::aa_key(&a.name);
        if prices.top.get(&key).is_some_and(|&top| top > a.ranks) {
            out.past_the_ladder += 1;
            continue;
        }
        for rank in 1..=a.ranks {
            let Some(&price) = prices.prices.get(&(key.clone(), rank)) else {
                continue;
            };
            let i = rank as usize - 1;
            if a.costs.len() <= i {
                a.costs.resize(i + 1, None);
            }
            match a.costs[i] {
                None => {
                    a.costs[i] = Some(price);
                    out.filled += 1;
                }
                Some(stated) if stated != price => out.differed += 1,
                Some(_) => out.agreed += 1,
            }
        }
    }
    out
}

/// Rank prices placed by purchase lines, keyed by `aa_key` and rank.
#[derive(Debug, Default)]
pub(crate) struct AaPrices {
    pub(crate) prices: std::collections::HashMap<(String, u32), u32>,
    /// The highest rank anybody was seen to buy, per ability.
    pub(crate) top: std::collections::HashMap<String, u32>,
    /// Ranks characters priced differently, and so left unplaced.
    pub(crate) disputed: usize,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct AaPriceMerge {
    pub(crate) filled: usize,
    pub(crate) agreed: usize,
    pub(crate) differed: usize,
    pub(crate) past_the_ladder: usize,
}

/// Spells the game handed over, aggregated past the player.
///
/// Same shape as `aa_observed`, and for the same reason: the history knows
/// which character was granted what and when, and a public reference needs
/// none of that. Grouping by spell and level drops the character, the server,
/// the timestamp and the build, and keeps how many times it was seen.
///
/// Level is part of the grouping rather than averaged into one figure. A
/// spell granted at level 4 on levelling and again at no level on a change of
/// invocation is two different statements about the game, and collapsing them
/// would turn "granted at 4" into "granted at 2".
pub(crate) fn spell_grants(conn: &Connection) -> Result<Vec<SpellGrant>> {
    if !has_table(conn, "spell_grants")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT spell, level, COUNT(*)
           FROM spell_grants WHERE {NOT_EXCLUDED} AND {THIS_GAMES_CHARACTER}
          GROUP BY spell, level ORDER BY spell, level"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok(SpellGrant {
            spell: r.get(0)?,
            level: r.get::<_, i64>(1)?.max(0) as u32,
            observations: r.get::<_, i64>(2)?.max(0) as u32,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn dedup_split(joined: &str) -> Vec<String> {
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

/// Fold the client's own AA listing into the wiki catalogue.
///
/// Two sources describing the same thing, and each knows something the other
/// does not. The wiki has categories, classes, requirements and — crucially —
/// how many ranks an ability has in total. The client dump has the ability's
/// id, a cost for every rank it listed, and a separate sentence for each.
///
/// Where they disagree about a cost, the client wins and nothing is thrown
/// away: the wiki's table is transcribed by hand and prints `?` for the ranks
/// nobody has bought, which are exactly the ranks a dump supplies. A `?` that
/// the client can fill stops being unknown; a number they both state and
/// disagree on is a wiki page that has gone stale.
///
/// An ability the wiki has never heard of is added rather than dropped. It is
/// a real ability — the client printed it — and a catalogue missing it is the
/// catalogue's problem.
pub(crate) fn merge_aa_dump(catalogue: &mut Vec<AaAbility>, dump: AaDumpFile) -> usize {
    // The same key the ingest will use. Two key functions for one purpose is
    // how a name comes to match here and not there — and it did: the wiki's
    // `Unbounded Strikethrough` and the client's `Unbound Strikethrough`
    // stayed apart through this merge, travelled as two abilities, and were
    // folded into one only at ingest, by which point the wiki's spelling had
    // already been written as the row's name.
    let key = eqldb_core::aa::aa_key;
    // The name is the key, and a dump entry from the other game is dropped
    // before it can reach one.
    //
    // Both halves matter. Keyed on the name alone with no filter — which is
    // what this was, once — an EverQuest listing found the EverQuest Legends
    // row of the same name and merged into it, so Innate Eminence went into
    // the database costing 7, which is EverQuest's price, over the 3 the
    // Legends dump gave for the same ability. Forty-four abilities share a
    // name across the two games and every one of them was wrong.
    //
    // The catalogue holds one game now, so the game half of the key would
    // always match and prove nothing. What still has to be checked is the
    // dump, which does not: one merged file carries several logs, and
    // `tools/import-aa-dump.py` has recorded which game each came from all
    // along. That tag is now the whole of the defence.
    let mut skipped = 0usize;
    let mut by_name: std::collections::HashMap<String, usize> = catalogue
        .iter()
        .enumerate()
        .map(|(i, a)| (key(&a.name), i))
        .collect();

    let (mut filled, mut differed, mut added) = (0usize, 0usize, 0usize);
    let mut unanchored = 0usize;
    for d in dump.abilities {
        // An entry that does not say which game it is counts as this one: the
        // dumps predate the field, and a listing taken on the machine running
        // a Legends export is overwhelmingly a Legends listing. An entry that
        // *does* say, and says otherwise, is dropped.
        if let Some(tag) = d.game.as_deref() {
            let named = eqlparser_core::game::Game::parse(tag);
            if named.is_some() && named != Some(eqldb_core::bundle::SITE_GAME) {
                skipped += 1;
                continue;
            }
        }
        let costs: Vec<Option<u32>> = d.ranks.iter().map(|r| u32::try_from(r.cost).ok()).collect();
        let descriptions: Vec<String> = d
            .ranks
            .iter()
            .filter(|r| !r.description.is_empty())
            .map(|r| r.description.clone())
            .collect();

        match by_name.get(&key(&d.name)).copied() {
            Some(i) => {
                let a = &mut catalogue[i];
                // The client's spelling wins. The wiki is a hand transcription
                // of what the client prints, so where they differ about what
                // it printed, the client is the better witness.
                //
                // Stripped of its toggle suffix first. A togglable ability is
                // listed as `Spell Casting Subtlety: Enabled`, and that suffix
                // is the state of a switch at the moment the command ran, not
                // part of the name. `aa_key` has always folded it for
                // matching -- which is why these rows find their wiki
                // counterpart at all -- but the name was adopted raw, so the
                // catalogue ended up publishing the switch position.
                let client_name = eqldb_core::aa::toggle_base(&d.name);
                if a.name != client_name {
                    a.name = client_name.to_string();
                }
                a.ability_id = Some(d.ability_id);
                a.rank_descriptions = descriptions;
                // Classes accumulate rather than replace. One dump proves
                // only the class it was taken from, and sixteen dumps of the
                // same ability are sixteen halves of the same fact.
                // Only fills a gap. The wiki catalogue is the better source
                // for a category where it has one, and a screenshot read
                // through OCR is not the thing to overwrite it with.
                if a.category.is_empty() && !d.category.is_empty() {
                    a.category = d.category.clone();
                }
                if a.expansion.is_empty() && !d.expansion.is_empty() {
                    a.expansion = d.expansion.clone();
                }
                // Classes are not taken from a listing, and cannot be.
                //
                // A listing shows what a character's whole class set can buy,
                // and EverQuest Legends starts you with two — so a marker
                // reading `AA: Ranger / Shaman` proves only that one of the
                // two can buy each ability, never which. Merging both wrote
                // `Ranger|Shaman` onto Hunter's Attack Power, which is a
                // Ranger ability; and onto the General and Archetype ones,
                // which anyone can buy and which carry no class precisely to
                // say so.
                //
                // The wiki tables an ability once per class that can buy it,
                // which is the fact this field wants, so it is left to do the
                // job alone. `classes` still travels in the dump for anyone
                // who can use it — it is a true statement about the character
                // who ran the command, just not about the ability.

                // The wiki's rank count stands unless something knows more.
                // The client only ever lists ranks still purchasable, so it
                // undercounts and never overcounts; the window's Cur/Max is
                // the ability's actual total and outranks both.
                //
                // Established before the costs are merged, because it is what
                // tells them where they go.
                a.ranks = a.ranks.max(costs.len() as u32).max(d.ranks_total);

                // Where a listing sits on the ladder is not knowable from
                // the listing.
                //
                // `tools/import-aa-dump.py` numbers ranks by the order it saw
                // them and says plainly that the number is an observed
                // position, not the ability's rank. The client lists only what
                // you can still buy, so the offset is however many you already
                // owned when the command was run — which varies per ability
                // and is not in the dump. In one file: Adamant Will listed one
                // rank of four at offset zero, Combat Fury listed three of
                // four at offset one.
                //
                // This used to merge by position anyway, and the client won
                // ties. That wrote fourteen ranks over correct wiki figures
                // with their own successors' prices: Combat Fury's [1,2,3,4]
                // became [2,3,4,4]. Aligning to the other end instead simply
                // moved the damage — Adamant Will's rank four took rank one's
                // price of 2 against the wiki's 9.
                //
                // So neither end is right, and a cost whose rank is unknown
                // cannot be filed under a rank. What the dump says is trusted;
                // where it says it is not. A listing is applied only when it
                // is anchored — every rank of the ability present, so the
                // offset is provably zero — and it never overwrites a stated
                // figure, because a wiki price that is wrong and a position
                // this misplaced look identical from here.
                // Either the listing covers the whole ability, so the offset
                // is provably zero, or the dump states that the character
                // owned nothing and position one is rank one.
                let anchored = !costs.is_empty() && (d.anchored || costs.len() as u32 == a.ranks);
                for (i, observed) in costs.iter().enumerate() {
                    let Some(observed) = *observed else { continue };
                    if !anchored {
                        unanchored += 1;
                        continue;
                    }
                    if a.costs.len() <= i {
                        a.costs.resize(i + 1, None);
                    }
                    match a.costs[i] {
                        None => {
                            a.costs[i] = Some(observed);
                            filled += 1;
                        }
                        Some(w) if w != observed => differed += 1,
                        Some(_) => {}
                    }
                }
            }
            None => {
                by_name.insert(key(&d.name), catalogue.len());
                catalogue.push(AaAbility {
                    name: d.name,
                    category: d.category,
                    expansion: d.expansion,
                    class: d.classes.join("|"),
                    ranks: d.ranks_total.max(costs.len() as u32),
                    costs,
                    description: descriptions.first().cloned().unwrap_or_default(),
                    requirements: String::new(),
                    ability_id: Some(d.ability_id),
                    rank_descriptions: descriptions,
                });
                added += 1;
            }
        }
    }
    if filled + added > 0 {
        eprintln!(
            "eqldb-export: AA dump filled {filled} unknown cost(s) and added \
             {added} ability(s) the wiki does not list"
        );
    }
    if differed > 0 {
        eprintln!(
            "eqldb-export: {differed} rank cost(s) in the dump disagree with the \
             catalogue and were not applied. The catalogue is positioned and the \
             dump is not, so a disagreement here is more likely a listing that \
             starts above rank one than a wiki price that is wrong."
        );
    }
    if unanchored > 0 {
        eprintln!(
            "eqldb-export: {unanchored} rank cost(s) could not be placed — the \
             listing showed only part of the ability and the client does not say \
             which part. Run /alt list again once fewer ranks are owned, or with \
             a class whose ranks are all still buyable."
        );
    }
    skipped
}

/// The ruleset a reading naming several servers is filed under, where they
/// all agree on one.
///
/// `None` for a single name — the caller's existing lookup handles that — and
/// `None` where the names disagree or any of them is unknown, so the reading
/// falls through to the same reporting an unrecognised server gets. A reading
/// whose flags belong to two different rulesets is a question, and answering
/// it by picking one would be a coin toss wearing an observation's clothes.
pub(crate) fn agreed_ruleset(key: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    let names: Vec<&str> = key
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    if names.len() < 2 {
        return None;
    }
    let mut rules = names.iter().map(|n| lookup(n));
    let first = rules.next().flatten()?;
    rules
        .all(|other| other.as_deref() == Some(first.as_str()))
        .then_some(first)
}

/// The recipes a book holds for this game, and none of the other's.
///
/// A recipe book is mostly EverQuest's: the EQTraders crawl the parser used
/// to embed held 535 recipes, one of them Legends'. Each keeps its own game,
/// and with one game in the database nothing downstream can filter on it, so
/// it is filtered here. Measured: ingesting the unfiltered book took the site
/// from 1 recipe to 535.
pub(crate) fn this_games_recipes(
    recipes: Vec<eqlparser_core::recipe::Recipe>,
) -> Vec<eqlparser_core::recipe::Recipe> {
    recipes
        .into_iter()
        .filter(|r| r.game == eqldb_core::bundle::SITE_GAME)
        .collect()
}

/// Turn a parse failure into one that names the reading it came from.
///
/// Serde reports a line and a column, which is precise and, in a batch of
/// seven hundred readings, not what a person needs. The useful question is
/// which *item* is wrong, and that is answerable: parse the file loosely,
/// try each reading on its own, and name the first that fails.
///
/// This exists because of a break that arrived with nobody editing anything.
/// `value_copper` was a field the transcription emitted and this struct did
/// not declare, so it was captured and discarded. When the field was
/// declared, a branch upstream that put a *list* there for a reading whose
/// crops disagreed stopped being harmless and became a hard deserialize
/// failure — with no change on either side. That branch fires rarely, which
/// means the day it does, whoever is holding the pipeline will not be either
/// of the people who built it.
pub(crate) fn blame_reading(text: &str, original: serde_json::Error) -> anyhow::Error {
    #[derive(serde::Deserialize)]
    struct Loose {
        #[serde(default)]
        items: Vec<serde_json::Value>,
    }
    let Ok(loose) = serde_json::from_str::<Loose>(text) else {
        // The file is not even shaped like a batch. Serde's own message is
        // the better one.
        return anyhow::Error::new(original);
    };
    for (i, raw) in loose.items.iter().enumerate() {
        if let Err(e) = serde_json::from_value::<eqldb_core::bundle::ItemFacts>(raw.clone()) {
            let name = raw
                .get("item")
                .and_then(|v| v.as_str())
                .unwrap_or("a reading with no item name");
            return anyhow::anyhow!(
                "reading {} of {} — {name:?} — could not be read: {e}",
                i + 1,
                loose.items.len()
            );
        }
    }
    // Every reading parses on its own, so the fault is in the envelope.
    anyhow::Error::new(original)
}
