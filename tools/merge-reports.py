#!/usr/bin/env python3
"""Fold one kind of per-log report across every log into a single file.

`eqldb-logscan` writes three reports per log — the Plane of Sky chain,
tradeskill combines, and quests and tasks. One per log, because a log is what
each is derived from.

These once existed only inside a running eqlparserd and were pulled off its
API; the tool that did that is gone, and so is the daemon. The reports are the
same reports.

They used to be written to one filename each and the last log parsed won. The
logs are read in config order, freeport then erudin then halas, and halas has
never been to the Plane of Sky, so every refresh ended by replacing a full
Sky record with an empty one:

    freeport   58 quests completed, 95 giver transcripts
    halas       0 completed,         0 transcripts   <- what the export saw

Nothing reported it. The file was present, well formed and the right length;
it simply described a character who had not been there. That is the same
shape as the achievement bug `567b20d` fixed and the item-id one before it —
a source that quietly shrinks, and an export that faithfully carries the
poorer version.

# What merging means, per kind

**sky** is a catalogue plus one character's progress against it. Every log
sees the same 95 quests; what differs is who has done what. So quests are
keyed by name, and per quest the merge takes the most evidence anybody has:
the highest completion count, the latest completion, the union of the giver's
transcribed lines, and the highest per-item turned-in and looted counts.

**tasks** is three lists — tasks, achievements and definitions — and merging
is a union keyed on the name, first writer winning, since a definition is a
fact about the game and two logs seeing it should not produce two rows.

**tradeskills** is not a union. Its costs and prices are statistics over one
character's combines, and adding two characters' averages together produces a
number neither of them measured. The richest single report is taken, by
combines observed, and which one it was is printed. Merging it properly needs
the underlying combines rather than the summary, which this endpoint does not
give.

Usage:
    tools/merge-reports.py --kind sky -o build/sky.json build/sky.*.json
"""

import argparse
import json
import pathlib
import sys


def say(msg):
    print(f"merge-reports: {msg}", file=sys.stderr)


def load(paths):
    out = []
    for p in paths:
        path = pathlib.Path(p)
        if not path.exists():
            continue
        try:
            out.append((path.name, json.loads(path.read_text(encoding="utf-8"))))
        except json.JSONDecodeError as e:
            say(f"{path.name}: not JSON ({e}) — skipped")
    return out


def merge_sky(docs):
    quests, order, base = {}, [], None
    for name, d in docs:
        if base is None:
            base = {k: v for k, v in d.items() if k != "quests"}
        for q in d.get("quests", []):
            k = q.get("name", "").strip().lower()
            if not k:
                continue
            cur = quests.get(k)
            if cur is None:
                quests[k] = json.loads(json.dumps(q))
                order.append(k)
                continue
            # The most anybody has done, not the last log to mention it.
            if q.get("completed", 0) > cur.get("completed", 0):
                cur["completed"] = q["completed"]
            for f in ("last_completed", "last_started"):
                if q.get(f) and (not cur.get(f) or q[f] > cur[f]):
                    cur[f] = q[f]
            if q.get("complete"):
                cur["complete"] = True
            # The giver's own words. A fact about the game, so every line any
            # log heard is kept, deduplicated on the text.
            seen = {l.get("text") for l in cur.get("giver_text", [])}
            for l in q.get("giver_text", []):
                if l.get("text") not in seen:
                    cur.setdefault("giver_text", []).append(l)
                    seen.add(l.get("text"))
            byname = {i.get("name"): i for i in cur.get("items", [])}
            for i in q.get("items", []):
                c = byname.get(i.get("name"))
                if c is None:
                    cur.setdefault("items", []).append(i)
                    continue
                for f in ("turned_in", "looted", "held"):
                    if i.get(f, 0) > c.get(f, 0):
                        c[f] = i[f]
                if i.get("have"):
                    c["have"] = True
    out = base or {}
    out["quests"] = [quests[k] for k in order]
    done = sum(1 for q in out["quests"] if q.get("completed", 0) > 0)
    text = sum(1 for q in out["quests"] if q.get("giver_text"))
    say(f"sky: {len(out['quests'])} quests, {done} completed by somebody, "
        f"{text} with the giver's words")
    return out


def merge_tasks(docs):
    out, seen = {}, {}
    for _name, d in docs:
        for key in ("tasks", "achievements", "definitions"):
            rows = d.get(key) or []
            keep = out.setdefault(key, [])
            mark = seen.setdefault(key, set())
            for r in rows:
                k = (r.get("name") if isinstance(r, dict) else str(r)) or ""
                k = k.strip().lower()
                if k and k in mark:
                    continue
                mark.add(k)
                keep.append(r)
    say("tasks: " + ", ".join(f"{k} {len(v)}" for k, v in out.items()))
    return out


def merge_tradeskills(docs):
    def weight(d):
        return (d.get("total_successes", 0) or 0) + (d.get("total_failures", 0) or 0)
    best_name, best = None, None
    for name, d in docs:
        if best is None or weight(d) > weight(best):
            best_name, best = name, d
    others = [n for n, _ in docs if n != best_name]
    say(f"tradeskills: kept {best_name} ({weight(best)} combines)"
        + (f"; NOT merged with {', '.join(others)} — see the header" if others else ""))
    return best


MERGE = {"sky": merge_sky, "tasks": merge_tasks, "tradeskills": merge_tradeskills,
         "quests": merge_tasks}


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inputs", nargs="+")
    ap.add_argument("--kind", required=True, choices=sorted(MERGE))
    ap.add_argument("-o", "--out", required=True)
    args = ap.parse_args()

    docs = load(args.inputs)
    if not docs:
        say(f"{args.kind}: nothing to merge")
        return 0
    say(f"{args.kind}: {len(docs)} report(s) — {', '.join(n for n, _ in docs)}")
    merged = MERGE[args.kind](docs)
    pathlib.Path(args.out).write_text(
        json.dumps(merged, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
