#!/usr/bin/env python3
"""Run deploy/pg-backup.sh's two verifiers against fixtures, with the
transport stubbed, and check each verdict.

Nothing here reaches a server. The script is copied into a scratch tree with
a stub deploy.pgtest.env, and `ssh`, `rsync` and `pg_restore` are stubs on
PATH: the `bash` session `--restore` opens on the test box answers with a
fixture of what the far end prints.

What it guards:

  EQLDB-286  a restore that pg_restore says failed -- a failed index, with
             every row count right -- is a failed restore. So is one whose far
             end never reported a status.
  EQLDB-288  a backup whose manifest recorded state.sqlite and which arrived
             without it is incomplete. One whose manifest names no SQLite state
             is PostgreSQL-only and passes.

Each case has its passing twin, so a verifier that refused everything would
fail here as surely as one that passed everything.
"""

import hashlib
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

REPO = pathlib.Path(__file__).resolve().parent.parent
SCRIPT = REPO / "deploy" / "pg-backup.sh"

ROWS = {"game.items": 5, "site.accounts": 2}


def backup(root, *, state):
    """A backup directory. `state` is None (manifest names no SQLite),
    "declared" (manifest names it, file absent) or "present"."""
    d = root / "backups" / f"2026-11-17-00000{len(list((root / 'backups').glob('*')))}"
    d.mkdir(parents=True)
    dump = b"PGDMP fixture"
    (d / "eqldb.dump").write_bytes(dump)
    lines = [
        "eqldb postgres backup fixture",
        "taken from fixture",
        "server 16",
        f"size {len(dump)} bytes",
        f"sha256 {hashlib.sha256(dump).hexdigest()}",
    ]
    if state:
        db = root / "state.sqlite"
        db.unlink(missing_ok=True)
        subprocess.run(
            ["sqlite3", str(db), "CREATE TABLE contributor_tokens(x); INSERT INTO contributor_tokens VALUES (1),(2);"],
            check=True,
        )
        lines.append(f"state_sha256 {hashlib.sha256(db.read_bytes()).hexdigest()}")
        lines.append("sqlite contributor_tokens 2")
        if state == "present":
            shutil.copy(db, d / "state.sqlite")
    lines += ["covered game 1 1", "covered site 1 1"]
    lines += [f"rows {t} {n}" for t, n in ROWS.items()]
    (d / "MANIFEST.txt").write_text("\n".join(lines) + "\n")
    return d


def tree():
    """A scratch copy of the script, its env and stub transport."""
    root = pathlib.Path(tempfile.mkdtemp(prefix="eqldb-pgbackup-check-"))
    (root / "deploy").mkdir()
    (root / "backups").mkdir()
    shutil.copy(SCRIPT, root / "deploy" / "pg-backup.sh")
    (root / "deploy" / "deploy.pgtest.env").write_text("RESTORE_HOST=stub@fixture.invalid\n")
    stubs = root / "bin"
    stubs.mkdir()
    # ssh: the restore session reads its script on stdin and answers with
    # the fixture; every other ssh is a no-op.
    (stubs / "ssh").write_text(
        '#!/bin/sh\nfor a; do [ "$a" = bash ] && { cat >/dev/null; cat "$FAR_END"; exit 0; }; done\nexit 0\n'
    )
    (stubs / "rsync").write_text("#!/bin/sh\nexit 0\n")
    (stubs / "pg_restore").write_text("#!/bin/sh\nexit 0\n")
    for f in stubs.iterdir():
        f.chmod(0o755)
    return root


def run(root, args, far_end=""):
    (root / "far-end.txt").write_text(far_end)
    env = dict(os.environ)
    env.update(
        PATH=f"{root / 'bin'}:{env['PATH']}",
        PG_BACKUP_DIR=str(root / "backups"),
        FAR_END=str(root / "far-end.txt"),
    )
    r = subprocess.run(
        ["bash", str(root / "deploy" / "pg-backup.sh"), *args],
        capture_output=True, text=True, env=env, cwd=root,
    )
    return r.returncode, r.stdout + r.stderr


def far_end(status, errors=()):
    out = [] if status is None else [f"STATUS {status}"]
    out.append(f"ERRORS {len(errors)}")
    out += [f"ERR {e}" for e in errors]
    out += [f"ROW {t} {n}" for t, n in ROWS.items()]
    return "\n".join(out) + "\n"


CASES = [
    # name, state, mode, far end, expected exit
    ("restore: index failed, counts match", "present", "restore",
     far_end(1, ["pg_restore: error: could not execute query: ERROR: could not create unique index"]), 1),
    ("restore: no status reported", "present", "restore", far_end(None), 1),
    ("restore: clean, counts match", "present", "restore", far_end(0), 0),
    ("check: state declared, file missing", "declared", "check", "", 1),
    ("check: no state declared", None, "check", "", 0),
    ("check: state declared and present", "present", "check", "", 0),
]


def main():
    wrong = []
    for name, state, mode, far, want in CASES:
        root = tree()
        try:
            d = backup(root, state=state)
            args = ["--check"] if mode == "check" else ["--restore", str(d)]
            got, out = run(root, args, far)
            if got != want:
                wrong.append(f"{name}: exit {got}, expected {want}\n" +
                             "\n".join("        " + l for l in out.strip().splitlines()[-6:]))
        finally:
            shutil.rmtree(root, ignore_errors=True)
    if wrong:
        print("check-pg-backup: the backup verifier gave the wrong verdict:", file=sys.stderr)
        for w in wrong:
            print(f"    {w}", file=sys.stderr)
        return 1
    print(f"    pg backup: {len(CASES)} verifier verdicts right, failed restores and missing state refused")
    return 0


if __name__ == "__main__":
    sys.exit(main())
