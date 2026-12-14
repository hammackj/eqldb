#!/usr/bin/env python3
"""Cut a PostgreSQL statement log into pages and say where the time went.

The log is keyed by the PAGEMARK-start/PAGEMARK-end statements the profile
script emits, one pair per page: what falls between a start and its end is
one measured request and nothing else.  A single marker per page is not
enough -- the next page's warm-up would land inside the window.  Only `eqldb_web`'s lines are
counted -- the markers themselves come in as `postgres`.

`bind` and `execute` are counted separately and added, because they are two
round trips and a reader waits for both.  A statement whose text spans lines
continues onto tab-indented lines, which are folded back in.
"""
import re, sys, collections

LINE = re.compile(
    r'^(?P<ts>\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+) UTC \[\d+\] '
    r'(?P<who>[\w@]+) LOG:  duration: (?P<ms>[\d.]+) ms  '
    r'(?P<kind>bind|execute|statement|parse)(?: (?P<name>\S+))?: (?P<sql>.*)$')

def rows(path):
    cur = None
    for raw in open(path, errors='replace'):
        if raw.startswith('\t') and cur:
            cur['sql'] += ' ' + raw.strip()
            continue
        if cur:
            yield cur
            cur = None
        m = LINE.match(raw.rstrip('\n'))
        if m:
            cur = m.groupdict()
            cur['ms'] = float(cur['ms'])
    if cur:
        yield cur

pages = collections.OrderedDict()
page = None
for r in rows(sys.argv[1]):
    if r['kind'] == 'statement' and 'PAGEMARK-start' in r['sql']:
        page = r['sql'].split('PAGEMARK-start ')[1].strip("'\" ")
        pages.setdefault(page, [])
        continue
    if r['kind'] == 'statement' and 'PAGEMARK-end' in r['sql']:
        page = None
        continue
    if page and r['who'].startswith('eqldb_web'):
        pages[page].append(r)

def squash(sql):
    return re.sub(r'\s+', ' ', sql).strip()[:120]

for name, rs in pages.items():
    if name == 'end':
        continue
    total = sum(r['ms'] for r in rs)
    execs = [r for r in rs if r['kind'] == 'execute']
    binds = [r for r in rs if r['kind'] == 'bind']
    print(f"\n=== {name}  {total:7.1f} ms in the database, "
          f"{len(execs)} statements ({sum(r['ms'] for r in binds):.1f} ms binding)")
    by = collections.defaultdict(lambda: [0.0, 0])
    for r in execs:
        k = squash(r['sql'])
        by[k][0] += r['ms']
        by[k][1] += 1
    top = sorted(by.items(), key=lambda kv: -kv[1][0])[:8]
    for sql, (ms, n) in top:
        share = 100 * ms / total if total else 0
        print(f"  {ms:7.1f} ms {n:3d}x {share:4.1f}%  {sql}")
