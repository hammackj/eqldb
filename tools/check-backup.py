#!/usr/bin/env python3
"""Run deploy/backup.sh into a fresh backup root, in a scratch tree.

EQLDB-312: the first backup into an empty BACKUP_DIR found no previous
backup, `grep` returned 1, and `set -euo pipefail` exited before a manifest
was written. EQLDB-313: an upload state holding only bundles read as empty
and was refused. This takes both at once -- a new root, a bundles-only
state -- and requires exit 0 and one manifest. Its twin, a state with
nothing in it at all, must still be refused.

Nothing here reaches a server: the copy has no deploy.env, so no
BACKUP_HOST, and the tree is deleted afterwards.
"""
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def run(rows: bool) -> tuple[int, int, str]:
    t = tempfile.mkdtemp(prefix="eqldb-backup-check-")
    try:
        os.makedirs(f"{t}/deploy")
        os.makedirs(f"{t}/uploads/hammackj/bundles")
        shutil.copy(f"{ROOT}/deploy/backup.sh", f"{t}/deploy/backup.sh")
        c = sqlite3.connect(f"{t}/uploads/state.sqlite")
        for tbl in ("uploaded_logs", "uploaded_shots", "contributor_tokens", "uploaded_bundles"):
            c.execute(f"CREATE TABLE {tbl} (x)")
        if rows:
            c.execute("INSERT INTO uploaded_bundles VALUES (1)")
        c.commit()
        c.close()
        with open(f"{t}/uploads/hammackj/bundles/a.json", "w") as f:
            f.write("{}")
        env = dict(os.environ, BACKUP_DIR=f"{t}/backups", BACKUP_HOST="")
        p = subprocess.run(["bash", f"{t}/deploy/backup.sh"], env=env,
                           capture_output=True, text=True, timeout=120)
        manifests = sum(
            1 for _, _, fs in os.walk(f"{t}/backups") for n in fs if n.startswith("MANIFEST")
        )
        return p.returncode, manifests, p.stdout + p.stderr
    finally:
        shutil.rmtree(t, ignore_errors=True)


def staged() -> str | None:
    """A refused run publishes nothing; its leftover is swept once stale."""
    t = tempfile.mkdtemp(prefix="eqldb-backup-staged-")
    try:
        os.makedirs(f"{t}/deploy")
        os.makedirs(f"{t}/uploads/hammackj/bundles")
        shutil.copy(f"{ROOT}/deploy/backup.sh", f"{t}/deploy/backup.sh")
        c = sqlite3.connect(f"{t}/uploads/state.sqlite")
        for tbl in ("uploaded_logs", "uploaded_shots", "contributor_tokens", "uploaded_bundles"):
            c.execute(f"CREATE TABLE {tbl} (x)")
        c.commit()
        with open(f"{t}/uploads/hammackj/bundles/a.json", "w") as f:
            f.write("{}")
        env = dict(os.environ, BACKUP_DIR=f"{t}/backups", BACKUP_HOST="")
        sh = lambda *a: subprocess.run(["bash", f"{t}/deploy/backup.sh", *a], env=env,
                                       capture_output=True, text=True, timeout=120)
        visible = lambda: sorted(n for n in os.listdir(f"{t}/backups") if not n.startswith("."))
        hidden = lambda: sorted(n for n in os.listdir(f"{t}/backups") if n.startswith("."))

        # Empty state: refused partway, after the snapshot was written.
        if sh().returncode == 0:
            return "the empty state was not refused"
        if visible():
            return f"a refused run left {visible()} looking like a backup"
        if len(hidden()) != 1:
            return f"expected one .partial after a refused run, found {hidden()}"
        if sh("--check").returncode == 0:
            return "--check passed on a directory holding only a partial backup"

        c.execute("INSERT INTO uploaded_bundles VALUES (1)")
        c.commit()
        c.close()
        old = f"{t}/backups/{hidden()[0]}"
        os.utime(old, (0, 0))
        import time
        time.sleep(1.1)  # a new stamp: the name has one-second resolution
        p = sh()
        if p.returncode != 0:
            return f"the second run failed:\n{p.stdout}{p.stderr}"
        if len(visible()) != 1 or hidden():
            return f"after a good run: visible {visible()}, hidden {hidden()}"
        if not os.path.exists(f"{t}/backups/{visible()[0]}/MANIFEST.txt"):
            return "the published backup has no manifest"
        if sh("--check").returncode != 0:
            return "--check failed on the published backup"
        return None
    finally:
        shutil.rmtree(t, ignore_errors=True)


def main() -> int:
    code, manifests, out = run(rows=True)
    if code != 0 or manifests != 1:
        print(f"backup: a first run with a bundles-only state exited {code} with "
              f"{manifests} manifest(s)\n{out}", file=sys.stderr)
        return 1
    code, manifests, out = run(rows=False)
    if code == 0:
        print("backup: an upload state with nothing in it was backed up as if sound",
              file=sys.stderr)
        return 1
    err = staged()
    if err:
        print(f"backup: {err}", file=sys.stderr)
        return 1
    print("    backup: a first run into a fresh root writes its manifest; an empty state is refused")
    print("    backup: a refused run publishes nothing, and its stale .partial is swept")
    return 0


if __name__ == "__main__":
    sys.exit(main())
