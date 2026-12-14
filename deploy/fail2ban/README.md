# The eqldb jails

Two fail2ban jails read Caddy's log for the site:

- **`eqldb-flood`** caps how fast one address may pull pages: 600 requests a
  minute, fifteen-minute ban. It is load protection, not security. The
  expensive route is the spell-list search, and one client going flat out is
  felt by every other reader.
- **`eqldb-auth`** counts refused writes (bad or unlisted upload tokens,
  failed logins) and bans an address that keeps trying. A token is 32 random
  bytes, so this is not about guessing; it keeps a flood of refusals from
  costing a database lookup each and burying anything real.

## Where these files are

`deploy/deploy.sh` copies this directory to `$DEPLOY_DIR/fail2ban/` on the
server on every run, with the `@DOMAIN@` and `@IGNOREIP@` markers filled in
from `deploy.env`. Install from that copy; the one in the repository is a
template, and `install.sh` refuses it.

At the end of each deploy, `deploy.sh` says whether the installed jails still
match the copy it just sent.

## Install

Needs root, because `/etc/fail2ban` is root-owned:

```sh
sudo /srv/eqldb/fail2ban/install.sh
```

It backs up what it replaces, runs both filters against the real log, and
reloads only if the flood filter matched something. That filter matches every
request on purpose, so zero matches means a broken regex. The auth filter may
match nothing on a site nobody has attacked.

To test a filter by hand without changing anything:

```sh
sudo fail2ban-regex /var/log/caddy/<your-domain>.log \
                    /srv/eqldb/fail2ban/eqldb-flood.conf
```

**Date template hits** must not be zero: if fail2ban cannot read the
timestamps it uses the time it read the line, and `findtime` stops meaning
anything.

## Your own address

`tools/check-released-links.py` crawls every page with no delay, and a site
that embeds the spell tooltips may fetch the API hundreds of times in a build.
Both look exactly like a flood. Put the addresses they run from in
`DEPLOY_IGNOREIP` in `deploy.env` (space separated), deploy, and reinstall.

## If it bans somebody it should not

```sh
sudo fail2ban-client status eqldb-flood          # who is in
sudo fail2ban-client set eqldb-flood unbanip 1.2.3.4
```

Bans are short on purpose: the likeliest thing to trip the flood jail is a
badly written scraper, and an hour-long ban on a reader who did nothing wrong
is worse than a few more minutes of load.
