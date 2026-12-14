//! Quests: merging the parser's tasks with the stated ones, and taking
//! players' names out of the dialogue.
//! Moved out of main.rs by EQLDB-204.

use super::*;

/// Fold newly-found quests into the list, enriching rather than duplicating.
///
/// A quest and a task are the same thing. *Renouncing Your Faith* is both a
/// walkthrough somebody wrote by hand and a task the client tracked with two
/// kill steps; filing those as two entries would give the reader two half
/// pages. So a name already present is merged into: the incoming record fills
/// in fields the existing one left empty, and its steps and dialogue are
/// adopted where the existing one has none. The richer description wins and
/// the flags accumulate.
pub(crate) fn merge_quests(into: &mut Vec<Quest>, incoming: Vec<Quest>) {
    for q in incoming {
        let key = q.name.trim().to_lowercase();
        match into
            .iter_mut()
            .find(|e| e.name.trim().to_lowercase() == key)
        {
            None => into.push(q),
            Some(e) => {
                // Being tracked as a task is a property of the quest, not of
                // whichever record mentioned it, so it sticks once set.
                e.task |= q.task;
                e.weekly |= q.weekly;
                if e.giver.is_empty() {
                    e.giver = q.giver;
                }
                if e.zone.is_empty() {
                    e.zone = q.zone;
                }
                if e.reward.is_empty() {
                    e.reward = q.reward;
                }
                if e.start.is_empty() {
                    e.start = q.start;
                }
                if e.classes.is_empty() {
                    e.classes = q.classes;
                }
                if e.items.is_empty() {
                    e.items = q.items;
                }
                // A hand-written account is the better read, so it is not
                // overwritten — but a task's structured steps are worth
                // having where nobody wrote any prose.
                if e.steps.is_empty() {
                    e.steps = q.steps;
                }
                if e.dialogue.is_empty() {
                    e.dialogue = q.dialogue;
                }
                if e.updated == 0 {
                    e.updated = q.updated;
                }
            }
        }
    }
}

/// Tracked tasks, as quests.
///
/// The task report carries both definitions — what a task's steps *are* — and
/// instances, which are this character having been assigned one. The steps
/// come from the definition; from the instance only the name, whether it is
/// weekly, and the dialogue are kept. When it was assigned and how many times
/// it has been completed are progress and stay behind.
pub(crate) fn task_quests(path: &Path) -> Result<Vec<Quest>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: TaskReport = serde_json::from_str(&text)
        .with_context(|| format!("parsing {} as a task report", path.display()))?;

    fn render(steps: &[eqlparser_core::task::TaskStepDef]) -> Vec<String> {
        steps
            .iter()
            .map(|st| match &st.kill_target {
                Some(t) if st.description.is_empty() => format!("Kill {t}"),
                _ => st.description.clone(),
            })
            .filter(|s| !s.is_empty())
            .collect()
    }

    // A definition exists for tasks nobody has been assigned yet, so it is
    // the wider source; an assigned task carries its own copy, which is what
    // the client actually showed.
    let defined: HashMap<String, Vec<String>> = report
        .definitions
        .iter()
        .map(|d| (d.name.to_lowercase(), render(&d.steps)))
        .collect();

    let mut out: Vec<Quest> = report
        .tasks
        .iter()
        .map(|t| Quest {
            name: t.name.clone(),
            steps: {
                let own = render(&t.steps);
                if own.is_empty() {
                    defined
                        .get(&t.name.to_lowercase())
                        .cloned()
                        .unwrap_or_default()
                } else {
                    own
                }
            },
            dialogue: t
                .dialogue
                .iter()
                .map(|l| QuestLine {
                    at: l.at,
                    speaker: l.speaker.clone(),
                    text: l.text.clone(),
                })
                .collect(),
            source: "task".to_string(),
            task: true,
            weekly: t.weekly,
            ..Default::default()
        })
        .collect();

    // Tasks that are defined but which nobody has been assigned are still
    // real quests, and are the only ones a reference can describe without a
    // player having done them.
    let assigned: std::collections::HashSet<String> =
        out.iter().map(|q| q.name.to_lowercase()).collect();
    for d in &report.definitions {
        if assigned.contains(&d.name.to_lowercase()) {
            continue;
        }
        out.push(Quest {
            name: d.name.clone(),
            steps: render(&d.steps),
            source: "task".to_string(),
            task: true,
            ..Default::default()
        });
    }
    Ok(out)
}

/// Drop dialogue that is not this quest's conversation.
///
/// The task tracker files say-channel chat against whatever task is open, so
/// a weekly assigned in the Oasis of Marr came out carrying the Emissary of
/// Zebuxoruk working through Renouncing Your Faith and a merchant offering a
/// Rusty Long Sword — three people talking near somebody who had a task, and
/// none of it about the task.
///
/// A quest with a named giver has exactly two voices worth keeping: the giver
/// and you. Anything else in earshot is somebody else's conversation, and on
/// a page headed "What was said" it reads as though it were the quest's.
///
/// A quest with no giver is left alone: there is nothing to filter against,
/// and dropping everything would lose lines that are perfectly good.
pub(crate) fn keep_the_givers_words(quests: &mut [Quest]) {
    for q in quests.iter_mut() {
        let giver = q.giver.trim().to_lowercase();
        if giver.is_empty() {
            continue;
        }
        q.dialogue.retain(|l| {
            let who = l.speaker.trim().to_lowercase();
            who == giver || who == "you" || who.is_empty()
        });
    }
}

/// The characters whose logs this bundle was built from.
///
/// An NPC addresses whoever is standing there, so a line naming one of these
/// is the contributor being spoken to. Used as one of the two signals for
/// finding a name in dialogue — see [`anonymise_quest_dialogue`].
pub(crate) fn our_characters(bundle: &Bundle) -> std::collections::BTreeSet<String> {
    bundle
        .logs
        .iter()
        .map(|l| l.character.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// Take the player names out of quest dialogue, and fold what is left.
///
/// An NPC in a busy zone greets everybody who walks past, and the parser
/// records all of it against whichever quest that NPC gives. Cilin
/// Spellsinger's six Bard tests each carried the same 21 lines, and 13 of
/// them were him talking to Tripsy, Morcheeba, Jeeroy and nine other people
/// who happened to be on the island. That is somebody else's name on a public
/// page, and it is also the reason the page was unreadable.
///
/// The two problems have one fix. Once the name is gone, eleven greetings that
/// differed only in who was being greeted become the same sentence, and
/// deduplicating collapses them. 21 lines becomes 9.
///
/// # Finding a name without a list of names
///
/// There is no roster to check against — `/who` knew 118 players and not one
/// of the twelve in Cilin's transcript, because you have to be looking at the
/// window when somebody is in it. And the salutations do not enumerate:
/// alongside "Greetings" the givers use "Peace to you", "Good day to you",
/// "Well met", "I have no need for this", "Foolishness or bravery" and
/// "Sacrificed much to come so far".
///
/// So a name is found by two signals, neither of which needs to know any:
///
///   * **The slot varies.** Blank the candidate and the rest of the sentence
///     is a template. "Greetings, _. Do you feel that you are [ready to be
///     tested] in song?" appears with 107 different fillers across the file.
///     A word that belongs to the sentence does not vary; a name does.
///   * **The filler is one of ours.** A line naming a character this bundle
///     was built from is the contributor being addressed, however many times
///     it appears.
///
/// The first catches everybody else, the second catches the contributor even
/// where their line is unique. Anything neither catches is left alone, which
/// is the right way to be wrong here: a missed redaction is visible on the
/// page and can be reported, while a word wrongly replaced is a sentence
/// quietly altered and nobody can tell.
pub(crate) fn anonymise_quest_dialogue(
    quests: &mut [Quest],
    ours: &std::collections::BTreeSet<String>,
) {
    use std::collections::{BTreeMap, BTreeSet};

    // A candidate is a capitalised word after a comma — where a name is
    // addressed in every line observed.
    fn candidates(text: &str) -> Vec<(usize, usize)> {
        let b = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i + 2 < b.len() {
            if b[i] == b',' && b[i + 1] == b' ' && b[i + 2].is_ascii_uppercase() {
                // One word, and a second capitalised word disqualifies it.
                //
                // A player's name in this game is a single word. An NPC's is
                // often two — Dason Goldblade, Cilin Spellsinger — so a
                // capitalised word following the candidate is evidence the
                // thing being addressed is a creature, and creatures are not
                // what this is redacting. Taking the pair was tried and it
                // replaced Dason Goldblade, who is a quest mob: exactly the
                // failure this function's header warns about, where a
                // sentence is quietly altered and the page cannot show it.
                let start = i + 2;
                let mut end = start;
                while end < b.len() && (b[end].is_ascii_alphabetic() || b[end] == b'\'') {
                    end += 1;
                }
                let followed_by_name =
                    end + 1 < b.len() && b[end] == b' ' && b[end + 1].is_ascii_uppercase();
                if end > start && end - start <= 20 && !followed_by_name {
                    out.push((start, end));
                }
                i = end;
            } else {
                i += 1;
            }
        }
        out
    }

    // Pass one: which templates take more than one filler.
    let mut fillers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for q in quests.iter() {
        for l in &q.dialogue {
            for (a, b) in candidates(&l.text) {
                let template = format!("{}\u{0}{}", &l.text[..a], &l.text[b..]);
                fillers
                    .entry(template)
                    .or_default()
                    .insert(l.text[a..b].to_string());
            }
        }
    }

    // Pass two: replace, then fold what has become identical.
    for q in quests.iter_mut() {
        for l in q.dialogue.iter_mut() {
            let mut text = l.text.clone();
            while let Some((a, b)) = candidates(&text).into_iter().find(|(a, b)| {
                let word = &text[*a..*b];
                let template = format!("{}\u{0}{}", &text[..*a], &text[*b..]);
                ours.contains(word) || fillers.get(&template).is_some_and(|f| f.len() > 1)
            }) {
                text.replace_range(a..b, NAME_REDACTED);
                // Re-scan: the replacement is not a candidate, so this
                // terminates, and a line can address two people.
                if !text.contains(',') {
                    break;
                }
            }
            l.text = text;
        }
        // Identical once the addressee is set aside. Folded on a key that
        // blanks *any* name after a comma, including the two-word ones the
        // redaction above deliberately leaves alone — "Greetings, Dason
        // Goldblade" is the same sentence as the one said to you, and Dason
        // is a quest mob whose name stays on the page everywhere it means
        // something. Blanking it to decide they are the same line does not
        // put a word in the giver's mouth; it only stops him saying hello
        // twice.
        //
        // The earliest is kept, which is the first time this NPC said this.
        fn fold_key(text: &str) -> String {
            // The redaction counts as a blanked name too, or the line said to
            // you never matches the same line said to somebody the redaction
            // left alone — which is how Dason Goldblade kept his own copy of
            // the greeting.
            let text = text.replace(NAME_REDACTED, "\u{1}");
            let text = text.as_str();
            let b = text.as_bytes();
            let (mut out, mut i) = (String::new(), 0);
            while i < b.len() {
                if b[i] == b','
                    && i + 2 < b.len()
                    && b[i + 1] == b' '
                    && (b[i + 2].is_ascii_uppercase() || b[i + 2] == 1)
                {
                    out.push_str(", \u{0}");
                    i += 2;
                    while i < b.len()
                        && (b[i].is_ascii_alphabetic()
                            || b[i] == b'\''
                            || b[i] == 1
                            || (b[i] == b' ' && i + 1 < b.len() && b[i + 1].is_ascii_uppercase()))
                    {
                        i += 1;
                    }
                } else {
                    out.push(b[i] as char);
                    i += 1;
                }
            }
            out
        }
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        q.dialogue.sort_by_key(|l| l.at);
        q.dialogue
            .retain(|l| seen.insert((l.speaker.clone(), fold_key(&l.text))));
    }
}

/// What stands in for a player's name in dialogue. Deliberately not a word the
/// game would ever print, so a reader can tell it apart from what was said.
pub(crate) const NAME_REDACTED: &str = "<a player>";
