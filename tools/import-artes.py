#!/usr/bin/env python3
"""Read the stances, invocations and artes out of the client, for /artes.

Writes `assets/artes.json`, which the site's /artes page reads.

# Where they are

`eqstr_us.txt`, and nowhere else the client carries in a form this reads.
Each one is a message the client prints when you take it up, and most are
followed by the name it shows:

    15642 You enact the triumvirate arte.
    15643 Triumvirate

Three kinds, told apart by the message:

  * a **stance** -- `You assume a(n) <x> stance.`
  * an **invocation** -- `You begin reciting the <x> invocation.`
  * an **arte** -- `You enact the <x> arte.`

The name is the string after the message when that string is not itself a
message. The first five stances are not laid out that way: their messages
are 15580-15584 and their names 15586-15590 in a different order
(`offensive` is `Offense Stance`, the fifth of them), so where the next
string is not a name, the name is the nearby one that starts the same way
as the message's word. A message whose name cannot be found keeps its own
word, capitalised, rather than stopping the run, and is reported.

The strings about a kind as a whole -- `You cannot change artes yet.`,
`You cease the arte.` -- are kept with it, as its rules.

# What each one does

`eqgame.exe`, not the string files. The stance window's description and the
hotbar button's icon are compiled into the client, and two pieces of code
hold them:

  * a **switch** on the ability's command number (117-140 on 4 Nov 2026)
    that hands the description window one of 24 literal strings. It is
    found by its shape -- `mov edx,[rcx+0x1c]; lea eax,[rdx-base]; cmp;
    ja; ... movzx eax,byte [r8+rax+bytes]; mov ecx,[r8+rax*4+cases]` --
    not by address, and it is the one whose cases mention the strategy
    skill.
  * one **button block** per ability that loads its full name (`Offensive
    Stance`), passes its command number in `edx` and stores its icon.

The command number is what joins them. The name joins the block to the
`eqstr_us.txt` entry: same kind, and the binary's name starts with the same
five letters as the message's word (`offensive` -> `Offensive Stance`,
`overchannel` -> `OverChannel Invocation`).

The switch describes the skill buttons too (Kick, Backstab), at numbers
outside the range these occupy. Chained has a description and no button
block: when exactly one entry has no block and exactly one number inside the
claimed range has no block, they are the same one. Anything else stops the
run, as does a description left over in that range or an entry with none.

The client still says nothing about class or cost. Those come from the
server.

# When

A description is dated from the `eqgame.exe` each snapshot keeps: the patch
whose build first carried today's text (`description_changed`).

An entry is dated from `assets/patches.json`: the patch whose diff added the message string
is the one that added it. A string with no such patch was there in the
first snapshot that kept `eqstr_us.txt` (25 Aug 2026), and is written with
`added: null`.

Usage:
    tools/import-artes.py                    from eqldb.json's game_dir
    tools/import-artes.py --game-dir DIR
    tools/import-artes.py --exe snapshots/.../eqgame.exe   an older build
"""
import argparse
import json
import pathlib
import re
import struct
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent

MESSAGES = [
    ("stance", re.compile(r"^You assume an? (.+) stance\.$")),
    ("invocation", re.compile(r"^You begin reciting the (.+) invocation\.$")),
    ("arte", re.compile(r"^You enact the (.+) arte\.$")),
]
RULES = {
    "stance": re.compile(r"\bstances?\b", re.I),
    "invocation": re.compile(r"\binvocations?\b", re.I),
    "arte": re.compile(r"\bartes?\b", re.I),
}
# How far from a message its name may sit. The first five stances' names
# are two to ten strings on.
NEAR = 12


def eqstr(path):
    out = {}
    for line in open(path, encoding="latin-1"):
        head, _, text = line.rstrip("\r\n").partition(" ")
        if head.isdigit():
            out[int(head)] = text
    return out


def is_message(text):
    return text.startswith("You ")


def squash(s):
    return re.sub(r"[^a-z]", "", s.lower().removesuffix(" stance"))


def pe_sections(b):
    pe = struct.unpack_from("<I", b, 0x3C)[0]
    n = struct.unpack_from("<H", b, pe + 6)[0]
    opt = struct.unpack_from("<H", b, pe + 20)[0]
    out = []
    for i in range(n):
        o = pe + 24 + opt + i * 40
        name = b[o : o + 8].rstrip(b"\0").decode()
        vsize, va, rsize, raw = struct.unpack_from("<IIII", b, o + 8)
        out.append((name, va, vsize, raw, rsize))
    return out


class Exe:
    """Just enough of a PE to follow RIP-relative loads to their strings."""

    def __init__(self, path=None, blob=None):
        self.b = blob if blob is not None else open(path, "rb").read()
        self.secs = pe_sections(self.b)

    def f(self, rva):
        for _, va, vs, raw, rs in self.secs:
            if va <= rva < va + max(vs, rs):
                return raw + rva - va
        raise ValueError(f"rva {rva:#x} is in no section")

    def rva(self, f):
        for _, va, vs, raw, rs in self.secs:
            if raw <= f < raw + rs:
                return va + f - raw
        raise ValueError(f"offset {f:#x} is in no section")

    def cstr(self, rva):
        f = self.f(rva)
        return self.b[f : self.b.index(b"\0", f)].decode("latin-1")

    def lea_rdx(self, rva):
        """The string a `lea rdx,[rip+d]` at `rva` loads, or None."""
        f = self.f(rva)
        if self.b[f : f + 3] != b"\x48\x8d\x15":
            return None
        return self.cstr(rva + 7 + struct.unpack_from("<i", self.b, f + 3)[0])

    def text(self):
        for name, va, vs, raw, rs in self.secs:
            if name == ".text":
                return va, self.b[raw : raw + rs]
        raise ValueError("no .text")


SWITCH = re.compile(
    rb"\x8b\x51\x1c\x8d\x42(.)\x3d(....)\x0f\x87....\x48\x98\x4c\x8d\x05(....)"
    rb"\x41\x0f\xb6\x84\x00(....)\x41\x8b\x8c\x80(....)", re.S)
# lea rdx,[rip+d]; lea rcx,[rsp+0x50] -- the button block loading the full name.
NAME_LOAD = re.compile(rb"\x48\x8d\x15(....)\x48\x8d\x4c\x24\x50", re.S)
# The command number, as an immediate: the struct field the switch reads
# (`mov [rbp-0x34],imm`), `mov edx,imm`, `mov r32,imm` or the `cmp [rax],imm8`
# older builds search a list with. Register allocation moves between builds,
# so every form is a candidate and the block must agree on one number that
# the switch describes.
KEY_FORMS = re.compile(rb"\xc7\x45\xcc(....)|[\xb8-\xbf](....)|\x83\x38(.)", re.S)
# The icon goes to [rbp-0x30] in most blocks and [rsp+0x20] in Summoner's.
ICON = re.compile(rb"\xc7\x45\xd0(....)|\xc7\x44\x24\x20(....)", re.S)
KIND_SUFFIX = {"stance": " Stance", "invocation": " Invocation", "arte": " Arte"}


def descriptions(exe):
    """{command number: description} from the stance window's switch."""
    tva, code = exe.text()
    for m in SWITCH.finditer(code):
        here = tva + m.start()
        bias = -struct.unpack("<b", m.group(1))[0]
        top = struct.unpack("<I", m.group(2))[0]
        # lea r8,[rip+d] must be the image base, rva 0, or this is not the shape.
        lea_at = here + m.start(3) - m.start() - 3
        if lea_at + 7 + struct.unpack("<i", m.group(3))[0] != 0:
            continue
        bytes_at = struct.unpack("<I", m.group(4))[0]
        cases_at = struct.unpack("<I", m.group(5))[0]
        out = {}
        for i in range(top + 1):
            case = exe.b[exe.f(bytes_at + i)]
            target = struct.unpack_from("<I", exe.b, exe.f(cases_at + case * 4))[0]
            text = exe.lea_rdx(target)
            if text:
                out[i + bias] = text
        if any("strategy skill" in t for t in out.values()):
            return out
    sys.exit("import-artes: no description switch in eqgame.exe")


def buttons(exe, desc):
    """[{name, key, icon}] for each hotbar block that loads a full name."""
    tva, code = exe.text()
    out, seen = [], set()
    for m in NAME_LOAD.finditer(code):
        name = exe.cstr(tva + m.end() - 5 + struct.unpack("<i", m.group(1))[0])
        kind = next((k for k, sfx in KIND_SUFFIX.items() if name.endswith(sfx)), None)
        if kind is None or name in seen:
            continue
        end = m.end() + 0x120
        nxt = NAME_LOAD.search(code, m.end(), end)
        end = nxt.start() if nxt else end
        keys = set()
        for x in KEY_FORMS.finditer(code, m.end(), end):
            raw = x.group(1) or x.group(2) or x.group(3)
            v = raw[0] if len(raw) == 1 else struct.unpack("<I", raw)[0]
            if v in desc:
                keys.add(v)
        icon = ICON.search(code, m.end(), end)
        if len(keys) != 1 or not icon:
            sys.exit(f"import-artes: button block for {name!r} at {tva + m.start():#x} "
                     f"has commands {sorted(keys)} and icon {bool(icon)}")
        seen.add(name)
        out.append({"name": name, "kind": kind,
                    "key": keys.pop(),
                    "icon": struct.unpack("<I", icon.group(1) or icon.group(2))[0]})
    return out


def paragraphs(text):
    return [p.strip() for p in re.split(r"(?:<br>\s*)+", text, flags=re.I) if p.strip()]


def describe(entries, exe_path):
    """Give each entry its description and icon, or stop the run."""
    exe = Exe(exe_path)
    desc = descriptions(exe)
    blocks = buttons(exe, desc)
    claimed = set()
    lonely = []
    for e in entries:
        key = squash(e["message_word"])[:5]
        hits = [b for b in blocks if b["kind"] == e["kind"]
                and squash(b["name"].removesuffix(KIND_SUFFIX[b["kind"]])).startswith(key)]
        if len(hits) > 1:
            sys.exit(f"import-artes: {e['name']!r} matches {[h['name'] for h in hits]}")
        if not hits:
            lonely.append(e)
            continue
        b = hits[0]
        if b["key"] not in desc:
            sys.exit(f"import-artes: {b['name']!r} is command {b['key']}, which has no description")
        claimed.add(b["key"])
        e.update(description=paragraphs(desc[b["key"]]), icon=b["icon"], command=b["key"])
    # The switch also describes the skill buttons (Kick, Backstab), so only a
    # command number among the claimed ones' range can be one of these.
    spare = sorted(k for k in set(desc) - claimed if min(claimed) < k < max(claimed))
    if len(lonely) == 1 and len(spare) == 1:
        lonely[0].update(description=paragraphs(desc[spare[0]]), icon=None, command=spare[0])
        print(f"import-artes: {lonely[0]['name']!r} has no button; command {spare[0]} is "
              "the only description left, so it is that one's", file=sys.stderr)
    elif lonely or spare:
        sys.exit(f"import-artes: unpaired entries {[e['name'] for e in lonely]}, "
                 f"descriptions {spare}")


def history(entries, patches, snapshots):
    """Date each description: the patch whose build first carried today's text.

    Snapshots keep `eqgame.exe` whole (zstd), from 2 Sep 2026 on. Walking
    them in patch order, the last build whose text for a command differs
    from the one before it is when that description changed. A text the
    first build already had is written `null`, like `added`.
    """
    builds = []
    for p in patches:
        z = snapshots / p["label"] / "eqgame.exe.zst"
        if z.is_file():
            blob = subprocess.run(["zstd", "-dcq", str(z)], check=True,
                                  capture_output=True).stdout
            builds.append((p["label"], descriptions(Exe(blob=blob))))
    for e in entries:
        e["description_changed"] = None
        last = None
        for label, d in builds:
            t = d.get(e["command"])
            if last is not None and t is not None and t != last:
                e["description_changed"] = label
            if t is not None:
                last = t
        if builds and last is not None and paragraphs(last) != e["description"]:
            sys.exit(f"import-artes: {e['name']!r} reads differently in the install "
                     f"than in the newest snapshot ({builds[-1][0]}); snapshot first")
    return [label for label, _ in builds]


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--game-dir", default="")
    ap.add_argument("--exe", default="", help="default: eqgame.exe in the game directory")
    ap.add_argument("--snapshots", default=str(ROOT / "snapshots/everquest-legends"),
                    help="where the kept eqgame.exe builds are, for when a description changed")
    ap.add_argument("--patches", default=str(ROOT / "assets/patches.json"))
    ap.add_argument("--show-on", action="append", default=[], metavar="LABEL",
                    help="also link this table from that patch's page; repeatable")
    ap.add_argument("-o", "--out", default=str(ROOT / "assets/artes.json"))
    args = ap.parse_args()

    game = pathlib.Path(args.game_dir or json.load(open(ROOT / "eqldb.json"))["game_dir"])
    s = eqstr(game / "eqstr_us.txt")
    patches = json.load(open(args.patches))["patches"]

    def added(sid):
        for p in patches:
            if any(r["id"] == sid for r in p.get("strings_added", [])):
                return p["label"]
        return None

    entries, used, guessed = [], set(), []
    for sid in sorted(s):
        for kind, pat in MESSAGES:
            m = pat.match(s[sid])
            if m:
                break
        else:
            continue
        word = m.group(1)
        name_id = None
        nxt = s.get(sid + 1, "")
        if nxt and not is_message(nxt) and (sid + 1) not in used:
            name_id = sid + 1
        else:
            key = squash(word)[:5]
            for nid in range(sid - NEAR, sid + NEAR + 1):
                t = s.get(nid, "")
                if nid in used or not t or is_message(t) or not squash(t).startswith(key):
                    continue
                name_id = nid
                break
        if name_id is None:
            guessed.append(f"{sid} {s[sid]!r}")
        used.add(name_id)
        entries.append({
            "kind": kind,
            "name": s[name_id] if name_id else word.title(),
            "message": s[sid],
            "string": sid,
            "name_string": name_id,
            "added": added(sid),
            "message_word": word,
        })
    describe(entries, pathlib.Path(args.exe) if args.exe else game / "eqgame.exe")
    for e in entries:
        del e["message_word"]
    # Patches oldest first, as the diff chain runs.
    order = sorted(patches, key=lambda p: (p.get("date") or p["label"][:10], p["label"]))
    builds = history(entries, order, pathlib.Path(args.snapshots))

    # A kind's rules: every other message in the block that names the kind.
    lo = min(e["string"] for e in entries) - NEAR
    hi = max(e["string"] for e in entries) + NEAR
    mine = {e["string"] for e in entries}
    rules = {k: [] for k in RULES}
    for sid in range(lo, hi + 1):
        t = s.get(sid, "")
        if sid in mine or not is_message(t):
            continue
        for kind, pat in RULES.items():
            if pat.search(t):
                rules[kind].append({"string": sid, "text": t, "added": added(sid)})

    # The patch pages that link to this table: every patch the data says
    # changed something in it, any kept from the last run, and any asked for
    # with --show-on.
    try:
        shown_on = json.load(open(args.out)).get("shown_on", [])
    except (OSError, ValueError):
        shown_on = []
    derived = {e.get(k) for e in entries for k in ("added", "description_changed")
               if e.get(k)} | {r["added"] for v in rules.values() for r in v if r.get("added")}
    shown_on = sorted(set(shown_on) | derived | set(args.show_on))
    out = {
        "shown_on": shown_on,
        "note": "Stances, invocations and artes, read by tools/import-artes.py: names and "
                "messages from eqstr_us.txt, descriptions, icons and command numbers from "
                "eqgame.exe. `icon: null` is an ability with no hotbar button.",
        "entries": entries,
        "rules": rules,
    }
    pathlib.Path(args.out).write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    for g in guessed:
        print(f"import-artes: no name string for {g}", file=sys.stderr)
    counts = {k: sum(e["kind"] == k for e in entries) for k in RULES}
    print(f"import-artes: {counts}, descriptions dated across {len(builds)} builds "
          f"-> {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
