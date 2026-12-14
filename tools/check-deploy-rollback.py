#!/usr/bin/env python3
"""Run deploy.sh's snapshot and rollback blocks against a scratch tree.

EQLDB-314: a deploy whose new build did not answer left it in place and
exited. deploy.sh now keeps the running binaries, unit and env file in
rollback/ before replacing them, and puts them back when the health check
fails. Neither block can be rehearsed on a server without taking a site
down, so both are cut out of deploy.sh as they are and run here with `ssh`
as a local shell and `systemctl` as a recorder.

Also checks the schema step runs before anything reaches the live tree.

Scratch files only.
"""
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
SH = (ROOT / "deploy/deploy.sh").read_text()


def block(start, end):
    i = SH.index(start)
    j = SH.index(end, i) + len(end)
    return SH[i:j]


SNAPSHOT = block('if [ -z "$dry" ]; then\n\tssh "$DEPLOY_HOST" bash -euo pipefail <<EOF\ncd $DEPLOY_DIR\nrm -rf rollback.next',
                 "\nEOF\nfi\n")
ROLLBACK = block('if ! ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF\ncd $DEPLOY_DIR\n[ -f rollback/eqldb-web ]',
                 'the site is down until fixed by hand." >&2\n\texit 1\nfi\n')


def run(t, script):
    env = dict(os.environ, HOME=str(t / "home"), PATH=f"{t / 'shim'}:{os.environ['PATH']}")
    prelude = f"""set -euo pipefail
ssh() {{ shift; "$@"; }}
dry=""
DEPLOY_HOST=box
DEPLOY_DIR={t / 'site'}
worker_bins="eqldb-worker"
"""
    return subprocess.run(["bash", "-c", prelude + script], env=env, capture_output=True, text=True)


def main():
    fails = []
    with tempfile.TemporaryDirectory() as d:
        t = pathlib.Path(d)
        site, unit_dir, shim = t / "site", t / "home/.config/systemd/user", t / "shim"
        for p in (site / "bin", unit_dir, shim):
            p.mkdir(parents=True)
        (shim / "systemctl").write_text(f"#!/bin/sh\necho \"$*\" >> {t / 'systemctl.log'}\n")
        (shim / "systemctl").chmod(0o755)
        for b in ("eqldb-web", "eqldb-ingest", "eqldb-worker"):
            (site / "bin" / b).write_text(f"old {b}")
        (site / "eqldb.db.env").write_text("old env")
        (site / "eqldb.db.env").chmod(0o600)
        (unit_dir / "eqldb.service").write_text("old unit")

        r = run(t, SNAPSHOT)
        if r.returncode != 0:
            fails.append(f"the snapshot failed: {r.stderr}")
        # The deploy then replaces all of it.
        for b in ("eqldb-web", "eqldb-ingest", "eqldb-worker"):
            (site / "bin" / b).write_text(f"new {b}")
        (site / "eqldb.db.env").write_text("new env")
        (unit_dir / "eqldb.service").write_text("new unit")

        r = run(t, ROLLBACK)
        if r.returncode != 0:
            fails.append(f"the rollback failed: {r.stderr}")
        for b in ("eqldb-web", "eqldb-ingest", "eqldb-worker"):
            got = (site / "bin" / b).read_text()
            if got != f"old {b}":
                fails.append(f"bin/{b} is {got!r} after the rollback")
        if (site / "eqldb.db.env").read_text() != "old env":
            fails.append("the env file was not restored")
        if (site / "eqldb.db.env").stat().st_mode & 0o777 != 0o600:
            fails.append("the restored env file is not 0600")
        if (unit_dir / "eqldb.service").read_text() != "old unit":
            fails.append("the unit was not restored")
        log = (t / "systemctl.log").read_text() if (t / "systemctl.log").exists() else ""
        if "--user daemon-reload" not in log or "--user restart eqldb.service" not in log:
            fails.append(f"systemd was not reloaded and restarted: {log!r}")

        # No rollback/ at all: refused, not a restart of whatever is there.
        import shutil
        shutil.rmtree(site / "rollback")
        r = run(t, ROLLBACK)
        if r.returncode == 0:
            fails.append("a rollback with nothing to restore from succeeded")

    # The schema step runs before the assets, the unit and the env file.
    schema = SH.index("==> schema: the steps the new eqldb-ingest carries")
    for later in ('rsync -avz --progress $dry assets/items/', '"$DEPLOY_HOST:$DEPLOY_DIR/eqldb.db.env"',
                  '"$DEPLOY_HOST:.config/systemd/user/eqldb.service"'):
        if SH.index(later) < schema:
            fails.append(f"{later} reaches the live tree before the schema is checked")
    if SH.index("cd $DEPLOY_DIR\nrm -rf rollback.next") > SH.index('"$DEPLOY_HOST:$DEPLOY_DIR/eqldb.db.env"'):
        fails.append("the snapshot is taken after the env file is replaced")

    for f in fails:
        print("check-deploy-rollback:", f, file=sys.stderr)
    if fails:
        return 1
    print("deploy rollback: snapshot and restore round-trip; schema before the live tree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
