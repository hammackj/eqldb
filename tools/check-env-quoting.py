#!/usr/bin/env python3
"""A credential with shell metacharacters survives the env files the deploy
scripts write and then source (EQLDB-325).

Each script splits a database URL into PG* lines with a small python block,
and writes EQLDB_* lines with printf. Both were unquoted, so a password with
a space, `$`, a quote or `;` was parsed -- or run -- by the shell that
sourced the file. This lifts the real python blocks and the real `shq`
function out of each script, feeds them an awkward URL through the
environment, sources the result with `sh`, and requires every value back
exactly. Nothing is run against a server.
"""
import os
import pathlib
import re
import subprocess
import sys
import urllib.parse as u

ROOT = pathlib.Path(__file__).resolve().parent.parent
PASSWORD = "it's a $HOME `id` \"x\";echo PWNED"
USER = "eq ldb"
URL = (f"postgres://{u.quote(USER, safe='')}:{u.quote(PASSWORD, safe='')}"
       "@db.example:6543/eqldb?sslmode=require&x=1")
WANT_PG = {"PGHOST": "db.example", "PGPORT": "6543", "PGUSER": USER,
           "PGPASSWORD": PASSWORD, "PGDATABASE": "eqldb"}


def source(text: str, names) -> dict:
    script = "set -a\n" + text + "\n" + "".join(
        f'printf "%s\\0" "${n}"\n' for n in names)
    p = subprocess.run(["sh", "-c", script], capture_output=True)
    if p.returncode:
        # The shell could not even read it, which is the failure being looked for.
        return {"sh": p.stderr.decode(errors="replace").strip()[:120]}
    vals = p.stdout.decode().split("\0")[:-1]
    return dict(zip(names, vals))


def splitters(src: str):
    # The python that turns a URL into PG* lines, wherever it is written.
    for m in re.finditer(r"import os, shlex, urllib\.parse as u\n(.*?)(?:\nPY\n|'\n|'$)",
                         src, re.S):
        yield "import os, shlex, urllib.parse as u\n" + m.group(1)


def main() -> int:
    bad, seen = [], 0
    for name in ("pg-backup.sh", "pg-copy.sh", "worker.sh"):
        src = (ROOT / "deploy" / name).read_text()
        found = list(splitters(src))
        if not found:
            bad.append(f"{name}: no URL splitter that imports shlex")
        for code in found:
            seen += 1
            text = subprocess.run([sys.executable, "-c", code], capture_output=True,
                                  text=True, check=True,
                                  env=dict(os.environ, EQLDB_URL=URL)).stdout
            got = source(text, list(WANT_PG))
            if got != WANT_PG:
                bad.append(f"{name}: the PG* lines read back as {got}")
    for name in ("pg-copy.sh", "worker.sh", "deploy.sh"):
        src = (ROOT / "deploy" / name).read_text()
        m = re.search(r"^shq\(\) \{.*\}$", src, re.M)
        if not m:
            bad.append(f"{name}: no shq")
            continue
        for v in (URL, PASSWORD, "game"):
            line = subprocess.run(
                ["bash", "-c", m.group(0) + "\nprintf 'V=%s\\n' \"$(shq \"$VAL\")\""],
                capture_output=True, text=True, check=True,
                env=dict(os.environ, VAL=v)).stdout
            if source(line, ["V"]) != {"V": v}:
                bad.append(f"{name}: shq does not round-trip {v!r}: {line.strip()}")
        raw = re.findall(r"""^.*printf '[A-Z_]+=%s\\n' "\$[^(].*$""", src, re.M)
        raw = [r for r in raw if ">\"$dbenv\"" not in r]
        if raw:
            bad.append(f"{name}: an env line is written unquoted: {raw[0].strip()}")
    if seen < 3:
        bad.append(f"only {seen} URL splitter(s) found; expected one in each of three scripts")
    if bad:
        for b in bad:
            print(f"env quoting: {b}", file=sys.stderr)
        return 1
    print(f"    env quoting: {seen} URL splitter(s) and 3 shq round-trip a hostile credential")
    return 0


if __name__ == "__main__":
    sys.exit(main())
