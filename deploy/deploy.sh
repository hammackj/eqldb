#!/usr/bin/env bash
# Build eqldb and put it on the server.
#
# The binary is built here rather than there, because building needs the
# eqlparser checkout next door and the server has no reason to hold a Rust
# toolchain. That makes the link against libc the thing to get right: this
# box runs a newer glibc than any server distro ships, so a dynamic binary
# built here will not start there. DEPLOY_STATIC=1 links against musl
# instead and the question goes away.
#
# Usage:
#   deploy/deploy.sh            build, upload, restart
#   deploy/deploy.sh --dry-run  say what would happen
#   deploy/deploy.sh --env FILE use another settings file
#
# --env is how the test box is deployed to. Without it the only way to aim
# this somewhere else is to edit deploy.env -- the file that points at
# production -- and put it back afterwards, which is a step that gets
# forgotten exactly once.
#
# This ships code, and the client-derived assets the site reads from disk. It
# does not write the database the site reads -- with one exception, which is
# its shape: before the new code is installed, the new eqldb-ingest applies
# any schema step the box has not had (eqldb_core::pg::MIGRATIONS) and
# proves the schema matches schema.pg.sql. Tables first, then code, which is
# the order the old one-off alter scripts asked a person to keep.
#
# `--publish` was here until 4 September and is now `deploy/rebuild.sh`, which
# copies the build box's database over this one. Splitting them means the
# destructive job is not one flag away from the routine one, and it fixed a
# second thing by construction: a publish inside this script ran
# `bin/eqldb-ingest` while the binary it had just uploaded was still sitting at
# `bin/eqldb-ingest.new`, so it built the schema with the previous deploy's
# copy.
#
# `--data` shipped a SQLite site database and was here until EQLDB-179. It is
# refused by name rather than dropped, for the same reason `--publish` is.
set -euo pipefail

# Single-quote a value for a file a shell will source (EQLDB-325). POSIX
# quoting, not bash's %q, because \`ssh host ". ./file"\` runs the account's
# login shell. In-process, so a credential never reaches an argv.
shq() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }

# Every local temporary is removed by this one trap. Each block used to set its
# own, which replaced the one before: the accounts check's credential file
# outlived a successful deploy because the unit's trap took its place
# (EQLDB-295). Add to the list; never call `trap ... EXIT` again here.
tmpfiles=""
trap 'rm -f $tmpfiles' EXIT

cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
. deploy/lib.sh

env_file=deploy/deploy.env
prev=""
for a in "$@"; do
	if [ "$prev" = "--env" ]; then env_file="$a"; fi
	prev="$a"
done


dry=""
skip=0
for a in "$@"; do
	if [ "$skip" = 1 ]; then skip=0; continue; fi
	case "$a" in
	# Gone with the SQLite site database (EQLDB-179). Refused by name: an
	# unknown-argument error would be the wrong answer to muscle memory.
	--data)
		echo "deploy: --data shipped a SQLite site database, and there is none" >&2
		echo "        since EQLDB-179. The data is PostgreSQL on the build box:" >&2
		echo "" >&2
		echo "          deploy/worker.sh --env $env_file --client DIR --bundle FILE" >&2
		echo "                                    add a refresh's output here" >&2
		echo "          deploy/rebuild.sh --env $env_file" >&2
		echo "                                    replace this box's with the build box's" >&2
		echo "" >&2
		echo "        The spell icons and the spell lists it also sent go with" >&2
		echo "        every deploy now." >&2
		exit 1
		;;
	# Moved out on 4 September, and refused here rather than dropped.
	#
	# A rebuild replaces the whole of `game` and therefore destroys anything
	# ingested into the live schema that the build box does not also hold.
	# It is a rebuild path: a schema change, a disaster, or a first fill.
	# Reaching it means typing its name.
	#
	# An unknown-argument error would be the wrong answer to somebody's
	# muscle memory, so this says where it went.
	--publish | --allow-shrink)
		echo "deploy: $a moved to deploy/rebuild.sh on 4 September." >&2
		echo "" >&2
		echo "        A rebuild replaces the whole database with the build" >&2
		echo "        box's, so it deletes anything ingested into the live" >&2
		echo "        schema that is not also there. It is for a schema" >&2
		echo "        change, a disaster or a first fill, not for a routine" >&2
		echo "        update." >&2
		echo "" >&2
		echo "          deploy/rebuild.sh --env $env_file" >&2
		echo "" >&2
		echo "        Run this deploy first: rebuild.sh refuses to build a" >&2
		echo "        schema with an eqldb-ingest older than the one here." >&2
		exit 1
		;;
	--dry-run) dry="--dry-run" ;;
	--env) skip=1 ;;
	*)
		echo "unknown argument: $a" >&2
		exit 1
		;;
	esac
done


load_env "$env_file"

# Turning accounts on is a deploy that can refuse to start, so it is checked
# before anything is built.
#
# `EQLDB_ACCOUNTS=1` makes a failure to open the `site` schema fatal, which is
# deliberate -- a box whose grants are missing should say so once in the
# journal rather than serve every public page and 404 on /login. The cost of
# that decision is this: deploying with the flag on and the grants absent
# takes the site down until somebody runs postgres-setup.sh, and the deploy
# reports success on its way past.
#
# So the privilege is asked of the database first. Two grants, because the web
# role both reads `site` and creates its tables -- see eqldb_core::site, which
# migrates on open.
#
# The credential travels as a 0600 file for the reason argv is refused
# everywhere else here: /proc/<pid>/cmdline is 0444.
if [ "${DEPLOY_ACCOUNTS:-0}" = 1 ]; then
	echo "==> accounts are on; checking eqldb_web can reach the site schema"
	acct_env=$(mktemp -t eqldb-acct-XXXXXX.env)
	chmod 600 "$acct_env"
	tmpfiles="$tmpfiles $acct_env"
	EQLDB_URL="$DEPLOY_DB" python3 - >"$acct_env" <<'PYEOF'
import os, shlex, urllib.parse as u
p = u.urlparse(os.environ["EQLDB_URL"])
print(f"PGHOST={p.hostname or '127.0.0.1'}")
print(f"PGUSER={u.unquote(p.username or '')}")
print(f"PGPASSWORD={u.unquote(p.password or '')}")
print(f"PGDATABASE={p.path.lstrip('/')}")
PYEOF
	rsync -az --chmod=F600 $dry "$acct_env" "$DEPLOY_HOST:/tmp/eqldb-acct.env"
	if [ -z "$dry" ]; then
		# `|| true`, and this is the whole reason: psql exits 2 on a refused
		# connection, and under `set -e` a command substitution's status is
		# the assignment's. Without it this guard died at the assignment with
		# no output at all -- a bare `exit 2` where a page of explanation was
		# written. A check that cannot report is worse than no check, because
		# it looks like the script itself is broken.
		acct_ok=$(ssh "$DEPLOY_HOST" 'set -a; . /tmp/eqldb-acct.env; set +a
			rm -f /tmp/eqldb-acct.env
			psql -tAc "SELECT has_schema_privilege(current_user,'"'"'site'"'"','"'"'USAGE'"'"')
			              AND has_schema_privilege(current_user,'"'"'site'"'"','"'"'CREATE'"'"')"' 2>&1) || true
		# Told apart, because they want opposite fixes: a refused connection
		# is a credential in $env_file that no longer matches the database,
		# and postgres-setup.sh will not help. Running it is in fact how the
		# password gets out of step in the first place -- an older copy of it
		# rotated all three on every run.
		case "$acct_ok" in
		*"password authentication failed"* | *"could not connect"* | *"connection to server"*)
			cat >&2 <<TXT
deploy: eqldb_web cannot log in to PostgreSQL on $DEPLOY_HOST at all.

        $acct_ok

        This is the credential in $env_file, not a missing grant. It is
        DEPLOY_DB there, and the password in it is not the one the database
        holds. Nothing has been built or uploaded.

        The site is likely answering 502 already, for the same reason.

        To see what the database has, on the server:

            sudo $DEPLOY_DIR/postgres-setup.sh --rotate

        which sets a new password, prints it, and takes the running site
        down until DEPLOY_DB matches it and you deploy again.
TXT
			exit 1
			;;
		esac
		if [ "$acct_ok" != t ]; then
			cat >&2 <<TXT
deploy: DEPLOY_ACCOUNTS=1, but eqldb_web cannot use and create in the
        'site' schema on $DEPLOY_HOST.

        Deploying now would ship a binary that refuses to start, and the
        site would be down until this was fixed. Nothing has been built or
        uploaded.

        The grants come from postgres-setup.sh, which needs a root shell:

            sudo $DEPLOY_DIR/postgres-setup.sh

        It prints every privilege it arranges and exits non-zero if any is
        missing, so a stale copy of that script shows up there rather than
        here. Deploy first if it reports one -- deploy.sh rsyncs it.

        To deploy without accounts in the meantime, set DEPLOY_ACCOUNTS=0.
TXT
			exit 1
		fi
		echo "    eqldb_web has USAGE and CREATE on site"
	fi
fi

build_binaries

# Worth knowing before the upload rather than after the restart fails.
#
# ldd says one of two things about a static binary depending on which it is —
# "statically linked" for a static-pie, "not a dynamic executable" otherwise —
# and the first version of this check only knew the second, so it warned about
# every successful build.
if [ "$DEPLOY_STATIC" = 1 ]; then
	links=$(ldd "$bin" 2>&1 || true)
	case "$links" in
	*"statically linked"* | *"not a dynamic executable"*) ;;
	*)
		echo "warning: $bin still has dynamic links:" >&2
		echo "$links" | sed 's/^/  /' >&2
		;;
	esac
fi
echo "    $bin ($(du -h "$bin" | cut -f1))"

# ------------------------------------------------------------------ unit

unit=$(mktemp)
tmpfiles="$tmpfiles $unit"
# Deleted, not emptied, when uploads are off. `ReadWritePaths=` with nothing
# after it resets the whole list rather than adding nothing to it, so an
# emptied version of that line would silently take away the data/ entry above
# it. Both upload lines carry the @UPLOADS@ marker, so matching it removes
# exactly the pair.
if [ "$DEPLOY_UPLOADS" = 1 ]; then
	uploads_sed="s|@UPLOADS@|$uploads_dir|g"
else
	uploads_sed="/@UPLOADS@/d"
fi
sed -e "s|@DIR@|$DEPLOY_DIR|g" \
	-e "s|@SCHEMA@|$DEPLOY_PG_SCHEMA|g" \
	-e "s|@PORT@|$DEPLOY_PORT|g" \
	-e "s|@SECTIONS@|$EQLDB_SECTIONS|g" \
	-e "s|@UPLOADERS@|$EQLDB_UPLOADERS|g" \
	-e "s|@BASEURL@|$DEPLOY_BASE_URL|g" \
	-e "s|@ACCOUNTS@|${DEPLOY_ACCOUNTS:-0}|g" \
	-e "$uploads_sed" \
	deploy/eqldb.service >"$unit"

# The unit must not reach the server still holding a marker. A missed
# substitution is not a syntax error to systemd — it would set the upload
# directory to the literal string "@UPLOADS@" and create it in the working
# directory, which is the kind of thing that works fine until somebody looks.
if grep -q '@[A-Z]*@' "$unit"; then
	echo "unit still has an unsubstituted marker:" >&2
	grep -n '@[A-Z]*@' "$unit" | sed 's/^/  /' >&2
	exit 1
fi

# ------------------------------------------------------- the one secret
#
# Where the site reads from, in a file of its own rather than on the
# ExecStart line the kernel publishes at /proc/<pid>/cmdline, mode 0444.
# See the comment on EnvironmentFile= in deploy/eqldb.service.
#
# `mktemp` makes it 0600 and rsync without --perms would give it the
# *destination's* default instead, so the mode is stated rather than
# inherited: --chmod=F600 is what the file lands as, whether or not one is
# already there. Nothing here is echoed, and the value is never an argument
# to anything -- it is written by a redirect, which does not reach argv.
dbenv=$(mktemp)
tmpfiles="$tmpfiles $dbenv"
# Not shq: this is the unit's EnvironmentFile=, read by systemd, which does
# not unquote the way a shell does. It is never sourced by a shell.
printf 'EQLDB_DATABASE=%s\n' "$DEPLOY_DB" >"$dbenv"

# ----------------------------------------------------------------- upload

# bin/ and data/ rather than everything in one directory, because that is
# how eqrng.com is already laid out on this box and a second convention
# would be a thing to remember for no gain.
echo "==> $DEPLOY_HOST:$DEPLOY_DIR  (from $env_file)"
# On a dry run too. rsync --dry-run still has to chdir into the destination,
# so skipping this made the dry run fail on exactly the deploy it is most
# worth running before — the first one. Empty directories are harmless.
# The upload directory is made here rather than by the service, because
# ReadWritePaths= on a path that does not exist stops the unit from starting
# at all. Made on every deploy, not only the first: it is one mkdir -p, and
# the alternative is a site that stays down until somebody remembers.
uploads_mkdir=""
[ "$DEPLOY_UPLOADS" = 1 ] && uploads_mkdir="$uploads_dir"
ssh "$DEPLOY_HOST" \
	"mkdir -p $DEPLOY_DIR/bin $DEPLOY_DIR/data $DEPLOY_DIR/assets $DEPLOY_DIR/tools $uploads_mkdir ~/.config/systemd/user"

rsync -avz --progress $dry "$bin" "$DEPLOY_HOST:$DEPLOY_DIR/bin/eqldb-web.new"
# And the importer, which used to be copied across by hand and so drifted.
#
# `schema.pg.sql` is `include_str!`d into it, so a stale eqldb-ingest builds a
# stale schema -- and a publish is build-then-promote, which means the *next*
# import silently reverts whatever the last deploy changed about the tables.
# That is not theoretical: on 3 September the ingest binary on the droplet
# predated the retirement of `drop_zones` and the index that replaced it, so
# the first publish after it would have dropped `drop_places_zone_pair` and
# put every zone page back to 13.4 seconds, with nothing to say why.
#
# Shipped together, from one build, so the pair cannot disagree.
rsync -avz --progress $dry "$ingest_bin" "$DEPLOY_HOST:$DEPLOY_DIR/bin/eqldb-ingest.new"
for w in $worker_bins; do
	rsync -avz --progress $dry "$out/$w" "$DEPLOY_HOST:$DEPLOY_DIR/bin/$w.new"
done

if [ -z "$dry" ]; then
# ----------------------------------------------------------------- schema
#
# With the binary just uploaded and not yet installed: the steps are compiled
# into it, and the site still running is the old binary, which a step that
# only adds does not disturb. A refusal here leaves everything as it was --
# the new binaries wait as .new, and the next deploy overwrites them.
#
# Before the assets, the unit and the env file, not after them (EQLDB-314):
# those go to the live tree, and a refusal that came after them left the old
# binary serving the new build's files and settings.
#
# As the importer, which owns every table in the schema. Its URL travels as a
# 0600 file for this step alone, as deploy/worker.sh sends it.
if [ -n "${DEPLOY_INGEST_DB:-}" ]; then
	echo "==> schema: the steps the new eqldb-ingest carries, before its code runs"
	menv=$(mktemp -t eqldb-migrate-XXXXXX.env)
	chmod 600 "$menv"
	tmpfiles="$tmpfiles $menv"
	{
		printf 'EQLDB_DATABASE=%s\n' "$(shq "$DEPLOY_INGEST_DB")"
		printf 'EQLDB_PG_SCHEMA=%s\n' "$(shq "$DEPLOY_PG_SCHEMA")"
	} >"$menv"
	rsync -az --chmod=F600 "$menv" "$DEPLOY_HOST:$DEPLOY_DIR/migrate.env"
	rm -f "$menv"
	if ! ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
trap 'rm -f migrate.env' EXIT
set -a
. ./migrate.env
set +a
chmod +x bin/eqldb-ingest.new
./bin/eqldb-ingest.new --pg-migrate --grant-read eqldb_web | sed 's/^/    /'
EOF
	then
		echo "deploy: the schema is not what this build expects, and nothing was" >&2
		echo "        installed. The site is still running the previous binary." >&2
		exit 1
	fi
else
	echo "==> schema: NOT checked -- $env_file sets no DEPLOY_INGEST_DB, so there is"
	echo "    no credential that can alter it. A step this build carries is not on"
	echo "    the box until deploy/worker.sh --migrate runs with one."
fi
fi

# The item icon atlases --- all 379 of them, on the code path.
#
# These were in the `--data` block, and sent only the sheets some item had
# *already* been given an icon from: 28 of 379, computed from
# `assets/item-icons.json` on the argument that a sheet no page references is
# a minute of deploy for pictures nobody asks for.
#
# Both halves of that were wrong once the icon picker existed. The picker's
# whole job is to give an icon to an item that has none, so the sheet it needs
# is by construction the sheet the filter drops --- the grid drew 50 tiles of
# which 22 were 404s, and 20 installed sheets numbered above the count were
# unreachable. And `--data` must not be run against a PostgreSQL deployment at
# all, so the set on the box had been frozen since 2 September with no deploy
# able to add to it.
#
# 25 MB once. rsync sends the difference, so every later deploy sends nothing,
# which is what the minute was really being spent on.
echo "==> item icon sheets ($(ls assets/items/*.png | wc -l))"
rsync -avz --progress $dry assets/items/ "$DEPLOY_HOST:$DEPLOY_DIR/assets/items/"

# The spell icons and the two spell lists, for the same reason and out of the
# same block: `--data` sent them, `--data` could not be run against a
# PostgreSQL site, and they sat at what 2 September sent. The site reads the
# two lists at startup to check that the passes which run after a spell load
# actually ran -- see the warnings eqldb-web prints -- and cannot tell a tagged
# database from an untagged one without them.
#
# An `if` rather than `[ -f ] && rsync`: under `set -e` the second form aborts
# the whole deploy when the file is absent, which is the case to tolerate.
echo "==> spell icons and spell lists"
rsync -avz --delete $dry assets/spells/ "$DEPLOY_HOST:$DEPLOY_DIR/assets/spells/"
# Renders of the creatures familiars and illusions use, from
# tools/render-spell-models.py. Looked for on disk by the spell page, so a
# render that is not sent is a page without its picture, not an error.
if [ -d assets/spell-models ]; then
	rsync -avz --delete $dry assets/spell-models/ "$DEPLOY_HOST:$DEPLOY_DIR/assets/spell-models/"
fi
# Renders of what each patch added to the art, from
# tools/render-patch-media.py, looked for the same way by the patch page.
if [ -d assets/patch-media ]; then
	rsync -avz --delete $dry assets/patch-media/ "$DEPLOY_HOST:$DEPLOY_DIR/assets/patch-media/"
fi
for f in wiki-spells.json unobtainable-spells.json reincarnation.json reincarnation-ranks.json artes.json ability-icons.json; do
	if [ -f "assets/$f" ]; then
		rsync -avz $dry "assets/$f" "$DEPLOY_HOST:$DEPLOY_DIR/assets/$f"
	fi
done
# Not the zone maps, which --data also sent. It chose them by asking the
# database which shortnames a log had paired with a zone, so as not to put
# another game's geometry on a public host; that question is PostgreSQL's now
# and nothing here asks it yet, so a box keeps the maps it was last sent.

# What is running now, kept so a deploy that does not come up can be put back
# (EQLDB-314): the binaries, and the unit and env file they started under,
# which are about to be replaced. One generation, overwritten by each deploy.
if [ -z "$dry" ]; then
	ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
rm -rf rollback.next
mkdir -m 700 rollback.next
for b in eqldb-web eqldb-ingest $worker_bins; do
	[ ! -f bin/\$b ] || cp -p bin/\$b rollback.next/
done
[ ! -f eqldb.db.env ] || cp -p eqldb.db.env rollback.next/
[ ! -f ~/.config/systemd/user/eqldb.service ] || cp -p ~/.config/systemd/user/eqldb.service rollback.next/
rm -rf rollback
mv rollback.next rollback
EOF
fi

rsync -avz --chmod=F600 $dry "$dbenv" "$DEPLOY_HOST:$DEPLOY_DIR/eqldb.db.env"
rsync -avz $dry "$unit" "$DEPLOY_HOST:.config/systemd/user/eqldb.service"
# A copy beside the site, the way eqrng.com keeps its units, so what is
# running can be read without going into ~/.config.
rsync -avz $dry "$unit" "$DEPLOY_HOST:$DEPLOY_DIR/eqldb.service"

# The files that need a root step to install. This repository is not checked
# out on the droplet, so they travel with the deploy rather than being pasted
# through a terminal.
# The Caddy block and the jails name the site, which is a setting, so the
# copies that travel are rendered. Only the domain is taken from the URL.
site_domain=${DEPLOY_BASE_URL#*://}
site_domain=${site_domain%%/*}
render_site() {
	sed -e "s|@DOMAIN@|$site_domain|g" \
		-e "s|@BASEURL@|$DEPLOY_BASE_URL|g" \
		-e "s|@PORT@|$DEPLOY_PORT|g" \
		-e "s|@EMBED_ORIGINS@|$DEPLOY_EMBED_ORIGINS|g" \
		-e "s|@IGNOREIP@|$DEPLOY_IGNOREIP|g" "$@"
}
caddy_file=$(mktemp)
render_site deploy/Caddyfile.snippet >"$caddy_file"
chmod 644 "$caddy_file"
rsync -avz $dry "$caddy_file" "$DEPLOY_HOST:$DEPLOY_DIR/Caddyfile.snippet"
rm -f "$caddy_file"
# Travels with the Caddy snippet and the fail2ban jails, and for the same
# reason: it is a thing root runs, once, and it is no use in a repository on
# a laptop when the shell that can run it is on the server.
rsync -avz $dry deploy/postgres-setup.sh "$DEPLOY_HOST:$DEPLOY_DIR/"
# The jail names the workstation it must never ban, which is a setting and
# not something to commit, so the copy that travels is rendered.
f2b_dir=$(mktemp -d)
cp -a deploy/fail2ban/. "$f2b_dir/"
for f in jail.local install.sh; do
	render_site "deploy/fail2ban/$f" >"$f2b_dir/$f"
done
rsync -avz $dry "$f2b_dir/" "$DEPLOY_HOST:$DEPLOY_DIR/fail2ban/"
rm -rf "$f2b_dir"

# Copying it is not installing it, and for the whole of 0.4 through 0.8 the
# difference went unnoticed: the jail sat in that directory next to a running
# fail2ban that had never been told about it. So ask the box which it is and
# say so at the end, where the closing output is read.
#
# Everything here is readable without root — /etc/fail2ban/jail.d is 0755 and
# the files inside it 0644 — so this only reports, and a box that answers
# nothing (no ssh, no fail2ban) leaves the note empty rather than failing a
# deploy over a warning.
f2b_note=""
if [ -z "$dry" ]; then
	f2b=$(ssh -n "$DEPLOY_HOST" '
		if [ ! -f /etc/fail2ban/jail.d/eqldb.local ]; then echo absent
		elif ! cmp -s /etc/fail2ban/jail.d/eqldb.local '"$DEPLOY_DIR"'/fail2ban/jail.local ||
		     ! cmp -s /etc/fail2ban/filter.d/eqldb-flood.conf '"$DEPLOY_DIR"'/fail2ban/eqldb-flood.conf ||
		     ! cmp -s /etc/fail2ban/filter.d/eqldb-auth.conf '"$DEPLOY_DIR"'/fail2ban/eqldb-auth.conf
		then echo stale
		else echo current
		fi' 2>/dev/null || true)
	case "$f2b" in
	absent)
		f2b_note="the rate-limit jails are NOT installed on this server.
    fail2ban sees nothing of eqldb until a root shell runs:
        sudo $DEPLOY_DIR/fail2ban/install.sh"
		;;
	stale)
		f2b_note="the installed rate-limit jails differ from the ones just
    shipped. Re-run in a root shell to pick them up:
        sudo $DEPLOY_DIR/fail2ban/install.sh"
		;;
	esac
fi

[ -n "$dry" ] && {
	echo "==> dry run, nothing restarted, and the schema not asked:"
	echo "    deploy/worker.sh --env $env_file --migrate --dry-run"
	echo "    asks it with the binary already installed"
	exit 0
}

# ---------------------------------------------------------------- restart
#
# The binaries move into place in one step each, after all of them have
# finished uploading. A half-uploaded binary is never the one systemd is
# asked to start.
#
# A restart, not a reload, and after a rebuild too. A promote is a rename, and
# a reader's *queries* follow it with no restart -- PostgreSQL invalidates the
# cached plan on the DDL and re-resolves through search_path. What does not
# follow it is everything `eqldb-web` computed once at startup: `learn_slugs`
# builds the address index then, and so are the released set, the level cap
# and the live expansions. That is how `/item/embalming_dust` 404'd on the
# live site on 3 September while `/item/embalming%20dust` answered.

ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
chmod +x bin/eqldb-web.new bin/eqldb-ingest.new
mv -f bin/eqldb-web.new bin/eqldb-web
mv -f bin/eqldb-ingest.new bin/eqldb-ingest
for w in $worker_bins; do
	chmod +x bin/\$w.new
	mv -f bin/\$w.new bin/\$w
done

# No timer, and no unit. The worker is run by a person over ssh, because it
# ingests contributor data into the live database and that is a decision
# rather than a schedule. The gate it enforces -- a log is read only once
# somebody has admitted it -- decides *what* is eligible; this decides when
# anything runs at all, and the two are deliberately separate.
#
# Already on for this user, but a rebuilt box would not have it and the
# service would then die with the ssh session rather than at deploy time.
loginctl enable-linger "\$USER" >/dev/null 2>&1 || true
systemctl --user daemon-reload
systemctl --user enable eqldb.service >/dev/null
systemctl --user restart eqldb.service
EOF


# It either answers or it does not, and finding out here beats finding out
# from the blog.
echo "==> waiting for it to answer"
for _ in $(seq 30); do
	if ssh "$DEPLOY_HOST" "curl -sf -o /dev/null http://127.0.0.1:$DEPLOY_PORT/"; then
		echo "    up"
		ssh "$DEPLOY_HOST" "systemctl --user --no-pager status eqldb.service | head -4"
		if [ -n "$f2b_note" ]; then
			echo
			echo "==> $f2b_note"
		fi
		exit 0
	fi
	sleep 1
done

echo "it did not answer in 30s — last lines of its log:" >&2
ssh "$DEPLOY_HOST" "journalctl --user -u eqldb.service -n 30 --no-pager" >&2

# Put back what was running before this deploy, so a bad binary or setting
# costs a minute of the site rather than however long it takes somebody to
# notice (EQLDB-314). The schema is not rolled back: its steps only add, and
# the previous binary ran against them before it was replaced. Nor are the
# assets, which the previous binary reads only where they exist.
echo "==> rolling back to the previous binaries, unit and env file" >&2
if ! ssh "$DEPLOY_HOST" bash -euo pipefail <<EOF
cd $DEPLOY_DIR
[ -f rollback/eqldb-web ] || { echo "    no rollback/ to restore from" >&2; exit 1; }
for f in rollback/*; do
	b=\${f##*/}
	case "\$b" in
	eqldb.db.env) cp -p "\$f" eqldb.db.env ;;
	eqldb.service) cp -p "\$f" ~/.config/systemd/user/eqldb.service; cp -p "\$f" eqldb.service ;;
	*) cp -p "\$f" bin/"\$b".rollback && mv -f bin/"\$b".rollback bin/"\$b" ;;
	esac
done
systemctl --user daemon-reload
systemctl --user restart eqldb.service
EOF
then
	echo "deploy: the rollback itself failed; the site is down until fixed by hand." >&2
	exit 1
fi
for _ in $(seq 30); do
	if ssh "$DEPLOY_HOST" "curl -sf -o /dev/null http://127.0.0.1:$DEPLOY_PORT/"; then
		echo "deploy: this build did not come up, and the previous one is serving again." >&2
		exit 1
	fi
	sleep 1
done
echo "deploy: this build did not come up, and neither did the previous one after the" >&2
echo "        rollback. The site is down." >&2
exit 1
