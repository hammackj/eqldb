#!/usr/bin/env python3
"""Log files sitting beside the configured ones that the config does not name.

`refresh.sh` reads exactly what `eqldb.json`'s `logs` names. That list is a
**claim about the disk**, and nothing checked it: on 9 September the config
named three logs and the directory held five, so 6.2 MB of the previous day's
play under a second character had never reached the history database, the
bundle or the site. The run reported four sources read and was telling the
truth about its config.

That is worse than a plain omission because the output looks complete. The
bundle's own `logs` list, `worker.sh --list`, the inspector and the About page
all report on what *was* read. None of them can report on what was not.

So this asks the directory instead. Every configured log has a parent, the
parent is where the client writes them all, and a `eqlog_*.txt` in it that the
config does not name is either a character somebody forgot to add or one they
left out on purpose. Both are worth a line; neither is worth refusing a
refresh over, which is why this prints and exits 0.

`exclude_servers` is honoured, because a deliberately excluded character that
warned on every run would be noise, and noise is how a real warning gets
scrolled past. The server is the last `_`-separated token of the filename, so
this needs no file opened: `eqlog_Merrick_test.txt` is on the `test`
server and stays quiet.

Usage:
    tools/unlisted-logs.py eqldb.json
    tools/unlisted-logs.py --selftest
"""
import json
import os
import sys


def configured(cfg):
    """Every log path the config names, expanded and resolved."""
    rows = cfg.get("logs") or (
        [{"path": cfg["log"]}] if cfg.get("log") else []
    )
    out = []
    for r in rows:
        p = r["path"] if isinstance(r, dict) else r
        if p:
            out.append(os.path.realpath(os.path.expanduser(p)))
    return out


def server_of(name):
    """The server a log filename says it is from.

    `eqlog_Corwin_freeport.txt` -> `freeport`. The last token rather than the
    third, because a log rotated by hand carries the date in the same field:
    `eqlog_Fennick_rivervale-260831.txt` is one file, not a character called
    `rivervale`.
    """
    stem = name[:-4] if name.lower().endswith(".txt") else name
    return stem.rsplit("_", 1)[-1] if "_" in stem else ""


def unlisted(cfg):
    """(path, bytes, mtime) for each log beside a configured one, unnamed.

    Sorted by size, largest first: the one worth acting on is usually the big
    one, and a directory of five wants its answer on the first line.
    """
    named = set(configured(cfg))
    excluded = {s.lower() for s in (cfg.get("exclude_servers") or [])}
    parents = []
    for p in named:
        d = os.path.dirname(p)
        if d and d not in parents:
            parents.append(d)

    found = []
    for d in parents:
        try:
            entries = os.listdir(d)
        except OSError:
            # A configured log on an unmounted drive. `refresh.sh` already
            # says "no log at <path>" for that; saying it twice helps nobody.
            continue
        for name in entries:
            low = name.lower()
            if not (low.startswith("eqlog_") and low.endswith(".txt")):
                continue
            full = os.path.realpath(os.path.join(d, name))
            if full in named:
                continue
            if server_of(name).lower() in excluded:
                continue
            try:
                st = os.stat(full)
            except OSError:
                continue
            found.append((full, st.st_size, st.st_mtime))
    found.sort(key=lambda r: -r[1])
    return found


def selftest():
    import tempfile
    import time

    ok = True

    def check(cond, what):
        nonlocal ok
        print(("  ok   " if cond else "  FAIL ") + what)
        ok = ok and cond

    with tempfile.TemporaryDirectory() as d:
        logs = os.path.join(d, "Logs")
        os.makedirs(logs)
        for n in (
            "eqlog_Corwin_freeport.txt",
            "eqlog_Delia_freeport.txt",
            "eqlog_Merrick_test.txt",
            "notalog.txt",
            "eqlog_Fennick_rivervale-260831.txt",
        ):
            with open(os.path.join(logs, n), "w") as f:
                f.write("x" * (100 if "Delia" in n else 10))
        time.sleep(0)

        cfg = {
            "logs": [{"path": os.path.join(logs, "eqlog_Corwin_freeport.txt")}],
            "exclude_servers": ["test"],
        }
        got = [os.path.basename(p) for p, _, _ in unlisted(cfg)]

        check("eqlog_Delia_freeport.txt" in got, "the unlisted log is named")
        check(
            "eqlog_Corwin_freeport.txt" not in got,
            "the configured log is not named",
        )
        check(
            "eqlog_Merrick_test.txt" not in got,
            "exclude_servers keeps a deliberate exclusion quiet",
        )
        check("notalog.txt" not in got, "a file that is not a log is ignored")
        check(
            "eqlog_Fennick_rivervale-260831.txt" in got,
            "a hand-rotated log is a log, not a server called rivervale",
        )
        check(got[0] == "eqlog_Delia_freeport.txt", "largest first")

        # The whole point: a config that names everything says nothing.
        cfg2 = dict(cfg)
        cfg2["logs"] = [
            {"path": os.path.join(logs, n)}
            for n in (
                "eqlog_Corwin_freeport.txt",
                "eqlog_Delia_freeport.txt",
                "eqlog_Fennick_rivervale-260831.txt",
            )
        ]
        check(unlisted(cfg2) == [], "nothing to say when the config is complete")

        # A `~` in the config resolves, for the same reason `field()` had to.
        check(
            server_of("eqlog_Corwin_freeport.txt") == "freeport",
            "the server is the last token",
        )

    print("unlisted-logs selftest:", "ok" if ok else "FAILED")
    return 0 if ok else 1


def main(argv):
    if "--selftest" in argv:
        return selftest()
    if len(argv) != 2:
        print(__doc__.strip().splitlines()[-3].strip(), file=sys.stderr)
        return 2
    with open(argv[1]) as f:
        cfg = json.load(f)
    found = unlisted(cfg)
    if not found:
        return 0
    n = len(found)
    print(
        f"refresh: {n} log file(s) sit beside the configured ones and are "
        f"named by nothing:",
        file=sys.stderr,
    )
    for path, size, _ in found:
        print(f"  {path}  ({size / 1048576:.1f} MB)", file=sys.stderr)
    print(file=sys.stderr)
    print(
        "  Nothing reads these. They are not in the history database, not in\n"
        "  the bundle, and not on the site, and every report this run prints\n"
        "  is about the logs that were read. Add one to `logs` in the config\n"
        "  to fold it in, or to `exclude_servers` to say so on purpose.",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
