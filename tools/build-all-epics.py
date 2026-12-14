#!/usr/bin/env python3
"""Build assets/guides/all-epics.json: the 16 class epics walked at once.

Every epic keeps its own order -- a step comes up only once the steps before
it in that epic are done -- and the route is the order of stops that costs
the least work: zone lines, ports and stops, each weighted (PORT_COST,
STOP_COST). A beam search over all sixteen epics at once finds a first
route; simulated annealing from many seeds then slides stops past other
epics' stops and merges revisits of a zone, keeping the best. At each stop every epic with work ready in that
zone does it, so a zone several epics need at the same point is one visit.

Travel is measured on a graph of zone exits (GRAPH below): Legends' own,
from the packet collector, where a character has been, and classic
EverQuest's elsewhere. Timorous Deep is the reason this matters: in Legends
it has a door to every home city, which no classic route knows.

Generated, never edited by hand: fix an epic's own guide and run this again.
Every step says where it came from (`from`), and the page links it back.

    tools/build-all-epics.py            write the file
    tools/build-all-epics.py --check    exit 1 if a file is out of date

It also writes assets/guides/travel.json: for every guide, this one
included, the stops in step order from Cabilis and the shortest way to each.
"""
import heapq
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GUIDES = os.path.join(HERE, "..", "assets", "guides")
OUT = os.path.join(GUIDES, "all-epics.json")
# Every guide's way from Cabilis, stop by stop: the route graph on its page.
TRAVEL = os.path.join(GUIDES, "travel.json")
ROSTER = os.path.join(HERE, "..", "assets", "zone-roster.json")

# Zone names are the guides' spellings ("The Burning Wood", not the client's
# "The Burning Woods").

# Legends' own exits, from norrlog-collector's records (game eql), 9 Dec
# 2026, in two kinds of evidence.
#
# CROSSED: a character went through -- a `zoneline` crossing, a `door` or
# a translocator. Both ways unless listed in ONE_WAY: the city doors in
# Timorous Deep are taken to have doors back, as every city in Legends has
# a translocator.
CROSSED = [
    ("Cabilis", "Lake of Ill Omen"), ("Cabilis", "The Swamp of No Hope"),
    ("Cabilis", "The Field of Bone"), ("Kaesora", "The Field of Bone"),
    ("The Burning Wood", "The Skyfire Mountains"),
    ("The Dreadlands", "The Burning Wood"),
    ("The Emerald Jungle", "Trakanon's Teeth"),
    ("The Northern Desert of Ro", "The Oasis of Marr"),
    ("The Skyfire Mountains", "The Overthere"),
    ("The Swamp of No Hope", "Tomar's Terrorfields"),
    ("The Swamp of No Hope", "Trakanon's Teeth"),
    ("Tomar's Terrorfields", "The Dreadlands"),
    # doors
    ("New Sebilis Expedition", "The Northern Desert of Ro"),
    ("The Oasis of Marr", "The Plane of Hate"),
    ("The Howling Stones", "The Overthere"),
    ("The Skyfire Mountains", "Veeshan's Peak"),
    ("The Ruins of Sebilis", "Trakanon's Teeth"),
] + [("Timorous Deep", city) for city in (
    "Ak'Anon", "Cabilis", "East Freeport", "Erudin", "Grobb", "Halas",
    "Neriak - Commons", "Northern Felwithe", "Oggok", "Rivervale",
    "South Kaladim", "The Greater Faydark")]

# LISTED: only a `zonepoint`, the server's table of where a zone sends you.
# It keeps entries Legends does not use -- the Plane of Knowledge, the
# Nexus, Frontier Mountains from Lake of Ill Omen and the Burning Wood
# (hammackj, 9 Dec 2026) -- so these cost LISTED_COST, and a route takes
# one only when it saves real travel. Move a pair to CROSSED once walked.
LISTED = [
    ("Cabilis", "The Warsliks Woods"),
    ("Lake of Ill Omen", "Tomar's Terrorfields"),
    ("Lake of Ill Omen", "The Warsliks Woods"), ("Lake of Ill Omen", "Veksar"),
    ("The Burning Wood", "Chardok"),
    ("The Dreadlands", "Karnor's Castle"),
    ("The Dreadlands", "Frontier Mountains"),
    ("The Emerald Jungle", "The City of Mist"),
    ("The Emerald Jungle", "The Field of Bone"),
    ("The Field of Bone", "Kurn's Tower"),
    ("The Field of Bone", "The Swamp of No Hope"),
    ("The Field of Bone", "The Warsliks Woods"),
    ("The Northern Desert of Ro", "East Commonlands"),
    ("The Northern Desert of Ro", "East Freeport"),
    ("The Northern Desert of Ro", "The Iceclad Ocean"),
    ("The Oasis of Marr", "The Southern Desert of Ro"),
    ("The Overthere", "Frontier Mountains"),
    ("The Overthere", "The Warsliks Woods"),
]
LISTED_COST = 2

# The Plane of Knowledge and the Nexus are not in Legends (hammackj, 9 Dec
# 2026): the client's zone points to them -- PoK from the Field of Bone,
# the Overthere and Tomar's Terrorfields, the Nexus from the Dreadlands --
# lead nowhere, and are left out.

# Wizard and Druid ports, classic and Kunark: Legends has all of them
# (hammackj, 9 Dec 2026). Cast from anywhere, so a port is one move to any
# of these, counted like one zone line.
PORTS = sorted({
    # Wizard
    "West Commonlands", "The Nektulos Forest", "The Northern Plains of Karana",
    "The Western Plains of Karana", "The Greater Faydark", "Toxxulia Forest",
    "The Northern Desert of Ro", "The Feerrott", "The Dreadlands",
    # Druid
    "The Surefall Glade", "The Misty Thicket", "Butcherblock Mountains",
    "The Steamfont Mountains", "The Lavastorm Mountains", "East Commonlands",
    "The Southern Desert of Ro",
})
PORT = "port"

# What a move costs, in the units the route minimises. A zone line is 1.
# A port is more: a porter to find or a spell to cast and wait out. A stop
# is more again: the run to the NPC or the camp, whatever zone it is in.
# Scored on zone lines alone, a port was as cheap as walking next door and
# the route hopped continents for single steps -- 147 times (9 Dec).
PORT_COST = 3
STOP_COST = 5

# Classic exits that Legends' own zone-point table also lists (collector,
# 10 Dec 2026). Stronger than ASSUMED -- the server sends them -- and costed
# the same, a zone line each: the classic map agrees, where LISTED's extras
# (the Plane of Knowledge, the Nexus, Frontier Mountains from Lake of Ill
# Omen and the Burning Wood) are ones Legends does not use. Left out from
# the same table: Lavaspinner's Lair, The Broodlands and The Caverns of
# Exile, later expansions' zones, as the Plane of Knowledge is.
CONFIRMED = [
    ("Butcherblock Mountains", "The Greater Faydark"),
    ("Butcherblock Mountains", "South Kaladim"),
    ("Butcherblock Mountains", "Dagnor's Cauldron"),
    ("Dagnor's Cauldron", "Kedge Keep"),
    ("Dagnor's Cauldron", "The Estate of Unrest"),
    ("Blackburrow", "Everfrost Peaks"),
    ("Everfrost Peaks", "Halas"),
    ("Everfrost Peaks", "Permafrost Keep"),
    ("Frontier Mountains", "The Mines of Nurga"),
    ("Frontier Mountains", "The Temple of Droga"),
    ("The Lavastorm Mountains", "Solusek's Eye"),
    ("The Lavastorm Mountains", "Nagafen's Lair"),
    ("The Lavastorm Mountains", "The Temple of Solusek Ro"),
    ("The Lavastorm Mountains", "Najena"),
    ("The Nektulos Forest", "The Lavastorm Mountains"),
    ("Paineel", "The Ruins of Old Paineel"),
    ("Paineel", "The Warrens"),
    ("Erudin", "Toxxulia Forest"),
    ("Toxxulia Forest", "Kerra Isle"),
    ("Toxxulia Forest", "Paineel"),
    # Not classic, listed only.
    ("The Temple of Droga", "The Mines of Nurga", LISTED_COST),
]

ONE_WAY = [
    ("The Oasis of Marr", "Timorous Deep"),  # Translocator Tradil
    ("Timorous Deep", "The Field of Bone"),
    # A door in Toxxulia Forest (collector, 10 Dec); no way back is known.
    ("Toxxulia Forest", "The Qeynos Aqueduct System"),
]

# Classic EverQuest's exits, for zones the collector has not been in. Each
# is a guess about Legends until a character walks it; when one is
# collected, move it to CROSSED. A third element is a cost in zone lines
# (a port, or a crossing nobody has measured).
ASSUMED = [
    # Kunark gaps
    ("Timorous Deep", "Firiona Vie"), ("The Warsliks Woods", "The Crypt of Dalnir"),
    # Antonica
    ("North Qeynos", "South Qeynos"),
    ("South Qeynos", "The Qeynos Aqueduct System"),
    ("North Qeynos", "Qeynos Hills"), ("Qeynos Hills", "The Surefall Glade"),
    ("Qeynos Hills", "The Western Plains of Karana"),
    ("Qeynos Hills", "Blackburrow"), ("Permafrost Keep", "The Permafrost Caverns"),
    ("The Western Plains of Karana", "The Northern Plains of Karana"),
    ("The Northern Plains of Karana", "The Southern Plains of Karana"),
    ("The Northern Plains of Karana", "Eastern Plains of Karana"),
    ("The Southern Plains of Karana", "Lake Rathetear"),
    ("The Southern Plains of Karana", "The Lair of the Splitpaw"),
    ("Eastern Plains of Karana", "The Gorge of King Xorbb"),
    ("The Gorge of King Xorbb", "Highpass Hold"),
    ("Highpass Hold", "Kithicor Forest"), ("Kithicor Forest", "Rivervale"),
    ("Rivervale", "The Misty Thicket"), ("Kithicor Forest", "West Commonlands"),
    ("West Commonlands", "East Commonlands"),
    ("East Commonlands", "West Freeport"),
    ("East Commonlands", "The Nektulos Forest"),
    ("West Freeport", "North Freeport"), ("North Freeport", "East Freeport"),
    ("West Freeport", "East Freeport"),
    ("The Nektulos Forest", "Neriak - Foreign Quarter"),
    ("Neriak - Foreign Quarter", "Neriak - Commons"),
    ("Neriak - Commons", "Neriak - Third Gate"),
    ("The Southern Desert of Ro", "The Innothule Swamp"),
    ("The Innothule Swamp", "Grobb"), ("The Innothule Swamp", "The City of Guk"),
    ("The City of Guk", "The Ruins of Old Guk"),
    ("The Innothule Swamp", "The Feerrott"), ("The Feerrott", "Oggok"),
    ("The Feerrott", "The Rathe Mountains"), ("The Feerrott", "The Plane of Fear"),
    ("The Rathe Mountains", "Lake Rathetear"),
    # Odus
    ("South Qeynos", "Erud's Crossing"), ("Erud's Crossing", "Erudin"),
    ("Erudin", "The Erudin Palace"), ("Paineel", "The Hole"),
    ("The Warrens", "The Stonebrunt Mountains"),
    # Faydwer
    ("South Kaladim", "North Kaladim"),
    ("Butcherblock Mountains", "The Ocean of Tears"),
    ("The Ocean of Tears", "East Freeport"),
    ("Butcherblock Mountains", "Timorous Deep"),
    ("The Greater Faydark", "Northern Felwithe"),
    ("Northern Felwithe", "Southern Felwithe"),
    ("The Greater Faydark", "The Lesser Faydark"),
    ("The Lesser Faydark", "The Steamfont Mountains"),
    ("The Lesser Faydark", "The Castle of Mistmoore"),
    ("The Steamfont Mountains", "Ak'Anon"),
    # The Plane of Sky has no walk-in: a port in, a gate out.
    ("Timorous Deep", "The Plane of Sky", 3),
]

START = "Cabilis"


def graph():
    g = {}
    for e in CROSSED + [x + (LISTED_COST,) for x in LISTED] + CONFIRMED + ASSUMED:
        a, b, w = (e + (1,))[:3]
        g.setdefault(a, {})[b] = w
        g.setdefault(b, {})[a] = w
    for a, b in ONE_WAY:
        g.setdefault(a, {})[b] = 1
        g.setdefault(b, {})
    for a in list(g):
        g[a][PORT] = PORT_COST
    g[PORT] = {b: 0 for b in PORTS}
    return g


def shortest(g, src):
    """Zone lines to every zone from src, and the zone each is reached from."""
    dist, prev, q = {src: 0}, {}, [(0, src)]
    while q:
        d, a = heapq.heappop(q)
        if d > dist[a]:
            continue
        for b, w in sorted(g[a].items()):
            if d + w < dist.get(b, 1 << 30):
                dist[b], prev[b] = d + w, a
                heapq.heappush(q, (d + w, b))
    return dist, prev


def continent(zone, roster={}):
    if not roster:
        for z in json.load(open(ROSTER))["zones"]:
            roster[z["zone"]] = z.get("continent", "")
    extra = {"Firiona Vie": "Kunark", "The Hole": "Odus"}
    return roster.get(zone) or extra.get(zone, "")


def epics():
    out = []
    for f in sorted(os.listdir(GUIDES)):
        if f.startswith("epic-") and f.endswith(".json"):
            g = json.load(open(os.path.join(GUIDES, f)))
            g["slug"] = f[:-5]
            out.append(g)
    return out


def queue(g):
    """The epic's steps in order, each with the zone it happens in."""
    q = []
    here = g.get("zone", "")
    for i, part in enumerate(g["parts"], 1):
        for j, s in enumerate(part["steps"], 1):
            here = s.get("zone") or here
            q.append((here, f"{i}.{j}", s))
    return q


def runs(q):
    """An epic's steps grouped into runs: consecutive steps in one zone."""
    out = []
    for zone, sid, s in q:
        if out and out[-1][0] == zone:
            out[-1][1].append((sid, s))
        else:
            out.append((zone, [(sid, s)]))
    return out


def route(gs, beam=800):
    """The stops that cost the least work, and that work.

    First a beam search: every state is how far each epic has got and where the
    character stands. From a state, any zone that is the next run of some
    epic can be the next stop, and every epic whose next run is there does
    it. States are ranked by the work so far plus a bound on what is left --
    the longest single epic's remaining walk and stops, which no route can
    beat -- and the best `beam` at each depth are kept. Then improve().
    """
    g = graph()
    slugs = [x["slug"] for x in gs]
    R = [runs(queue(x)) for x in gs]
    zones = {z for r in R for z, _ in r} | {START}
    missing = sorted(z for z in zones if z not in g)
    if missing:
        sys.exit(f"build-all-epics: zones with no exits in GRAPH: {missing}")
    D = {z: shortest(g, z)[0] for z in zones}
    for a in zones:
        for b in zones:
            if b not in D[a]:
                sys.exit(f"build-all-epics: no way from {a} to {b}")
    # tail[e][i]: the zone lines epic e must still walk from its run i on.
    tail = []
    for r in R:
        t = [0] * (len(r) + 1)
        for i in range(len(r) - 2, -1, -1):
            t[i] = t[i + 1] + D[r[i][0]][r[i + 1][0]]
        tail.append(t)
    n = len(R)

    def bound(pos, at):
        # The longest single epic still to walk: its travel, and a stop for
        # each of its runs left. No route can do better than that one epic.
        return max((D[at][R[e][pos[e]][0]] + tail[e][pos[e]]
                    + STOP_COST * (len(R[e]) - pos[e])
                    for e in range(n) if pos[e] < len(R[e])), default=0)

    start = (tuple(0 for _ in R), START)
    frontier = {start: (0, None)}
    best = None
    seen = {}
    while frontier:
        nxt = {}
        for (pos, at), (cost, parent) in frontier.items():
            for z in sorted({R[e][pos[e]][0] for e in range(n) if pos[e] < len(R[e])}):
                p = tuple(pos[e] + (pos[e] < len(R[e]) and R[e][pos[e]][0] == z)
                          for e in range(n))
                c = cost + D[at][z] + STOP_COST
                key = (p, z)
                if key in nxt and nxt[key][0] <= c:
                    continue
                if seen.get(key, 1 << 30) <= c:
                    continue
                nxt[key] = (c, ((pos, at), parent))
        for key, (c, _) in nxt.items():
            seen[key] = c
        done = [(c, k) for k, (c, _) in nxt.items()
                if all(k[0][e] == len(R[e]) for e in range(n))]
        for c, k in done:
            if best is None or c < best[0]:
                best = (c, k, nxt[k][1])
        ranked = sorted(((c + bound(*k), c, k) for k, (c, _) in nxt.items()
                         if not all(k[0][e] == len(R[e]) for e in range(n))))
        if best:
            ranked = [x for x in ranked if x[0] < best[0]]
        frontier = {k: nxt[k] for _, _, k in ranked[:beam]}
    cost, last, chain = best
    states = [last]
    while chain:
        states.append(chain[0])
        chain = chain[1]
    states.reverse()  # START first
    # Each stop as (zone, {epic: run}), for improve().
    seq = []
    for (p0, _), (p1, z) in zip(states, states[1:]):
        seq.append((z, {e: p0[e] for e in range(n) if p1[e] > p0[e]}))
    seq = search(seq, D)
    cost = work(seq, D)
    stops = []
    for z, done in seq:
        steps = []
        for e in sorted(done):
            for sid, s in R[e][done[e]][1]:
                step = {k: v for k, v in s.items() if k != "zone"}
                step["zone"] = z
                step["from"] = {"guide": slugs[e], "step": sid}
                steps.append(step)
        stops.append((z, steps))
    return cost, stops, g


def work(seq, D):
    at, total = START, 0
    for z, _ in seq:
        total += D[at][z] + STOP_COST
        at = z
    return total


def improve(seq, D, rounds=1_500_000, seed=9, t0=6.0):
    """Simulated annealing on the beam's route.

    Stops for different epics do not depend on each other, so a stop may
    move anywhere between the nearest stops before and after it that share
    an epic with it. A move picks a stop and a place in that window; landing
    beside a stop in the same zone merges the two, a revisit gone. Worse
    orders are taken now and then while the temperature is high, so the
    search climbs out of the dead ends a greedy pass stops in. Seeded, so
    the guide rebuilds the same.
    """
    import math
    import random

    rng = random.Random(seed)
    seq = [(z, dict(d)) for z, d in seq]

    def zone(i):
        return seq[i][0] if 0 <= i < len(seq) else (START if i < 0 else None)

    def leg(a, b):
        return D[a][b] if b is not None else 0

    def window(j):
        mine = seq[j][1].keys()
        lo = j
        while lo > 0 and not any(e in seq[lo - 1][1] for e in mine):
            lo -= 1
        hi = j
        while hi < len(seq) - 1 and not any(e in seq[hi + 1][1] for e in mine):
            hi += 1
        return lo, hi

    for r in range(rounds):
        if len(seq) < 3:
            break
        temp = t0 * (1 - r / rounds) + 0.01
        j = rng.randrange(len(seq))
        lo, hi = window(j)
        if lo == hi:
            continue
        i = rng.randint(lo, hi)
        if i == j:
            continue
        z = seq[j][0]
        # Taking j out joins its neighbours.
        gain = leg(zone(j - 1), z) + leg(z, zone(j + 1)) - leg(zone(j - 1), zone(j + 1)) + STOP_COST
        # Where it goes: between a and b, indices as if j were gone.
        rest = seq[:j] + seq[j + 1:]
        k = i if i < j else i  # insertion index into rest
        a = rest[k - 1][0] if k > 0 else START
        b = rest[k][0] if k < len(rest) else None
        if a == z and k > 0:
            cost, merge = 0, k - 1
        elif b == z:
            cost, merge = 0, k
        else:
            cost, merge = leg(a, z) + leg(z, b) - leg(a, b) + STOP_COST, None
        delta = cost - gain
        if delta <= 0 or rng.random() < math.exp(-delta / temp):
            stop = seq.pop(j)
            if merge is not None:
                seq[merge][1].update(stop[1])
            else:
                seq.insert(k, stop)
    return seq


def _improve(job):
    seq, D, seed, t0 = job
    out = improve(seq, D, seed=seed, t0=t0)
    return work(out, D), seed, out


def search(seq, D):
    """improve() from many seeds, keeping the best route of all.

    One annealing run lands in a different dead end for every small change
    to the graph: its merges cannot be undone, and which it makes depends on
    the order the links were read. On 10 Dec, moving twenty links from
    ASSUMED to CONFIRMED at the same cost took the route from 1,952 to 1,999.
    So: sixteen seeds from the beam's route, then two rounds of eight from
    the best so far, started cool (t0 0.5) so they refine it rather than
    scramble it. Seeded and ordered, so it rebuilds the same; about a minute
    on eight cores.
    """
    import multiprocessing

    best = (work(seq, D), 0, seq)
    rounds = [(range(1, 17), 6.0), (range(17, 25), 0.5), (range(25, 33), 0.5)]
    with multiprocessing.get_context("fork").Pool(8) as pool:
        for seeds, t0 in rounds:
            got = pool.map(_improve, [(best[2], D, s, t0) for s in seeds])
            top = min(got, key=lambda x: (x[0], x[1]))
            if top[0] < best[0]:
                best = top
    return best[2]


def travel(path):
    """`A → B → port → C → D` as `A → B → port to C → D`."""
    out = []
    for z in path:
        if out and out[-1] == PORT:
            out[-1] = f"port to {z}"
        else:
            out.append(z)
    return " → ".join(out)


def build(beam=800):
    gs = epics()
    cost, stops, g = route(gs, beam)
    parts = []
    seen = {}
    at = START
    for zone, steps in stops:
        seen[zone] = seen.get(zone, 0) + 1
        _, prev = shortest(g, at)
        path = [zone]
        while path[-1] != at:
            path.append(prev[path[-1]])
        path.reverse()
        parts.append({
            "title": zone + (f" (visit {seen[zone]})" if seen[zone] > 1 else ""),
            # Where you stand after the last stop, then only the moves:
            # the path is not an itinerary to read from the start.
            "story": f"From {at}: {travel(path).split(' → ', 1)[1]}.",
            "steps": steps,
        })
        at = zone
    total = sum(len(p["steps"]) for p in parts)
    return {
        "name": "All The Epics At Once",
        "published": True,
        "series": "Every class epic",
        "classes": sorted({c for g in gs for c in g.get("classes", [])}),
        "reward": [r for g in gs for r in g.get("reward", [])],
        "giver": "",
        "zone": "Cabilis",
        "level": "46+",
        "story": (
            f"The {len(gs)} class epics in one run from Cabilis, every stop "
            "doing what each epic has ready there. Each step is tagged with "
            "its epic: tick your own, or carry a group through them all."
        ),
        "parts": parts,
        "notes": [
            "Do only your own classes' steps, or carry a group through all of "
            "them: each step's epic tag says whose it is.",
            "Parts within one epic that its guide says can be done in any "
            "order are still kept in the guide's order here.",
            "Each stop's Travel line is the shortest way there from the stop "
            "before it, a port counted as one zone line. It assumes a Wizard "
            "or Druid port to any classic or Kunark destination whenever one "
            "helps.",
        ],
        "sources": [{"title": f"{g['series']}: {g['name']}",
                     "url": f"/quest/{g['name']}"} for g in gs],
        "generated_by": "tools/build-all-epics.py",
    }


def routes(combined):
    """Each guide's stops from START, in its own step order."""
    g = graph()
    out = {}
    docs = []
    for f in sorted(os.listdir(GUIDES)):
        if f.endswith(".json") and f not in ("all-epics.json", "travel.json"):
            docs.append((f[:-5], json.load(open(os.path.join(GUIDES, f)))))
    docs.append(("all-epics", combined))
    for slug, doc in docs:
        at, legs, total = START, [], 0
        for zone, steps in runs(queue(doc)):
            if zone not in g:
                sys.exit(f"build-all-epics: {slug}: {zone} has no exits in GRAPH")
            dist, prev = shortest(g, at)
            path = [zone]
            while path[-1] != at:
                path.append(prev[path[-1]])
            path.reverse()
            way = travel(path).split(" → ")
            # Moves are zone lines and ports, counted; dist is weighted.
            legs.append({"zone": zone, "path": way, "moves": len(way) - 1,
                         "steps": [sid for sid, _ in steps]})
            total += len(way) - 1
            at = zone
        out[slug] = {"moves": total, "legs": legs}
    return {"start": START, "guides": out}


def main():
    doc = build()
    files = {
        OUT: json.dumps(doc, indent=1, ensure_ascii=False) + "\n",
        TRAVEL: json.dumps(routes(doc), indent=1, ensure_ascii=False) + "\n",
    }
    if "--check" in sys.argv:
        for path, text in files.items():
            current = open(path).read() if os.path.exists(path) else ""
            if current != text:
                sys.exit(f"build-all-epics: {os.path.relpath(path)} is out of "
                         "date; run tools/build-all-epics.py")
        return
    for path, text in files.items():
        with open(path, "w") as f:
            f.write(text)
    print(f"wrote {OUT}: {len(doc['parts'])} visits, "
          f"{sum(len(p['steps']) for p in doc['parts'])} steps; and {TRAVEL}")


if __name__ == "__main__":
    main()
