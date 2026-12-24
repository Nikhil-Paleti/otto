#!/bin/sh
# Stands in for otto-install when you run otto on your own computer: given
# an app, a release and a run id, it makes the run's folder in
# OTTO_STATE_DIR (/tmp/otto-state by default), returns, and in the
# background prints what a deploy would into the run's log, sleeping a
# little between steps, then writes the run's result.json and the app's
# current release. A build looks like a deploy, and what's added is written
# down unchecked. It changes nothing else.
#   cargo run -- --dev me --install "$PWD/scripts/fake-install.sh" --state-dir /tmp/otto-state
state=${OTTO_STATE_DIR:-/tmp/otto-state}
case $1 in
--owner)
	echo Nikhil-Paleti
	exit
	;;
--add)
	mkdir -p "$state/apps"
	[ ! -e "$state/apps/$3" ] || {
		echo "otto-install: otto already deploys $3" >&2
		exit 12
	}
	printf 'kind=%s\nrepo=Nikhil-Paleti/%s\nat=%s\naccess=%s\n' "$2" "$4" "$5" "$6" >"$state/apps/$3"
	exit
	;;
--build) shift ;;
esac
app=$1
release=$2
run=$3
dir="$state/runs/$run"
mkdir -p "$state/runs"
mkdir "$dir" 2>/dev/null || {
	echo "otto-install: run $run already exists" >&2
	exit 12
}
(
	for step in "Downloading $app-x86_64-linux-musl" "Stopping $app" "Backing up" \
		"Installing $release" "Starting $app" "Waiting for /healthz"; do
		echo "==> $step"
		sleep 1
	done >"$dir/log"
	mkdir -p "$state/$app" && echo "$release" >"$state/$app/current"
	echo "==> Done: $app runs $release" >>"$dir/log"
	printf '{"app":"%s","release":"%s","code":0,"finished_at":%s}\n' \
		"$app" "$release" "$(date +%s)" >"$dir/result.json.new"
	mv "$dir/result.json.new" "$dir/result.json"
) </dev/null >/dev/null 2>&1 &
echo "otto-install: started"
