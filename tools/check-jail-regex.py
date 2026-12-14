#!/usr/bin/env python3
"""Does the auth jail's pattern actually match the lines Caddy writes?

`crates/eqldb-web/tests/fail2ban_unit.rs` asserts that every token-gated
endpoint is *named* in `deploy/fail2ban/eqldb-auth.conf`. That is the half
that rots -- somebody adds an endpoint and not a filter -- and it is checked
where the routes are.

It is not the same question as whether the pattern works. A filter can name
every endpoint and match nothing, because the anchoring is wrong or the log
format moved, and fail2ban does not complain: a jail that never matches looks
exactly like a jail with nothing to do. So this runs the real pattern over
real log shapes, with a real regex engine, and says which way each one went.

Here rather than in the Rust suite because the workspace has no regex crate
and this is not worth one. Run by `tools/test.sh`.

Usage:  tools/check-jail-regex.py        exits non-zero on any disagreement
"""

import pathlib
import re
import sys

CONF = pathlib.Path(__file__).resolve().parent.parent / "deploy/fail2ban/eqldb-auth.conf"


def caddy(uri: str, status: int, ip: str = "203.0.113.9") -> str:
    """One line of Caddy's JSON access log, in the shape the server writes.

    Kept faithful rather than minimal: the pattern walks across the whole
    line with `.*`, so what sits between `remote_ip` and `uri` -- and between
    `uri` and `status` -- is part of what is being tested.
    """
    return (
        '{"level":"info","ts":1788000000.1,"logger":"http.log.access",'
        '"msg":"handled request","request":{"remote_ip":"%s","remote_port":"51234",'
        '"proto":"HTTP/2.0","method":"POST","host":"eqldb.hammackj.com","uri":"%s",'
        '"headers":{"User-Agent":["curl/8.5.0"]}},"duration":0.01,"size":42,'
        '"status":%d}' % (ip, uri, status)
    )


# (uri, status, should_match, why)
CASES = [
    # The refusals this jail exists to count. A stranger offering tokens is
    # refused at the lookup, before the app's rate limiter -- which is keyed
    # by contributor and so cannot see them at all.
    ("/api/bundle", 401, True, "unknown token"),
    ("/api/bundle", 403, True, "a token sending another contributor's bundle"),
    ("/api/logs", 401, True, "unknown token"),
    ("/api/shots", 401, True, "unknown token"),
    ("/api/shots/zip", 401, True, "never watched before 4 Sep 2026"),
    ("/login", 401, True, "the one endpoint where a password can be guessed"),
    # Caddy's uri carries the query string (EQLDB-305).
    ("/api/readings/verdicts?since=0&limit=100", 401, True, "a query after the path"),
    ("/login?next=%2Fbundles", 403, True, "a query on the login form"),
    ("/api/bundles?x=1", 401, False, "a longer path is not a watched one"),
    ("/api/readings/verdicts?since=0", 200, False, "a good read with a query"),
    # And what must not count.
    ("/api/bundle", 202, False, "an accepted bundle"),
    ("/api/logs", 200, False, "a good upload"),
    ("/api/census", 200, False, "an ordinary read"),
    ("/item/Rusty%20Dagger", 404, False, "an ordinary miss"),
    ("/api/bundle", 413, False, "too large is not an authentication failure"),
    ("/api/bundle", 415, False, "not a bundle is not an authentication failure"),
    ("/api/bundle", 429, False, "rate-limited means the app already counted it"),
    ("/api/bundle", 422, False, "wrong game is not an authentication failure"),
]


FLOOD = CONF.with_name("eqldb-flood.conf")

# The flood jail counts every request but the static files.
FLOOD_CASES = [
    ("/spells", True, "a page"),
    ("/api/item?name=x", True, "an API read"),
    ("/search?q=/static/x", True, "a query that only mentions /static/"),
    ("/static/patch-media/2026-12-01-post-patch/armor17.png", False, "a patch picture"),
    ("/static/style.css", False, "the stylesheet"),
]


def one(text: str, key: str) -> str:
    lines = [l for l in text.splitlines() if l.strip().startswith(key)]
    if len(lines) != 1:
        raise SystemExit(f"check-jail-regex: expected one {key} line, found {len(lines)}")
    return lines[0].split("=", 1)[1].strip()


def flood() -> int:
    text = FLOOD.read_text()
    fail = re.compile(one(text, "failregex").replace("<HOST>", r"(?P<host>[0-9a-fA-F:.]+)"))
    ignore = one(text, "ignoreregex")
    ign = re.compile(ignore) if ignore else None
    bad = 0
    for uri, want, why in FLOOD_CASES:
        line = caddy(uri, 200)
        got = bool(fail.search(line)) and not (ign and ign.search(line))
        if got != want:
            bad += 1
            print(f"    WRONG  flood {uri}: counted={got}, expected={want} ({why})",
                  file=sys.stderr)
    if bad:
        print(f"check-jail-regex: {bad} of {len(FLOOD_CASES)} flood cases disagree with "
              f"{FLOOD.name}", file=sys.stderr)
        return 1
    print(f"    flood regex: {len(FLOOD_CASES)} requests, static files uncounted")
    return 0


def main() -> int:
    if flood():
        return 1
    if not CONF.exists():
        print(f"check-jail-regex: {CONF} does not exist", file=sys.stderr)
        return 1
    text = CONF.read_text()
    lines = [l for l in text.splitlines() if l.strip().startswith("failregex")]
    if len(lines) != 1:
        print(
            f"check-jail-regex: expected one failregex line, found {len(lines)}",
            file=sys.stderr,
        )
        return 1

    # fail2ban substitutes <HOST> with its own address pattern and captures
    # it. An equivalent capture here, so a pattern that stopped capturing an
    # address -- and would therefore ban nobody -- fails below.
    raw = lines[0].split("=", 1)[1].strip()
    try:
        pat = re.compile(raw.replace("<HOST>", r"(?P<host>[0-9a-fA-F:.]+)"))
    except re.error as e:
        print(f"check-jail-regex: the failregex does not compile: {e}", file=sys.stderr)
        return 1

    bad = 0
    for uri, status, want, why in CASES:
        m = pat.search(caddy(uri, status))
        got = m is not None
        if got != want:
            bad += 1
            print(
                f"    WRONG  {uri} {status}: matched={got}, expected={want} ({why})",
                file=sys.stderr,
            )
        elif got and m.group("host") != "203.0.113.9":
            bad += 1
            print(
                f"    WRONG  {uri} {status}: captured host {m.group('host')!r}, "
                "so fail2ban would ban the wrong address",
                file=sys.stderr,
            )

    if bad:
        print(
            f"check-jail-regex: {bad} of {len(CASES)} cases disagree with "
            f"{CONF.name}. A jail that matches nothing looks exactly like a "
            "jail with nothing to do.",
            file=sys.stderr,
        )
        return 1
    print(f"    jail regex: {len(CASES)} log shapes, all as intended")
    return 0


if __name__ == "__main__":
    sys.exit(main())
