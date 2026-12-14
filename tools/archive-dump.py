#!/usr/bin/env python3
"""Dump the site's database into data/ as CSV, for the public archive.

    tools/archive-dump.py                 # production, per deploy/deploy.env
    tools/archive-dump.py --env FILE      # another deployment
    tools/archive-dump.py --check         # re-scan data/ for real names only

eqldb.hammackj.com is being retired, and this repository is what it leaves
behind. Every table in the `game` schema is written to data/game/<table>.csv,
plus the editorial tables from `site` that say what was released and who
wrote what (content, marks, flags, icon picks and suggestions) to data/site/.
tools/archive-load.sh puts them back into a PostgreSQL database that the web
server can run on.

# What is left out

The rest of `site`: accounts, password hashes, sessions, upload decisions,
the ingest log and site_meta. They are the running site's own state, and
the first three are credentials. The editorial tables name their editor by
account id; those become names (see `Deciders`).

# Names

Other players' names are pseudonymised, in every column and inside every
string: contributor names, character names, and log file names such as
`eqlog_<name>_<server>`, which a word-boundary search misses because `_` is
a word character. The map is deploy/archive-names.json, which is gitignored
because it is a list of the real names. A run fails if any real name
survives the rewrite, matched case-insensitively and bounded only by
letters and digits, so `Default` is not a hit and `eqlog_name_x` is.

# Shape

Rows are ordered by their text, so a re-dump of unchanged data is
byte-identical and a changed one diffs as the rows that changed. A file over
50 MB is gzipped: GitHub warns at 50 and refuses at 100, and `spells` is
the one table that big. data/MANIFEST.json records each table's file, row
count and sha256, and the run checks every count against the database's own.

The credential travels as a 0600 file deleted on first read, never on argv.
"""

import argparse
import csv
import gzip
import hashlib
import io
import json
import os
import re
import shlex
import subprocess
import sys
import tarfile
import tempfile
import urllib.parse
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "data"
NAMES = ROOT / "deploy" / "archive-names.json"
SITE_TABLES = ["content", "marks", "flags", "icon_picks", "icon_suggestions"]
GZIP_OVER = 50 * 1024 * 1024

csv.field_size_limit(sys.maxsize)


def die(msg):
    print(f"archive-dump: {msg}", file=sys.stderr)
    sys.exit(1)


def load_env(path):
    """The deployment's settings, read the way the deploy scripts read them."""
    out = subprocess.run(
        ["bash", "-c", 'set -a; . "$1"; set +a; env -0', "_", str(path)],
        check=True,
        capture_output=True,
    ).stdout
    env = dict(kv.split("=", 1) for kv in out.decode().split("\0") if "=" in kv)
    for k in ("DEPLOY_HOST", "DEPLOY_DB", "DEPLOY_PG_SCHEMA"):
        if not env.get(k):
            die(f"{path} sets no {k}")
    return env


def name_rules():
    if not NAMES.exists():
        die(f"{NAMES} is missing: it maps each real name to its pseudonym")
    names = json.loads(NAMES.read_text())["names"]
    # Longest first, so a name is replaced before a shorter one inside it.
    order = sorted(names, key=len, reverse=True)
    pat = re.compile(
        r"(?<![A-Za-z0-9])(" + "|".join(re.escape(n) for n in order) + r")(?![A-Za-z0-9])",
        re.IGNORECASE,
    )
    folded = {n.lower(): p for n, p in names.items()}

    def sub(m):
        found = m.group(1)
        new = folded[found.lower()]
        if found.islower():
            return new.lower()
        if found.isupper():
            return new.upper()
        return new

    return pat, sub


REMOTE = r"""
set -e
set -a; . "$ENVF"; set +a; rm -f "$ENVF"
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
mkdir "$d/game" "$d/site"
psql -v ON_ERROR_STOP=1 -tAc "SELECT table_name FROM information_schema.tables
    WHERE table_schema = '$G' AND table_type = 'BASE TABLE' ORDER BY 1" > "$d/game.list"
for t in $(cat "$d/game.list"); do
    psql -v ON_ERROR_STOP=1 -q -c "\copy (SELECT * FROM $G.\"$t\" r ORDER BY r::text COLLATE \"C\") TO '$d/game/$t.csv' CSV HEADER NULL '\\N'"
    printf 'game,%s,%s\n' "$t" "$(psql -tAc "SELECT count(*) FROM $G.\"$t\"")" >> "$d/counts.csv"
done
for t in $SITE; do
    psql -v ON_ERROR_STOP=1 -q -c "\copy (SELECT * FROM site.\"$t\" r ORDER BY r::text COLLATE \"C\") TO '$d/site/$t.csv' CSV HEADER NULL '\\N'"
    printf 'site,%s,%s\n' "$t" "$(psql -tAc "SELECT count(*) FROM site.\"$t\"")" >> "$d/counts.csv"
done
psql -v ON_ERROR_STOP=1 -q -c "\copy (SELECT id, display_name FROM site.accounts) TO '$d/accounts.csv' CSV HEADER"
tar cz -C "$d" game site counts.csv accounts.csv
"""


def fetch(env, into):
    url = urllib.parse.urlparse(env["DEPLOY_DB"])
    cred = (
        f"PGHOST={shlex.quote(url.hostname or '127.0.0.1')}\n"
        f"PGPORT={shlex.quote(str(url.port or 5432))}\n"
        f"PGUSER={shlex.quote(urllib.parse.unquote(url.username or ''))}\n"
        f"PGPASSWORD={shlex.quote(urllib.parse.unquote(url.password or ''))}\n"
        f"PGDATABASE={shlex.quote(url.path.lstrip('/'))}\n"
    )
    host = env["DEPLOY_HOST"]
    remote_env = "/tmp/eqldb-archive.env"
    fd, local = tempfile.mkstemp(suffix=".env")
    try:
        os.fchmod(fd, 0o600)
        os.write(fd, cred.encode())
        os.close(fd)
        subprocess.run(["rsync", "-az", "--chmod=F600", local, f"{host}:{remote_env}"], check=True)
    finally:
        os.unlink(local)
    script = (
        f"ENVF={remote_env}; G={shlex.quote(env['DEPLOY_PG_SCHEMA'])}; "
        f"SITE={shlex.quote(' '.join(SITE_TABLES))}\n{REMOTE}"
    )
    print(f"==> dumping {env['DEPLOY_PG_SCHEMA']} and the site tables on {host}")
    tgz = subprocess.run(["ssh", host, "sh -s"], input=script.encode(), capture_output=True)
    if tgz.returncode != 0:
        die("the remote dump failed:\n" + tgz.stderr.decode())
    with tarfile.open(fileobj=io.BytesIO(tgz.stdout), mode="r:gz") as tar:
        tar.extractall(into, filter="data")


def rewrite(src, pat, sub, scrub=None):
    """The CSV with every real name replaced and the table's scrub applied.

    Returns the new body, the rows read and the rows kept. NULL is written
    as `\\N` (see the module notes), so a csv round trip keeps NULL and the
    empty string apart; with PostgreSQL's default, both came back as '' and
    the first load failed on a NOT NULL column.
    """
    text = pat.sub(sub, Path(src).read_text(encoding="utf-8"))
    rows = list(csv.reader(io.StringIO(text, newline="")))
    head, body = rows[0], rows[1:]
    kept = scrub(head, body) if scrub else body
    out = io.StringIO()
    w = csv.writer(out, lineterminator="\n")
    w.writerow(head)
    w.writerows(kept)
    return out.getvalue().encode("utf-8"), len(body), len(kept)


# A player's pet, mount, familiar or warder, considered or killed as if it
# were a creature: `Noclin`s Pet`, `Pons's mount`. The owner is a player.
PET = re.compile(r"^[A-Za-z]+[`']s (pet|mount|familiar|warder)$", re.I)


class Deciders:
    """An editorial row's account id becomes the account's name.

    `decider_id` and `author_id` are keys into site.accounts, which is not
    published. The ids are not credentials, but they are account keys, and
    a name says more. The author keeps their name; any other account is
    "editor". The account list is read for this and not written anywhere.
    """

    def __init__(self, accounts_csv, keep=("hammackj",)):
        r = list(csv.DictReader(io.StringIO(accounts_csv, newline="")))
        self.name = {x["id"]: (x["display_name"] if x["display_name"] in keep else "editor") for x in r}

    def __call__(self, head, body):
        cols = [i for i, h in enumerate(head) if h in ("decider_id", "author_id")]
        for row in body:
            for i in cols:
                if row[i] not in ("", "\\N"):
                    row[i] = self.name.get(row[i], "editor")
        return body


def drop_pets(head, body):
    return [r for r in body if not any(PET.match(v) for v in r)]


# "Hail, Voidling" is a player hailing somebody. An NPC greets with "Hail
# and well met", never "Hail," and a name, so one such line marks a player
# even if they also chatted: "got a group about to start" outlived the
# three-word rule.
HAIL = re.compile(r"^\s*hail,\s", re.I)


def hailish(text):
    t = text.strip()
    return t.lower().startswith("hail") or len(t.split()) <= 3


class Dialogue:
    """Quest dialogue read from logs keeps the contributor and the NPCs only.

    A Sky or task record's dialogue is the log verbatim, so it holds every
    player who hailed the same NPC in earshot, and the NPC's answers to them
    by name. Kept: the contributor's own lines, relabelled "You" as the
    hand-written quests have them, and NPC lines within ten seconds after
    one, which is the NPC answering them. Dropped: every other speaker, and
    any kept line that still names one of those speakers. A speaker counts
    as a player when every line it says, across every quest, is a hail or a
    keyword of three words or fewer, or when it ever hails somebody by name;
    NPCs make speeches. The hand-written
    quests (`source` = manual) were curated when they were written and are
    left alone.
    """

    WINDOW = 10

    def __init__(self, quests_csv, logs_csv, npcs=()):
        def rows(path):
            r = list(csv.reader(io.StringIO(path, newline="")))
            return [dict(zip(r[0], x)) for x in r[1:]]

        self.own = {}
        for r in rows(logs_csv):
            self.own.setdefault(r["contributor"], {r["contributor"]}).add(r["character"])
        everyone = set().union(*self.own.values()) if self.own else set()
        said, where = {}, {}
        self.npcs = {n.lower() for n in npcs}
        for q in rows(quests_csv):
            self.npcs.add(q["giver"].lower())
            if q["source"] == "manual" or q["dialogue"] in ("", "\\N"):
                continue
            for l in json.loads(q["dialogue"]):
                said.setdefault(l["speaker"], []).append(l["text"])
                where.setdefault(l["speaker"], set()).add(q["name"])
        # Somebody the site knows as a creature or a quest giver, or who
        # speaks in more than one quest, is an NPC. A player passing by
        # shouts once, in one place: "ANYONE need a group?".
        self.known = {s for s in said if s.lower() in self.npcs or len(where[s]) > 1}
        self.players = {
            s for s, lines in said.items()
            if s != "You"
            and (s in everyone or all(hailish(t) for t in lines) or any(HAIL.match(t) for t in lines))
        }
        self.names = re.compile(
            r"(?<![A-Za-z])(" + "|".join(re.escape(n) for n in sorted(self.players, key=len, reverse=True)) + r")(?![A-Za-z])"
        ) if self.players else None
        self.lines_in = self.lines_out = 0

    def filter(self, contributor, lines):
        own = self.own.get(contributor, {contributor})
        kept, last = [], None
        for l in lines:
            self.lines_in += 1
            s, at = l["speaker"], l.get("at")
            if s == "You" or s in own:
                kept.append({**l, "speaker": "You"})
                last = at
            elif s in self.players or s not in self.known:
                continue
            elif last is not None and at is not None and 0 <= at - last <= self.WINDOW:
                kept.append(l)
        kept = [l for l in kept if not (self.names and self.names.search(l["text"]))]
        self.lines_out += len(kept)
        return kept

    def __call__(self, head, body):
        i, src, who = head.index("dialogue"), head.index("source"), head.index("contributor")
        for r in body:
            if r[src] != "manual" and r[i] not in ("", "\\N"):
                r[i] = json.dumps(self.filter(r[who], json.loads(r[i])), ensure_ascii=False)
        return drop_pets(head, body)


# What a key or a password looks like. The run refuses to write data/ if
# any table matches, before anything is written. Game text does not:
# "Secrets of Faydwer" has no `=` after it, and an item called a Token is
# not `token=`.
SECRET_PATTERNS = [
    re.compile(p)
    for p in (
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
        r"\bssh-(rsa|ed25519|dss) AAAA",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bsk-ant-[A-Za-z0-9_-]{10,}",
        r"\bsk-[A-Za-z0-9]{20,}",
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
        r"\bAIza[0-9A-Za-z_-]{30,}",
        r"\bBearer [A-Za-z0-9._~+/-]{20,}",
        r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}",
        r"(?i)\b(api_key|apikey|secret_key|access_token|auth_token|password|passwd|pwd)\s*[:=]",
        r"(?i)postgres(ql)?://[^\s\"',]*:[^\s\"',@]+@",
        r"\$(argon2(id|i|d)?|2[aby]|pbkdf2[-_a-z0-9]*|scrypt|6)\$",
    )
]


def secrets(name, text):
    """Every line of `text` that looks like a credential, as `name:line: pattern`."""
    hits = []
    for n, line in enumerate(text.splitlines(), 1):
        for p in SECRET_PATTERNS:
            if p.search(line):
                hits.append(f"{name}:{n}: {p.pattern}")
    return hits


def survivors(pat, text):
    return sorted({m.group(1) for m in pat.finditer(text)})


def write(dest_dir, table, body):
    dest_dir.mkdir(parents=True, exist_ok=True)
    plain, packed = dest_dir / f"{table}.csv", dest_dir / f"{table}.csv.gz"
    if len(body) > GZIP_OVER:
        plain.unlink(missing_ok=True)
        # mtime=0 and no name, so the same rows give the same bytes.
        with open(packed, "wb") as raw, gzip.GzipFile(
            filename="", mode="wb", fileobj=raw, mtime=0, compresslevel=9
        ) as gz:
            gz.write(body)
        return packed
    packed.unlink(missing_ok=True)
    plain.write_bytes(body)
    return plain


def read_back(path):
    return gzip.decompress(path.read_bytes()) if path.suffix == ".gz" else path.read_bytes()


def check(pat):
    bad = 0
    for p in sorted(DATA.rglob("*.csv*")):
        hits = survivors(pat, read_back(p).decode("utf-8"))
        if hits:
            bad += 1
            print(f"  {p.relative_to(ROOT)}: {', '.join(hits)}")
    return bad


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--env", default=str(ROOT / "deploy" / "deploy.env"))
    ap.add_argument("--check", action="store_true", help="only scan data/ for real names")
    a = ap.parse_args()
    pat, sub = name_rules()
    if a.check:
        leaks = [h for p in sorted(DATA.rglob("*.csv*")) for h in secrets(str(p.relative_to(ROOT)), read_back(p).decode("utf-8"))]
        for h in leaks[:20]:
            print("  " + h)
        n = check(pat) + len(leaks)
        print("no real names or credentials in data/" if n == 0 else f"{n} problem(s): a real name or a credential")
        sys.exit(1 if n else 0)

    env = load_env(a.env)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        fetch(env, tmp)
        counts = {}
        for line in (tmp / "counts.csv").read_text().splitlines():
            schema, table, n = line.split(",")
            counts[(schema, table)] = int(n)

        named = lambda t: pat.sub(sub, (tmp / "game" / f"{t}.csv").read_text(encoding="utf-8"))
        npcs = set()
        for t, col in (("creatures", "name"), ("considers", "name"), ("vendors", "merchant"), ("turnins", "npc")):
            r = list(csv.reader(io.StringIO(named(t), newline="")))
            if col in r[0]:
                i = r[0].index(col)
                npcs.update(x[i] for x in r[1:])
        dialogue = Dialogue(named("quests"), named("logs"), npcs)
        deciders = Deciders((tmp / "accounts.csv").read_text(encoding="utf-8"))

        manifest = {"tables": {}}
        wrong, dropped, bodies = [], [], []
        for (schema, table), want in sorted(counts.items()):
            scrub = (
                dialogue if (schema, table) == ("game", "quests")
                else deciders if schema == "site"
                else drop_pets
            )
            body, rows, kept = rewrite(tmp / schema / f"{table}.csv", pat, sub, scrub)
            if rows != want:
                wrong.append(f"{schema}.{table}: {rows} rows read, {want} in the database")
            if kept != rows:
                dropped.append(f"{schema}.{table}: {rows - kept} player pet/mount row(s)")
            leaks = secrets(f"{schema}/{table}.csv", body.decode("utf-8"))
            if leaks:
                die("refusing to write data/: something looks like a credential:\n  " + "\n  ".join(leaks[:20]))
            bodies.append((schema, table, body, kept))
        for schema, table, body, kept in bodies:
            path = write(DATA / schema, table, body)
            manifest["tables"][f"{schema}.{table}"] = {
                "file": str(path.relative_to(DATA)),
                "rows": kept,
                "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
            }
        # A table dropped since the last dump must not linger.
        listed = {DATA / m["file"] for m in manifest["tables"].values()}
        for p in DATA.rglob("*.csv*"):
            if p not in listed:
                p.unlink()
        (DATA / "MANIFEST.json").write_text(json.dumps(manifest, indent=1, sort_keys=True) + "\n")

    if wrong:
        die("row counts disagree:\n  " + "\n  ".join(wrong))
    for d in dropped:
        print(f"  dropped {d}")
    print(f"  quest dialogue from logs: kept {dialogue.lines_out} of {dialogue.lines_in} lines; "
          f"{len(dialogue.players)} other speakers dropped")
    n = check(pat)
    if n:
        die(f"{n} file(s) still name a player; extend deploy/archive-names.json")
    total = sum(m["rows"] for m in manifest["tables"].values())
    print(f"wrote {len(manifest['tables'])} tables, {total} rows, to {DATA.relative_to(ROOT)}/")


if __name__ == "__main__":
    main()
