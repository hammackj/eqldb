"""Which UI skin the client is set to.

Shared by the two icon extractors, because the mistake it prevents was made in
both and fixing one would have left the other. `extract-spell-icons.py`
defaulted to `default` and so did `extract-item-icons.py`; this install runs
`default_modern`, and between them that was 97% of spell icons and 67% of item
icons rendered in art the player never sees.
"""

import pathlib
import sys


def _who():
    """Whichever extractor called, so the line names the right one."""
    return pathlib.Path(sys.argv[0]).stem or "uiskin"


def skin_in_use(gamedir):
    """Which UI skin the client is actually set to.

    Asked rather than assumed. The sheets used to be taken from `default`
    because that is the directory name anybody would reach for, and this
    install runs `default_modern` — so nine of the sixty-three spell sheets
    were the wrong artwork, and every spell whose icon sits on one of them was
    drawn in a skin the player does not use.

    The setting lives in the per-character `UI_<name>_<layout>.ini`, not in
    `eqclient.ini`, and there is one per character and layout. `defaults.ini`
    says `Default` and is the shipped default rather than the choice.

    Where the characters disagree the most common wins and the rest are named,
    because the sheets are one directory and cannot be both — but a silent
    pick would be the same mistake in a new place.
    """
    import collections
    votes = collections.Counter()
    for ini in sorted(pathlib.Path(gamedir).glob("UI_*.ini")):
        try:
            for line in ini.read_text(errors="replace").splitlines():
                if line.lower().startswith("uiskin="):
                    votes[line.split("=", 1)[1].strip()] += 1
                    break
        except OSError:
            continue
    if not votes:
        print(f"{_who()}: no UI_*.ini names a skin; using 'default'",
              file=sys.stderr)
        return "default"
    best, n = votes.most_common(1)[0]
    if len(votes) > 1:
        others = ", ".join(f"{k} ({v})" for k, v in votes.most_common()[1:])
        print(f"{_who()}: characters disagree about the skin — "
              f"using {best} ({n}), leaving out {others}", file=sys.stderr)
    else:
        print(f"{_who()}: the client is set to {best}", file=sys.stderr)
    return best
