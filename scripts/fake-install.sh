#!/bin/sh
# Stands in for otto-install when you run otto on your own computer: prints
# what a deploy would, sleeps a little between steps, records the release
# in OTTO_STATE_DIR (/tmp/otto-state by default) and changes nothing else.
#   cargo run -- --dev me --install "$PWD/scripts/fake-install.sh" --state-dir /tmp/otto-state
app=$1
release=$2
state=${OTTO_STATE_DIR:-/tmp/otto-state}
for step in "Downloading $app-x86_64-linux-musl" "Stopping $app" "Backing up" \
	"Installing $release" "Starting $app" "Waiting for /healthz"; do
	echo "==> $step"
	sleep 1
done
mkdir -p "$state/$app" && echo "$release" >"$state/$app/current"
echo "==> Done: $app runs $release"
