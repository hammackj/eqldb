#!/usr/bin/env python3
"""Turn transcribed book pages into the file `eqldb-export --books` reads.

`pipeline/scan_books.py` in the OCR tree finds an open book in a screenshot
and cuts one crop per printed page; `ocr/read.py` decodes each into lines.
This is the step after that: it takes the decoded pages, groups them under the
book they came from, and writes the asset the export carries into a bundle.

    tools/import-books.py draft --crops ~/Pictures/eql-items/pipeline/crops_books_a
    # ... edit books.draft.json: name the books, fix the glyphs ...
    tools/import-books.py build books.draft.json -o assets/books.json

# Why there are two steps and a file in between

The reader is good at this prose and not perfect at it: measured on the pages
it cuts, lines come back at 0.97 to 0.995, which is a wrong character every
few hundred and roughly one per page. `Guide to Blacksmithing` arrives as
`Buide to Blacksmithing` and `produce the` as `broduce the`. A page of prose
is exactly where that hides -- it reads as a typo rather than as a misreading,
and nothing downstream can tell.

So the draft is where a person looks at it. That is the same arrangement the
item readings have on `/reviews`, one notch cruder: a file rather than a page,
because a book page is one long string with no fields to score and the review
page's whole shape is per-field confidence.

# The book's name is not on the crop

Nothing in the book window says which book it is -- the panel holds two pages
and a Done button. The name comes from the item you clicked to open it, which
is to say from the person. `draft` leaves it empty and `build` refuses a book
without one, rather than inventing a title from the first line: on a book
whose first page is a title page that would be right, and on one that opens
mid-sentence it would file the book under `With your sewing kit, place`.

# The page number is on the crop and does not read

`scan_books.py` keeps the number strip above the text for exactly this, and
the atlas only partly covers the face it is drawn in -- `8` decodes at 0.998
and `7` comes back as ink the reader cannot name. So `draft` writes what it
got, which is often nothing, and 0 means nobody has said. It sorts last on the
site and is labelled rather than printed as page zero.
"""

import argparse
import json
import os
import re
import sys

# The crops `scan_books.py` writes: `book<tag>_<shot>_<hit><page>.png`, where
# the last two digits are which book in the shot and which page of it. Only
# used to keep a book's pages in the order they were cut when nothing else can
# order them -- the number on the page is the real answer and this is not a
# substitute for it.
CROP = re.compile(r"^book[^_]*_(?P<shot>\d+)_(?P<hit>\d)(?P<page>\d)\.png$")


def decoded(path, reader):
    """-> (page number, text, worst score) for one crop.

    `scan_books.py` keeps the number strip above the text, so where the reader
    can name those glyphs the first line *is* the page number and there is no
    reason to make somebody type it again. Where it cannot, the number is 0
    and the person fills it in.

    Taken only when the whole first line is digits, and at most three of them.
    A page that opens on a numeral -- a recipe book's `3 Metal Bits` -- has a
    line beginning with a digit and continuing, and treating that as the page
    number would silently eat the first ingredient.
    """
    lines = [l for l in reader.read_crop(path) if l.get("text")]
    page = 0
    if lines:
        head = lines[0]["text"].strip()
        if head.isdigit() and len(head) <= 3:
            page = int(head)
            lines = lines[1:]
    text = "\n".join(l["text"] for l in lines)
    worst = min((l.get("score", 0.0) for l in lines), default=0.0)
    return page, text, worst


def draft(args):
    """Read every crop and write a file for somebody to correct."""
    sys.path.insert(0, os.path.join(args.ocr, "ocr"))
    sys.path.insert(0, os.path.join(args.ocr, "pipeline"))
    try:
        import read as reader
    except ImportError as e:
        raise SystemExit(
            f"import-books: cannot import the reader from {args.ocr} ({e}).\n"
            f"  --ocr should point at the eql-items tree."
        )

    names = sorted(n for n in os.listdir(args.crops) if CROP.match(n))
    if not names:
        raise SystemExit(f"import-books: no book crops in {args.crops}")

    pages = []
    for n in names:
        page, text, worst = decoded(os.path.join(args.crops, n), reader)
        if not text.strip():
            # A blank page should not have been cut at all; if one was, it is
            # not a transcription and must not become an empty page in the
            # middle of a book.
            print(f"  {n}: nothing decoded, skipped", file=sys.stderr)
            continue
        pages.append({
            # Filled in by hand: nothing on the crop says which book this is.
            "book": "",
            # Read off the crop where the glyphs were nameable, 0 where they
            # were not. Check it: a misread number is worse than a missing one.
            "page": page,
            "text": text,
            "evidence": n,
            # Not carried into the bundle. Here so the person correcting the
            # file can start with the pages the reader was least sure of.
            "worst_score": round(worst, 3),
        })

    pages.sort(key=lambda p: p["worst_score"])
    out = {
        "note": (
            "Draft book pages, decoded from crops and not yet corrected. Set "
            "`book` on every page to the item's name and `page` to the number "
            "printed above the text, then run `import-books.py build`. Pages "
            "are ordered worst-read first; `worst_score` is the lowest glyph "
            "match on the page and is not carried into the bundle."
        ),
        "crops": os.path.abspath(args.crops),
        "pages": pages,
    }
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=2, ensure_ascii=False)
    print(f"{len(pages)} page(s) decoded -> {args.out}")
    print(f"  worst page reads at {pages[0]['worst_score']}, "
          f"best at {pages[-1]['worst_score']}")
    unnumbered = sum(1 for p in pages if not p["page"])
    print(f"  {len(pages) - unnumbered} page number(s) read off the crop, "
          f"{unnumbered} not")
    print("  every page needs a `book`; check the numbers that did read")
    return 0


def build(args):
    """Turn a corrected draft into the asset the export reads."""
    with open(args.draft, encoding="utf-8") as fh:
        doc = json.load(fh)
    rows = doc.get("pages") or []

    unnamed = [r for r in rows if not (r.get("book") or "").strip()]
    if unnamed:
        # Refused rather than dropped: a page with no book is a page nobody
        # can file, and guessing the title from the first line would file a
        # book that opens mid-sentence under `With your sewing kit, place`.
        raise SystemExit(
            f"import-books: {len(unnamed)} page(s) have no `book`:\n"
            + "\n".join(f"    {r.get('evidence', '?')}" for r in unnamed[:10])
            + ("\n    ..." if len(unnamed) > 10 else "")
            + "\n  Name the book each page came from. Nothing on the crop says."
        )

    books = {}
    for r in rows:
        title = r["book"].strip()
        text = (r.get("text") or "").strip()
        if not text:
            continue
        books.setdefault(title, []).append({
            "page": int(r.get("page") or 0),
            "text": text,
            "evidence": (r.get("evidence") or "").strip(),
        })

    out = {
        "note": (
            "Books, transcribed from photographs of their own windows. A page "
            "number of 0 is a page nobody could read the number of, which is "
            "not page zero: the site sorts those last and says so."
        ),
        "books": [
            {
                "name": title,
                "game": args.game,
                # Numbered pages in order, then the ones nobody numbered. The
                # site sorts them again; this only makes the file readable.
                "pages": sorted(ps, key=lambda p: (p["page"] == 0, p["page"])),
            }
            for title, ps in sorted(books.items())
        ],
    }
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=2, ensure_ascii=False)

    total = sum(len(b["pages"]) for b in out["books"])
    print(f"{len(out['books'])} book(s), {total} page(s) -> {args.out}")
    for b in out["books"]:
        blank = sum(1 for p in b["pages"] if p["page"] == 0)
        print(f"  {b['name']}: {len(b['pages'])} page(s)"
              + (f", {blank} unnumbered" if blank else ""))
    return 0


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    sub = ap.add_subparsers(dest="cmd", required=True)

    d = sub.add_parser("draft", help="decode the crops into a file to correct")
    d.add_argument("--crops", required=True, help="a crops_books_* directory")
    d.add_argument("--ocr", default=os.path.expanduser("~/Pictures/eql-items"),
                   help="the eql-items tree, for its reader")
    d.add_argument("-o", "--out", default="books.draft.json")
    d.set_defaults(fn=draft)

    b = sub.add_parser("build", help="turn a corrected draft into the asset")
    b.add_argument("draft")
    b.add_argument("-o", "--out", default="books.json")
    b.add_argument("--game", default="eql")
    b.set_defaults(fn=build)

    args = ap.parse_args()
    return args.fn(args)


if __name__ == "__main__":
    raise SystemExit(main())
