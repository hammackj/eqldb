#!/usr/bin/env python3
"""Refuse a Rust file that has grown past what one reading can hold.

EQLDB-84 split the web crate once and it regrew: main.rs was 16,098 lines
when EQLDB-204 found it, mixing accounts, uploads, middleware, every page and
every editor. Nothing stopped it because nothing measured it. This does.

The limit is LIMIT lines for any `*.rs` under crates/. A file past it fails
unless tools/file-size-limits.txt lists it, and a listed file fails if it
grows past its listed number. That makes the list a ratchet: the big files
that remain may shrink but not grow, and a new one cannot appear quietly.

A listed file that is back under the limit, or no longer exists, also fails:
an entry nobody needs is permission nobody meant to keep.

    python3 tools/check-file-sizes.py            # this repository
    python3 tools/check-file-sizes.py --self-test
"""
import os
import sys
import tempfile

LIMIT = 2500
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def read_limits(path):
    out = {}
    for n, line in enumerate(open(path, encoding="utf-8"), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        count, rel = line.split(None, 1)
        if rel in out:
            sys.exit("%s:%d: %s is listed twice" % (path, n, rel))
        out[rel] = int(count)
    return out


def sizes(root):
    out = {}
    crates = os.path.join(root, "crates")
    for d, dirs, files in os.walk(crates):
        dirs[:] = [x for x in dirs if x != "target"]
        for f in files:
            if f.endswith(".rs"):
                p = os.path.join(d, f)
                with open(p, "rb") as fh:
                    out[os.path.relpath(p, root)] = fh.read().count(b"\n")
    return out


def problems(found, limits, limit=LIMIT):
    bad = []
    for rel, n in sorted(found.items()):
        allowed = limits.get(rel)
        if allowed is None and n > limit:
            bad.append("%s is %d lines, past the %d-line limit; split it, or list it in "
                       "tools/file-size-limits.txt with the reason" % (rel, n, limit))
        elif allowed is not None and n > allowed:
            bad.append("%s is %d lines, past its listed %d; it may shrink, not grow"
                       % (rel, n, allowed))
    for rel, allowed in sorted(limits.items()):
        if rel not in found:
            bad.append("%s is listed but does not exist; take it off the list" % rel)
        elif found[rel] <= limit:
            bad.append("%s is %d lines, back under the limit; take it off the list"
                       % (rel, found[rel]))
    return bad


def self_test():
    def run(files, listed):
        with tempfile.TemporaryDirectory() as t:
            for rel, n in files.items():
                p = os.path.join(t, rel)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                open(p, "w").write("x\n" * n)
            return problems(sizes(t), listed, limit=10)

    a = "crates/a/src/main.rs"
    cases = [
        ("small and unlisted", {a: 10}, {}, 0),
        ("big and unlisted", {a: 11}, {}, 1),
        ("big, listed, at its number", {a: 20}, {a: 20}, 0),
        ("big, listed, grown", {a: 21}, {a: 20}, 1),
        ("listed, back under the limit", {a: 10}, {a: 20}, 1),
        ("listed, gone", {}, {a: 20}, 1),
        ("under target/ is not ours", {"crates/target/x.rs": 99}, {}, 0),
    ]
    ok = True
    for name, files, listed, want in cases:
        got = len(run(files, listed))
        if got != want:
            print("FAIL %s: %d problems, wanted %d" % (name, got, want))
            ok = False
    print("self-test %s (%d cases)" % ("ok" if ok else "FAILED", len(cases)))
    return ok


def main():
    if "--self-test" in sys.argv[1:]:
        sys.exit(0 if self_test() else 1)
    limits = read_limits(os.path.join(ROOT, "tools", "file-size-limits.txt"))
    bad = problems(sizes(ROOT), limits)
    for b in bad:
        print("    file size: " + b, file=sys.stderr)
    if bad:
        sys.exit(1)
    print("    file size: no Rust file past %d lines but the %d listed, none of them grown"
          % (LIMIT, len(limits)))


if __name__ == "__main__":
    main()
