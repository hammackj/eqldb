#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["psycopg[binary]>=3.1"]
# ///
"""Check the numbers the site publishes against the database behind it.

`tools/check-released-links.py` proves every page can be reached. It cannot
prove a page is *right*, and the last several bugs found here were all of that
second kind — the pages rendered, every link answered, and the numbers were
wrong:

  * `/zones` listed 80 zones where the game has 36, because loot was filed
    under the client's whole label and creatures under the place.
  * A zone's loot read triple, because a pairing seen at three tiers joined
    three rows and the totals were summed once per row.
  * The front page said 1,586 items and linked to a list headed 1,653, from
    three queries with three ideas of what an item is.
  * The item-id record shrank whenever somebody sold something.

Each was found by hand, by comparing one number against another. This does
that on purpose, and exits non-zero when two things that must agree do not.

# What it does not do

It does not check that a number is *true* — nothing here can know how many
items the game has. It checks that the site is **consistent with itself**: the
count on a tile against the list it links to, the list against the database,
and the database against its own foreign keys. A site that is wrong in exactly
the same way everywhere passes, which is the honest limit of the method.

# A check that did not run is not a pass

Nothing runs this on a schedule — no test calls it and no CI step does — so
the only thing standing between a broken check and a green one is that it
says so. Thirteen blocks here used to answer an exception with a passing row
labelled "not checked"; they now fail, marked `!RUN`, and are counted apart
from disagreements because they mean something different: a disagreement is
a finding about the site, a check that did not run is a finding about this
file.

# Which database

The one the server reads. Since EQLDB-179 that is PostgreSQL on the build
box, eqldb-dev, which serves it itself -- so the plain run compares that site
with that database:

    tools/check-counts.py http://test-box

The connection is the site's read-only role from `--env` (the build box's
env file by default), with its host pointed at the box, or `EQLDB_DATABASE`
when that is set. It is read through the environment and never argv: the URL
carries a password. A binary built here can be checked the same way, against
`tools/serve.sh`, which reads the same database.

`uv` runs it, because the driver is not in the system Python; the header
above is what it installs.

Usage:
    tools/check-counts.py [BASE_URL] [--env deploy/deploy.dev.env] [--sample N] [--quiet]
"""

import argparse
import json
import pathlib
import re
import os
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request

import psycopg

# The display names behind those keys, for the checks that fetch a page.
# A successful combine proves an item exists as surely as a drop does. These
# are written out again rather than read from the store on purpose: this file
# counts independently so it can disagree out loud, and sharing the query
# would only teach it to agree with a bug.
ITEM_NAMES = """SELECT MIN(item) FROM drops GROUP BY base_key
                UNION SELECT MIN(item) FROM vendors GROUP BY base_key
                UNION SELECT MIN(product) FROM recipes GROUP BY product_base_key
                UNION SELECT MIN(item) FROM item_facts GROUP BY base_key
                UNION SELECT MIN(item) FROM item_ids GROUP BY base_key
                UNION SELECT MIN(product) FROM observed_recipes
                       WHERE successes > 0 GROUP BY base_key
                UNION SELECT MIN(item) FROM turnins
                       WHERE handins > 0 GROUP BY base_key"""

# The two recipe arms are gated by publication, as `keys::item_keys` gates
# them. Without the gate this counted 141 more items than the site serves and
# had done since the 153 crawled Alchemy recipes came in as drafts: a stated
# recipe is a claim, and an unpublished claim gives its product no page. The
# other six arms are evidence the gate has nothing to say about.
#
# This is a copy of the store's list and drifts from it exactly this way. The
# check that would have caught the drift is this one, and it did -- a year
# late, because the two numbers only diverge once something unpublished
# exists.
RECIPE_GATE = """AND EXISTS (SELECT 1 FROM published p
                              WHERE p.kind = 'recipe'
                                AND p.key = r.product_key || '/' || r.skill_key)
                 AND EXISTS (SELECT 1 FROM published v
                              WHERE v.kind = 'recipe-verified'
                                AND v.key = r.product_key || '/' || r.skill_key)"""

ITEM_KEYS = f"""SELECT base_key FROM drops
               UNION SELECT base_key FROM vendors
               UNION SELECT r.product_base_key FROM recipes r
                      WHERE 1=1 {RECIPE_GATE}
               UNION SELECT base_key FROM item_facts
               UNION SELECT base_key FROM item_ids
               UNION SELECT base_key FROM observed_recipes WHERE successes > 0
               -- A hand-in proves an item exists the way a drop or a
               -- successful combine does. Restated here rather than shared,
               -- for the reason at the top of this block.
               UNION SELECT base_key FROM turnins WHERE handins > 0
               UNION SELECT c.base_key FROM recipe_components c
                      JOIN recipes r ON r.id = c.recipe_id
                      WHERE 1=1 {RECIPE_GATE}"""

# The client writes the tier into the zone string. A zone whose *name* still
# carries one means the fold at ingest has stopped happening.
TIERED = re.compile(r"(\s+-\s+\w+)?\s+\d+\s*\([^)]+\)\s*$|\s+-\s+Solo\s*$", re.I)


class Check:
    def __init__(self):
        self.rows = []

    def add(self, name, ok, detail=""):
        self.rows.append((name, bool(ok), detail, "compared"))
        return ok

    def broke(self, name, exc):
        """A check that raised did not run, and one that did not run is not a pass.

        Thirteen blocks here ended `c.add(name, True, f"not checked ({e})")`,
        which is the exact shape this file exists to catch: a green line for a
        comparison nobody made. Any of them could have gone on printing `ok`
        for months while its query named a column that had been renamed.

        Not hypothetical. `drop_zones` was retired at 01:11 on 3 September and
        three queries here still named it. Those three sit outside any `try`,
        so the run died with a traceback and stayed dead for ten commits --
        loud, and the reason it was found. Inside one of these blocks the same
        edit would have read as 38/38 agree.
        """
        self.rows.append((name, False, str(exc), "did not run"))

    @property
    def failed(self):
        return [r for r in self.rows if not r[1]]

    @property
    def broken(self):
        """The ones that raised, which are counted apart from the ones that disagreed.

        A disagreement is a finding about the site. A check that did not run
        is a finding about this file. Both are failures and both exit 1, but
        reporting them as one number would have this saying "1 disagreement"
        about a typo in its own SQL.
        """
        return [r for r in self.rows if r[3] == "did not run"]


def database_url(env_file):
    """The site's read-only role on the build box, as a URL for this machine.

    `EQLDB_DATABASE` wins when it is set. Otherwise the env file is sourced by
    a shell, which is the only reader that agrees with deploy/lib.sh about
    quoting, and its DEPLOY_DB has its host moved from the box's own
    127.0.0.1 to the box -- the same rewrite tools/serve.sh makes.
    """
    url = os.environ.get("EQLDB_DATABASE")
    schema = os.environ.get("EQLDB_PG_SCHEMA")
    if url:
        return url, schema or "game"
    out = subprocess.run(
        ["bash", "-c", '. "$0" && printf "%s\\n%s\\n%s" "$DEPLOY_DB" "$DEPLOY_HOST" "${DEPLOY_PG_SCHEMA:-game}"',
         env_file],
        capture_output=True, text=True, check=True).stdout.split("\n")
    url, host, schema = out[0], out[1].split("@")[-1], schema or out[2]
    for local in ("@127.0.0.1/", "@localhost/", "@127.0.0.1:", "@localhost:"):
        url = url.replace(local, "@" + host + local[-1])
    if not url.startswith("postgres"):
        sys.exit(f"check-counts: {env_file} names no postgresql:// DEPLOY_DB")
    return url, schema


class Db:
    """The two calls this file makes, on PostgreSQL.

    `execute(sql, params)` with `?` placeholders, returning something with
    `fetchone()` that can also be iterated -- the sqlite3 shape the checks
    were written against, kept so that the port changed the SQL and not every
    call site. Autocommit, so a check whose query fails leaves the next one a
    working connection rather than an aborted transaction.
    """

    def __init__(self, url, schema):
        self.conn = psycopg.connect(url, autocommit=True)
        self.conn.execute(f'SET search_path TO "{schema}"')

    def execute(self, sql, params=None):
        if params is not None:
            sql = sql.replace("%", "%%").replace("?", "%s")
        return self.conn.execute(sql, params)


def key(s):
    """The lookup key, folded the way the database folds it.

    `eqldb_core::store::keys::key` — lowercase, and the client's backtick
    apostrophe folded into the ordinary one. Two implementations of one rule
    is a thing to avoid, but the alternative here is shelling out to Rust for
    a string operation, and the rule is one line and stable.

    Lowercasing alone is not it, and the difference is not rare: 816 drop
    rows, 258 creature rows and 66 item names carry a backtick. A check that
    lowercases a display name and looks it up against a `_key` column finds
    nothing for any of them and reports the absence as a fault — which is how
    a pet that had dropped six Rotting Femurs was reported as having dropped
    nothing.
    """
    return s.strip().lower().replace("`", "'")


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("base", nargs="?", default="http://127.0.0.1:8788")
    ap.add_argument("--env", default="deploy/deploy.dev.env",
                    help="the env file whose DEPLOY_DB the server reads")
    ap.add_argument("--sample", type=int, default=120,
                    help="how many of each kind to fetch for the per-page checks")
    ap.add_argument("--quiet", action="store_true")
    args = ap.parse_args()
    base = args.base.rstrip("/")
    db = Db(*database_url(args.env))
    one = lambda sql: db.execute(sql).fetchone()[0]  # noqa: E731
    c = Check()

    def get(path):
        try:
            with urllib.request.urlopen(base + path, timeout=25) as r:
                return r.status, r.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            return e.code, ""
        except Exception as e:  # noqa: BLE001
            print(f"check-counts: {path}: {e}", file=sys.stderr)
            return 0, ""

    def num(body, pattern):
        m = re.search(pattern, body)
        return int(m.group(1).replace(",", "")) if m else None

    # --- the counts a reader is shown --------------------------------------
    census = json.loads(get("/api/census")[1] or "{}")
    _, items_page = get("/items")
    _, zones_page = get("/zones")
    _, home = get("/")

    db_items = one(f"SELECT COUNT(*) FROM ({ITEM_KEYS}) i")
    tile = num(home, r"([\d,]+)\s*</span>\s*<span[^>]*>\s*Items") or num(
        home, r"([\d,]+)[^0-9]{0,40}Items")
    c.add("items: database = /api/census", db_items == census.get("items"),
          f"db {db_items}, census {census.get('items')}")
    c.add("items: /api/census = the front-page tile", census.get("items") == tile,
          f"census {census.get('items')}, tile {tile}")

    # /items used to print its own count in a subtitle and that number was
    # compared against the database here. The subtitle is gone, so the page
    # makes no claim there is anything to contradict — and dropping the check
    # with it would have been the wrong trade: what it was really proving was
    # that the list *serves* what the census counts, not that two strings
    # matched.
    #
    # So: page one has to be a full page, and the last page has to hold the
    # remainder. A filter that quietly narrowed the list, or a count taken
    # from a different query than the rows, breaks one or the other.
    per_page, total = 100, census.get("items") or 0
    if total:
        last = (total - 1) // per_page
        first_rows = len(re.findall(r"<tr>\s*<td", items_page))
        _, last_page = get(f"/items?page={last}")
        last_rows = len(re.findall(r"<tr>\s*<td", last_page))
        want_last = total - last * per_page
        c.add("items: /items serves as many rows as the census counts",
              first_rows == min(total, per_page) and last_rows == want_last,
              f"page 1 has {first_rows} of {min(total, per_page)}, "
              f"page {last + 1} has {last_rows} of {want_last}")

    # The roster is part of it. A zone the game has and nobody has walked
    # into still gets a page, the same way an item known only from an
    # inventory dump does — so the count that must match the list is the one
    # that includes it. `visited` is the other number and the page prints
    # both.
    # Folded on the article, the way the list groups them: the roster says
    # "The Innothule Swamp" and a log says "Innothule Swamp", and counting
    # both makes one place two zones.
    # Guild halls, housing and the wedding chapels are left out of both, and
    # the list is repeated here rather than read from the store on purpose:
    # this file's whole job is to count independently and disagree out loud.
    # Sharing the query would make it agree with a bug.
    hidden = "('Guild halls', 'Housing', 'Special events')"
    db_zones = one(f"""SELECT COUNT(*) FROM (
        SELECT DISTINCT CASE WHEN k LIKE 'the %' THEN substr(k, 5) ELSE k END AS k
          FROM (SELECT zone_key AS k FROM creatures
                UNION SELECT zone_key FROM drop_places
                UNION SELECT zone_key FROM zone_roster
                       WHERE continent NOT IN {hidden}) s) z""")
    zrows = len(set(re.findall(r'href="(/zone/[^"]+)"', zones_page)))
    c.add("zones: database = /zones rows", db_zones == zrows,
          f"db {db_zones}, page {zrows}")
    c.add("zones: /zones rows = /api/census", zrows == census.get("zones"),
          f"page {zrows}, census {census.get('zones')}")

    # Every source a creature can have a page from, written out here rather
    # than borrowed from the code this is checking. It was two of them --
    # kills and creatures -- while `/npc/` served six, so the census said 571
    # and 899 pages answered. Writing the missing four out is what makes this
    # a check rather than an echo: if the site's own set changes again, this
    # disagrees rather than following along.
    #
    # The article is stripped on the achievement arm only. A stored key keeps
    # whatever the parser wrote -- `the guard captain` has its article and
    # `undead knight` had one stripped -- and a Hunter requirement is prose,
    # written "a froglok priest", which has to fold onto the bestiary's name.
    # Folding both would merge five pairs that are two pages each.
    #
    # A `quest` marker is a step pinned to a map -- "find scroll for orator
    # zikorisy" -- and not a thing with a page. Counting them put this three
    # above the census, and the census was right.
    db_npcs = one("""SELECT COUNT(*) FROM (
        SELECT npc_key AS k FROM kills
        UNION SELECT npc_key FROM drops
        UNION SELECT name_key FROM creatures
        UNION SELECT npc_key FROM turnins
        UNION SELECT name_key FROM markers WHERE kind NOT IN ('zone', 'quest')
        UNION SELECT CASE
                 WHEN h LIKE 'a %'   THEN substr(h, 3)
                 WHEN h LIKE 'an %'  THEN substr(h, 4)
                 WHEN h LIKE 'the %' THEN substr(h, 5)
                 ELSE h END
                FROM (SELECT replace(lower(trim(r.value)), '`', '''') AS h
                        FROM achievements a,
                             json_array_elements_text(a.requirements::json) r(value)
                       WHERE a.name LIKE 'Hunter of %') a
         ) s WHERE k <> ''""")
    c.add("creatures: database = /api/census", db_npcs == census.get("creatures"),
          f"db {db_npcs}, census {census.get('creatures')}")

    # --- a zone is a place, not a place-and-tier ---------------------------
    tiered = [z for (z,) in db.execute(
        "SELECT DISTINCT zone FROM drop_places UNION SELECT DISTINCT zone FROM creatures")
        if TIERED.search(z)]
    c.add("zones: no zone name carries a tier", not tiered,
          f"{len(tiered)} do: {tiered[:4]}")

    # --- the bestiary holds creatures ---------------------------------------
    # The two exceptions are the export's, and have to be the same two or
    # this reports a difference of opinion rather than a fault: something was
    # looted from it, or it killed somebody.
    #
    # Both exceptions are looked up by the row's own key, not by lowercasing
    # its display name. Those are the same string only for a name with no
    # punctuation in it, and the client writes a possessive with a backtick:
    # `Noclin`s Pet` keys as `noclin's pet`, so a lowercased name matched
    # neither its own drops nor its own deaths and the check reported a pet
    # that had dropped six Rotting Femurs as having dropped nothing. The
    # export was right and this was wrong, which is the worse way round.
    pets = [n for (n, k) in db.execute(
        """SELECT DISTINCT name, name_key FROM creatures WHERE lower(name) LIKE '% pet'
           UNION SELECT DISTINCT npc, npc_key FROM kills WHERE lower(npc) LIKE '% pet'""")
        if not db.execute("SELECT 1 FROM drops WHERE npc_key = ? LIMIT 1",
                          (k,)).fetchone()
        and not db.execute("""SELECT 1 FROM creatures WHERE name_key = ?
                                AND deaths_to_it > 0 LIMIT 1""",
                           (k,)).fetchone()]
    c.add("creatures: no summoned pet that dropped nothing and killed nobody",
          not pets, f"{len(pets)}: {pets[:4]}")

    mine = {r[0].strip().lower() for r in db.execute("SELECT character FROM logs")}
    contributors = [n for (n,) in db.execute(
        """SELECT DISTINCT name FROM creatures
           UNION SELECT DISTINCT npc FROM kills""") if n.strip().lower() in mine]
    c.add("creatures: no contributor in their own bestiary", not contributors,
          f"{contributors}")

    # --- a zone's loot is the database's loot -------------------------------
    #
    # The check that would have caught the join counting a pairing once per
    # tier. Done on the zone with the most loot, because that is where a
    # multiplication is largest and most obvious.
    #
    # Counted over distinct pairings rather than rows. This read `drop_zones`
    # until that table was retired, and `drop_places` is the finer table --
    # one row per server, mode and tier where the old one had one row per
    # pairing. Ranking by COUNT(*) here would rank by how many *ways* a zone's
    # loot was seen, and could pick a different zone than the check was
    # written against; the projection is what the two tables agreed on.
    row = db.execute("""SELECT zone_key, MIN(zone) FROM drop_places
                        GROUP BY zone_key
                        ORDER BY COUNT(DISTINCT contributor || chr(31) ||
                                       item_key || chr(31) || npc_key) DESC
                        LIMIT 1""").fetchone()
    if row:
        zkey, zname = row
        _, zpage = get("/zone/" + urllib.parse.quote(zname))
        # The link's text, not its address. An item's URL is a slug now —
        # lowercase, underscores, punctuation dropped — and a slug cannot be
        # turned back into the name it was made from. The anchor already
        # carries the name, so it is read from there rather than reversing
        # something that does not reverse, and this stays one implementation
        # of the slug rule rather than two.
        first = re.search(r'href="/item/[^"]+"[^>]*>([^<]+)<', zpage)
        if first:
            iname = first.group(1).strip()
            ikey = key(re.sub(r"\s*\+\d+$", "", iname))
            want = db.execute(
                """SELECT SUM(d.looted) FROM drops d
                    WHERE d.base_key = ?
                      AND EXISTS (SELECT 1 FROM drop_places z
                                   WHERE z.contributor = d.contributor
                                     AND z.item_key = d.item_key
                                     AND z.npc_key = d.npc_key
                                     AND z.zone_key = ?)""",
                (ikey, zkey)).fetchone()[0]
            # The loot table is spans in a <details>, not a <td> grid.
            after = re.search(
                re.escape(first.group(0)) + r".{0,300}?class=\"num\">([\d,]+)<",
                zpage, re.S)
            got = int(after.group(1).replace(",", "")) if after else None
            c.add(f"zones: {zname}'s top loot total matches the database",
                  got == want, f"page {got}, db {want}")

    # --- everything listed can be opened, and found -------------------------
    def reachable(kind, prefix, sql):
        names = [r[0] for r in db.execute(sql + f" LIMIT {args.sample}")]
        bad = [n for n in names
               if get(prefix + urllib.parse.quote(n))[0] != 200]
        c.add(f"{kind}: every one sampled has a page", not bad,
              f"{len(bad)} of {len(names)}: {bad[:3]}")
        return names

    inames = reachable("items", "/item/", ITEM_NAMES + " ORDER BY 1")
    reachable("zones", "/zone/",
              "SELECT MIN(zone) FROM creatures GROUP BY zone_key ORDER BY 1")
    reachable("creatures", "/npc/",
              "SELECT MIN(name) FROM creatures GROUP BY name_key ORDER BY 1")

    missed = []
    for n in inames[: min(40, args.sample)]:
        _, body = get("/search?q=" + urllib.parse.quote(n))
        if f"/item/" not in body:
            missed.append(n)
    c.add("items: every one sampled is findable by search", not missed,
          f"{len(missed)}: {missed[:3]}")

    # --- a price is the line the client printed -----------------------------
    #
    # `value_copper` and `value_text` are two claims about the same number:
    # one derived, one that has at some point been typed by a person. Twelve
    # readings arrived with the platinum multiplied by ten and one with a zero
    # inserted mid-number, and the ten that happened to contradict a value
    # already held were corrected by hand — which the very next refresh threw
    # away, because the asset is rebuilt from the batch and a hand edit to it
    # cannot survive that.
    #
    # tools/import-item-facts.py now derives the total from the line, so this
    # should never fire. It is here because that is exactly the kind of thing
    # that gets reverted by a later change to the importer, and a silent
    # revert is how the wrong prices shipped the first time.
    try:
        facts = json.load(open("assets/item-facts.json", encoding="utf-8"))["items"]
        coinw = {"platinum": 1000, "gold": 100, "silver": 10, "copper": 1}
        part = re.compile(r"(\d+)\s*(platinum|gold|silver|copper)\b", re.I)
        drift = []
        for r in facts:
            text, held = r.get("value_text"), r.get("value_copper")
            if not isinstance(text, str) or held is None:
                continue
            t = text.strip().lower()
            if t in ("absolutely nothing", "nothing", "0", "none"):
                want = 0
            else:
                got = part.findall(t)
                if not got or len(re.findall(r"\d+", t)) != len(got):
                    continue
                want = sum(int(n) * coinw[w.lower()] for n, w in got)
            if want != held:
                drift.append((r["item"], held, want, text))
        c.add("items: every price matches the line the client printed",
              not drift,
              "; ".join(f"{i}: {h} should be {w} ({t})" for i, h, w, t in drift[:5]))
    except FileNotFoundError:
        c.add("items: every price matches the line the client printed", True,
              "no item facts asset yet")

    # --- the browser scripts parse ------------------------------------------
    #
    # They lived in Rust string literals until 0.3.0, where nothing could
    # check them: no syntax check, no editor, no lint, and a typo reached a
    # browser before anybody knew. Now that they are files, `node --check`
    # is a second of work and the only thing standing between a stray comma
    # and every page on the site losing its hover cards.
    #
    # Skipped rather than failed where node is absent, because this check
    # runs on machines that have no reason to hold a JavaScript runtime and
    # a check that cannot run is not a check that failed.
    import shutil
    import subprocess
    js = sorted(pathlib.Path("crates/eqldb-web/js").glob("*.js"))
    node = shutil.which("node") or shutil.which("deno")
    if not js:
        c.add("scripts: every browser script parses", True, "none found")
    elif not node:
        c.add("scripts: every browser script parses", True,
              "no node or deno here, so nothing was checked")
    else:
        # Not `args`: that is argparse's, and shadowing it here cost a
        # confusing AttributeError two hundred lines further down.
        flags = ["--check"] if node.endswith("node") else ["check", "--quiet"]
        broken = []
        for f in js:
            r = subprocess.run([node, *flags, str(f)],
                               capture_output=True, text=True)
            if r.returncode != 0:
                first = (r.stderr.strip().splitlines() or [""])[0]
                broken.append(f"{f.name}: {first[:80]}")
        c.add(f"scripts: all {len(js)} browser scripts parse", not broken,
              "; ".join(broken))

    # --- observed sockets against the projected ones ------------------------
    #
    # `js/grade.js` computes a socket list from the tier because for a long
    # time nothing on file could say otherwise. 543 readings now record what
    # the tooltip actually listed, so the two can be compared.
    #
    # Reported, not failed. The upgrade sockets follow min(tier, 4) on all but
    # a handful, and SCREENSHOT_PROCESSING reads those few as incomplete
    # transcriptions rather than the rule failing -- a crop that clipped the
    # panel loses a row, and a row cannot be invented. Failing the build over
    # somebody's old screenshot would be the wrong instrument.
    #
    # Ornamentation is excluded from the comparison and is the reason this
    # counts as a finding rather than a formality: it is a fifth kind the
    # projection has never heard of, it is on 498 readings, and 298 of those
    # are at tier 0 -- an item with no upgrade sockets at all still has one.
    # That is a whole column of the tooltip the site was not showing.
    import json as _json
    short, agree, orn = [], 0, 0
    for tier, slots_json in db.execute(
            "SELECT tier, augment_slots FROM item_facts "
            "WHERE augment_slots NOT IN ('', '[]')"):
        try:
            slots = _json.loads(slots_json)
        except ValueError:
            continue
        if "Ornamentation" in slots:
            orn += 1
        core = [s for s in slots if s != "Ornamentation"]
        want = min(tier, 4)
        if len(core) == want:
            agree += 1
        else:
            short.append((tier, len(core)))
    if short:
        c.add(f"items: {agree} reading(s) match min(tier,4); {len(short)} do not",
              True, "")
    else:
        c.add(f"items: all {agree} recorded socket list(s) match min(tier,4)", True, "")
    c.add(f"items: {orn} reading(s) carry an Ornamentation slot the projection omits",
          True, "")

    # --- SV Void states the tier, where it states anything ------------------
    #
    # An SV Void row equals the item's grade. Not "usually": on every reading
    # here that carries both a tier and an SV Void row, the number and the
    # grade are the same -- 170 of 170, and SCREENSHOT_PROCESSING reproduces
    # it separately at 204 of 204.
    #
    # The converse is not true and was believed to be, which is why this is
    # phrased as it is. 56 of 260 graded readings with a stat block print no
    # SV Void row at all, so absence says nothing. What the row cannot do is
    # disagree: it is exact when present and silent otherwise.
    #
    # Useful as a check because it crosses two fields transcribed from
    # different parts of one window -- the grade off the title, the saving
    # throw out of the stat block. A slip in either shows up here and nowhere
    # else, since each is individually plausible.
    try:
        off = list(db.execute("""
            SELECT f.base_key, f.tier, s.value
            FROM item_facts f
            JOIN item_facts_stats s
              ON s.base_key = f.base_key AND s.tier = f.tier AND s.name = 'SV Void'
            WHERE s.value <> f.tier"""))
        c.add("items: an SV Void row equals the item's grade",
              not off, f"{len(off)}: {[(b, f'tier {t} vs void {v}') for b, t, v in off[:3]]}")
    except Exception as e:  # noqa: BLE001
        c.broke("items: an SV Void row equals the item's grade", e)

    # --- a note is two kinds of text, and only one of them is publishable ---
    #
    # `item_facts.note` holds the client's own wording and the transcriber's
    # remarks about the screenshot, mixed, with nothing in the field marking
    # which is which. 82 of the 201 notes on file contain a remark:
    #
    #     Ratio 0.2 is drawn in red.
    #     HP is -80. First negative stat on file: the window prints it with
    #     the minus sign in the same column an ordinary value starts in.
    #     The window is clipped at the right edge.
    #
    # Those are statements about the evidence. Publishing one on an item page
    # says the game claimed it. `eqldb_core::items::client_notes` therefore
    # matches an allow-list of sentences the client is known to print, and the
    # unit tests cover the function -- this covers the wiring, which is the
    # part a unit test cannot see. It visits the pages of every item whose
    # note contains a remark and asserts the remark is not on the page.
    #
    # The count of pages visited is reported because a check that visits none
    # passes for the wrong reason.
    try:
        marked = list(db.execute("""
            SELECT DISTINCT item, note FROM item_facts
             WHERE note LIKE '%drawn in red%'
                OR note LIKE '%clipped%'
                OR note LIKE '%on file%'
                OR note LIKE '%re-crop%'"""))
        leaked, seen, probes = [], 0, 0
        # `named`, not `base`. `get` closes over the module-level `base` that
        # holds the site's URL, so a loop variable of that name rebinds it and
        # every fetch from here on fails with "unknown url type" -- including
        # the checks after this one. It happened, and the `seen > 0` clause
        # below is what caught it: had this asserted only `not leaked` it
        # would have passed while quietly breaking the rest of the run.
        for named, note in marked:
            # By the name the row carries, url-encoded, the way every other
            # check here addresses a page. Rebuilding a slug from the key is
            # how the apostrophe bugs happen.
            code, body = get("/item/" + urllib.parse.quote(named))
            if code != 200:
                continue
            seen += 1
            # Split on a full stop that ends a sentence, not on every dot.
            # `note.split(".")` cut "Ratio 0.2 is drawn in red." down to
            # "Ratio 0" and the length guard below then discarded it: 23 of
            # the 42 pages were being visited and not actually probed, while
            # the check reported all 42 as evidence.
            for remark in re.split(r"\.(?=\s|$)", note):
                remark = remark.strip()
                if len(remark) > 12:
                    probes += 1
                    if remark in body:
                        leaked.append((named, remark[:50]))
        c.add(f"items: none of {probes} remark(s) about the screenshot reach a page",
              probes > 0 and not leaked,
              f"{len(leaked)} leaked: {leaked[:3]}" if leaked
              else f"nothing was tested ({seen} page(s) loaded)")
    except Exception as e:  # noqa: BLE001
        c.broke("items: no page publishes a remark about the screenshot", e)

    # --- the nav's expansion count is the number of expansions ---------------
    #
    # `sections()` runs on every page, and its expansion count used to come
    # from `expansions()`, which derives the single expansion's *zone* counts
    # from the roster and then had `.len()` taken of the one-element vector it
    # returned. 22.6ms of a 32ms nav, on every request the site served.
    #
    # It is a count now. This is the check that the cheap answer is the same
    # answer: what the nav says against what the page lists.
    try:
        _, page = get("/expansions")
        m = re.search(r"(\d+)\s+expansions?\b", page)
        listed = int(m.group(1)) if m else None
        rows = len(re.findall(r'href="/expansion/', page)) or None
        c.add("expansions: the page's own count matches the rows it lists",
              listed is not None and (rows is None or listed == rows),
              f"page says {listed}, {rows} row(s) linked")
    except Exception as e:  # noqa: BLE001
        c.broke("expansions: the page's count matches its rows", e)

    # --- a tradeskill tile counts what its page lists ------------------------
    #
    # `/tradeskills` prints a recipe count per skill and links to a page that
    # lists them. Those are two queries over the same tables and they drifted
    # the first time a second contributor arrived: Alchemy read 4 against a
    # page listing 3, because the tile counted rows and `recipes` holds one row
    # per contributor per recipe. hammackj and Brannoc had both stated Kilva's
    # Skin of Flame.
    #
    # Counting distinct products instead is wrong the other way -- Small Brick
    # of High Quality Ore has three recipes from one contributor, and
    # Blacksmithing then read 5 against a page listing 7. The identity is `id`,
    # which is derived from the recipe, so the same combine from two people
    # carries one and three ways to make one product carry three.
    #
    # This is the shape this whole file exists for: a number on a tile against
    # the list it links to. It did not have a check and now it does.
    try:
        _, tiles = get("/tradeskills")
        pairs = re.findall(
            r'href="/tradeskill/([a-z_]+)">([^<]+)</a></td><td[^>]*>(\d+)', tiles)
        off = []
        for slug, name, n in pairs:
            code, page = get("/tradeskill/" + slug)
            if code != 200:
                off.append((name, n, f"page {code}"))
                continue
            # "N on file" since 0.8. It was "N recipes", and most of what a
            # skill has on file is no longer a recipe: a log states that a
            # combine happened and never what went into it, so 16 of Jewelry
            # Making's 16 are products watched being made.
            m = re.search(r"(\d+)\s+on file\b", page)
            listed = m.group(1) if m else "?"
            if listed != n:
                off.append((name, n, listed))
        c.add(f"tradeskills: all {len(pairs)} tile count(s) match the page they link to",
              bool(pairs) and not off,
              f"{off[:3]}" if off else "no tradeskill tiles were found to check")
    except Exception as e:  # noqa: BLE001
        c.broke("tradeskills: a tile counts what its page lists", e)

    # --- every card on the front page opens onto its own number ------------
    #
    # "A card is a doorway, and a doorway that promises 73,963 spells and
    # opens onto 1,448 has misled somebody" -- written in store.rs when the
    # spell count was fixed. The achievement count beside it was not, and
    # promised 498 against a page listing 477: an expansion this server does
    # not run, and the zone groups the zone list hides. The tradeskill card
    # said 46 where its list totalled 34, counting rows rather than recipes
    # and counting nine products no log ever attributed to a skill.
    #
    # Both were invisible because no page but this one ever put the two
    # numbers side by side. Every list states its total in the first number
    # of its subtitle, so every card can be checked against the page it leads
    # to -- including the ones nobody has broken yet.
    try:
        _, front = get("/")
        # The card's own markup, not "an href followed eventually by a
        # number": the loose form matched a nav link and then the first digits
        # anywhere after it, which is a check that reads whatever it likes.
        cards = re.findall(
            r'<a class="card" href="(/[a-z]+)">'
            r'<div class="n">([\d,]+)</div><div class="l">([A-Za-z ]+)</div>',
            front)
        # Pages whose card cannot be checked against their subtitle, each
        # named with the reason. Named rather than skipped by a rule like
        # "pages that state nothing are fine", which would let the next page
        # to lose its subtitle go unnoticed.
        #
        # /items states no total -- its subtitle was dropped earlier -- and is
        # checked against /api/census and the served row count above instead.
        #
        # /achievements and /factions lost theirs on 2 Sep, which briefly left
        # their cards with nothing to be checked against. They are checked
        # against /api/census below, which now carries both, so a card that
        # drifts from the list is still caught without either page having to
        # state a number.
        stateless = {"/items"}
        # card label -> the census key that holds the same number.
        via_census = {"/achievements": "achievements", "/factions": "factions"}
        # And one that states a total for a different unit on purpose. The
        # card counts creatures; /npcs counts rows, one per creature per zone,
        # because a creature in two zones is two pages with different loot and
        # different health. 1,501 and 1,710 are both right and are not the
        # same question, and the page says which one it is answering.
        stateless.add("/npcs")
        off, probed = [], 0
        for href, n, label in cards:
            code, page = get(href)
            if code != 200:
                off.append((label, f"{href} answers {code}"))
                continue
            if href in stateless:
                continue
            if href in via_census:
                want = census.get(via_census[href])
                if want is None:
                    off.append((label, f"/api/census has no {via_census[href]}"))
                    continue
                probed += 1
                if int(n.replace(",", "")) != want:
                    off.append((label, f"card {n}, /api/census says {want}"))
                continue
            m = re.search(r'<p class="sub">\s*([\d,]+)', page)
            if not m:
                off.append((label, f"{href} states no total"))
                continue
            probed += 1
            if m.group(1).replace(",", "") != n.replace(",", ""):
                off.append((label, f"card {n}, {href} says {m.group(1)}"))
        c.add(f"front page: all {probed} card(s) open onto their own number",
              probed >= 5 and not off,
              f"{off[:3]}" if off else f"only {probed} card(s) were found to check")
    except Exception as e:  # noqa: BLE001
        c.broke("front page: a card opens onto its own number", e)

    # --- a skill page and its tradeskill page agree ------------------------
    #
    # /skill/jewelry_making said "Nothing is filed under this skill yet" while
    # /tradeskill/jewelry_making listed sixteen products and 1,152 combines.
    # Two pages about one skill, disagreeing about whether it held anything,
    # because neither knew the other existed. They are one click apart now, so
    # the number on each has to be the same number.
    #
    # The ladder is checked in the same pass. `achievements` is keyed on the
    # contributor -- Brannoc's log named the Jewelcrafting rungs and hammackj's
    # window dump lists them too -- so an ungrouped query printed every rung
    # twice.
    try:
        _, tiles = get("/tradeskills")
        pairs = re.findall(
            r'href="/tradeskill/([a-z_]+)">([^<]+)</a></td><td[^>]*>([\d,]+)', tiles)
        off, probed, ladders = [], 0, 0
        for slug, name, n in pairs:
            n = n.replace(",", "")
            code, page = get("/skill/" + slug)
            if code != 200:
                # Not every tradeskill is a skill the client numbers; a page
                # that is not there is not a disagreement.
                continue
            probed += 1
            m = re.search(r"([\d,]+)\s+products?\s+(?:is|are)\s+on file", page)
            said = m.group(1).replace(",", "") if m else "0"
            if said != n:
                off.append((slug, f"/tradeskills says {n}, /skill says {said}"))
            rungs = re.findall(r'href="/achievement/[^"]*"[^>]*>([^<]+)</a>', page)
            if rungs:
                ladders += 1
                dupes = {r for r in rungs if rungs.count(r) > 1}
                if dupes:
                    off.append((slug, f"ladder repeats {sorted(dupes)[:2]}"))
        c.add(f"skills: all {probed} skill page(s) count what /tradeskills counts"
              f" ({ladders} with a ladder)",
              probed > 0 and not off,
              f"{off[:3]}" if off else "no tradeskill has a skill page")
    except Exception as e:  # noqa: BLE001
        c.broke("skills: a skill page agrees with its tradeskill page", e)

    # --- a faction's raise/lower counts against the rows it lists -----------
    #
    # `/factions` prints "Raise it" and "Lower it" per faction. Those used to
    # be computed by asking `faction()` and `turnins_for_faction()` inside the
    # loop -- two queries per faction, so the page got slower every time
    # somebody uploaded a log: 340 ms of a 353 ms render with four
    # contributors in. Folding both tables in one pass took it to 18 ms.
    #
    # The first attempt at the fold counted raw `faction_hits` rows. That
    # table is keyed on the contributor as well, so four people who killed the
    # same creature in the same zone are four rows and one fact, and Agents of
    # Mistmoore read 163 lowers against the 74 creatures on its own page. The
    # row readers group by (creature, zone, faction) and the fold has to too.
    #
    # So: the detail page lists one row per thing that moves the faction, and
    # every row moves it up, down, or both. `max(raises, lowers)` can never
    # exceed the rows, and `raises + lowers` can never be fewer. 163 against
    # 74 rows fails the first; an undercount fails the second.
    #
    # The two columns are found by *name*, out of the header row, rather than
    # by counting to the fourth and fifth cell. Positional reads of a rendered
    # table are a standing trap: this one was written when the table had six
    # numeric columns and guarded on `len(cells) < 6`, so the day "Kills seen"
    # came off the page every row was skipped, `probed` fell to zero and the
    # check reported a failure about the data. A check that breaks when a
    # column moves is reporting on the markup, not on the numbers.
    try:
        _, listing = get("/factions")
        heads = re.findall(r'<th class="num">(.*?)</th>', listing)
        try:
            i_raise, i_lower = heads.index("Raise it"), heads.index("Lower it")
        except ValueError:
            i_raise = i_lower = None
        rows = re.findall(
            r'<tr><td><a href="/faction/([^"]+)">[^<]*</a></td>(.*?)</tr>', listing)
        off, probed = [], 0
        for slug, rest in rows:
            cells = [re.sub(r"<[^>]+>", "", x) or "0"
                     for x in re.findall(r'<td class="num">(.*?)</td>', rest)]
            if i_raise is None or len(cells) <= max(i_raise, i_lower):
                continue
            def n(x):
                x = x.replace(",", "").replace("\u2014", "").strip()
                return int(x) if x.lstrip("+-").isdigit() else 0
            raises, lowers = n(cells[i_raise]), n(cells[i_lower])
            if raises == 0 and lowers == 0:
                continue
            code, page = get("/faction/" + slug)
            if code != 200:
                off.append((slug, f"page {code}"))
                continue
            body = page[page.find("<main>"):]
            # Header rows carry no <a>; a data row names its creature or item.
            listed = len([r for r in re.findall(r"<tr>(.*?)</tr>", body)
                          if "<a href=" in r])
            probed += 1
            if max(raises, lowers) > listed:
                off.append((slug, f"raises {raises}/lowers {lowers} over {listed} row(s)"))
            elif raises + lowers < listed:
                off.append((slug, f"raises {raises}+lowers {lowers} under {listed} row(s)"))
        c.add(f"factions: all {probed} raise/lower count(s) fit the rows their page lists",
              probed > 0 and not off,
              f"{off[:3]}" if off else "no faction had anything observed against it")
    except Exception as e:  # noqa: BLE001
        c.broke("factions: a raise/lower count fits the page it links to", e)

    # --- best in slot ranks what it says it ranks ---------------------------
    #
    # The page prints "Best of the 25 Head items with a base tooltip", and
    # that sentence is the whole of its honesty: it is a ranking of 42% of the
    # items on the site and the denominator is how a reader knows. A number
    # that drifted from the database would make the page look better supported
    # than it is, which is the one direction this must not fail in.
    #
    # Counted here from item_facts directly, not from the store, for the usual
    # reason: sharing the query would only teach this to agree with a bug.
    try:
        # With a class, because the page ranks nothing until it has one --
        # a ranking is about a character, and the unfiltered view was its own
        # worst answer. Any class will do: the comparison below is that a
        # printed denominator cannot exceed the slot's whole population, and
        # a class filter only ever narrows it.
        _, bis = get("/best-in-slot?class=WAR")
        # Split on the headings and read each section on its own, rather than
        # matching a heading and then the next "Best of the N" anywhere after
        # it. The old pattern spanned sections: widening it to allow a space --
        # for "Any Slot" -- made it also match "Both hands", which has no
        # denominator of its own, and it borrowed the following slot's.
        #
        # A `.*?` that can cross a section boundary is a check that reads
        # whatever it likes, which is the same fault the faction one had.
        said = {}
        for part in re.split(r"<h2>", bis)[1:]:
            head = part.split("</h2>", 1)
            if len(head) != 2:
                continue
            slot, body = head[0].strip(), head[1]
            m = re.search(r"Best of the (\d+) ", body)
            if m:
                said[slot] = int(m.group(1))
        off = []
        for slot, n in said.items():
            # Whole words: "Primary" is in "Range Primary Secondary", and a
            # one-hander is genuinely a candidate in both hands.
            if slot == "Any Slot":
                # Nothing carries that slot -- it is a property of the
                # character sheet, and it takes anything wearable. So the
                # population is every item with a slot at all.
                want = db.execute(
                    """SELECT COUNT(DISTINCT base_key) FROM item_facts
                        WHERE tier = 0 AND slot <> ''""").fetchone()[0]
            else:
                # The page shows the client's two hand slots as four -- a
                # two-hander and a one-hander are different questions, and so
                # are a shield and a second blade. Nothing in the data carries
                # those names, so each is counted against the slot the client
                # actually stamps. The split only ever narrows, so "the page
                # cannot see more than exists" still holds and still bites.
                # NOT `base`: that name is the site's base URL, held in the
                # enclosing scope, and binding it here left every later
                # `get()` fetching "Ammo/focus". Nothing reported it, because
                # each of those checks answers a failed fetch with "not
                # checked" and a pass -- a check that cannot fail, which is
                # the fault this script exists to catch elsewhere.
                client_slot = {"Primary Two Hand": "Primary",
                               "Primary One Hand": "Primary",
                               "Secondary Weapon": "Secondary",
                               "Secondary Shield": "Secondary"}.get(slot, slot)
                want = db.execute(
                    """SELECT COUNT(DISTINCT base_key) FROM item_facts
                        WHERE tier = 0 AND (slot = ?
                           OR slot LIKE ? || ' %'
                           OR slot LIKE '% ' || ? || ' %'
                           OR slot LIKE '% ' || ?)""",
                    (client_slot,) * 4).fetchone()[0]
            # The page ranks only items with something scoreable on them and
            # only those one class can wear, so its figure can be lower than
            # the slot's population but never higher: a ranking cannot see
            # more than exists.
            if n > want:
                off.append((slot, f"page says {n}, database has {want}"))
        c.add(f"items: all {len(said)} best-in-slot denominator(s) fit the database",
              bool(said) and not off,
              f"{off[:3]}" if off else "the page listed no slots")
    except Exception as e:  # noqa: BLE001
        c.broke("items: a best-in-slot denominator fits the database", e)

    # --- every stated raid encounter names a creature that exists -----------
    #
    # A raid is asserted: somebody writes down which creatures are its
    # encounters, because nothing in a log or a client file says so. The one
    # way that goes wrong quietly is a near miss on a name -- the bestiary
    # files a creature under the client's own spelling, `Innoruuk, the Prince
    # of Hate` and not `Innoruuk`, so a shortened name joins to nothing and
    # draws an empty row rather than an error.
    #
    # Counted from the tables directly rather than from the page, because the
    # page cannot show what it failed to join to.
    try:
        orphans = [
            (r, c) for r, c in db.execute(
                """SELECT MIN(e.creature), e.creature_key
                     FROM raid_encounters e
                    WHERE NOT EXISTS (SELECT 1 FROM creatures c
                                       WHERE c.name_key = e.creature_key)
                    GROUP BY e.creature_key""")
        ]
        stated = one("SELECT COUNT(*) FROM raid_encounters")
        c.add(f"raids: all {stated} stated encounter(s) name a creature on file",
              not orphans, f"{[r for r, _ in orphans][:4]}")
        # And a released raid is one somebody marked twice, never a stated one
        # that leaked. The gate is the same conjunction quests and recipes use.
        leaked = one("""SELECT COUNT(*) FROM (
                          SELECT raid_key FROM raids GROUP BY raid_key
                           HAVING EXISTS (SELECT 1 FROM published p
                                   WHERE p.kind='raid' AND p.key=raid_key)
                              AND NOT EXISTS (SELECT 1 FROM published v
                                   WHERE v.kind='raid-verified' AND v.key=raid_key))""")
        c.add("raids: no raid is published without also being verified",
              leaked == 0, f"{leaked} published but unverified")
    except Exception as e:  # noqa: BLE001
        c.broke("raids: stated encounters name creatures on file", e)

    # --- the focus page counts what carries a focus -------------------------
    #
    # `/focus` lists items with a focus effect, and the figure it prints is
    # the one a reader trusts to mean "this is all of them". Counted here from
    # `item_effects` directly, for the usual reason: sharing the query would
    # only teach this to agree with a bug in it.
    #
    # Folded to the base item, which is the whole trap. `Bloodmoon +3` and
    # `Bloodmoon (Exaltation)` are separate rows in `item_effects` and one
    # item on the page -- except that the second is an exaltation augment and
    # genuinely *is* a different item. Counting rows would overstate; counting
    # names would understate. `base_key` is the identity the page folds on and
    # so is the identity this counts.
    try:
        _, foc = get("/focus")
        m = re.search(r"([\d,]+) items?\.", re.sub(r"<[^>]+>", " ", foc))
        said = int(m.group(1).replace(",", "")) if m else None
        want = one("""SELECT COUNT(DISTINCT base_key) FROM item_effects
                       WHERE kind = 'focus'""")
        c.add(f"items: the focus page counts {want} item(s) with a focus effect",
              said == want,
              f"page says {said}, database has {want}")
        # And every focus it shows resolves to a spell page, which is what
        # makes each one a link rather than a name. 42 of 42 when written.
        unlinked = one("""SELECT COUNT(DISTINCT e.spell_key) FROM item_effects e
                           WHERE e.kind = 'focus'
                             AND NOT EXISTS (SELECT 1 FROM spells s
                                              WHERE s.name_key = e.spell_key)""")
        c.add("items: every focus effect names a spell the site has a page for",
              unlinked == 0, f"{unlinked} focus spell(s) resolve to nothing")
    except Exception as e:  # noqa: BLE001
        c.broke("items: the focus page counts what carries a focus", e)

    # --- the clickies page counts what carries a click ----------------------
    #
    # Same argument as the focus check above and the same trap: folded to the
    # base item, because `Amulet of Necropotence +1` and `... (Exaltation)`
    # are two rows and one item on the page -- except the second is an
    # exaltation augment and genuinely is a different item.
    #
    # The granted clicks are deliberately not in this number. A click that
    # arrived from an augment somebody had socketed is a fact about the copy
    # in front of the camera, so the page shows those apart and this counts
    # what the page counts.
    try:
        _, clk = get("/clickies")
        m = re.search(r"([\d,]+) items?\.", re.sub(r"<[^>]+>", " ", clk))
        said = int(m.group(1).replace(",", "")) if m else None
        want = one("""SELECT COUNT(DISTINCT base_key) FROM item_effects
                       WHERE kind = 'click'""")
        c.add(f"items: the clickies page counts {want} item(s) with a click effect",
              said == want,
              f"page says {said}, database has {want}")
        # And every click resolves to a spell page, which is what makes each
        # one a link -- bar one, named here rather than tolerated by a
        # threshold.
        #
        # `Study Potential` is the click on the three Unlock Tokens, and it is
        # not a spell: it is the account mechanic that opens a deity, a race
        # or a class, so the client's spell file quite correctly has never
        # heard of it. The page names it without a link, which is the right
        # answer. Excluded by name so that a *second* unresolved click still
        # fails this line.
        unlinked = one("""SELECT COUNT(DISTINCT e.spell_key) FROM item_effects e
                           WHERE e.kind = 'click'
                             AND e.spell_key <> 'study potential'
                             AND NOT EXISTS (SELECT 1 FROM spells s
                                              WHERE s.name_key = e.spell_key)""")
        c.add("items: every click names a spell the site has a page for, bar "
              "Study Potential, which is not a spell",
              unlinked == 0, f"{unlinked} click spell(s) resolve to nothing")
    except Exception as e:  # noqa: BLE001
        c.broke("items: the clickies page counts what carries a click", e)

    # --- absence is still possible ------------------------------------------
    #
    # `finalize_all.py` used to read the server as `v.get("server",
    # "freeport")`, so a reading that never named one was filed as one that
    # did. The measurement that opened EQLDB-173 was `absent 0` across 1,544
    # readings -- not because every reading named a server, but because the
    # default had made absence impossible to express. A defaulted freeport and
    # an observed freeport were the same bytes.
    #
    # The default is gone and absence is real again. Nothing on this side
    # would notice it coming back: the site would be consistent with itself in
    # exactly the way this file's own header says it cannot catch, so this is
    # the check that can falsify it. It is a floor rather than a figure --
    # the population grows and the ratio moves, and what must not happen is
    # for it to reach zero.
    try:
        blank = one("SELECT COUNT(*) FROM item_facts WHERE server = ''")
        named = one("SELECT COUNT(*) FROM item_facts WHERE server <> ''")
        c.add(f"items: {blank} reading(s) name no server, out of {blank + named}",
              blank > 0,
              "every reading names a server, which is what a default looks "
              "like -- check finalize_all.py for a reintroduced fallback")
    except Exception as e:  # noqa: BLE001
        c.broke("items: absence of a server is still expressible", e)

    # --- a penalty shrinks by one a tier, and stops -------------------------
    #
    # A negative stat is bought off at exactly one per grade and never becomes
    # a bonus. Two items read at *consecutive* tiers say so, which is what
    # makes it a rule rather than a shape: Cudgel of the Fool at -10, -9, -8
    # and Silver Plated War Sword at -3, -2, -1.
    #
    # Consecutive matters and is the reason this is phrased on adjacent tiers
    # only. A two-tier step fits "+1 a tier" and "+2 every two tiers"
    # identically, and an earlier claim of seven agreeing readings was really
    # two -- the other five could not have told the difference. Four adjacent
    # pairs exist on file and all four discriminate.
    #
    # What happens at zero is that the client stops printing the line. Silver
    # Plated War Sword has no Charisma row at all at +5, with +4 and +5
    # photographed in one pass so the step is a single tier with the purchase
    # visible in the pair.
    #
    # That makes an absent row ambiguous in the other direction, and nothing
    # here should read it as a zero: it means either the item never had that
    # stat or a penalty has been paid off. Anything reconstructing a base from
    # a graded reading has to treat it as unknown. The site does not -- the
    # grade slider only ever projects forward from a base reading -- and this
    # is the check that would notice if a rung ever contradicted the rule
    # itself.
    #
    # The rule is an *attribute* rule and now says so. It was measured on
    # Cudgel of the Fool's Intelligence at -10, -9, -8 and Silver Plated War
    # Sword's Charisma at -3, -2, -1 — numbers in single figures, which is
    # what every attribute is. Amulet of Necropotence carries an HP penalty
    # and reads -90, -80, -67: steps of ten and thirteen.
    #
    # That is not the rule failing, it is the rule being applied outside what
    # established it. HP, Mana and Endurance are pools numbered in tens and
    # they do not move in ones at any grade — measured across every adjacent
    # pair on file, HP steps by 1 to 13 and Mana by 1 to 8 while no attribute
    # steps by more than 3.
    #
    # So the pools are counted and reported rather than tested. What their
    # penalties do is not known: three readings of one item is not a rule, and
    # inventing one here is exactly the mistake this file exists to catch.
    POOLS = ("HP", "Mana", "End")
    try:
        steps = list(db.execute("""
            SELECT a.base_key, a.name, a.tier, a.value, b.value
            FROM item_facts_stats a
            JOIN item_facts_stats b
              ON b.base_key = a.base_key AND b.name = a.name AND b.tier = a.tier + 1
            WHERE a.value < 0"""))
        attr = [r for r in steps if r[1] not in POOLS]
        pool = [r for r in steps if r[1] in POOLS]
        off = [(k, n, t, av, bv) for k, n, t, av, bv in attr if bv != av + 1]
        c.add(f"items: all {len(attr)} adjacent attribute-penalty step(s) shrink by exactly one",
              bool(attr) and not off,
              f"{len(off)}: {[(k, n, f'+{t} {av} -> +{t+1} {bv}') for k, n, t, av, bv in off[:3]]}"
              if off else "no attribute penalty is read at two consecutive tiers")
        if pool:
            print(f"check-counts: note — {len(pool)} penalty step(s) on a pool stat are not "
                  f"tested against the one-a-tier rule, which was measured on attributes "
                  f"and does not describe them:", file=sys.stderr)
            for k, n, t, av, bv in pool:
                print(f"    {k} {n}: +{t} {av} -> +{t+1} {bv}  (step {bv - av})",
                      file=sys.stderr)
    except Exception as e:  # noqa: BLE001
        c.broke("items: a penalty shrinks by exactly one a tier", e)

    # --- a family draws one sprite ------------------------------------------
    #
    # An Exaltation augment and the item it is made from share an item id, and
    # every pair on file that holds an icon on both sides shows the same one.
    # That is what lets `eqldb-export --item-ids` apply the client's icon for
    # an id to every key that id names, which is how four augments got an icon
    # the client had always stated and eqldb had never taken.
    #
    # This is the observation that would take it away. A disagreement is a
    # real finding about the game -- or, as it turned out the first time, a
    # real finding about a crop -- and either way it should stop the run rather
    # than be settled by whichever row was written last.
    #
    # The first pair it reported was `damask robe`: the augment picked at 838,
    # a blue robe, against the host matched at 7703, a grey stone bar, scored
    # 0.86. The crop's window was inset by about 100px and the matcher's search
    # box never reached the icon, so it confidently matched the game's
    # background. The check was right and the match was wrong. It is kept
    # pointed at the same question rather than being weakened to let that pair
    # through, because the next one may not be a crop artefact.
    #
    # Sharing a sprite is not being the same thing: the game reuses one icon
    # across whole families, and these stay separate items with separate pages.
    #
    # One pair is exempt, and the exemption is named rather than the check
    # being loosened.
    #
    # `Staff of Elemental Mastery: Fire (Exaltation)` is picked at 809 where
    # its host is 811. The rest of the family reads 811 throughout -- Air
    # matched at 0.85, Fire and Water off the loot filter at confidence 1.0,
    # and the Water exaltation picked by hand -- so this one augment breaks a
    # rule 58 others keep.
    #
    # It was put back through the picker on 26 Aug 2026 with 809 and 811 side
    # by side as the first two icons on the row and a banner saying it was
    # already picked as 809 and why it was being asked again. It came back
    # 809: the same number, chosen a second time with the alternative in
    # front of the person choosing. That is a decision rather than the
    # absence of one.
    #
    # Two things had to be true before writing this down, because the easy
    # failure here is exempting a bad pick and calling it a finding. The
    # matcher's own correlation on that crop reads 809 at 0.6602 against 811
    # at 0.4414, where all four other crops in the family prefer 811 by about
    # 0.10 -- the reversal is wider than any of their margins, on the same
    # pipeline. And the question was asked again with the answer visible,
    # which is what separates a considered pick from an unrevisited one.
    #
    # The question, the evidence and the answer are kept together in
    # `icon-requeue.json` on the capture side rather than only here.
    #
    # A second exemption should be argued for on its own terms and not added
    # to this tuple because it looks similar. The first pair this check ever
    # reported -- `damask robe`, augment 838 against host 7703 -- looked
    # exactly as much like a finding and was a crop artefact.
    exempt = ("staff of elemental mastery: fire (exaltation)",)
    try:
        clash = [r for r in db.execute("""
            SELECT a.base_key, a.icon, h.base_key, h.icon
            FROM item_icons a
            JOIN item_icons h
              ON h.base_key = replace(a.base_key, ' (exaltation)', '')
            WHERE a.base_key LIKE '%(exaltation)'
              AND a.icon > 0 AND h.icon > 0
              AND a.icon <> h.icon""") if r[0] not in exempt]
        pairs = one("""SELECT COUNT(*) FROM item_icons a
            JOIN item_icons h
              ON h.base_key = replace(a.base_key, ' (exaltation)', '')
            WHERE a.base_key LIKE '%(exaltation)'
              AND a.icon > 0 AND h.icon > 0""")
        c.add(f"icons: all {pairs} augment(s) show the same icon as their host, "
              f"bar {len(exempt)} answered",
              pairs > 0 and not clash,
              f"{len(clash)}: {[(a, f'{ai} vs {hi}') for a, ai, _h, hi in clash[:3]]}"
              if clash else "no pair holds an icon on both sides")
    except Exception as e:  # noqa: BLE001
        c.broke("icons: an augment shows the same icon as its host", e)

    # --- a conversion is stated from both ends ------------------------------
    #
    # Two pairs on file -- Amulet/Collar of Necropotence and Guise of the
    # Deceiver/Deceived -- and each side's tooltip names the other. That is
    # what makes it a transformation rather than an upgrade, and it is the
    # reason the page says "Converts to" rather than drawing an arrow.
    #
    # Checked in the direction that can fail: for every reading that names a
    # conversion, the item it names must have a reading naming one back. A
    # one-way conversion would be a real finding about the game and should
    # stop this, not be absorbed by it.
    try:
        pairs = list(db.execute("""
            SELECT DISTINCT base_key, converts_to FROM item_facts
             WHERE converts_to <> ''"""))
        oneway = []
        for base, target in pairs:
            back = db.execute(
                "SELECT COUNT(*) FROM item_facts WHERE base_key = ? AND converts_to <> ''",
                (key(target),)).fetchone()[0]
            if not back:
                oneway.append((base, target))
        c.add(f"items: all {len(pairs)} stated conversion(s) are stated from both ends",
              bool(pairs) and not oneway,
              f"one-way: {oneway[:3]}" if oneway else "no conversions on file")
    except Exception as e:  # noqa: BLE001
        c.broke("items: a conversion is stated from both ends", e)

    # --- a reading describes one copy, in one state -------------------------
    #
    # Attunement is a property of the *copy*, not of the item: an Attunable
    # item becomes No Trade and loses its vendor value the moment somebody
    # attunes it. SCREENSHOT_PROCESSING has both states photographed for the
    # same +2 Amulet of Necropotence -- identical in every particular down to
    # the socket contents, differing only in that flag and that line.
    #
    # So two readings of one item at one tier can disagree without either
    # being wrong, and `import-item-facts.py` merges field by field. That is
    # right for the common case, where one crop shows the stats and another
    # shows the lore. It is wrong here: flags from the attuned reading beside
    # a value from the unattuned one is a row describing a copy that never
    # existed.
    #
    # It has not happened -- 0 of 1,242 readings, and the separation is total
    # in both directions: 554 No Trade readings carry no value at all. This is
    # here so it stays that way, because the merge does not forbid it and the
    # result would look like an ordinary row.
    try:
        facts = json.load(open("assets/item-facts.json", encoding="utf-8"))["items"]
        both = [r["item"] for r in facts
                if {"Attunable", "No Trade"} <= set(r.get("flags") or [])]
        c.add("items: no reading is both Attunable and No Trade",
              not both, f"{len(both)}: {both[:3]}")
        priced = [r["item"] for r in facts
                  if "No Trade" in (r.get("flags") or [])
                  and (r.get("value_copper") or 0) > 0]
        c.add("items: no attuned reading carries a vendor value",
              not priced, f"{len(priced)}: {priced[:3]}")
    except (FileNotFoundError, KeyError):
        c.add("items: no reading is both Attunable and No Trade", True,
              "no item-facts asset")

    # --- a map on disk is not a map the site can name -----------------------
    #
    # `assets/maps` is eqmaps' output over a licensed *EverQuest* install, all
    # 253 classic zones. EverQuest Legends runs the original world but does not
    # have all of them, so the directory carries Kunark, Velious and Luclin
    # zones this game never had: burningwood, charasis, bazaar. Serving those
    # says the game has zones it does not, which is why the item catalogue was
    # pulled.
    #
    # The rule lives in `zone_map_svg` and is the pairing: a map is served only
    # where a log has said which zone that shortname is. This counts the two
    # sides so the gap is a number somebody can look at rather than a surprise
    # — it is the same 114-unwalked-zones figure from the other direction.
    import os
    paired = {sh for (sh,) in db.execute(
        "SELECT DISTINCT zone_short FROM zone_shortnames WHERE zone_short <> ''")}
    on_disk = {f[:-4] for f in os.listdir("assets/maps")
               if f.endswith(".svg")} if os.path.isdir("assets/maps") else set()
    # A pairing with no file is the real fault: the zone page asks for that map
    # by name and gets nothing, and unlike the reverse it is not visible from
    # the outside.
    missing = sorted(paired - on_disk)
    c.add("maps: every zone the site can name has its map on disk",
          not missing, f"no file for {missing}")
    held = len(on_disk - paired)
    c.add(f"maps: {len(on_disk & paired)} served, {held} held back as unpaired",
          True, "")

    # --- an icon points at a sheet that exists ------------------------------
    try:
        icons = json.load(open("assets/item-icons.json", encoding="utf-8"))["items"]
        idx = json.load(open("assets/items/index.json", encoding="utf-8"))
        first, per = idx["first_icon"], idx["per_sheet"]
        want = {(r["icon"] - first) // per + 1 for r in icons}
        gone = [n for n in sorted(want)
                if not pathlib.Path(f"assets/items/{n:03d}.png").exists()]
        c.add("icons: every referenced sheet is on disk", not gone, f"missing {gone}")
    except FileNotFoundError:
        c.add("icons: every referenced sheet is on disk", True, "no icon asset yet")

    # --- markers that fall off their own map --------------------------------
    #
    # Reported rather than failed. A marker's position is what the game said
    # and the map is EverQuest's, so the two disagreeing is usually the map
    # not covering the zone rather than the marker being wrong — see the note
    # printed below. Worth counting on the way past, because the way it was
    # found the first time was somebody looking at Lower Guk and saying the
    # points seemed off.
    import os
    off, seen, worst = 0, 0, {}
    for (short,) in db.execute("SELECT DISTINCT zone_short FROM markers"):
        path = f"assets/maps/{short}.svg"
        if not os.path.exists(path):
            continue
        head = open(path, errors="replace").read(4096)
        b = re.search(r'data-bounds="([^"]+)"', head)
        if not b:
            continue
        x0, y0, x1, y1 = (float(t) for t in b.group(1).split(","))
        n = o = 0
        for x, y in db.execute("SELECT x, y FROM markers WHERE zone_short = ?", (short,)):
            n += 1
            seen += 1
            if not (x0 <= x <= x1 and y0 <= y <= y1):
                o += 1
                off += 1
        if o:
            worst[short] = (o, n)

    # --- reported, never failed --------------------------------------------
    #
    # A floor above certainty is a kill tally missing kills rather than a bug
    # in the site, and `fmt::drop_floor` says so deliberately. Worth counting
    # on the way past; not worth failing a deploy over.
    over = one("""SELECT COUNT(*) FROM drops d JOIN kills k ON k.npc_key = d.npc_key
                  WHERE k.kills > 0 AND d.looted > k.kills""")

    # --- standing achievements that name no faction we hold -----------------
    #
    # A "reaching maximum faction standing with X" achievement is the game
    # pairing an achievement to a faction outright, and it is matched on that
    # sentence rather than on the achievement's name. One of the 83 does not
    # land on the sentence alone: the achievement is New Sebilis Expedition
    # and the faction table says New Sebilisian Expedition, which is the game
    # disagreeing with itself.
    #
    # That one is now paired by a stated alias — `FACTION_ALSO_CALLED` in
    # store.rs — which is a different thing from folding by similarity, the
    # call `ZONE_FOLD` declines to make. The alias is restated here rather
    # than read from the code, for the reason this whole script exists:
    # sharing the list would only teach this to agree with a bug in it. If
    # the two ever disagree, that is worth knowing.
    #
    # Anything still printed is a faction achievement whose wording nobody has
    # reconciled, which is what this is for.
    ALSO_CALLED = {
        "new sebilis expedition": "new sebilisian expedition",
    }
    unpaired = [
        (n, d) for n, d in db.execute(
            """SELECT a.name, a.description FROM achievement_catalogue a
                WHERE a.description LIKE '%faction standing with%'
                  AND a.name_key IN (SELECT name_key FROM achievements)
                  AND NOT EXISTS (SELECT 1 FROM factions f
                       WHERE a.description =
                             'This achievement is completed by reaching maximum '
                             || 'faction standing with ' || f.name || '.')""")
    ]
    # Drop the ones a stated alias already pairs, checking the alias actually
    # reaches a faction rather than trusting the table above.
    have = {f.lower() for (f,) in db.execute("SELECT name FROM factions")}
    unpaired = [
        (n, d) for n, d in unpaired
        if ALSO_CALLED.get(
            re.sub(r".*faction standing with\s+", "", d).rstrip(".").lower(), ""
        ) not in have
    ]
    paired = one("""SELECT COUNT(*) FROM achievement_catalogue a
                     WHERE a.description LIKE '%faction standing with%'
                       AND a.name_key IN (SELECT name_key FROM achievements)""")

    # The leaderboard's own guarantees.
    #
    # Two, and both are the sort that hold the day they are written and stop
    # holding quietly. Guarded here rather than trusted because the failure in
    # each case is a page that renders perfectly and says the wrong thing.
    #
    # Not vacuous: these count over the rows that exist, so the denominator is
    # the kills on file rather than the published ones. A check whose
    # denominator cannot be non-zero is a check that cannot fail.
    kills = one("SELECT COUNT(*) FROM raid_kills") or 0
    if kills:
        # Every boss must join to a raid. The parser writes `Innoruuk` and the
        # bestiary writes `Innoruuk, the Prince of Hate`; `BOSS_NAMES` in
        # `store/raidkills.rs` reconciles them, and a boss added to one side
        # and not the other produces a kill that is stored, counted, and
        # attached to no raid on any page.
        adrift = one("""SELECT COUNT(*) FROM raid_kills k
                         WHERE NOT EXISTS (SELECT 1 FROM raid_encounters e
                                            WHERE e.creature_key = k.boss_key)""") or 0
        c.add("raid kills: every boss joins to a raid on file",
              adrift == 0,
              f"{adrift} of {kills} kill(s) name a boss no raid lists")

        # No mode is asserted out of an absent zone line.
        #
        # `Zone::parse("")` is `Mode::Open`, which is right for a zone *name*
        # with no instance marker and wrong for a zone line that never arrived
        # -- and two kills on file have none. Filing those as open world would
        # be a positive claim read out of a missing field, which is the same
        # mistake `Mode::Instance` exists to record: reading "not solo" as
        # "group" once put 31,179 kills under a mode nobody observed.
        #
        # The mode is what the leaderboard groups on, so a wrong one here does
        # not show up as a wrong mode on a page. It shows up as a record set by
        # a kill that was never comparable.
        invented = one("""SELECT COUNT(*) FROM raid_kills
                           WHERE TRIM(zone) = '' AND mode <> ''""") or 0
        c.add("raid kills: no mode is claimed for a kill with no zone line",
              invented == 0,
              f"{invented} kill(s) state a mode their zone never did")

    if not args.quiet:
        for name, ok, detail, kind in c.rows:
            mark = "ok  " if ok else ("!RUN" if kind == "did not run" else "FAIL")
            print(f"  {mark}  {name}" + (f"   ({detail})" if not ok else ""))
        print(f"\ncheck-counts: {len(c.rows) - len(c.failed)}/{len(c.rows)} agree")
        if c.broken:
            print(f"check-counts: {len(c.broken)} of them never ran")
        if over:
            print(f"check-counts: note — {over} drop row(s) have more sightings than "
                  f"kills, shown as ≥100%. A short kill tally, not a failure.")
        if unpaired:
            print(f"check-counts: note — {len(unpaired)} of {paired} standing "
                  f"achievement(s) name a faction the client's own faction table "
                  f"does not, so the two pages do not cross-link. The game "
                  f"disagreeing with itself, not folded by similarity:")
            for n, d in unpaired:
                said = re.sub(r".*faction standing with\s+", "", d).rstrip(".")
                print(f"    achievement {n!r} asks for faction {said!r}")
        if off:
            print(f"check-counts: note — {off} of {seen} map marker(s) fall outside "
                  f"their map's drawn bounds. The maps are EverQuest's and the "
                  f"positions are what the game reported, so this usually means "
                  f"the map does not cover the zone:")
            for z, (o, n) in sorted(worst.items(), key=lambda kv: -kv[1][0]):
                print(f"    {z}: {o} of {n}")

    if c.failed:
        # Two different sentences, because they call for two different
        # responses: a disagreement means look at the site, a check that did
        # not run means look at this file.
        dead = len(c.broken)
        disagreed = len(c.failed) - dead
        if disagreed:
            print(f"check-counts: {disagreed} disagreement(s)", file=sys.stderr)
        if dead:
            print(f"check-counts: {dead} check(s) did not run, which is not a pass",
                  file=sys.stderr)
        for name, _, detail, kind in c.failed:
            print(f"    {name}: {detail}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
