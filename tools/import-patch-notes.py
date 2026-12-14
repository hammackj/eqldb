#!/usr/bin/env python3
"""Fold a published patch announcement into `assets/patches.json`.

Everything else on a patch page is derived by comparing two copies of the
client. A diff can say that `spells_us.txt` moved and that Lifetap's first
slot went from 6 to 8; it cannot say that the change was meant to stop
detrimental spells overwriting beneficial buffs, and it cannot say anything at
all about a patch that only moved a server-side loot table. The announcement
is the only part of a patch that says *why*, and the only part a reader can
act on.

So it is a field on the row -- `notes` -- and this fills it.

## What gets kept

The article body, as text, with the site's furniture removed: the "Natch
Potes" title line, the date stamp under it, the "Share:" row and the four
empty bullets that are its icons. What is left begins with the heading the
game gave the patch and runs to the end of the article.

Nothing is reformatted. `views::patch_notes` renders it with two rules -- a
blank line is a paragraph, a line beginning `-` or `*` is a bullet -- which is
the shape a patch note already has, and it escapes on the way out. A stray
backtick in the game's own wording (there is one in the 28 July note, in
"Kerran is` now available") stays where they put it: this is a record of what
was published, not a tidied version of it.

## Patches with no snapshot either side

Six announcements were published before anybody here was keeping client
snapshots, and three of them -- 4 August, 29 July, 28 July 2026 -- have no
patch row at all. They get one, labelled by date alone rather than by the
`<date>-post-patch` snapshot name the compared rows carry, because there is no
snapshot to name. `previous` stays empty, and that is what the site reads to
know a row was never diffed: `/patches` marks it "not compared" and the
patch's own page says so instead of printing a diff of nothing.

A row like that is not a lesser patch. It is a patch whose announcement is the
whole of what is known, which is more than the site could say about it before.

## Usage

    tools/import-patch-notes.py URL [URL ...]
    tools/import-patch-notes.py saved.html --date 2026-08-04
    tools/import-patch-notes.py URL --dry-run

The date is read out of the announcement's own heading -- `EverQuest Legends
Update - 09/01/2026`, `EverQuest Legends Update - 2026/8/25` -- and matched
against the rows already on file. Both orders appear in six pages, and both
are read. Pass `--date` where a page says nothing usable.

Where a date matches two rows, as 25 August does, the notes go on the first by
label: the announcement is for the patch, and the second row that day is the
hotfix that followed it, which was announced separately or not at all.

    --self-test   parse the shapes this has met, and write nothing
"""

import argparse
import html
import json
import pathlib
import re
import sys
import urllib.request

UA = "Mozilla/5.0 (eqldb tools/import-patch-notes.py)"

# The furniture, in the order it appears above the announcement proper. Each
# is matched against a whole line.
CHROME = (
    re.compile(r"^Natch Potes\b"),
    re.compile(r"^[A-Z][a-z]{2} \d{1,2}, \d{4}$"),
    re.compile(r"^Share:$"),
    re.compile(r"^-$"),
    re.compile(r"^$"),
)

# `EverQuest Legends Update - 09/01/2026`, and `... - 2026/8/25`, and
# `EverQuest Legends Launch Day Patch - 7/28/2026`. The heading is where the
# date comes from, because the stamp under the title is the date the article
# was *posted* and is a day early on two of the six.
# `re.M` because it is searched for inside the whole article, not matched
# against one line -- without it `^` is the start of the text and the heading
# is on the seventh line of every one of these pages.
HEADING = re.compile(r"^EverQuest Legends\b.*?-\s*(\d[\d/\-.]+\d)\s*$", re.M)


def say(msg):
    print(f"import-patch-notes: {msg}", file=sys.stderr)


def article(page):
    """The `<article>` body as text.

    Tags out, entities decoded, `<li>` turned into a `- ` bullet and the block
    ends turned into newlines. Deliberately not an HTML parser with a DOM: the
    question is what the prose says, every one of these pages puts it in one
    `<article>`, and a dependency is a thing to keep working.
    """
    m = re.search(r"<article\b.*?</article>", page, re.S)
    if not m:
        return ""
    a = m.group(0)
    a = re.sub(r"<(script|style)\b.*?</\1>", "", a, flags=re.S)
    a = re.sub(r"<br\s*/?>", "\n", a)
    a = re.sub(r"</(p|li|h[1-6]|div|tr|ul|ol)>", "\n", a)
    a = re.sub(r"<li[^>]*>", "\n- ", a)
    a = re.sub(r"<[^>]+>", "", a)
    t = html.unescape(a)
    t = t.replace(" ", " ")
    t = re.sub(r"[ \t]+", " ", t)
    t = "\n".join(line.strip() for line in t.split("\n"))
    # A bullet whose text was in a child element lands on the line below the
    # dash. Join it back, or every item on the 4 August page renders as an
    # empty bullet followed by an orphaned paragraph.
    #
    # `[ \t]*` and not `\s*`: `\s` includes the newline, so the greedy version
    # ate every blank line after a dash and pulled whatever came next up onto
    # it. What came next was the four empty `<li>`s of the share-icon row
    # followed by the announcement's own heading, which all collapsed into
    # `- - - - EverQuest Legends Update - 09/01/2026` --- a line that is no
    # longer a heading, so every one of the six pages then said it did not
    # know which patch it was. An empty bullet stays empty, and `CHROME`
    # drops it.
    t = re.sub(r"^-[ \t]*\n[ \t]*(?=\S)", "- ", t, flags=re.M)
    return re.sub(r"\n{3,}", "\n\n", t).strip()


def strip_chrome(text):
    """Everything from the game's own heading down.

    Falls back to dropping the leading furniture line by line where no heading
    matches, so a page that changes its wording still yields the announcement
    rather than nothing.
    """
    lines = text.split("\n")
    for i, line in enumerate(lines):
        if HEADING.match(line):
            return "\n".join(lines[i:]).strip()
    while lines and any(c.match(lines[0]) for c in CHROME):
        lines.pop(0)
    return "\n".join(lines).strip()


def dated(text):
    """The date the heading names, as `YYYY-MM-DD`, or `''`.

    `09/01/2026` is month first and `2026/8/25` is year first, and both are in
    these six pages. The four-digit part says which: whichever end it is on is
    the year, and the other two are month and day in the order that leaves.
    """
    m = HEADING.search(text)
    if not m:
        return ""
    parts = re.split(r"[/\-.]", m.group(1))
    if len(parts) != 3:
        return ""
    if len(parts[0]) == 4:
        y, mo, d = parts
    elif len(parts[2]) == 4:
        mo, d, y = parts
    else:
        return ""
    try:
        y, mo, d = int(y), int(mo), int(d)
    except ValueError:
        return ""
    if not (2000 <= y <= 2100 and 1 <= mo <= 12 and 1 <= d <= 31):
        return ""
    return f"{y:04d}-{mo:02d}-{d:02d}"


def named(text):
    """The heading itself, which is what the game called this patch."""
    m = HEADING.search(text)
    return m.group(0).strip() if m else ""


def without_heading(notes, name):
    """The announcement with its own heading off, once `name` has taken it.

    The heading is the patch's name and the page prints the name as its `h1`.
    Left in the notes as well it appears twice, an inch apart, which reads as
    a rendering fault rather than as a record.
    """
    if name and notes.startswith(name):
        return notes[len(name):].lstrip("\n")
    return notes


def place(patches, date, notes, name, source):
    """Put the notes on the row for `date`, adding a row if there is none.

    Returns `(patches, what_happened)`.
    """
    hits = sorted(
        (p for p in patches if p.get("date") == date),
        key=lambda p: p.get("label") or "",
    )
    if hits:
        row = hits[0]
        was = row.get("notes") or ""
        row["notes"] = notes
        # `name` only where there is none. A row somebody named by hand --
        # `Hotfix 09/02/2026` -- keeps the name they typed; the heading is a
        # reasonable name and not a better one.
        if not row.get("name"):
            row["name"] = name
        row["notes_source"] = source
        verb = "replaced the notes on" if was else "added notes to"
        extra = f", and {len(hits) - 1} other row(s) that day left alone" if len(hits) > 1 else ""
        return patches, f"{verb} {row['label']}{extra}"

    # No row: a patch from before the snapshots. Labelled by its date alone,
    # because the label of a compared row is the name of the client snapshot
    # taken after it and there is no such snapshot here. `previous` empty is
    # what the site reads as "never diffed".
    row = {
        "label": date,
        "name": name,
        "date": date,
        "previous": "",
        "files_changed": 0,
        "files_added": 0,
        "files_removed": 0,
        "files": {"changed": [], "added": [], "removed": []},
        "spells_added": [],
        "spells_removed": [],
        "spells_changed": [],
        "notes": notes,
        "notes_source": source,
    }
    patches.append(row)
    patches.sort(key=lambda p: (p.get("date") or "", p.get("label") or ""))
    return patches, f"added {date}, which had no row -- announcement only"


def fetch(src):
    if src.startswith("http://") or src.startswith("https://"):
        req = urllib.request.Request(src, headers={"User-Agent": UA})
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
        return raw.decode("utf-8", "replace")
    return pathlib.Path(src).read_text("utf-8", errors="replace")


def selftest():
    """The shapes the six announcements actually have.

    Written from them rather than invented: both date orders, the bullet whose
    text is on the next line, the backtick in the game's own wording, and a
    page whose article is missing.
    """
    # Each heading inside a body, not alone on a line of its own: the heading
    # sits seven lines down every one of these pages, and a `^` that is only
    # the start of the string finds none of them. Asking the single-line
    # question is asking one that cannot fail.
    def body(heading):
        return f"Natch Potes - x\n\nAug 04, 2026\n\nShare:\n\n{heading}\n\nGeneral\n"

    assert dated(body("EverQuest Legends Update - 09/01/2026")) == "2026-09-01"
    assert dated(body("EverQuest Legends Update - 2026/8/25")) == "2026-08-25"
    assert dated(body("EverQuest Legends Launch Day Patch - 7/28/2026")) == "2026-07-28"
    assert dated(body("EverQuest Legends Update - 2026/8/4")) == "2026-08-04"
    assert dated(body("Nothing dated here")) == ""
    # 13 as a month is not a month, whichever end the year is on.
    assert dated(body("EverQuest Legends Update - 13/01/2026")) == ""
    assert named(body("EverQuest Legends Update - 2026/8/4")) \
        == "EverQuest Legends Update - 2026/8/4"

    body = (
        "Natch Potes - August 4, 2026\n\nAug 04, 2026\n\nShare:\n\n-\n\n-\n\n"
        "EverQuest Legends Update - 2026/8/4\n\nGeneral\n\n"
        "- Fixed an issue.\n"
    )
    got = strip_chrome(body)
    assert got.startswith("EverQuest Legends Update - 2026/8/4"), got
    assert "Natch Potes" not in got
    assert "Share:" not in got

    # A page whose wording changed and whose heading no longer matches still
    # loses its furniture.
    plain = "Natch Potes - August 4, 2026\n\nAug 04, 2026\n\nShare:\n\n-\n\nSomething new.\n"
    assert strip_chrome(plain) == "Something new."

    # The bullet whose text was in a child element.
    assert article("<article><ul><li><p>Fixed a thing.</p></li></ul></article>") \
        == "- Fixed a thing."
    # And the share-icon row: four `<li>`s with nothing in them, above the
    # heading. Joining a dash to the next *non-blank* line rather than the
    # next line swallowed all four and the heading with them.
    share = article(
        "<article><h1>Natch Potes - x</h1><ul>"
        "<li><a href='#'><img/></a></li><li><a href='#'><img/></a></li>"
        "<li><a href='#'><img/></a></li><li><a href='#'><img/></a></li>"
        "</ul><h2>EverQuest Legends Update - 09/01/2026</h2>"
        "<ul><li>Fixed a thing.</li></ul></article>"
    )
    assert dated(share) == "2026-09-01", share
    assert strip_chrome(share).startswith("EverQuest Legends Update"), share
    # And one whose text is not.
    assert article("<article><ul><li>Fixed a thing.</li></ul></article>") \
        == "- Fixed a thing."
    # The game's own backtick survives. It is a record, not a correction.
    assert "is` now" in article("<article><p>Kerran is` now available.</p></article>")
    # Escaped markup comes back as the characters it stood for, and is escaped
    # again by maud when the page renders it.
    assert article("<article><p>a &amp; b &lt;c&gt;</p></article>") == "a & b <c>"
    assert article("<html><p>no article here</p></html>") == ""

    # Placing: an existing row takes the notes and keeps a name somebody typed.
    rows = [
        {"label": "2026-08-25-post-patch", "date": "2026-08-25", "name": ""},
        {"label": "2026-08-25-post-patch-2", "date": "2026-08-25", "name": "Hotfix"},
    ]
    rows, what = place(rows, "2026-08-25", "the note", "EQL Update", "u")
    assert rows[0]["notes"] == "the note"
    assert rows[0]["name"] == "EQL Update"
    assert "notes" not in rows[1], "the second row that day is a different patch"
    assert rows[1]["name"] == "Hotfix"
    assert "1 other row(s) that day left alone" in what, what

    # A date with no row gets one, and it is marked as never diffed.
    rows, what = place(rows, "2026-07-28", "launch day", "EQL Launch Day Patch", "u")
    new = next(r for r in rows if r["label"] == "2026-07-28")
    assert new["previous"] == "" and new["files_changed"] == 0
    assert new["notes"] == "launch day"
    assert "announcement only" in what, what
    # And it sorted into place rather than onto the end.
    assert [r["label"] for r in rows][0] == "2026-07-28"

    # The heading goes to `name`, so it comes off the notes.
    assert without_heading("EQL Update - 1\n\nGeneral\n", "EQL Update - 1") \
        == "General\n"
    # And stays where no name took it.
    assert without_heading("General\n- a thing", "") == "General\n- a thing"

    say("self-test: date orders, chrome, bullets, entities and placement all hold")
    return 0


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inputs", nargs="*", help="announcement URL, or a saved HTML file")
    ap.add_argument("-o", "--out", default="assets/patches.json")
    ap.add_argument("--date", default="",
                    help="YYYY-MM-DD, where the page's own heading does not "
                         "say. Names one patch, so one input at a time")
    ap.add_argument("--dry-run", action="store_true",
                    help="say what would land where, and write nothing")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        return selftest()
    if not args.inputs:
        ap.error("nothing to read; pass a URL or a saved page, or --self-test")
    if args.date and len(args.inputs) != 1:
        sys.exit("--date names one patch; pass one announcement at a time")

    out = pathlib.Path(args.out)
    doc = json.loads(out.read_text(encoding="utf-8")) if out.exists() else {}
    patches = doc.get("patches") or []
    before = len(patches)

    wrote = 0
    for src in args.inputs:
        try:
            page = fetch(src)
        except Exception as e:                      # noqa: BLE001 -- report and go on
            say(f"{src}: could not be read ({e}) -- skipped")
            continue
        text = article(page)
        if not text:
            say(f"{src}: no <article> in it -- skipped")
            continue
        notes = strip_chrome(text)
        date = args.date or dated(text)
        if not date:
            say(f"{src}: nothing in it says which patch this is; pass --date")
            continue
        if not notes:
            say(f"{src}: the article is empty once the furniture is off -- skipped")
            continue
        name = named(text)
        # Counted after the heading comes off, not before: the number in the
        # line below is meant to be the size of what was stored, and `notes`
        # at this point is the size of what was read.
        body = without_heading(notes, name)
        patches, what = place(patches, date, body, name, src)
        say(f"{date}: {what} ({len(body)} characters)")
        wrote += 1

    if not wrote:
        say("nothing landed; leaving the file alone")
        return 1

    doc["patches"] = patches
    say(f"{before} patch(es) held, {len(patches)} now, {wrote} announcement(s) folded in")
    if args.dry_run:
        say("dry run; nothing written")
        return 0
    out.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    say(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
