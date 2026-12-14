#!/usr/bin/env python3
"""Read what a log says about the skills, and what the client calls them.

Two sources, neither of which is a screenshot, for the two things a skill page
can say without one.

# What the log gives: how high a skill goes

    You have become better at Bash! (250)

Eight thousand of those in one log. The number is the skill's new value, so
the highest ever seen is a **floor on the cap**: the game permitted somebody
to reach it, whatever the ceiling turns out to be. That is the same shape as
every drop count here — "looted 47" is a floor on how often a thing drops, not
a rate — and it is the reason this carries `at_least` rather than `cap`.

What it deliberately does not carry is how many times anybody practised, or
who. A skill's ceiling is a fact about the game; one character's progress
towards it is not, and is left in the log the same way levels are.

# What the client gives: the names

`eqstr_us.txt` holds the client's own spelling of every skill — `1H Slashing`,
`Percussion Instruments`, `Specialize Abjure`. eqldb has had a hand-written
table of these all along, and it disagrees in case on most of them and in
wording on a few: the table says `specialize abjuration` where the client says
`Specialize Abjure`.

The client wins, as it does everywhere else here. The two are matched on the
name folded to lower case, so a skill the table has never heard of still
arrives — and several do. This log practises **Athletics**, **Cleave**,
**Common Tongue** and **Strategy**, none of which are in the classic block of
skill names; Legends added them.

The block is not identified by its line numbers, which would be a magic range
that a patch could shift. A line is a skill name if a log has somebody
becoming better at it, which is a fact about this game rather than a guess
about a file's layout.

Usage:
    tools/import-skills.py LOG [LOG...] --game eql \\
        [--client "/path/to/EverQuest Legends"] [-o skills.json]
"""

import argparse
import json
import pathlib
import re
import sys

BETTER = re.compile(r"You have become better at (?P<skill>[^!]+)! \((?P<value>\d+)\)")
# `13856 1H Slashing` — an id and the rest of the line.
EQSTR = re.compile(r"^(?P<id>\d+)\s+(?P<text>.+?)\s*$")


def practised(paths):
    """The highest value seen for each skill, across every log given."""
    best = {}
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as fh:
            for line in fh:
                m = BETTER.search(line)
                if not m:
                    continue
                skill = m.group("skill").strip()
                value = int(m.group("value"))
                if value > best.get(skill, 0):
                    best[skill] = value
    return best


def client_names(client):
    """Every string the client ships, by lower-cased text.

    The whole file rather than a range: a skill is identified by a log having
    seen it, so there is nothing to be gained by guessing which lines are
    skills and something to lose if the guess ages badly.
    """
    path = pathlib.Path(client) / "eqstr_us.txt"
    if not path.exists():
        return {}
    out = {}
    with open(path, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            m = EQSTR.match(line)
            if not m:
                continue
            text = m.group("text")
            key = text.lower()
            # The file holds the same word twice at different capitalisations,
            # because a skill's name and a combat message's fragment are both
            # strings: `12201 bash` for "you bash a rat", `13867 Bash` for the
            # skill. Keeping whichever came first kept the fragment and
            # published `bash`, `kick` and `taunt` in lower case. A name is
            # capitalised, so a capitalised variant wins over one that is not.
            if key not in out or (text[:1].isupper() and not out[key][:1].isupper()):
                out[key] = text
    return out


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("logs", nargs="+")
    ap.add_argument("--game", default="unknown",
                    help="which game these logs are from; never inferred")
    ap.add_argument("--client", help="the installation, for eqstr_us.txt")
    ap.add_argument("-o", "--out", default="skills.json")
    args = ap.parse_args()

    best = practised(args.logs)
    if not best:
        say("no skill-up lines in any of those logs; nothing to write")
        return 1

    named = client_names(args.client) if args.client else {}
    corrected = 0
    rows = []
    for skill, value in sorted(best.items()):
        client = named.get(skill.lower())
        if client and client != skill:
            corrected += 1
        rows.append({
            "skill": client or skill,
            # A floor, not a cap: somebody reached this, so the game allows at
            # least this. Whether it allows more is not in the log.
            "at_least": value,
            "game": args.game,
        })

    doc = {
        "note": (
            "The highest skill value any log has seen, which is a floor on the "
            "cap rather than the cap. Names are the client's own where "
            "eqstr_us.txt supplies one. How often anybody practised, and who, "
            "is progression and is deliberately not here."
        ),
        "source": ", ".join(pathlib.Path(p).name for p in args.logs),
        "game": args.game,
        "skills": rows,
    }
    if args.out == "-":
        json.dump(doc, sys.stdout, indent=1, ensure_ascii=False)
        sys.stdout.write("\n")
    else:
        with open(args.out, "w", encoding="utf-8") as fh:
            json.dump(doc, fh, indent=1, ensure_ascii=False)
            fh.write("\n")

    say(f"{len(rows)} skill(s) -> {args.out}")
    if named:
        say(f"  {corrected} name(s) took the client's spelling over the log's")
    else:
        say("  no --client, so the log's spelling stands")
    ceiling = max(r["at_least"] for r in rows)
    at_ceiling = sum(1 for r in rows if r["at_least"] == ceiling)
    say(f"  highest seen anywhere: {ceiling}, reached by {at_ceiling} skill(s)")
    return 0


def say(msg):
    print(f"import-skills: {msg}", file=sys.stderr)


if __name__ == "__main__":
    sys.exit(main())
