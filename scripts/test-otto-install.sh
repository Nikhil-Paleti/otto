#!/bin/bash
# The checks below are code in single quotes, run later by `expect`.
# shellcheck disable=SC2016
# Runs deploy/otto-install against a pretend server in a temporary folder:
# fake systemctl, systemd-run, curl and journalctl, and an app whose
# "binary" is a text file that says whether it comes up healthy. Changes
# nothing outside that folder. Run it from anywhere: scripts/test-otto-install.sh
set -uo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
failures=0

fake() {
	mkdir -p "$root/fakebin"
	cat >"$root/fakebin/$1"
	chmod 755 "$root/fakebin/$1"
}

# systemd-run: run the command in this process, with the variable it sets.
fake systemd-run <<'F'
#!/bin/bash
while [[ $1 == --* ]]; do
	case $1 in --setenv=*) export "${1#--setenv=}" ;; esac
	shift
done
exec "$@"
F
# systemctl: start "runs" the binary: one that says migrate changes the
# database, one that says healthy answers /healthz.
fake systemctl <<'F'
#!/bin/bash
echo "systemctl $*" >>"$ROOT/calls"
case $1 in
stop) rm -f "$ROOT/running" ;;
start)
	cp "$ROOT/bin/slate" "$ROOT/running"
	if grep -q migrate "$ROOT/bin/slate"; then echo migrated >>"$ROOT/data/slate.db"; fi
	;;
is-active) [[ -e $ROOT/running ]] ;;
cat) exit 0 ;;
esac
F
fake curl <<'F'
#!/bin/bash
out= url=
while (($#)); do
	case $1 in -o) out=$2; shift ;; http*) url=$1 ;; esac
	shift
done
case $url in
*/healthz) grep -q healthy "$ROOT/running" 2>/dev/null && echo '{"ok": true}' || exit 22 ;;
https://github.com/*/releases/download/*)
	rel=${url#*/releases/download/}
	[[ -e $ROOT/releases/$rel ]] || exit 22
	cp "$ROOT/releases/$rel" "$out"
	;;
*) exit 6 ;;
esac
F
fake journalctl <<'F'
#!/bin/bash
echo "slate: pretend log line"
F

# The script under test, pointed at $root instead of the real server.
sed -e "s|^export PATH=|export PATH=$root/fakebin:|" \
	-e "s|^STATE=.*|STATE=$root/state|" \
	-e "s|^HEALTH_WAIT=.*|HEALTH_WAIT=2|" \
	-e 's#^\[\[ \$EUID -eq 0 \]\] ||#: ||#' \
	-e "s|-o root -g root ||" \
	-e "s|/run/otto-install.lock|$root/lock|" \
	-e "s|bin=/usr/local/bin/|bin=$root/bin/|" \
	-e "s|db=/var/lib/[a-z]*/|db=$root/data/|" \
	"$here/deploy/otto-install" >"$root/otto-install"
chmod 755 "$root/otto-install"
export ROOT=$root

# A release on the pretend GitHub: a "binary" saying $2, with a checksum.
release() {
	local dir="$root/releases/$1"
	mkdir -p "$dir"
	{ printf '\177ELF\n'; echo "$2"; } >"$dir/slate-x86_64-linux-musl"
	(cd "$dir" && sha256sum slate-x86_64-linux-musl >slate-x86_64-linux-musl.sha256)
}

reset() {
	rm -rf "${root:?}/bin" "$root/data" "$root/state" "$root/calls" "$root/running"
	mkdir -p "$root/bin" "$root/data"
	{ printf '\177ELF\n'; echo "old healthy"; } >"$root/bin/slate"
	chmod 755 "$root/bin/slate"
	echo "rows" >"$root/data/slate.db"
	echo "wal" >"$root/data/slate.db-wal"
	cp "$root/bin/slate" "$root/running"
}

check() {
	local name=$1 want=$2
	shift 2
	reset
	"$root/otto-install" "$@" >"$root/out" 2>&1
	local got=$?
	if [[ $got == "$want" ]]; then
		echo "ok   $name"
	else
		echo "FAIL $name: exit $got, wanted $want"
		sed 's/^/     /' "$root/out"
		failures=$((failures + 1))
	fi
}

expect() {
	if eval "$2"; then echo "ok     $1"; else
		echo "FAIL   $1"
		failures=$((failures + 1))
	fi
}

release main-1111111 "new healthy"
release main-2222222 "new migrate broken"
release main-3333333 "new healthy"
echo "0000000000000000000000000000000000000000000000000000000000000000  slate-x86_64-linux-musl" \
	>"$root/releases/main-3333333/slate-x86_64-linux-musl.sha256"

check "installs a healthy release" 0 slate main-1111111
expect "the new binary is in place" 'grep -q "new healthy" "$root/bin/slate"'
expect "it records what runs" '[[ $(cat "$root/state/slate/current") == main-1111111 ]]'
expect "the old binary and database are backed up" \
	'grep -q "old healthy" "$root"/state/slate/backups/*-unknown/bin && [[ -e $(echo "$root"/state/slate/backups/*-unknown/slate.db-wal) ]]'
expect "it keeps a log" 'ls "$root"/state/logs/*-slate-main-1111111.log >/dev/null'

check "rolls back a release that won't come up" 10 slate main-2222222
expect "the old binary is back" 'grep -q "old healthy" "$root/bin/slate"'
expect "the database is back as it was" '[[ $(cat "$root/data/slate.db") == rows ]]'
expect "the WAL is back" '[[ $(cat "$root/data/slate.db-wal") == wal ]]'
expect "it says so" 'grep -q "back on the version that ran before and healthy" "$root/out"'
expect "it shows the app's log" 'grep -q "pretend log line" "$root/out"'

check "refuses a checksum that doesn't match, changing nothing" 12 slate main-3333333
expect "the app was never stopped" '! grep -q stop "$root/calls" 2>/dev/null'
expect "the binary is untouched" 'grep -q "old healthy" "$root/bin/slate"'

check "refuses a release that isn't there" 12 slate main-4444444
check "refuses a tag that isn't a release" 12 slate 'main-1111111;id'
check "refuses an app it doesn't know" 12 tessera main-1111111
check "refuses an app that isn't installed yet" 12 kite main-1111111
check "refuses extra arguments" 12 slate main-1111111 extra

echo
if ((failures)); then
	echo "$failures failed"
	exit 1
fi
echo "all passed"
