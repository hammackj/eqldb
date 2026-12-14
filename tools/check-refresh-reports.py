#!/usr/bin/env python3
"""Check that tools/refresh.sh keeps one log's per-log reports apart from
another's, and from the last run's (EQLDB-283).

What it runs is the refresh's own code, not a copy of it:

  * the Python that turns the config into (path, game, tag) rows, cut out of
    refresh.sh and run on a config naming two logs the client named alike,
    from two folders -- their tags must differ;
  * the built eqldb-logscan, `--emit --tag`, over fixture logs where one
    forages Roots and the other Berries, then tools/merge-imports.py over
    the forage reports of exactly those tags -- both items must survive,
    in either order.

And two things it reads rather than runs, because the rest of a refresh
ingests into a database:

  * the clean-up loop at the top must name every per-log kind the scanner
    writes, so a log taken out of the config cannot leave a report behind;
  * no merge may glob `$WORK/<kind>.*.json`, which is how a stale report
    was picked up.

The fixture logs live in a temporary directory and are read by nothing but
this check.
"""

import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

REPO = pathlib.Path(__file__).resolve().parent.parent
REFRESH = REPO / "tools" / "refresh.sh"
SCANNER_SRC = REPO / "crates" / "eqldb-logscan" / "src" / "main.rs"


def target_dir():
    return pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or REPO / "target")


def scanner():
    target = target_dir()
    for p in (target / "debug" / "eqldb-logscan", target / "release" / "eqldb-logscan"):
        if p.exists():
            newest_src = max(f.stat().st_mtime for f in (REPO / "crates").rglob("*.rs"))
            if p.stat().st_mtime >= newest_src:
                return p
    subprocess.run(["cargo", "build", "-q", "-p", "eqldb-logscan"], cwd=REPO, check=True)
    return target / "debug" / "eqldb-logscan"


def log_rows(config):
    text = REFRESH.read_text()
    m = re.search(r"LOGS=\$\(python3 - \"\$CONFIG\" <<'EOF'\n(.*?)\nEOF\n", text, re.S)
    if not m:
        raise SystemExit("check-refresh-reports: the config reader has moved in refresh.sh")
    out = subprocess.run([sys.executable, "-", str(config)], input=m.group(1),
                         capture_output=True, text=True, check=True).stdout
    return [line.split("\t") for line in out.splitlines() if line]


def forage_log(path, item):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "[Mon Aug 03 00:37:10 2026] You have entered Rivervale.\n"
        f"[Mon Aug 03 00:37:12 2026] You have scrounged up {item}.\n"
    )


def found(forage_json):
    got = {}
    for z in json.loads(forage_json.read_text()).get("zones", []):
        for row in z.get("items") or []:
            got[row["item"]] = got.get(row["item"], 0) + row["times"]
    return got


def main():
    wrong = []
    text = REFRESH.read_text()

    # Every kind the scanner writes per log, against the clean-up loop.
    written = set(re.findall(r'out\(\s*"([a-z-]+)"', SCANNER_SRC.read_text())) | {"aa-dump"}
    m = re.search(r'for kind in ([a-z -]+); do\n\s*rm -f "\$WORK/\$kind"\.\*\.json', text)
    cleared = set(m.group(1).split()) if m else set()
    if not cleared:
        wrong.append("refresh.sh no longer clears the per-log reports at the start of a run")
    elif written - cleared:
        wrong.append(f"refresh.sh does not clear {sorted(written - cleared)} between runs")
    for g in re.findall(r'for f in "\$WORK"/[a-z-]+\.\*\.json', text):
        wrong.append(f"refresh.sh merges a glob, which picks up a stale report: {g}")

    with tempfile.TemporaryDirectory(prefix="eqldb-refresh-check-") as d:
        d = pathlib.Path(d)
        a = d / "archive-a" / "eqlog_Corwin_freeport.txt"
        b = d / "archive-b" / "eqlog_Corwin_freeport.txt"
        forage_log(a, "Roots")
        forage_log(b, "Berries")
        cfg = d / "eqldb.json"
        cfg.write_text(json.dumps({"logs": [{"path": str(a), "game": "eql"},
                                            {"path": str(b), "game": "eql"}]}))
        rows = log_rows(cfg)
        tags = [r[2] for r in rows]
        if len(set(tags)) != 2:
            wrong.append(f"two same-named logs share a tag: {tags}")

        scan = scanner()
        by_path = {r[0]: r[2] for r in rows}
        for order in ([a, b], [b, a]):
            work = d / ("work-" + hashlib.sha1(str(order).encode()).hexdigest()[:6])
            work.mkdir()
            for log in order:
                subprocess.run([str(scan), "--emit", str(work), "--tag", by_path[str(log)], str(log)],
                               capture_output=True, check=True)
            parts = [str(work / f"forage.{by_path[str(log)]}.json") for log in order]
            subprocess.run([sys.executable, str(REPO / "tools" / "merge-imports.py"),
                            "-o", str(work / "forage.json"), *parts], capture_output=True, check=True)
            got = found(work / "forage.json")
            if got != {"Roots": 1, "Berries": 1}:
                wrong.append(f"order {[p.parent.name for p in order]}: forage merged to {got}, "
                             "expected one Roots and one Berries")

    # EQLDB-279: an EverQuest log beside a Legends one. The scanner is given
    # each log's game the way refresh.sh gives it, and the Legends bundle
    # must hold the Legends log's kill and source only. Under target/, not a
    # temporary directory: the export rightly leaves /tmp logs out.
    if not re.search(r'--emit "\$WORK" --tag "\$tag" --game "\$game"', text):
        wrong.append("refresh.sh does not pass each log's game to the scanner")
    export = scan.parent / "eqldb-export"
    if not export.exists() or export.stat().st_mtime < scan.stat().st_mtime:
        subprocess.run(["cargo", "build", "-q", "-p", "eqldb-export"], cwd=REPO, check=True)
        export = target_dir() / "debug" / "eqldb-export"
    root = REPO / "target" / "check-refresh-reports"
    shutil.rmtree(root, ignore_errors=True)
    try:
        eq = root / "eq" / "eqlog_Corwin_firiona.txt"
        eql = root / "eql" / "eqlog_Corwin_freeport.txt"
        for path, zone, npc in ((eq, "Lake Rathetear", "a rockhopper"),
                                (eql, "Greater Faydark", "a bixie")):
            path.parent.mkdir(parents=True)
            path.write_text(f"[Mon Aug 03 00:37:10 2026] You have entered {zone}.\n"
                            f"[Mon Aug 03 00:37:12 2026] You have slain {npc}!\n")
        cfg = root / "eqldb.json"
        cfg.write_text(json.dumps({"logs": [{"path": str(eq), "game": "eq"},
                                            {"path": str(eql), "game": "eql"}]}))
        work = root / "work"
        work.mkdir()
        for lpath, lgame, ltag, _ in log_rows(cfg):
            subprocess.run([str(scan), "--emit", str(work), "--tag", ltag, "--game", lgame, lpath],
                           capture_output=True, check=True)
        subprocess.run([str(export), "--contributor", "check", "--history", "history.db"],
                       cwd=work, capture_output=True, check=True)
        b = json.loads((work / "eqldb-bundle.json").read_text())
        kills = sorted((k["npc"], k["kills"]) for k in b["kills"])
        servers = sorted(l.get("server", "") for l in b["logs"])
        if kills != [("a bixie", 1)] or servers != ["freeport"]:
            wrong.append(f"a Legends bundle from an EverQuest and a Legends log holds kills "
                         f"{kills} and logs {servers}; expected one bixie and freeport")
    except subprocess.CalledProcessError as e:
        wrong.append(f"the mixed-game run failed: {' '.join(map(str, e.cmd))}: "
                     f"{(e.stderr or b'').decode(errors='replace').strip()[-200:]}")
    finally:
        shutil.rmtree(root, ignore_errors=True)

    if wrong:
        print("check-refresh-reports:", file=sys.stderr)
        for w in wrong:
            print(f"    {w}", file=sys.stderr)
        return 1
    print(f"    refresh reports: same-named logs kept apart in both orders; "
          f"all {len(written)} per-log kinds cleared each run; an EverQuest log stays out "
          f"of the Legends bundle")
    return 0


if __name__ == "__main__":
    sys.exit(main())
