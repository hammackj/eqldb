#!/usr/bin/env python3
r"""Is anything in a deploy script's SQL being run as a shell command?

Every script under `deploy/` hands SQL to `psql`, and it does so through
`-c "..."` or an unquoted `<<SQL` heredoc, because the SQL has to interpolate
`$SCHEMA`. Both of those also perform **command substitution**, so a backtick
pair anywhere inside runs as a command and is replaced by its output.

That is not hypothetical. A one-off alter script (since removed) carried this in
a `--` SQL comment, quoting the function it was explaining:

    -- laid down by anything: `stamp_new_items` writes it once per batch

and running it on production on 9 Sep 2026 printed

    ./alter-release-grants.sh: 1: stamp_new_items: not found

`postgres-setup.sh` had three more of the same, and that one is run as root to
create roles and rotate passwords.

Nothing broke, because in all four cases the substitution happened inside a
comment and the SQL either side stayed valid. That is luck rather than design:
the same backticks around a phrase that happens to name a real command would
run it, as whoever is running the script, in the middle of a schema change.
And the failure is quiet in the other direction too --- an mid-statement
substitution eats the SQL between the backticks and `psql` is handed something
shorter than what the file says.

The rule is narrow and mechanical: outside a `#` comment, a backtick in a
deploy script must be escaped. `\`` is what the SQL wants anyway, since these
scripts quote identifiers and EverQuest item keys with them.

Here rather than in the Rust suite because it is a property of shell files.
Run by `tools/test.sh`.

Usage:  tools/check-deploy-scripts.py     exits non-zero on any live backtick
"""

import pathlib
import re
import subprocess
import sys

DEPLOY = pathlib.Path(__file__).resolve().parent.parent / "deploy"


HEREDOC = re.compile(r"<<-?\s*(?P<q>['\"]?)(?P<word>[A-Za-z_][A-Za-z0-9_]*)(?P=q)")


def live_backticks(text):
    """Line numbers holding a backtick the shell would act on.

    At the top level a `#` comment is safe --- the shell never looks inside
    one. **Inside an unquoted heredoc it is not**, and that is the case this
    check first got wrong: a heredoc body is one long word the shell expands
    before any `#` in it means anything, so a comment written for the *remote*
    shell is substituted by the *local* one on its way there. `pg-backup.sh`
    ships its whole remote half as `<<EOF`, and a paragraph explaining this
    very bug ran six commands while being sent:

        deploy/pg-backup.sh: line 478: game.observed: command not found
        deploy/pg-backup.sh: line 478: postgres-setup.sh: command not found

    So the heredocs are tracked. `<<'EOF'` and `<<"EOF"` quote the body and
    nothing in it is live; `<<EOF` and `<<-EOF` do not.

    An escaped backtick is the fix everywhere and never counts.

    # The level this cannot see

    `pg-backup.sh` ships a whole *shell script* to the droplet through an
    unquoted heredoc, so a backtick in it passes two shells, not one. An
    escaped one survives the local shell and is then live for the remote one
    wherever it lands inside double quotes --- which is how

        bash: line 62: character_snapshots_id_seq: command not found

    came out of a SQL comment written as `\\`name\\`` inside `psql -tAc "..."`
    on the server. Escaping it twice would work and would be unreadable, so
    the rule for a heredoc that carries shell is simply: no backticks in it.
    A `#` comment at the *remote* script's own top level is still safe, and
    that file has a dozen of them.

    This check stops at one level. It is the level where the SQL is.
    """
    out = []
    ends = []          # terminators of the heredocs currently open, innermost last
    quoted = []        # whether each of those quotes its body
    for n, line in enumerate(text.split("\n"), 1):
        if ends and line.strip() == ends[-1]:
            ends.pop()
            quoted.pop()
            continue
        inside = bool(ends)
        live_here = (not inside) or (not quoted[-1])
        if inside:
            # Every line of an unquoted heredoc is expanded, `#` included.
            if live_here and "`" in line.replace("\\`", ""):
                out.append((n, line.rstrip()))
        else:
            commented = line.lstrip().startswith("#")
            if not commented and "`" in line.replace("\\`", ""):
                out.append((n, line.rstrip()))
            # A heredoc opened on this line takes effect from the next one ---
            # unless the line is a comment, where `<<TXT` is a mention and not
            # an opener. This scanned comments too until 12 Sep 2026, so a
            # paragraph *explaining* an unquoted heredoc opened a phantom one
            # that never closed, and every backtick below it in the file was
            # reported: three false hits in the very script whose fix the
            # comment described. A checker that fails on the explanation of
            # the bug it checks for is one somebody turns off.
            if commented:
                continue
            for m in HEREDOC.finditer(line):
                ends.append(m.group("word"))
                quoted.append(bool(m.group("q")))
    return out


def parses(path):
    """Does a shell actually accept this file?

    Added after `worker.sh` spent an unknown number of days unparseable past
    line 162 with nothing saying so. The cause was three characters:

        : "${DEPLOY_INGEST_DB:?set ... in $env_file
               into game, and the site's own credential can only read it.

    Inside `${VAR:?word}` bash tracks quotes, so the apostrophe in `site's`
    opened a single-quoted run that swallowed the next two hundred lines ---
    including the `<<EOF` that ships the remote half of `--client`. Lines
    meant as a here-document were then parsed as code.

    Nothing reported it, and that is the part worth the check. A shell parses
    lazily, command by command: `--list` calls `exec ssh` on line 162 and
    replaces the process before the parser ever reaches the damage. So the one
    subcommand anybody ran to see what was on the server worked perfectly,
    while `--bundles` and the plain ingest run --- the two that put data in
    --- died on `line 391: bundle_id,: command not found`.

    `sh` as well as `bash` because these carry `#!/bin/sh` and dash differs.
    """
    out = []
    for shell in ("bash", "sh"):
        r = subprocess.run(
            [shell, "-n", str(path)], capture_output=True, text=True
        )
        if r.returncode != 0:
            out.append(f"{shell}: {r.stderr.strip().splitlines()[0] if r.stderr.strip() else 'refused it'}")
    return out


def self_test():
    """The checker's own four cases, run before it checks anything else.

    Added on 12 Sep 2026 after both halves went wrong on the same file in one
    evening. A `--` SQL comment quoting `hit`, `crit` and `miss` inside an
    unquoted heredoc ran three commands on production; the fix for it was a
    paragraph that *mentioned* `<<TXT`, and the checker treated that mention
    as an opener and reported three backticks that were not live.

    A checker with no test of its own is a claim, and this one had been making
    two: that it catches the live case, and that it leaves the safe one alone.
    """
    cases = [
        ("an unquoted heredoc expands its comments",
         "as_postgres <<TXT\n-- `oops` in a comment\nTXT\n", 1),
        ("a quoted heredoc does not",
         "as_postgres <<'TXT'\n-- `safe` in a comment\nTXT\n", 0),
        # The second line here is deliberately another `#` comment. A bare
        # `--` line at the top level is NOT safe -- the shell would try to run
        # `--` and would substitute the backticks first -- and an earlier
        # draft of this case asserted otherwise. The checker disagreed and was
        # right.
        ("a # comment mentioning <<TXT opens nothing",
         "# prose about <<TXT and `words`\n# more prose with `words`\n", 0),
        ("but real code on the next line is still seen",
         "# prose about <<TXT\necho `date`\n", 1),
        ("an escaped backtick is the fix and never counts",
         "as_postgres <<TXT\n-- \\`fine\\` here\nTXT\n", 0),
    ]
    bad = []
    for what, text, want in cases:
        got = len(live_backticks(text))
        if got != want:
            bad.append(f"    {what}: found {got}, expected {want}")
    if bad:
        print("check-deploy-scripts: the checker itself is wrong:", file=sys.stderr)
        print("\n".join(bad), file=sys.stderr)
        return 1
    return 0


# worker.sh --rehearse rolls back only a lone `--bundle FILE`; anything it is
# combined with ran for real (EQLDB-278). Each form below must be refused
# with exit 2 before the env file is read. The two allowed forms must get past
# that check, to the missing env file, which is exit 1. Both argument orders.
REHEARSE_REFUSED = [
    ["--client", "build", "--bundle", "b.json", "--rehearse"],
    ["--bundle", "b.json", "--client", "build", "--rehearse"],
    ["--rehearse", "--client", "build", "--bundle", "b.json"],
    ["--client", "--rehearse"],
    ["--patches", "--rehearse"],
    ["--bundle", "b.json", "--patches", "--rehearse"],
    ["--aa", "--rehearse"],
    ["--bundle", "b.json", "--aa", "--rehearse"],
    ["--bundles", "--rehearse"],
    ["--migrate", "--rehearse"],
    ["--bundle", "b.json", "--migrate", "--rehearse"],
    ["--rehearse"],
]
REHEARSE_ALLOWED = [
    ["--bundle", "b.json", "--rehearse"],
    ["--rehearse", "--bundle", "b.json"],
]
# --allow-rollback the same way (EQLDB-274): a lone --bundle FILE or refused.
REHEARSE_REFUSED += [
    ["--bundles", "--allow-rollback"],
    ["--client", "--allow-rollback"],
    ["--client", "build", "--bundle", "b.json", "--allow-rollback"],
    ["--migrate", "--allow-rollback"],
]
REHEARSE_ALLOWED += [
    ["--bundle", "b.json", "--allow-rollback"],
    ["--allow-rollback", "--bundle", "b.json"],
]


def rehearse_guard():
    """The forms of worker.sh --rehearse that answer wrongly, or []."""
    worker = DEPLOY / "worker.sh"
    env = ["--env", "/nonexistent/eqldb-check.env"]
    wrong = []
    for args, want in [(a, 2) for a in REHEARSE_REFUSED] + [(a, 1) for a in REHEARSE_ALLOWED]:
        r = subprocess.run(["sh", str(worker), *env, *args], capture_output=True, text=True)
        if r.returncode != want:
            wrong.append(f"{' '.join(args)}: exit {r.returncode}, expected {want}")
    return wrong


CRATES = DEPLOY.parent / "crates"
BINARY = re.compile(r"(?:\./bin/|/)?(eqldb-(?:web|ingest|worker))(?:\.new)?\b(?!\.)")
FLAG = re.compile(r"(?<![\w-])--([a-z][a-z-]*)")
# fetch-uploads.sh runs a locally built eqldb-web through a variable.
VIA_VARIABLE = {"fetch-uploads.sh": ('"$bin"', "eqldb-web")}


def known_flags(binary):
    """Every `"--flag"` literal in a binary's sources."""
    found = set()
    for rs in (CRATES / binary / "src").rglob("*.rs"):
        found.update(re.findall(r'"--([a-z][a-z-]*)"', rs.read_text()))
    return found


def unknown_flags():
    """Flags the deploy scripts pass to one of our binaries that it does not
    take. de01dff removed `--take-records` from eqldb-web while
    fetch-uploads.sh still called it, and the script stopped after the files
    came down and before the records did (EQLDB-296)."""
    known = {b: known_flags(b) for b in ("eqldb-web", "eqldb-ingest", "eqldb-worker")}
    wrong = []
    for path in sorted(DEPLOY.rglob("*.sh")):
        var = VIA_VARIABLE.get(path.name)
        for n, line in enumerate(path.read_text().splitlines(), 1):
            code = line.split(" #")[0]
            if code.lstrip().startswith("#") or code.lstrip().startswith("echo"):
                continue
            hits = [(m.end(), m.group(1)) for m in BINARY.finditer(code)]
            if var and var[0] in code:
                hits.append((code.index(var[0]) + len(var[0]), var[1]))
            for start, binary in hits:
                if "rsync" in code[:start]:
                    continue
                for flag in FLAG.findall(code[start:]):
                    if flag not in known[binary]:
                        wrong.append(f"{path.relative_to(DEPLOY.parent)}:{n}: "
                                     f"{binary} has no --{flag}")
    return wrong


DSN = re.compile(r"\$\{?DEPLOY_[A-Z_]*DB\b")
# Forms that never put the value in a process's argv: shell builtins, a test,
# and an environment prefix on the command that reads it.
DSN_SAFE = re.compile(
    r"^\s*(?:printf\b|case\b|\[|if \[|: \"|\[ -n)"
    r"|^\s*[A-Z_]+=\"\$DEPLOY_[A-Z_]*DB\" \S")


def credential_leaks():
    """Lines that hand a database URL to a program as an argument, and local
    scripts that set more than one EXIT trap. /proc/<pid>/cmdline is 0444, and
    a second trap replaces the first, which left the accounts credential behind
    after every successful deploy (EQLDB-295)."""
    wrong = []
    for path in sorted(DEPLOY.rglob("*.sh")):
        rel = path.relative_to(DEPLOY.parent)
        heredoc, traps = None, []
        for n, line in enumerate(path.read_text().splitlines(), 1):
            if heredoc:
                if line.strip() == heredoc:
                    heredoc = None
                continue
            m = HEREDOC.search(line)
            if m and not line.lstrip().startswith("#"):
                heredoc = m.group("word")
            if line.lstrip().startswith("#"):
                continue
            if DSN.search(line) and not DSN_SAFE.search(line):
                wrong.append(f"{rel}:{n}: a database URL on a command line")
            if re.match(r"\s*trap .* EXIT\s*$", line):
                traps.append(n)
        if len(traps) > 1 and path.name in ("deploy.sh", "worker.sh", "pg-backup.sh"):
            wrong.append(f"{rel}: {len(traps)} local EXIT traps (lines "
                         f"{', '.join(map(str, traps))}); each replaces the last")
    return wrong


def fence_mismatch():
    """The rebuild's advisory lock number, if the script and eqldb-core
    disagree on it. Two numbers would be two locks, and the fence would hold
    nothing out (EQLDB-294)."""
    rust = (CRATES / "eqldb-core/src/pg.rs").read_text()
    shell = (DEPLOY / "pg-copy-remote.sh").read_text()
    r = re.search(r"pub const REBUILD_FENCE: i64 = ([\d_]+);", rust)
    sh = re.search(r"^REBUILD_FENCE=(\d+)$", shell, re.M)
    if not r or not sh:
        return "REBUILD_FENCE is missing from pg.rs or pg-copy-remote.sh"
    if int(r.group(1).replace("_", "")) != int(sh.group(1)):
        return f"REBUILD_FENCE is {r.group(1)} in pg.rs and {sh.group(1)} in pg-copy-remote.sh"
    return None


def main():
    if self_test() != 0:
        return 1
    fence = fence_mismatch()
    if fence:
        print(f"check-deploy-scripts: {fence}", file=sys.stderr)
        return 1
    wrong = credential_leaks()
    if wrong:
        print("check-deploy-scripts: a credential can outlive or escape the run:",
              file=sys.stderr)
        for w in wrong:
            print(f"    {w}", file=sys.stderr)
        return 1
    wrong = unknown_flags()
    if wrong:
        print("check-deploy-scripts: a deploy script passes a flag the binary does "
              "not take:", file=sys.stderr)
        for w in wrong:
            print(f"    {w}", file=sys.stderr)
        return 1
    wrong = rehearse_guard()
    if wrong:
        print("check-deploy-scripts: worker.sh --rehearse is not refused where it "
              "would run something for real (EQLDB-278):", file=sys.stderr)
        for w in wrong:
            print(f"    {w}", file=sys.stderr)
        return 1
    scripts = sorted(DEPLOY.rglob("*.sh"))
    if not scripts:
        print("check-deploy-scripts: no deploy scripts found", file=sys.stderr)
        return 1
    broken = []
    for path in scripts:
        for why in parses(path):
            broken.append(f"{path.relative_to(DEPLOY.parent)}: {why}")
    if broken:
        print(
            "check-deploy-scripts: a shell will not parse this. It fails when "
            "execution reaches it, not when it is read, so an early `exec` or "
            "an untaken branch can hide it for a long time:",
            file=sys.stderr,
        )
        for b in broken:
            print(f"    {b}", file=sys.stderr)
        return 1
    bad = []
    for path in scripts:
        for n, line in live_backticks(path.read_text()):
            bad.append(f"{path.relative_to(DEPLOY.parent)}:{n}: {line.strip()}")
    if bad:
        print(
            "check-deploy-scripts: a backtick the shell will run --- at the "
            "top level outside a # comment, or anywhere inside an unquoted "
            "heredoc, comments included:",
            file=sys.stderr,
        )
        for b in bad:
            print(f"    {b}", file=sys.stderr)
        print(
            "    Escape it as \\` . These bodies are handed to psql or to a "
            "remote shell, and the local shell substitutes first.",
            file=sys.stderr,
        )
        return 1
    # And that every script running psql through sudo asks first whether sudo
    # works.
    #
    # `if ! as_postgres ... | grep -q '^t$'` is the shape all of these use to
    # test for a table, and a pipeline's exit status is grep's -- so sudo
    # refusing to run produces no rows and reads exactly like "that table is
    # not there". The script then names the database as the problem when it
    # never reached the database.
    #
    # It has happened twice, to the same person, a day apart: once on 7 Sep
    # (in the books-notes alter script) and again on
    # 9 Sep on the patch-notes script, because the first fix was a better check
    # in one file rather than a question asked of all of them. This is the
    # question asked of all of them.
    # Scoped to the scripts that define `as_postgres()`, which is the whole
    # old alter-* family and is where the misreport happened.
    # `postgres-setup.sh` demands `id -u` = 0 on its second line, so sudo has
    # nothing to ask for; `pg-backup.sh` sudos inside the heredoc it ships to
    # the droplet, where the check would have to travel too.
    sudoers = [p for p in scripts if "as_postgres()" in p.read_text()]
    missing = [
        str(p.relative_to(DEPLOY.parent))
        for p in sudoers
        if 'as_postgres -tAc "SELECT 1"' not in p.read_text()
    ]
    if missing:
        print(
            "check-deploy-scripts: these run psql through sudo and never ask "
            "whether sudo works, so a password prompt they cannot answer will "
            "be reported as a missing table:",
            file=sys.stderr,
        )
        for m in missing:
            print(f"    {m}", file=sys.stderr)
        print(
            '    Add the preflight: `if ! psql_says=$(as_postgres -tAc '
            '"SELECT 1" 2>&1); then` ... exit 1, right after as_postgres is '
            "defined. Copy it from any of the others.",
            file=sys.stderr,
        )
        return 1

    # Every character-profile table is caught by the pattern that holds them
    # back.
    #
    # `deploy/pg-copy-remote.sh` holds back a profile by matching
    # `character_*` rather than by listing tables, because a list went stale
    # on 11 Sep 2026: six tables of fight detail (the fight feature, removed
    # 13 Nov, EQLDB-192) were left with no DELETE anywhere. A pattern is
    # better than a list and is still not proof: a table called
    # `characterlog`, or one holding profile rows under another prefix
    # entirely, matches neither.
    #
    # So the schema is read and every table whose name mentions a character
    # is checked against the pattern. A new one that does not match fails
    # here, where the answer is to rename it or widen the pattern -- rather
    # than on a public host, where the answer is a row that has already
    # travelled.
    schema = (DEPLOY.parent / "crates/eqldb-core/schema.pg.sql").read_text()
    tables = set(re.findall(r"CREATE TABLE (?:IF NOT EXISTS )?(\w+)", schema))
    copier = (DEPLOY / "pg-copy-remote.sh").read_text()
    if "\tcharacter_*) return 0 ;;" not in copier:
        print(
            "check-deploy-scripts: deploy/pg-copy-remote.sh no longer holds back "
            "`character_*` in local_to_this_box, so a rebuild would carry "
            "character profiles off the box they are on.",
            file=sys.stderr,
        )
        return 1
    personal = sorted(t for t in tables if "character" in t.lower())
    unmatched = [t for t in personal if not t.startswith("character_")]
    if unmatched:
        print(
            "check-deploy-scripts: these tables mention a character and are not "
            "caught by the `character_*` pattern deploy/pg-copy-remote.sh "
            "holds back by, so their rows would travel:",
            file=sys.stderr,
        )
        for t in unmatched:
            print(f"    {t}", file=sys.stderr)
        print(
            "    Rename it to character_<something>, or widen the pattern in "
            "local_to_this_box. A profile does not leave the box it is on.",
            file=sys.stderr,
        )
        return 1

    print(
        f"    deploy scripts: {len(scripts)} parse, hold no live backticks, "
        f"and all {len(sudoers)} that sudo to psql check that it answered; "
        f"--rehearse/--allow-rollback refused in {len(REHEARSE_REFUSED)} forms"
    )
    print(
        f"    held back: all {len(personal)} character table(s) match the pattern "
        f"pg-copy-remote.sh holds back by"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
