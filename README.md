# otto

**One button to deploy my apps.** otto is a small web page on my server.
It lists each app (slate, kite, and otto itself) with the version the server runs and the
newest release on GitHub, and a press of Deploy installs that release:
download, check, back up, swap, restart, health check, and roll back by
itself if the new version doesn't come up. There's a live log while it
runs, a history afterwards, and Rollback to any recent release.

Agents can look too: otto is a read-only MCP server at `/mcp`, for what
each app runs, its releases, and each deploy's history and log. Deploys
stay a press on the page.

One Rust binary and a SQLite file, behind Caddy and
[tessera](https://github.com/Nikhil-Paleti/tessera)'s login, with a web
app built on [mica](https://github.com/Nikhil-Paleti/mica).

## How a deploy works

1. Every app's repository has a Release workflow. When it's started, it
   builds a static x86_64 Linux binary from `main` on GitHub's runners and
   publishes it as a release tagged `main-<commit>` with a sha256 checksum
   beside it. A merge alone builds nothing. Build and deploy on otto's page
   starts the workflow, follows it, and deploys what it publishes.
2. otto asks GitHub for each app's releases every 10 minutes, or as often as
   you set, and when you press Check GitHub. Public repositories need no
   token; a private one is read with a read-only token of its own, which you
   save in Settings.
3. Deploy runs `sudo -n /usr/local/sbin/otto-install <app> <release> <run>`.
   That root-owned script ([deploy/otto-install](deploy/otto-install)) is
   the only thing otto can do as root. It takes only an app it knows and a
   `main-<commit>` tag, downloads that release from the app's own
   repository, checks the checksum, then stops the app, backs up its binary
   and database (with the WAL), swaps the binary, starts the app and waits
   for `/healthz`. If anything after the stop fails, it puts the old binary
   and database back. It runs as its own systemd unit and returns at once,
   so it finishes even if otto restarts.
4. The unit writes its output to `/var/lib/otto-install/runs/<run>/log`
   and, at the end, its exit code to `result.json` beside it. otto reads
   that folder, keeps every line and shows it live. When otto starts and a
   deploy was still running, it picks that run up again.
5. That is how otto deploys itself: the install stops otto, swaps it,
   starts it, checks its `/healthz` and puts the old otto back if the new
   one doesn't come up. The page loses otto for a few seconds and then
   carries on with the log.

A static site works the same way with files instead of a binary: its release
is a `tar.gz`, the script unpacks it into a new folder, switches a symlink
to it, checks the homepage and switches back if it doesn't load. When
there's no release, Build and deploy has the server build the newest commit
itself, in a closed-off container.

**Add** on otto's page takes a new website or app from your own GitHub
account. The script checks what otto sends, works out every path itself and
keeps the list where otto can only read it. A website's first deploy also
puts it in Caddy; an app's first install is by hand.

Apart from that, config, secrets, Caddy and anything a release needs changed
by hand are never part of a deploy.

## Setting it up

[docs/setup.md](docs/setup.md): the one-time server steps.

## Working on it

You need Rust 1.85 or newer, and Node 22 or newer for the web app.

```sh
(cd web && npm ci && npm run build)
cargo run -- --dev me --install "$PWD/scripts/fake-install.sh" --state-dir /tmp/otto-state
```

Then open http://127.0.0.1:8003. `--dev` skips login (debug builds only).
`scripts/fake-install.sh` writes what a deploy would print into a run
folder under `/tmp/otto-state` and changes nothing else.

Checks:

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
scripts/test-otto-install.sh   # the install script, against a pretend server
(cd web && npm run check && npm test && npm run build)
```

## License

AGPL-3.0-only.
