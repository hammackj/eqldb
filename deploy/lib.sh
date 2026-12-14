#!/usr/bin/env bash
# What the deploy scripts share, in one place: the settings file, read the
# same way everywhere, and the build, done the same way everywhere.
#
# Sourced, not run. Every function here expects the caller to have sourced the
# settings file already, through `load_env`.

# Read the settings file named by `$1` and apply every default.
#
# Sets: DEPLOY_* as the file and the defaults below leave them, and
# `uploads_dir`.
load_env() {
	local env_file=$1
	[ -f "$env_file" ] || {
		echo "$env_file missing — copy deploy.env.example and edit it" >&2
		exit 1
	}
	# The file holds three live database passwords, so it is 0600 or this
	# stops. Not a warning: a warning in a deploy log is read afterwards, and
	# the fix is one chmod.
	#
	# It was 0644 on the workstation until 4 Sep, and the only thing keeping
	# it from every local account was the home directory being 0700 -- one
	# `chmod 755 ~`, one restore, one copy onto a shared box and that is
	# gone. Everything downstream already treats this string as secret:
	# `deploy.sh` rsyncs it with `--chmod=F600`, the unit is 0600, and both
	# binaries refuse a URL on `--db` because argv is world-readable. The
	# source of the credential was the one copy nothing checked.
	local mode
	mode=$(stat -c %a "$env_file" 2>/dev/null || stat -f %Lp "$env_file" 2>/dev/null || echo "")
	case "$mode" in
	"" ) : ;;                     # no stat worth trusting; do not block a deploy over it
	*00 ) : ;;                    # 600, 400, 700 -- owner only
	* )
		echo "$env_file is mode $mode and holds database passwords." >&2
		echo "    chmod 600 $env_file" >&2
		exit 1
		;;
	esac

	# shellcheck disable=SC1090
	. "$env_file"

	: "${DEPLOY_HOST:?set DEPLOY_HOST in deploy/deploy.env}"
	: "${DEPLOY_DIR:=/srv/eqldb}"
	: "${DEPLOY_PORT:=8778}"
	: "${EQLDB_SECTIONS:=}"
	: "${EQLDB_UPLOADERS:=}"
	# Addresses the rate-limit jail never bans (space separated).
	: "${DEPLOY_IGNOREIP:=}"
	# Origins allowed to frame /embed (space separated); none by default.
	: "${DEPLOY_EMBED_ORIGINS:=}"
	: "${DEPLOY_STATIC:=1}"
	# Whether this box accepts log uploads. Off unless deploy.env says otherwise,
	# because a site that takes writes from the internet should be something
	# somebody turned on rather than something a default did.
	: "${DEPLOY_UPLOADS:=0}"
	# Where the site reads from: a `postgresql://` URL. It carries a password,
	# which is why it lives in the settings file rather than on a command line
	# and why nothing echoes it -- it is written to `$DEPLOY_DIR/eqldb.db.env`
	# 0600 and read by the unit's EnvironmentFile=, the unit itself is 0600, and
	# `eqldb-web` prints only the host and schema. It is deliberately *not* on
	# the ExecStart line: argv is world-readable and that is where this
	# password leaked until 3 September.
	#
	# Required. It defaulted to a SQLite file under data/ until EQLDB-179, and
	# a settings file that still relies on that default names a database
	# nothing can open.
	case "${DEPLOY_DB:-}" in
	postgresql://* | postgres://*) : ;;
	*)
		echo "$env_file: DEPLOY_DB must be the site's postgresql:// URL. There is" >&2
		echo "    no SQLite site database since EQLDB-179." >&2
		exit 1
		;;
	esac
	# Which PostgreSQL namespace to read. `game` is the one a promote renames
	# into.
	: "${DEPLOY_PG_SCHEMA:=game}"
	# What the site calls itself in an absolute URL -- the og:image a link
	# preview fetches, chiefly. It was baked into the unit as the production
	# host, which is wrong the moment there is a second deployment: the test box
	# would have told Discord to fetch its preview images from production.
	#
	# Required, with no default, because every default is wrong somewhere and
	# wrong silently. Defaulting to localhost would have pointed production's
	# preview images at localhost:8780 on the first deploy after this change --
	# a broken picture in every pasted link, and nothing in the deploy log about
	# it. There is no value that is right for both a public site and a test box,
	# so each states its own.
	: "${DEPLOY_BASE_URL:?set DEPLOY_BASE_URL in $env_file — the absolute URL this
	   site answers on, e.g. https://eqldb.example.com. Link previews need it and
	   there is no safe default.}"

	# Uploaded logs are the only thing under $DEPLOY_DIR that is not a copy of
	# something in this repository -- everything else can be rebuilt by running
	# the deploy again, and they cannot. Their own directory, which no rsync
	# here names.
	uploads_dir="$DEPLOY_DIR/uploads"
}

# ------------------------------------------------------------------- build
#
# Build the parser at its pinned commit, and say which (EQLDB-264).
#
# The parser was a path dependency on ../eqlparser, so cargo compiled that
# working tree as it sat on disk; on 13 Nov 2026 another session's half-added
# `NpcProfile.considered` would have shipped. It is now a git dependency on
# the public repository at a `rev` in Cargo.toml, so the commit is in
# Cargo.lock and the build is `--locked`.
#
# What could still put a working tree into a deploy is a local `[patch]`
# override -- the documented way to develop against a checkout. Refused here
# rather than trusted: deploy without it.
parser_is_pinned() {
	local f
	for f in .cargo/config.toml .cargo/config; do
		if [ -f "$f" ] && grep -q '^\[patch' "$f"; then
			echo "$f overrides a dependency with [patch], and the build would compile" >&2
			echo "that instead of the pinned parser. Move it aside to deploy." >&2
			exit 1
		fi
	done
	local src
	src=$(awk '/^name = "norrlog-core"/{f=1} f && /^source = /{print; exit}' Cargo.lock)
	case "$src" in
	*git+https://github.com/hammackj/norrlog*) ;;
	*)
		echo "Cargo.lock does not take norrlog-core from the pinned repository:" >&2
		echo "  ${src:-no source line}" >&2
		exit 1 ;;
	esac
	src=${src%\"}
	echo "==> parser at ${src##*#}"
}
#
# Every binary, in one cargo invocation. Sets $out, $bin, $ingest_bin and
# $worker_bins.
#
# The one invocation is the whole point, and it is not tidiness. Cargo unifies
# features across the packages named in a single build, so asking for one
# package produces a *different binary* from asking for five -- and it writes
# both to the same path. Measured on 4 September, same source, same target:
#
#   cargo build --release --target musl -p eqldb-ingest            5f8975a5…
#   cargo build --release --target musl -p eqldb-web -p …ingest …  6bf79492…
#
# The second is what the deploy ships. So a rebuild that built the ingest on
# its own to compare against the server would have found a mismatch every
# time, on a server running exactly the right code -- which is how this was
# noticed. One function, called by both, is the point.
#
# `bin/` and the worker's three come out of the same build for the older
# reason: `schema.pg.sql` is `include_str!`d into eqldb-ingest, and the bundle
# format is agreed between the export that writes it and the ingest that reads
# it. Binaries from different builds is the drift this prevents.
build_binaries() {
	parser_is_pinned
	if [ "$DEPLOY_STATIC" = 1 ]; then
		target=x86_64-unknown-linux-musl
		command -v musl-gcc >/dev/null || {
			echo "musl-gcc not found. Install it (Arch: sudo pacman -S musl)," >&2
			echo "or set DEPLOY_STATIC=0 if the server runs this same distro." >&2
			exit 1
		}
		rustup target list --installed | grep -qx "$target" ||
			rustup target add "$target"
		echo "==> building static ($target)"
		cargo build --release --locked --target "$target" \
			-p eqldb-web -p eqldb-ingest -p eqldb-worker -p eqldb-logscan -p eqldb-export
		out="target/$target/release"
	else
		echo "==> building dynamic (glibc $(ldd --version | head -1 | grep -o '[0-9.]*$'))"
		cargo build --release --locked \
			-p eqldb-web -p eqldb-ingest -p eqldb-worker -p eqldb-logscan -p eqldb-export
		out="target/release"
	fi
	bin="$out/eqldb-web"
	ingest_bin="$out/eqldb-ingest"
	# The worker ingests posted bundles through eqldb-ingest, which ships
	# beside it as $ingest_bin. It also drove eqldb-logscan and eqldb-export
	# until log uploads were removed on 12 Nov 2026; those two are still
	# built here, in the one invocation, so the binaries that do ship come
	# out of the same feature set as before -- see cargo-unifies-features.
	worker_bins="eqldb-worker"
}
