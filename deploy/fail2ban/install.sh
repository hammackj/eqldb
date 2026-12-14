#!/usr/bin/env bash
# Install the eqldb rate-limit jail. Needs root.
#
# `deploy/deploy.sh` copies this directory to the server on every run, but it
# cannot install what is in it: /etc/fail2ban is root-owned and the deploy
# account has no sudo. So the last step is a root shell, and this is what to
# run in it:
#
#   sudo /srv/eqldb/fail2ban/install.sh
#
# It backs up anything it replaces, checks the filter against the site's real
# log before touching the running service, and reloads only if that check
# passes. Run it again after a deploy that changed either file; it is safe to
# repeat.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
FILTER=/etc/fail2ban/filter.d/eqldb-flood.conf
AUTH_FILTER=/etc/fail2ban/filter.d/eqldb-auth.conf
JAIL=/etc/fail2ban/jail.d/eqldb.local
LOG=/var/log/caddy/@DOMAIN@.log

[ "$(id -u)" = 0 ] || {
	echo "install: needs root — try: sudo $0" >&2
	exit 1
}
command -v fail2ban-client >/dev/null || {
	echo "install: fail2ban is not installed here" >&2
	exit 1
}

# The jail reads Caddy's log for this host. Without it fail2ban starts the
# jail and quietly never matches anything, which looks exactly like a jail
# that is working.
[ -f "$LOG" ] || {
	echo "install: $LOG does not exist." >&2
	echo "         Caddy writes it on the first request to the site — visit" >&2
	echo "         @BASEURL@/ once, then run this again." >&2
	exit 1
}

# The repository's copies name no site and no address; deploy.sh fills the
# markers in from deploy.env and sends the result. Installing an unfilled one
# would hand fail2ban a literal marker as a log path or an address.
if grep -qE '@[A-Z_]+@' "$here/jail.local" || case $LOG in *@*) true ;; *) false ;; esac; then
	echo "install: $here holds unfilled @...@ markers." >&2
	echo "         Install the copy deploy/deploy.sh sent to the server." >&2
	exit 1
fi

stamp=$(date +%Y%m%d-%H%M%S)
for f in "$FILTER" "$AUTH_FILTER" "$JAIL"; do
	if [ -f "$f" ]; then
		cp -a "$f" "$f.bak-$stamp"
		echo "backed up $f -> $f.bak-$stamp"
	fi
done

install -m 0644 "$here/eqldb-flood.conf" "$FILTER"
install -m 0644 "$here/eqldb-auth.conf" "$AUTH_FILTER"
install -m 0644 "$here/jail.local" "$JAIL"
echo "installed $FILTER"
echo "installed $AUTH_FILTER"
echo "installed $JAIL"

# Check the filter against the real log before reloading rather than after.
#
# A filter that matches nothing is the failure worth catching here: the jail
# comes up, reports itself healthy, and defends nothing. Caddy writes ANSI
# colour codes into this file and puts the address inside the JSON rather
# than at the start of the line, so a regex that looks reasonable can still
# match zero lines.
echo "checking the filters against $LOG"
matched=$(fail2ban-regex "$LOG" "$FILTER" 2>/dev/null |
	sed -n 's/^Lines: .* \([0-9]\+\) matched.*/\1/p' | head -1)
matched=${matched:-0}
if [ "$matched" -eq 0 ]; then
	echo "install: the flood filter matched none of the lines in $LOG." >&2
	echo "         Not reloading. The previous config is still in place" >&2
	echo "         and the backups above are beside each file." >&2
	exit 1
fi
echo "    eqldb-flood matched $matched line(s)"

# The auth filter is allowed to match nothing, and that is the difference
# between the two. The flood filter matches every request, so zero means the
# regex is broken. This one matches only *refused* writes, and a site nobody
# has attacked yet honestly has none -- refusing to reload over that would
# make a quiet week look like a broken config.
auth=$(fail2ban-regex "$LOG" "$AUTH_FILTER" 2>/dev/null |
	sed -n 's/^Lines: .* \([0-9]\+\) matched.*/\1/p' | head -1)
echo "    eqldb-auth matched ${auth:-0} line(s) (zero is fine; it counts refusals)"

fail2ban-client reload
echo
fail2ban-client status eqldb-flood
echo
fail2ban-client status eqldb-auth
