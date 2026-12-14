#!/usr/bin/env python3
"""Import the player spell list from eqlwiki.com.

The wiki keeps one page per spell, all of them in `Category:Spells`, organised
underneath into twelve per-class lists. That category is the closest thing
there is to a statement of which spells a EverQuest Legends character can
actually get — the client's own `spells_us.txt` is the modern EverQuest file
and says nothing about which of its 73,963 entries this server uses.

This makes one API request per 500 members, four in all, and writes their
names. It does no matching: `eqldb-ingest --wiki-spells` does that against the
database, so the rules for turning a name into a spell — exact first, then a
punctuation-insensitive key and only where it is unambiguous — stay in the one
place that already implements them rather than being written a second time
here in Python and left to drift.

Output is committed, like `tools/import-aa.py`'s. It is somebody else's page,
it changes rarely, and a site rebuild should not depend on their server being
up.

What it deliberately does not do:

  * Filter. The category holds pets, NPCs and the occasional scratch page
    (`BurningTouch2`), and dropping those here would mean deciding what counts
    as a spell in a script with no database to check against. They travel, and
    the 536 of them that match nothing are reported by ingest as unmatched —
    which is also how a wiki rename shows up rather than silently shrinking
    the list.

  * Resolve ranks. `Chords of Dissonance IV` and `Chords of Dissonance` are
    separate wiki pages and one row in the client's file. Ingest resolves
    that; a name is all this needs to carry.

Usage:
    tools/import-wiki-spells.py [-o assets/wiki-spells.json]
                                [--category Spells]
"""

import argparse
import json
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

API = "https://eqlwiki.com/api.php"
# Identify the tool, as a courtesy to whoever runs the wiki.
UA = "eqldb-wiki-spell-import/1.0 (+https://github.com/hammackj/eqldb)"

# The main namespace. Subcategories and talk pages are not spells.
MAIN_NAMESPACE = "0"
# What the API gives an anonymous caller in one request.
PER_REQUEST = "500"


def members(category):
    """Every page in a category, following continuations."""
    out = []
    cont = {}
    while True:
        params = {
            "action": "query",
            "list": "categorymembers",
            "cmtitle": f"Category:{category}",
            "cmlimit": PER_REQUEST,
            "cmnamespace": MAIN_NAMESPACE,
            "format": "json",
        }
        params.update(cont)
        url = API + "?" + urllib.parse.urlencode(params)
        req = urllib.request.Request(url, headers={"User-Agent": UA})
        with urllib.request.urlopen(req, timeout=45) as r:
            body = json.load(r)
        if "error" in body:
            raise SystemExit(f"import-wiki-spells: the API said: {body['error']}")
        out += [m["title"] for m in body["query"]["categorymembers"]]
        # `continue` is absent on the last page, which is how the loop ends.
        if "continue" not in body:
            return out
        cont = body["continue"]
        # Four requests, half a second apart. There is no hurry and it is
        # somebody else's server.
        time.sleep(0.5)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("-o", "--out", default="assets/wiki-spells.json")
    ap.add_argument("--category", default="Spells")
    args = ap.parse_args()

    try:
        titles = members(args.category)
    except urllib.error.URLError as e:
        raise SystemExit(f"import-wiki-spells: cannot reach {API}: {e}")

    names = sorted(set(titles))
    if not names:
        # An empty category is far more likely to be a renamed page than a
        # wiki that lost its spells, and writing the file anyway would replace
        # a good list with nothing.
        raise SystemExit(
            f"import-wiki-spells: Category:{args.category} is empty. "
            "Refusing to write: that is a renamed category, not a wiki with "
            "no spells in it."
        )

    doc = {
        "note": (
            "Every page in eqlwiki.com's Category:Spells. The closest thing "
            "there is to a statement of which spells an EverQuest Legends "
            "character can get: the client's own spells_us.txt is the modern "
            "EverQuest file and does not say. Names only — eqldb-ingest "
            "matches them against the spell database."
        ),
        "source": f"https://eqlwiki.com/Category:{args.category}",
        # The same tag every catalogue file carries, and checked on load: a
        # file describing the other game must not replace this game's.
        "game": "everquest-legends",
        "names": names,
    }
    if args.out == "-":
        json.dump(doc, sys.stdout, indent=1, ensure_ascii=False)
        sys.stdout.write("\n")
    else:
        with open(args.out, "w", encoding="utf-8") as fh:
            json.dump(doc, fh, indent=1, ensure_ascii=False)
            fh.write("\n")
    dupes = len(titles) - len(names)
    print(
        f"import-wiki-spells: {len(names)} names"
        + (f" ({dupes} duplicate title(s) collapsed)" if dupes else "")
        + f" -> {args.out}",
        file=sys.stderr,
    )


if __name__ == "__main__":
    main()
