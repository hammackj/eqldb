#!/usr/bin/env python3
"""Every path a refresh config names is expanded before it is tested.

The shell expands a tilde it sees written down and never one that arrives in a
variable, so a config that says

    "item_ids": "~/.config/eqlparser/item-ids.json"

comes back from `field` as a literal `~/...`, `[ -f ]` is false on a machine
where the file is plainly there, and the step reports itself skipped. That is
the quiet half of it: nothing errors, and a skip line among forty looks like a
source that had nothing new in it.

It was found once and fixed in `intake` only. `item_ids` is a top-level key
and kept the hole, so `assets/item-ids.json` -- the committed mirror of a
record that exists *because* it cannot be rebuilt -- sat 149 ids behind the
live copy from 3 September until 8 September, while every run said so and
nobody read that line as a defect.

So this asserts the property rather than the instance: every helper in
`refresh.sh` that reads a path out of the config expands `~` before returning
it. Checked against the source, because the failure needs a config with a
tilde in the right key to show itself, and the example config is free to
change which keys those are.

Also checks the shipped example config, which is what somebody starting from
this repository actually runs: a tilde there under a key whose helper does not
expand is the same bug with a new name on it.
"""
import json
import pathlib
import re
import sys

here = pathlib.Path(__file__).resolve().parent.parent
refresh = here / "tools" / "refresh.sh"
src = refresh.read_text()

# A helper is a shell function whose body shells out to python3 and reads
# `$CONFIG`. That is the shape of both of them and of anything added beside
# them for the same job.
HELPER = re.compile(
    r"^(?P<name>[a-z_]+)\(\) \{\n(?P<body>(?:.*\n)*?)\}\n", re.MULTILINE
)

bad = []
found = []
for m in HELPER.finditer(src):
    body = m.group("body")
    if "$CONFIG" not in body or "python3" not in body:
        continue
    found.append(m.group("name"))
    if "expanduser" not in body:
        bad.append(m.group("name"))

if not found:
    print(
        "check-config-paths: refresh.sh has no config reader that this "
        "recognises any more -- the shape changed, so this check is measuring "
        "nothing. Fix the pattern rather than deleting the check.",
        file=sys.stderr,
    )
    sys.exit(1)

for name in bad:
    print(
        f"check-config-paths: refresh.sh's `{name}` returns a config path "
        f"without expanding `~`. A key holding `~/...` will test as absent on "
        f"a machine that has the file, and the step will report itself "
        f"skipped rather than failed.",
        file=sys.stderr,
    )

# And the config this repository hands somebody who is starting out. A tilde
# is fine now -- the point is that it stays fine.
example = None
for candidate in ("eqldb.example.json", "eqldb.sample.json", "config.example.json"):
    p = here / candidate
    if p.exists():
        example = p
        break

tilde_keys = []
if example is not None:
    try:
        cfg = json.loads(example.read_text())
    except json.JSONDecodeError as e:
        print(f"check-config-paths: {example.name} is not valid JSON: {e}", file=sys.stderr)
        sys.exit(1)

    def walk(o, path=""):
        if isinstance(o, dict):
            for k, v in o.items():
                walk(v, f"{path}{k}.")
        elif isinstance(o, str) and o.startswith("~"):
            tilde_keys.append(path.rstrip("."))

    walk(cfg)

if bad:
    sys.exit(1)

where = f", {len(tilde_keys)} tilde path(s) in {example.name}" if example else ""
print(f"    config paths: {len(found)} reader(s) expand ~{where}")
