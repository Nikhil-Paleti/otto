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

# systemd-run: run the command here, with the variable it sets. With
# --wait it passes on the command's exit code; without, like the real one,
# it says 0 once the unit has started (here: once it has finished, so the
# checks can look at what it left).
fake systemd-run <<'F'
#!/bin/bash
wait=0
while [[ $1 == --* ]]; do
	case $1 in --setenv=*) export "${1#--setenv=}" ;; --wait) wait=1 ;; esac
	shift
done
if ((wait)); then exec "$@"; fi
"$@" >/dev/null 2>&1 </dev/null
exit 0
F
# systemctl: start "runs" the binary: one that says migrate changes the
# database, one that says healthy answers /healthz.
fake systemctl <<'F'
#!/bin/bash
echo "systemctl $*" >>"$ROOT/calls"
case $1 in
stop) rm -f "$ROOT/running" ;;
start)
	cp "$ROOT/bin/$2" "$ROOT/running"
	if grep -q migrate "$ROOT/bin/$2"; then echo migrated >>"$ROOT/data/slate.db"; fi
	;;
is-active) [[ -e $ROOT/running ]] ;;
show) echo 0 ;;
reload) exit 1 ;; # this Caddy can only restart
restart)
	rm -f "$ROOT/serving"
	[[ ! -e $ROOT/caddy-breaks || -z $(ls "$ROOT/caddy/otto" 2>/dev/null) ]] && caddy adapt >"$ROOT/serving"
	;;
cat) [[ $2 =~ ^(slate|kite|otto)\.service$ || -e $ROOT/units/$2 ]] ;;
esac
F
# caddy: its settings, as far as the script looks at them.
fake caddy <<'F'
#!/bin/bash
echo "caddy $*" >>"$ROOT/caddy-calls"
[[ ! -e $ROOT/caddy-cant-read ]] || exit 1
{
	echo nikhilpaleti.com
	echo slate.example.com
	[[ -e $ROOT/caddy-ignores ]] || grep -hoE '^[a-z0-9.-]+ \{' "$ROOT"/caddy/otto/*.caddy 2>/dev/null | cut -d' ' -f1
} | jq -R '{match: [{host: [.]}], headers: {host: "text"}}' | jq -s '{apps: {http: {routes: .}}}'
F
fake getent <<<'#!/bin/bash
[[ $2 != nowhere.example.com ]]'
fake curl <<'F'
#!/bin/bash
echo "curl $*" >>"$ROOT/curl-calls"
out= url= auth=
while (($#)); do
	case $1 in -o) out=$2; shift ;; -H) [[ $2 != @* ]] || auth=$(cat "${2#@}"); shift ;; http*) url=$1 ;; esac
	shift
done
# The private repository: 404 without the token, as GitHub does.
private=https://api.github.com/repos/Nikhil-Paleti/nikhil-paleti.github.io/releases
if [[ $url == "$private"/* && $auth != "Authorization: Bearer $TOKEN" ]]; then exit 22; fi
case $url in
https://nikhilpaleti.com/ | https://*.example.com/)
	# Caddy: the live folder's homepage, unless the page says it's broken.
	page="$ROOT/www/${url#https://}index.html"
	host=${url#https://}
	if [[ $host != nikhilpaleti.com/ ]] && ! grep -qF "\"${host%/}\"" "$ROOT/serving"; then exit 35; fi
	if [[ -e $ROOT/caddy-down ]] || ! [[ -e $page ]] || grep -q broken "$page"; then exit 22; fi
	cp "$page" "$out"
	;;
*/healthz) grep -q healthy "$ROOT/running" 2>/dev/null && echo '{"ok": true}' || exit 22 ;;
"$private"/tags/*)
	# A release's files, numbered by where they are in $ROOT/files.
	rel=${url##*/}
	[[ -d $ROOT/releases/$rel ]] || exit 22
	for f in "$ROOT/releases/$rel"/*; do
		echo "$f" >>"$ROOT/files"
		jq -n --arg name "${f##*/}" --argjson id "$(wc -l <"$ROOT/files")" '{$name, $id}'
	done | jq -s '{assets: .}' >"$out"
	;;
"${private%/releases}"/commits/main)
	jq -n --arg sha "$(cat "$ROOT/head")" '{$sha, commit: {message: "Bigger headline\n\nmore"}}' >"$out"
	;;
https://api.github.com/repos/Nikhil-Paleti/my.blog/commits/main)
	[[ -z $auth ]] || exit 22
	jq -n --arg sha "$(cat "$ROOT/head")" '{$sha, commit: {message: "A post"}}' >"$out"
	;;
https://api.github.com/repos/*/tarball/*) echo source >"$out" ;;
"$private"/assets/*) cp "$(sed -n "${url##*/}p" "$ROOT/files")" "$out" ;;
https://github.com/Nikhil-Paleti/nikhil-paleti.github.io/*) exit 22 ;;
https://github.com/*/releases/download/*)
	rel=${url#*/releases/download/}
	[[ -e $ROOT/releases/$rel ]] || exit 22
	cp "$ROOT/releases/$rel" "$out"
	;;
*) exit 6 ;;
esac
F
# runuser: the checks aren't root, so just run the command.
fake runuser <<'F'
#!/bin/bash
echo "runuser $*" >>"$ROOT/runuser-calls"
while [[ $1 != -- ]]; do shift; done
shift
exec "$@"
F
# docker: "builds" the site by running $ROOT/pack in the scratch folder.
fake docker <<'F'
#!/bin/bash
args=$*
echo "docker ${args//$'\n'/ }" >>"$ROOT/docker-calls"
[[ ! -e $ROOT/no-docker ]] || exit 1
[[ $1 == run ]] || exit 0
command=${*: -1}
while [[ $1 != --mount ]]; do shift; done
cd "$(sed 's/.*src=\(.*\),dst=.*/\1/' <<<"$2")" || exit 1
case $command in
*"npm ci"*) mkdir site && [[ -e source.tar.gz ]] && echo "added packages" ;;
*"release.sh pack"*)
	cd site && if [[ -e $ROOT/plain-site ]]; then
		# The command itself, with an npm that leaves the site in dist.
		npm() { echo "npm $*" && cp -r "$ROOT/dist" dist; }
		cd .. && export -f npm && ASSET=$(grep -o 'ASSET=[^ ]*' <<<"$args" | cut -d= -f2) bash -c "$command"
	else
		mkdir release && . "$ROOT/pack"
	fi
	;;
esac
F
for f in iptables mkfs.ext4 mount umount chown; do
	fake "$f" <<'F'
#!/bin/bash
echo "${0##*/} $*" >>"$ROOT/setup-calls"
[[ "$*" != *" -D "* ]] # nothing left to take away
F
done
fake mountpoint <<<'#!/bin/false'
fake journalctl <<'F'
#!/bin/bash
echo "slate: pretend log line"
F

# The script under test, pointed at $root instead of the real server.
sed -e "s|^export PATH=|export PATH=$root/fakebin:|" \
	-e "s|^STATE=.*|STATE=$root/state|" \
	-e "s|^HEALTH_WAIT=.*|HEALTH_WAIT=2|" \
	-e "s|^RUN_GROUP=.*|RUN_GROUP=$(id -gn)|" \
	-e 's#^\[\[ \$EUID -eq 0 \]\] ||#: ||#' \
	-e "s|-o root -g root ||" \
	-e "s|/run/otto-install.lock|$root/lock|" \
	-e "s|bin=/usr/local/bin/|bin=$root/bin/|" \
	-e "s|db=/var/lib/[a-z\$1]*/|db=$root/data/|" \
	-e "s|\"/usr/local/bin/\$1\" \"/var/lib/\$1\" \"/etc/\$1\"|\"$root/bin/\$1\" \"$root/lib/\$1\" \"$root/etc/\$1\"|" \
	-e "s|/etc/caddy|$root/caddy|" \
	-e "s|^CERTIFICATE_WAIT=.*|CERTIFICATE_WAIT=2|" \
	-e "s|^OWNER_FILE=.*|OWNER_FILE=$root/owner|" \
	-e "s|/run/otto-install-add.lock|$root/add-lock|" \
	-e "s|=/var/www/|=$root/www/|" \
	-e "s|^TOKEN_FILE=.*|TOKEN_FILE=$root/token|" \
	"$here/deploy/otto-install" >"$root/otto-install"
chmod 755 "$root/otto-install"
export ROOT=$root TOKEN=github_pat_pretend0123456789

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
check "knows otto, and refuses it here too" 12 otto main-1111111
expect "because it isn't installed" 'grep -q "otto isn.t installed here yet" "$root/out"'
check "refuses a run id that isn't one" 12 slate main-1111111 '../7-1'
check "refuses extra arguments" 12 slate main-1111111 7-1 extra

# For otto: a run id starts the install on its own and returns; the run's
# folder gets the log and then result.json with the exit code.
run="$root/state/runs/7-1700000000"
result() { [[ $(cat "$run/result.json") == "{\"app\":\"slate\",\"release\":\"$1\",\"code\":$2,\"finished_at\":"* ]]; }
check "starts a run and returns" 0 slate main-1111111 7-1700000000
expect "it says which unit" 'grep -q "started otto-install-slate-" "$root/out"'
expect "the run says it installed" 'result main-1111111 0'
expect "the run has the whole log" 'grep -q "Done: slate runs main-1111111" "$run/log"'
expect "otto's group can read the run, no one else" '[[ $(stat -c %a "$run") == 750 && $(stat -c %a "$run/log" "$run/result.json" | sort -u) == 640 ]]'
expect "the new binary is in place" 'grep -q "new healthy" "$root/bin/slate"'

check "a run that rolls back says so" 0 slate main-2222222 7-1700000000
expect "the run says it rolled back" 'result main-2222222 10'
expect "the old binary is back" 'grep -q "old healthy" "$root/bin/slate"'

check "a run that's refused says so" 0 slate main-3333333 7-1700000000
expect "the run says it was refused" 'result main-3333333 12'
expect "the log says why" 'grep -q "checksum mismatch" "$run/log"'

reset
mkdir -p "$run"
"$root/otto-install" slate main-1111111 7-1700000000 >"$root/out" 2>&1
# shellcheck disable=SC2034 # read by expect below
code=$?
expect "refuses a run id that's been used" '[[ $code == 12 ]] && grep -q "already exists" "$root/out" && [[ ! -e $run/log ]]'

reset
mkdir -p "$root/state/runs"
for i in $(seq 1 52); do mkdir "$root/state/runs/$i-$((1700000000 + i))"; done
"$root/otto-install" slate main-1111111 99-1600000000 >/dev/null 2>&1
expect "keeps the newest 50 runs and this one" \
	'[[ $(ls "$root/state/runs" | wc -l) == 51 && -d $root/state/runs/99-1600000000 && ! -e $root/state/runs/2-1700000002 && -d $root/state/runs/3-1700000003 ]]'

# A static site: a tar.gz unpacked beside the old folders, and a symlink.
www="$root/www/nikhilpaleti.com"
site_release() { # <tag>: packs $root/dist, the way the site's workflow does
	mkdir -p "$root/releases/$1"
	tar -czf "$root/releases/$1/website.tar.gz" -C "$root/dist" .
	sum_site "$1"
}
sum_site() { (cd "$root/releases/$1" && sha256sum website.tar.gz >website.tar.gz.sha256); }
new_dist() {
	rm -rf "$root/dist"
	mkdir -p "$root/dist/blog"
	echo "$1" >"$root/dist/index.html"
	echo post >"$root/dist/blog/index.html"
}
reset_site() {
	reset
	rm -rf "$root/www" "$root/caddy-down" "$root/token" "$root/token-website" "$root/curl-calls"
	(umask 077 && echo "$TOKEN" >"$root/token")
	mkdir -p "$www.releases/by-hand"
	echo "old page" >"$www.releases/by-hand/index.html"
	ln -s "$www.releases/by-hand" "$www"
}
check_site() {
	local name=$1 want=$2
	reset_site
	[[ -z ${before_site:-} ]] || eval "$before_site"
	rm -f "$root/docker-calls" "$root/setup-calls"
	"$root/otto-install" "${@:4}" website "$3" >"$root/out" 2>&1
	local got=$?
	if [[ $got == "$want" ]]; then echo "ok   $name"; else
		echo "FAIL $name: exit $got, wanted $want"
		sed 's/^/     /' "$root/out"
		failures=$((failures + 1))
	fi
}
untouched='[[ $(readlink "$www") == "$www.releases/by-hand" && $(ls "$www.releases") == by-hand ]]'

new_dist "new page"
chmod 4777 "$root/dist/blog/index.html"
touch -d 2001-01-01 "$root/dist/index.html"
site_release main-5555555
new_dist "broken page"
site_release main-6666666
new_dist "new page"
rm "$root/dist/index.html"
site_release main-7777777

check_site "installs a site" 0 main-5555555
expect "the live path shows the new files" '[[ $(cat "$www/index.html") == "new page" && $(cat "$www/blog/index.html") == post ]]'
expect "the live path is a symlink to the release's folder" '[[ $(readlink "$www") == "$www.releases/"*Z-main-5555555 ]]'
expect "the old folder is still there" '[[ -e $www.releases/by-hand/index.html ]]'
expect "it records what runs" '[[ $(cat "$root/state/website/current") == main-5555555 ]]'
expect "files are plain, readable and dated now" \
	'[[ $(stat -c %a "$www/blog/index.html" "$www/blog/" | xargs) == "644 755" && $(stat -c %Y "$www/index.html") -gt 1700000000 ]]'
expect "no service was touched" '! grep -q . "$root/calls" 2>/dev/null'
expect "the token is in no log, output or command line" \
	'grep -q "releases/assets/" "$root/curl-calls" && ! grep -rqF "$TOKEN" "$root/curl-calls" "$root/out" "$root/state"'

before_site='mv "$root/token" "$root/token-website"; echo github_pat_shared0123456789 >"$root/token"'
check_site "uses the site's own token over the shared one" 0 main-5555555
before_site='mv "$root/token" "$root/token-slate"'
check_site "never uses another app's token" 12 main-5555555
rm "$root/token-slate"
before_site='rm "$root/token"'
check_site "refuses a private repository without a token" 12 main-5555555
expect "it says where to add one" 'grep -q "on otto.s page" "$root/out"'
expect "it read the file as otto, not as root" 'grep -q "^runuser -u otto -- head" "$root/runuser-calls"'
before_site='echo "root:secret line" >"$root/other"; ln -sf "$root/other" "$root/token"'
check_site "refuses a token file that leads to something else" 12 main-5555555
expect "without showing what it holds" '! grep -rq "secret line" "$root/out" "$root/state"'
before_site='rm "$root/token"; mkfifo "$root/token"'
check_site "gives up on a token file that never ends" 12 main-5555555
before_site='echo github_pat_expired0123456789 >"$root/token"'
check_site "refuses when GitHub refuses the token" 12 main-5555555
expect "it says why, without the token" 'grep -q "may have expired" "$root/out" && ! grep -q github_pat "$root/out"'
expect "nothing changed" "$untouched"
before_site=

check_site "rolls a site back when its homepage doesn't load" 10 main-6666666
expect "the live path is back on the old folder, and the new one is gone" "$untouched"
expect "nothing is recorded" '[[ ! -e $root/state/website/current ]]'

before_site='touch "$root/caddy-down"'
check_site "says so when the old homepage doesn't load either" 11 main-5555555
expect "the live path is back on the old folder" "$untouched"
before_site=

check_site "refuses a site with no homepage" 12 main-7777777
expect "nothing changed" "$untouched"

before_site='rm "$www"; mv "$www.releases/by-hand" "$www"'
check_site "refuses a live path that's still a plain folder" 12 main-5555555
expect "the folder is untouched" '[[ ! -L $www && $(cat "$www/index.html") == "old page" ]]'
before_site=

# Archives that try to write outside their folder. $root/dist is left as a
# good site each time, so only the bad entry can be why it's refused.
evil() { # <what> <tar arguments...>
	local what=$1
	shift
	mkdir -p "$root/releases/main-9999999"
	tar -czPf "$root/releases/main-9999999/website.tar.gz" -C "$root/dist" "$@"
	sum_site main-9999999
	rm -f "$root/evil"
	check_site "refuses $what" 12 main-9999999
	expect "because of what the archive holds" 'grep -q "the archive holds a" "$root/out"'
	expect "nothing changed or escaped" "$untouched"' && [[ ! -e $root/evil ]]'
}
new_dist "new page"
echo evil >"$root/evil"
evil "a path that climbs out" . ../evil
echo evil >"$root/evil"
evil "an absolute path" . "$root/evil"
ln -s /etc "$root/dist/etc"
evil "a symlink" .
rm "$root/dist/etc"
ln "$root/dist/index.html" "$root/dist/again.html"
evil "a hard link" .
rm "$root/dist/again.html"
mkfifo "$root/dist/pipe"
evil "a special file" .
rm "$root/dist/pipe"

mkdir -p "$root/releases/main-8888888"
echo "not an archive" >"$root/releases/main-8888888/website.tar.gz"
sum_site main-8888888
check_site "refuses a file that isn't an archive" 12 main-8888888
truncate -s 501M "$root/dist/big"
site_release main-8888888
check_site "refuses an archive that unpacks to too much" 12 main-8888888
expect "nothing changed" "$untouched"
rm "$root/dist/big"

before_site='for i in 1 2 3 4 5 6 7; do mkdir "$www.releases/2026010${i}T000000Z-main-000000$i"; done'
check_site "installs over older folders" 0 main-5555555
expect "keeps the newest 5, the live one and the one made by hand" \
	'[[ $(ls "$www.releases" | wc -l) == 7 && ! -e $www.releases/20260102T000000Z-main-0000002 && -d $www.releases/20260103T000000Z-main-0000003 ]]'
before_site=

# The server builds the site itself.
printf 'abcdef1%.0s' 1 2 3 4 5 >"$root/head"
echo -n abcde >>"$root/head"
new_dist "built page"
echo 'tar -czf release/website.tar.gz -C "$ROOT/dist" .; echo packed' >"$root/pack"
check_site "builds main's newest commit and installs it" 0 main-abcdef1 --build
expect "the live path shows what was built" '[[ $(cat "$www/index.html") == "built page" ]]'
expect "it records what runs" '[[ $(cat "$root/state/website/current") == main-abcdef1 ]]'
expect "it says which commit" 'grep -q "abcdef1abcde: Bigger headline$" "$root/out" && grep -q "^Built abcdef1.* here" "$root/out"'
expect "the build itself has no network" 'grep "release.sh pack" "$root/docker-calls" | grep -q -- "--network none"'
expect "packages install without running their code" \
	'grep "npm ci" "$root/docker-calls" | grep -q "npm_config_ignore_scripts=true"'
expect "both steps are held down" \
	'[[ $(grep "docker run" "$root/docker-calls" | grep -- "--read-only --cap-drop ALL --security-opt no-new-privileges" | grep -- "--memory 1024m" | grep -c -- "--user 1990017:1990017") == 2 ]]'
expect "the token never goes near docker" '! grep -qF "$TOKEN" "$root/docker-calls" "$root/setup-calls" "$root/out"'
expect "the network is fenced before npm runs, and taken away" \
	'grep -q "iptables -w -I INPUT -i otto-build0 -j REJECT" "$root/setup-calls" && tail -n 1 "$root/docker-calls" | grep -q "network rm otto-build"'
expect "the scratch disk is gone" '! ls -d "$root"/state/website/download.* 2>/dev/null'

echo 'echo "type error"; exit 2' >"$root/pack"
check_site "a build that fails changes nothing" 13 main-abcdef1 --build
expect "the live site is as it was" "$untouched"
expect "it shows the build's output" 'grep -q "^  type error" "$root/out"'
echo 'ln -s "$ROOT/releases/main-5555555/website.tar.gz" release/website.tar.gz' >"$root/pack"
check_site "refuses a build that hands over a link" 13 main-abcdef1 --build
echo 'rmdir release; ln -s "$ROOT/releases/main-5555555" release' >"$root/pack"
check_site "refuses a build whose folder is a link" 13 main-abcdef1 --build
echo 'cp "$ROOT/releases/main-9999999/website.tar.gz" release/' >"$root/pack"
check_site "checks what a build made like a download" 12 main-abcdef1 --build
expect "the live site is as it was" "$untouched"
check_site "refuses when main has moved on" 12 main-1234567 --build
before_site='touch "$root/no-docker"'
check_site "refuses without Docker" 12 main-abcdef1 --build
rm "$root/no-docker"
before_site=
check "builds nothing but the site" 12 --build slate main-1111111

echo 'exit 2' >"$root/pack"
reset_site
"$root/otto-install" --build website main-abcdef1 8-1700000000 >"$root/out" 2>&1
expect "a run says its build failed" 'grep -q "\"code\":13," "$root/state/runs/8-1700000000/result.json"'

# Adding a site or an app, as otto does: through sudo, so SUDO_USER is otto.
reset_adding() {
	reset_site
	rm -rf "${root:?}/units" "${root:?}/lib" "${root:?}/etc" "${root:?}/caddy" "${root:?}/serving"
	mkdir -p "$root/units" "$root/lib" "$root/etc" "$root/caddy"
	printf 'nikhilpaleti.com {\n}\nimport %s/caddy/otto/*.caddy\n' "$root" >"$root/caddy/Caddyfile"
	echo Nikhil-Paleti >"$root/owner"
}
adding() { # <name> <exit code> <arguments...>
	local name=$1 want=$2 got
	SUDO_USER=${by:-otto} "$root/otto-install" --add "${@:3}" >"$root/out" 2>&1
	got=$?
	if [[ $got == "$want" ]]; then echo "ok   $name"; else
		echo "FAIL $name: exit $got, wanted $want"
		sed 's/^/     /' "$root/out"
		failures=$((failures + 1))
	fi
}
# Everything that adding could change, to see that a refusal changed nothing.
snapshot() { find "$root/www" "$root/state" "$root/bin" ! -name '*lock' -printf '%P %y %l %s\n' | sort; }
refuses() { # <what> <why, in the output> <arguments...>
	local before after
	mkdir -p "$root/state/apps"
	before=$(snapshot)
	adding "refuses $1" 12 "${@:3}"
	after=$(snapshot)
	expect "because of that" "grep -q -- '$2' '$root/out'"
	expect "nothing changed" "$([[ $before == "$after" ]] && echo true || echo false)"
}
installs() { # <what> <exit code> <arguments...>
	"$root/otto-install" "${@:3}" >"$root/out" 2>&1
	local got=$?
	expect "$1" "[[ $got == $2 ]]"
}

reset_adding
"$root/otto-install" --owner >"$root/out" 2>&1
expect "says whose repositories can be added" '[[ $(cat "$root/out") == Nikhil-Paleti ]]'
# shellcheck disable=SC2034 # read by expect below
blog="$root/www/blog.example.com"
adding "adds a site" 0 site blog my.blog blog.example.com public
expect "it writes down what it was told, with the owner from the server" \
	'[[ $(xargs <"$root/state/apps/blog") == "kind=site repo=Nikhil-Paleti/my.blog at=blog.example.com access=public" ]]'
expect "otto can read it" '[[ $(stat -c %a "$root/state/apps" "$root/state/apps/blog" | xargs) == "755 644" ]]'
expect "the live path is a symlink to a page that stands in" \
	'[[ $(readlink "$blog") == "$blog.releases/empty" ]] && grep -q "Nothing here yet" "$blog/index.html"'
adding "adds an app" 0 app notes notes 8004 private
expect "it makes nothing but the entry" '[[ ! -e $root/bin/notes && $(ls "$root/state/apps") == $'"'blog\nnotes'"' ]]'

mkdir -p "$root/releases/main-aaaaaaa"
new_dist "a blog"
tar -czf "$root/releases/main-aaaaaaa/blog.tar.gz" -C "$root/dist" .
{ printf '\177ELF\n'; echo "notes healthy"; } >"$root/releases/main-aaaaaaa/notes-x86_64-linux-musl"
(cd "$root/releases/main-aaaaaaa" && for f in blog.tar.gz notes-x86_64-linux-musl; do sha256sum "$f" >"$f.sha256"; done)
expect "Caddy doesn't have the site yet" '[[ ! -e $root/caddy/otto/blog.caddy ]]'
installs "deploys the site it added" 0 blog main-aaaaaaa
expect "Caddy has it now, and started again once" \
	'grep -qx "blog.example.com {" "$root/caddy/otto/blog.caddy" && grep -qx "	root \* $blog" "$root/caddy/otto/blog.caddy" && [[ $(grep -c "restart caddy" "$root/calls") == 1 ]]'
sleep 1 # a release's folder is named by the second
installs "deploys it again" 0 blog main-aaaaaaa
expect "without touching Caddy" '[[ $(grep -c "restart caddy" "$root/calls") == 1 ]]'
expect "from the repository it was told" 'grep -q "Nikhil-Paleti/my.blog/releases/download/main-aaaaaaa/blog.tar.gz" "$root/curl-calls"'
expect "the live path shows it" '[[ $(cat "$blog/index.html") == "a blog" && $(cat "$root/state/blog/current") == main-aaaaaaa ]]'
expect "the first site is as it was" "$untouched"
new_dist "built here"
touch "$root/plain-site"
installs "builds a public site with npm where it has no script of its own" 0 --build blog main-abcdef1
expect "the live path shows it" '[[ $(cat "$blog/index.html") == "built here" ]] && grep -q "^  npm run build" "$root/out"'
expect "with no token near it" '! grep -q "api.github.com/repos/Nikhil-Paleti/my.blog.*auth" "$root/curl-calls"'
rm "$root/plain-site"
installs "doesn't build an app" 12 --build notes main-abcdef1
installs "doesn't deploy the app before its first install" 12 notes main-aaaaaaa
expect "it says so" 'grep -q "notes isn.t installed here yet" "$root/out"'
rm "$root/token"
echo "$TOKEN" >"$root/token-notes"
{ printf '\177ELF\n'; echo "by hand"; } >"$root/bin/notes"
chmod 755 "$root/bin/notes"
touch "$root/units/notes.service"
installs "a private app needs its release from GitHub's API" 12 notes main-aaaaaaa
expect "and says what it couldn't read" 'grep -q "release of Nikhil-Paleti/notes" "$root/out"'
sed -i s/private/public/ "$root/state/apps/notes"
installs "then deploys the app" 0 notes main-aaaaaaa
expect "its program and service are its own" 'grep -q "notes healthy" "$root/bin/notes" && grep -q "systemctl stop notes" "$root/calls" && ! grep -q "stop slate" "$root/calls"'
rm "$root/token-notes"

refuses "a name that's been added" "already deploys blog" site blog other other.example.com public
refuses "an address that's been added" "blog already uses blog.example.com" site blog2 other blog.example.com public
refuses "a port that's been added" "notes already uses 8004" app notes2 other 8004 public
for name in slate kite otto website; do refuses "$name, which is there from the start" "already deploys $name" site "$name" x x.example.com public; done
refuses "the first site's address" "website already uses" site second x nikhilpaleti.com public
refuses "slate's port" "slate already uses 8001" app notes2 x 8001 public
for name in apps runs logs; do refuses "$name, a folder of its own" "keeps the name $name" site "$name" x x.example.com public; done

# Names, repositories, addresses and ports that aren't.
for name in '' .. . ../x a/b 'a b' 'a;id' '$(id)' A -a 9a a.b "a
b" a_b "$(printf 'a%.0s' {1..33})"; do
	refuses "the name '$name'" "can.t be a name" site "$name" x x.example.com public
done
for repository in '' .. ../x someone/else Nikhil-Paleti/x 'x y' 'x?y' 'x#y' -x https://github.com/a/b "x
y"; do
	refuses "the repository '$repository'" "isn.t the name of a GitHub repository" site newer "$repository" x.example.com public
done
for address in '' localhost .. ../etc x..example.com .example.com x.example.com/ x.example.com:80 'x.example.com {' '*.example.com' \
	X.example.com -x.example.com x.example.c0m 127.0.0.1 "x.example.com
y"; do
	refuses "the address '$address'" "isn.t a web address" site newer x "$address" public
done
for port in '' 0 80 1023 65536 99999 8004x 08004 -8004 '8004+1' 'a[$(id)]'; do
	refuses "the port '$port'" "isn.t a port" app newer x "$port" public
done
refuses "an unknown kind" "add a site or an app" script newer x 8005 public
refuses "an unknown access" "say public or private" site newer x x.example.com 1
refuses "too few arguments" "^otto-install: usage" site newer x x.example.com
refuses "too many arguments" "^otto-install: usage" site newer x x.example.com public Someone-Else

# What the server already has.
refuses "the name of a program" "/ls is already on this server" app ls x 8005 public
touch "$root/units/mailer.service"
refuses "the name of a service" "the mailer service is already" app mailer x 8005 public
refuses "the name of a user" "the user nobody is already" app nobody x 8005 public
for there in bin lib etc state; do
	mkdir -p "$root/$there/newer"
	refuses "a name with something in $there" "$there/newer is already on this server" app newer x 8005 public
	rmdir "$root/$there/newer"
done
ln -s /nowhere "$root/bin/newer"
refuses "a name that's a dangling link" "bin/newer is already on this server" app newer x 8005 public
by=nikhil adding "but by hand, an app that's already there can be added" 0 app newer x 8005 public
expect "and it's left as it is" '[[ $(readlink "$root/bin/newer") == /nowhere ]]'
mkdir "$root/www/taken.example.com" "$root/www/taken2.example.com.releases"
by=nikhil refuses "an address whose folder is there, even by hand" "taken.example.com is already" site third x taken.example.com public
refuses "an address whose releases folder is there" "taken2.example.com.releases is already" site third x taken2.example.com public

rm "$root/owner"
refuses "anything until the server says whose repositories" "doesn.t say whose" site third x third.example.com public
for owner in '' a/b '../x' 'a b'; do
	echo "$owner" >"$root/owner"
	refuses "the owner '$owner'" "doesn.t say whose" site third x third.example.com public
done

# A new site and Caddy.
first_deploy() { # <what> <exit code>: of a site that was just added
	installs "$1" "$2" fresh main-aaaaaaa
	expect "the site still shows its stand-in" '[[ $(readlink "$root/www/fresh.example.com") == */empty && $(ls "$root/www/fresh.example.com.releases") == empty ]]'
	expect "nothing is left in Caddy" '[[ ! -e $root/caddy/otto/fresh.caddy ]]'
}
echo Nikhil-Paleti >"$root/owner"
cp "$root/releases/main-aaaaaaa/blog.tar.gz" "$root/releases/main-aaaaaaa/fresh.tar.gz"
(cd "$root/releases/main-aaaaaaa" && sha256sum fresh.tar.gz >fresh.tar.gz.sha256)
refuses "an address Caddy has already" "Caddy already serves slate.example.com" site fresh x slate.example.com public
touch "$root/caddy-cant-read"
refuses "a site while Caddy can't read its settings" "sudo caddy adapt" site fresh x fresh.example.com public
rm "$root/caddy-cant-read"
echo "import other/*.caddy" >"$root/caddy/Caddyfile"
refuses "a site before Caddy takes in otto's" "add this line at the end of" site fresh x fresh.example.com public
echo "import $root/caddy/otto/*.caddy" >"$root/caddy/Caddyfile"
adding "adds a site that has no DNS record yet" 0 site nowhere x nowhere.example.com public
installs "but doesn't deploy it" 12 nowhere main-aaaaaaa
expect "it says why" 'grep -q "nowhere.example.com has no DNS record yet" "$root/out"'

adding "adds one more" 0 site fresh fresh fresh.example.com public
touch "$root/caddy-ignores"
first_deploy "refuses when Caddy doesn't take the file in" 12
rm "$root/caddy-ignores"
touch "$root/caddy-down"
first_deploy "takes the site out of Caddy again when it doesn't load" 12
expect "Caddy is as it was" 'grep -q blog.example.com "$root/serving" && ! grep -q fresh "$root/serving"'
expect "it says where to look" 'grep -q "check that its DNS record" "$root/out"'
rm "$root/caddy-down"
touch "$root/caddy-breaks"
mv "$root/caddy/otto/blog.caddy" "$root/"
first_deploy "takes it out when Caddy doesn't start with it" 12
expect "Caddy is back" '[[ -s $root/serving ]]'
mv "$root/blog.caddy" "$root/caddy/otto/"
first_deploy "says so when Caddy doesn't come back" 11
expect "loudly" 'grep -q "CADDY DIDN.T COME BACK" "$root/out"'
rm "$root/caddy-breaks"
installs "then deploys it once Caddy works" 0 fresh main-aaaaaaa
expect "the live path shows it" '[[ $(cat "$root/www/fresh.example.com/index.html") == "a blog" ]]'

echo
if ((failures)); then
	echo "$failures failed"
	exit 1
fi
echo "all passed"
