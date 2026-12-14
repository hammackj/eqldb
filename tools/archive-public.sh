#!/bin/sh
# Build the public archive as a fresh one-commit repository.
#
#   tools/archive-public.sh DEST
#
# The full history stays private. The public repository is one commit of
# HEAD's tree, less what is not published:
#
#   snapshots/               the client's own files, copied before and after
#                            each patch. Daybreak's executables and text, not
#                            ours to redistribute; the scripts that took them
#                            (tools/snapshot-client.py and friends) stay.
#   .git-blame-ignore-revs   names commits that will not exist there.
#
# Then it checks the result: no real player name (from the gitignored
# deploy/archive-names.json, case-insensitively, `_` not counting as part of a
# name), no address outside the documentation ranges, no home directory, and
# no mention of the assistant that wrote much of it beyond the README's note.
# A hit fails the run and leaves DEST for inspection.
#
# It does not push. DEST is a repository with no remote.
set -eu

[ $# -eq 1 ] || { sed -n '2,3p' "$0" >&2; exit 2; }
dest=$1
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"

if [ -e "$dest" ] && [ -n "$(ls -A "$dest" 2>/dev/null)" ]; then
	echo "archive-public: $dest exists and is not empty" >&2
	exit 1
fi
[ -z "$(git status --porcelain --untracked-files=no -- . ':!assets/item-ids.json')" ] || {
	echo "archive-public: commit first; the archive is HEAD, not the working tree" >&2
	exit 1
}

mkdir -p "$dest"
git archive --format=tar HEAD -- . ':!snapshots' ':!.git-blame-ignore-revs' | tar -x -C "$dest"
echo "==> $(cd "$dest" && find . -type f | wc -l) files from $(git rev-parse --short HEAD)"

# The code, tests and assets still name the author's own characters (log
# file names, fixtures, screenshot evidence). Pseudonymise them here with the
# same map and case rules as tools/archive-dump.py, so the private tree keeps
# working names. data/ is skipped: the dump already wrote it pseudonymised,
# and MANIFEST.json holds its hashes. Amerzel is skipped: what remains of
# that name is a citation of eql-info, kept by decision.
python3 - "$dest" "$here/deploy/archive-names.json" <<'PY'
import json, re, sys
from pathlib import Path

dest, names = Path(sys.argv[1]), json.loads(Path(sys.argv[2]).read_text())["names"]
names = {k: v for k, v in names.items() if k.lower() != "amerzel"}
pat = re.compile(
    r"(?<![A-Za-z0-9])(" + "|".join(re.escape(n) for n in sorted(names, key=len, reverse=True)) + r")(?![A-Za-z0-9])",
    re.I,
)
folded = {n.lower(): p for n, p in names.items()}


def sub(m):
    found, new = m.group(1), folded[m.group(1).lower()]
    return new.lower() if found.islower() else new.upper() if found.isupper() else new


files = hits = 0
for p in sorted(dest.rglob("*")):
    rel = p.relative_to(dest)
    if not p.is_file() or rel.parts[0] == "data" or str(rel) == "tools/archive-public.sh":
        continue
    try:
        text = p.read_text(encoding="utf-8")
    except (UnicodeDecodeError, OSError):
        continue
    new, n = pat.subn(sub, text)
    if n:
        p.write_text(new, encoding="utf-8")
        files, hits = files + 1, hits + n
print(f"==> pseudonymised {hits:,} name(s) in {files} file(s) outside data/")
PY

python3 - "$dest" "$here/deploy/archive-names.json" <<'PY'
import json, re, sys
from pathlib import Path

dest, names = Path(sys.argv[1]), json.loads(Path(sys.argv[2]).read_text())["names"]
# Credits to Amerzel's eql-info are kept by decision; they are a citation of
# a public resource, not a contributor's name in the data.
credit = re.compile(r"Amerzel'?s? eql-info|eql-info.{0,40}Amerzel", re.I)
name = re.compile(
    r"(?<![A-Za-z0-9])(" + "|".join(re.escape(n) for n in sorted(names, key=len, reverse=True)) + r")(?![A-Za-z0-9])",
    re.I,
)
ip = re.compile(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\d.])")
doc_ip = re.compile(r"^(127\.|0\.0\.0\.0$|192\.0\.2\.|198\.51\.100\.|203\.0\.113\.|1\.2\.3\.4$)")
home = re.compile(r"/home/(?!somebody\b|u/|p/|you/|user/)[a-z]|/mnt/Games|/Users/[A-Za-z]")
bot = re.compile(r"\bclaude|\banthropic\b", re.I)

bad = []
for p in sorted(dest.rglob("*")):
    if not p.is_file():
        continue
    rel = p.relative_to(dest)
    # This script, which has to spell out what it looks for, and SVG path
    # data, where four dotted numbers in a row are coordinates.
    if str(rel) == "tools/archive-public.sh":
        continue
    try:
        text = p.read_text(encoding="utf-8")
    except (UnicodeDecodeError, OSError):
        continue
    for n, line in enumerate(text.splitlines(), 1):
        for m in name.finditer(line):
            if m.group(1).lower() == "amerzel" and credit.search(line):
                continue
            if m.group(1).lower() == "amerzel" and str(rel).startswith(("tools/import-spells.py", "crates/eqldb-core/src/spells.rs")):
                continue
            bad.append(f"{rel}:{n}: player name {m.group(1)}")
        for m in ip.finditer(line if 'const GITHUB: &str = "M' not in line else ""):
            a = m.group(0)
            if all(0 <= int(x) <= 255 for x in m.groups()) and not doc_ip.match(a):
                bad.append(f"{rel}:{n}: address {a}")
        if home.search(line):
            bad.append(f"{rel}:{n}: home directory")
        if bot.search(line) and str(rel) != "README.md":
            bad.append(f"{rel}:{n}: {bot.search(line).group(0)}")
if bad:
    print("archive-public: the tree is not clean:", file=sys.stderr)
    for b in bad[:200]:
        print("  " + b, file=sys.stderr)
    if len(bad) > 200:
        print(f"  ... and {len(bad) - 200} more", file=sys.stderr)
    sys.exit(1)
print("==> no player names, addresses, home directories or assistant mentions")
PY

cd "$dest"
git init -q -b main
git add -A
git -c commit.gpgsign=false commit -q -m "eqldb, archived

The code and data of eqldb.hammackj.com, an EverQuest Legends database,
as it stood when the site was retired. See README.md."
echo "==> $(git rev-parse --short HEAD) in $dest: one commit, no remote"
