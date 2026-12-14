#!/usr/bin/env python3
"""Import a patch diff over a row that already records spell changes.

EQLDB-318: a differ run that could not compare spells exited 0 with no
spells section, and import-patches.py read the absence as "no spells
changed", replacing a row that had them. Now a diff naming a section in
`not_compared` is refused and leaves the file as it was, and a diff that
simply does not carry a section (`--files-only`) keeps what the row held.
A successful comparison that found nothing still writes nothing.

Scratch files only.
"""
import json
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
LABEL = "2026-12-08-post-patch"
CHANGED = [{"id": 1, "name": "Minor Healing", "changes": [{"field": "mana", "said": "10 -> 12"}]}]


def run(t, diff):
    out = t / "patches.json"
    out.write_text(json.dumps({"patches": [{"label": LABEL, "date": LABEL[:10], "previous": "x",
                                            "spells_changed": CHANGED, "spells_added": [],
                                            "spells_removed": []}]}))
    before = out.read_text()
    d = t / "diff.json"
    d.write_text(json.dumps(diff))
    p = subprocess.run([sys.executable, str(ROOT / "tools/import-patches.py"), str(d),
                        "-o", str(out)], capture_output=True, text=True)
    rows = json.loads(out.read_text()).get("patches") or []
    row = next((r for r in rows if r.get("label") == LABEL), {})
    return p.returncode, out.read_text() == before, row, p.stdout + p.stderr


def main() -> int:
    base = {"old": "2026-12-01-post-patch", "new": LABEL,
            "files": {"added": [], "removed": [], "changed": ["spells_us.txt"]}}
    bad = []
    with tempfile.TemporaryDirectory(prefix="eqldb-patch-check-") as t:
        t = pathlib.Path(t)
        code, same, _, out = run(t, {**base, "not_compared": {"spells": "import-spells failed"}})
        if code == 0 or not same:
            bad.append(f"a failed spell comparison was imported (exit {code}, file "
                       f"{'unchanged' if same else 'rewritten'})\n{out}")
        code, _, row, out = run(t, base)
        if code != 0 or row.get("spells_changed") != CHANGED:
            bad.append(f"a diff without a spells section emptied the row's spells "
                       f"(exit {code}): {row.get('spells_changed')}\n{out}")
        code, _, row, out = run(t, {**base, "spells": {"added": [], "removed": [], "changed": []}})
        if code != 0 or row.get("spells_changed"):
            bad.append(f"a comparison that found no changes kept the old ones: "
                       f"{row.get('spells_changed')}\n{out}")
    if bad:
        for b in bad:
            print(f"patch import: {b}", file=sys.stderr)
        return 1
    print("    patch import: a failed comparison is refused; an absent section keeps the row's")
    return 0


if __name__ == "__main__":
    sys.exit(main())
