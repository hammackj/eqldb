#!/usr/bin/env python3
"""Crawl the site as the public sees it and fail on a link that does not answer.

The site is built section by section and released one section at a time, which
is the right way round: `EQLDB_SECTIONS` holds back what is not finished so an
unfinished part never blocks a deploy of a finished one. That gate is solid in
the direction people check — a held-back section 404s, and nothing leaks.

It is the other direction that goes wrong quietly. A *released* page can link
into a *held-back* one, and then the finished section is the thing that looks
broken. Spells alone put 38 dead links on the site this way: every spell page
names the scroll that scribes it, `/item/` was shut, and every one of those
was a 404 on the only section that had been released.

Nothing reported it. A held-back section is invisible by design, so the way to
discover it was to click a link on the live site — which is the same shape as
the pipeline bug that let the database hold 271 tooltip readings while 602 sat
on disk.

So this crawls what a visitor can actually reach and checks every internal
link it finds. Run it against a server started the way production starts one:

    EQLDB_SHOW_UNPUBLISHED=0 tools/serve.sh spells
    tools/check-released-links.py

Exits non-zero if anything reachable is broken, so it can gate a deploy.

# It crawls the whole site, and says so when it does not

`--max` used to default to 400. A crawl that hit that printed the same
"every link on the released site answers" a complete one does, so four
sections were called clean on a fourteenth of the site — the full sweep is
5,708 pages. A partial check wearing a clean check's words is worse than no
check, because it is believed.

So there is no cap now unless one is asked for, and asking for one that
actually bites is an error rather than a footnote.

Usage:
    tools/check-released-links.py [BASE_URL] [--max PAGES] [--quiet]

`--max` is for interrupting a run by hand, not for routine use.
"""

import argparse
import collections
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

# Where a visitor can start. Everything else is found by following links.
SEEDS = ["/", "/about", "/spells", "/search?q=heal"]

HREF = re.compile(r'href="([^"]+)"')


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """A redirect is an answer, not a page to follow blindly.

    Following them would let one bad link look fine because it bounced to
    somewhere that works, and a 308 to a page that 404s is still a broken
    link. So they are recorded and their target is checked on its own.
    """

    def redirect_request(self, *_a, **_k):
        return None


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("base", nargs="?", default="http://127.0.0.1:8788")
    ap.add_argument("--max", type=int, default=0,
                    help="most pages to crawl; 0, the default, means all of "
                         "them. A run that stops on this says so and fails.")
    ap.add_argument("--quiet", action="store_true")
    args = ap.parse_args()
    base = args.base.rstrip("/")
    opener = urllib.request.build_opener(NoRedirect)

    def fetch(path):
        try:
            with opener.open(base + path, timeout=20) as r:
                ctype = r.headers.get("Content-Type", "")
                body = r.read().decode("utf-8", "replace") if "html" in ctype else ""
                return r.status, body, r.headers.get("Location")
        except urllib.error.HTTPError as e:
            return e.code, "", e.headers.get("Location")
        except Exception as e:  # noqa: BLE001 — a dead server is a failure too
            print(f"check-released-links: {path}: {e}", file=sys.stderr)
            return 0, "", None

    seen = set()
    status = {}
    broken = collections.defaultdict(set)
    queue = list(SEEDS)

    # No cap unless one is asked for. This defaulted to 400 and a crawl that
    # hit it still printed "every link on the released site answers" — a
    # partial sweep reporting the same words as a complete one, which is the
    # one thing a pre-flight check must never do. The full site is 5,708 pages
    # with everything released, so the old default was covering about a
    # fourteenth of it and calling that clean.
    capped = args.max > 0
    # Pages the cap refused to queue. Counting the leftover queue instead does
    # not work: the cap stops the queue being refilled, so it drains to empty
    # and a truncated crawl looks exactly like a finished one.
    dropped = set()

    while queue and (not capped or len(seen) < args.max):
        path = queue.pop(0)
        if path in seen:
            continue
        seen.add(path)
        code, body, _ = fetch(path)
        if code != 200 or not body:
            continue
        for href in HREF.findall(body):
            # Only this site's own pages. An external link is somebody
            # else's uptime and not something a deploy should block on.
            if not href.startswith("/") or href.startswith("//"):
                continue
            href = href.split("#")[0]
            if not href:
                continue
            if href not in status:
                code, _, loc = fetch(href)
                # A redirect is fine only if what it points at answers.
                if code in (301, 302, 307, 308) and loc:
                    target = loc if loc.startswith("/") else urllib.parse.urlparse(loc).path
                    code, _, _ = fetch(target)
                status[href] = code
            if status[href] >= 400 or status[href] == 0:
                broken[href].add(path)
            if status[href] == 200 and href not in seen and href not in queue:
                if not capped or len(seen) + len(queue) < args.max:
                    queue.append(href)
                else:
                    dropped.add(href)

    if not args.quiet:
        print(f"check-released-links: crawled {len(seen)} page(s), "
              f"checked {len(status)} distinct link(s)")

    # Stopping early is a failure, not a footnote. Whatever was not reached
    # was not checked, and saying so beside a clean result would still leave
    # a reader believing the site had been swept.
    unreached = dropped | set(queue)
    if unreached:
        print(f"check-released-links: stopped at the --max {args.max} page "
              f"limit — {len(unreached)} reachable page(s) were never "
              f"crawled, so the links on them are unchecked. This is not a "
              f"clean result. Re-run without --max.", file=sys.stderr)
        return 1

    if not broken:
        if not args.quiet:
            print("check-released-links: every link on the released site answers")
        return 0

    print(f"check-released-links: {len(broken)} broken link target(s) "
          f"reachable from the released site:", file=sys.stderr)
    for href, sources in sorted(broken.items()):
        print(f"    {status[href]}  {href}", file=sys.stderr)
        for src in sorted(sources)[:3]:
            print(f"            linked from {src}", file=sys.stderr)
        if len(sources) > 3:
            print(f"            ... and {len(sources) - 3} more", file=sys.stderr)
    print("\nEither the section those point at should be released, or the page "
          "linking to them should print the name without a link — see "
          "`item_link` and `skill_link` in views.rs.", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
