# Setting otto up on the server

These are the one-time steps, done by hand over SSH. They need `sudo`.
After them, deploys are a button on otto's page.

Before you start:

- slate (and later kite) already runs on the server, installed by hand once,
  with its systemd service, its database and its Caddy site.
- tessera and Caddy run there too.
- The app's repository is public and has a release workflow, so GitHub
  has a release like `main-90aac0b` with `slate-x86_64-linux-musl` and
  `slate-x86_64-linux-musl.sha256` attached. otto lists nothing until then.

Below, `otto.example.com` is the address you give otto. Use your own.

## 1. DNS

Add an `A` record (and `AAAA` if the server has IPv6) for `otto.example.com`
pointing at the server, the same way slate's name points there.

## 2. The otto user and the binary

```sh
sudo useradd --system --no-create-home --shell /usr/sbin/nologin otto

# The newest otto release, checked against its checksum.
tag=main-xxxxxxx   # from https://github.com/Nikhil-Paleti/otto/releases
cd /tmp
curl -fLO https://github.com/Nikhil-Paleti/otto/releases/download/$tag/otto-x86_64-linux-musl
curl -fLO https://github.com/Nikhil-Paleti/otto/releases/download/$tag/otto-x86_64-linux-musl.sha256
sha256sum -c otto-x86_64-linux-musl.sha256
sudo install -o root -g root -m 755 otto-x86_64-linux-musl /usr/local/bin/otto
```

## 3. The proxy secret

Caddy sends it with every request, so only Caddy can talk to otto.

```sh
sudo install -d -m 700 /etc/otto
openssl rand -hex 32 | sudo tee /etc/otto/proxy-secret >/dev/null
sudo chmod 600 /etc/otto/proxy-secret
```

## 4. The install script and its sudoers rule

From a checkout of this repository (or the raw files on GitHub):

```sh
sudo install -o root -g root -m 755 deploy/otto-install /usr/local/sbin/otto-install
sudo install -o root -g root -m 440 deploy/otto.sudoers /etc/sudoers.d/otto
sudo visudo -c
sudo -u otto sudo -n -l    # should list /usr/local/sbin/otto-install and nothing else
```

Read `otto-install` first: it is the one thing otto can run as root. Check
that its app table (the `case $app in` block) matches the server: each
app's binary, service, database and `/healthz` port.

## 5. The service

```sh
sudo install -m 644 deploy/otto.service /etc/systemd/system/otto.service
sudo systemctl edit otto
```

In the editor, add your name exactly as tessera names you (the same value
as slate's `SLATE_OWNER`), and where Sign out goes:

```ini
[Service]
Environment=OTTO_OWNER=<you>
Environment=OTTO_SIGN_OUT_URL=https://auth.example.com/logout?next=https://otto.example.com/
```

Then:

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now otto
systemctl status otto
curl -s http://127.0.0.1:8003/healthz    # {"ok":true}
```

## 6. tessera

Add `https://otto.example.com` to `TESSERA_APPS` in tessera's env file
(comma-separated, next to slate's), then restart tessera:

```sh
sudo systemctl restart tessera
```

## 7. Caddy

Add `OTTO_PROXY_SECRET=<the contents of /etc/otto/proxy-secret>` to the
root-only env file Caddy loads (where `SLATE_PROXY_SECRET` is). Add the site
from `deploy/Caddyfile` with your address, check it and restart Caddy
(`admin off` means a reload is a restart):

```sh
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl restart caddy
```

## 8. Try it

Open `https://otto.example.com` on your phone and sign in with your passkey.
Each app shows "Running: not known yet" until otto's first deploy of it,
since the hand install left no record. Press Deploy on the newest release
and watch the log. The page shows each step; if the new version doesn't
come up, the script puts the old binary and database back by itself.

Backups and logs are in `/var/lib/otto-install/<app>/backups` and
`/var/lib/otto-install/logs` (the newest 5 backups per app are kept). Each
deploy's log and result, which otto reads, are in
`/var/lib/otto-install/runs/<run>` (the newest 50 are kept).

## 9. Let otto deploy itself

otto is in the install script's app table (binary `/usr/local/bin/otto`,
service `otto`, database `/var/lib/otto/otto.db`, health on port 8003).
To list it on its own page, add it to `OTTO_APPS`:

```sh
sudo systemctl edit otto
```

```ini
[Service]
Environment=OTTO_APPS=slate=Nikhil-Paleti/slate,kite=Nikhil-Paleti/kite,otto=Nikhil-Paleti/otto
```

```sh
sudo systemctl restart otto
```

A deploy of otto works like any other: the install runs as its own unit,
stops otto, backs up its binary and database, swaps, starts it and waits
for `/healthz`, and puts the old otto back if the new one doesn't come up.
The page loses otto for a few seconds while it restarts, then picks the
log back up.

### Moving from an otto that predates this

An otto from before self-deploy (main-1a7aa77) runs the install script with
two arguments and waits on it; this one passes a third, a run id, and
reads the run's folder. Update both by hand once, script first:

```sh
# The script, from a checkout of this repository at the new release.
sudo install -o root -g root -m 755 deploy/otto-install /usr/local/sbin/otto-install
sudo -u otto sudo -n -l    # still only /usr/local/sbin/otto-install

# The binary, as in step 2, with the new tag.
sudo install -o root -g root -m 755 otto-x86_64-linux-musl /usr/local/bin/otto
sudo systemctl restart otto
curl -s http://127.0.0.1:8003/healthz    # {"ok":true}
```

The sudoers rule doesn't change. From then on, otto updates itself from
its page.

## 10. A static site

`website` in the install script's table is nikhilpaleti.com: plain files
that Caddy serves from `/var/www/nikhilpaleti.com`. Its repository is
private, so otto needs a token to read its releases. Do these in order.

1. **Update otto.** Deploy the newest otto from its own page. Then install
   the script by hand from a checkout at that release, since otto can't
   change it, and `jq`, which it uses to read private releases:

   ```sh
   sudo install -o root -g root -m 755 deploy/otto-install /usr/local/sbin/otto-install
   sudo apt install jq
   ```

2. **Make the token.** On GitHub: Settings, Developer settings, Personal
   access tokens, Fine-grained tokens, Generate new token.

   - Repository access: Only select repositories, `nikhil-paleti.github.io`
   - Permissions, Repository permissions: Contents, Read-only. GitHub adds
     Metadata by itself. Nothing else.

   Put it in a file only root can read. Paste it, press Enter, then Ctrl-D:

   ```sh
   sudo sh -c 'umask 077; cat > /etc/otto/github-token'
   sudo stat -c '%U %a' /etc/otto/github-token    # root 600
   ```

   It can read everything in that one repository, its history too, and
   change nothing. When it expires, otto's page says so: make a new one, put
   it in the same file and restart otto.

3. **Check the homepage from the server.** After each deploy the script asks
   Caddy, on the server itself, for the homepage. See that it can:

   ```sh
   curl -sS -o /dev/null -w '%{http_code}\n' \
     --resolve nikhilpaleti.com:443:127.0.0.1 https://nikhilpaleti.com/    # 200
   ```

4. **Turn the live folder into a symlink.** Today's files move into the
   releases folder and stay there as `by-hand`. Run the last two together:
   the site is missing for the moment between them.

   ```sh
   sudo install -d -o root -g root -m 755 /var/www/nikhilpaleti.com.releases
   sudo mv /var/www/nikhilpaleti.com /var/www/nikhilpaleti.com.releases/by-hand &&
     sudo ln -s /var/www/nikhilpaleti.com.releases/by-hand /var/www/nikhilpaleti.com
   ```

   Run step 3's check again. Caddy's config doesn't change. To undo it:

   ```sh
   sudo rm /var/www/nikhilpaleti.com &&
     sudo mv /var/www/nikhilpaleti.com.releases/by-hand /var/www/nikhilpaleti.com
   ```

5. **List it on otto's page.** In `sudo systemctl edit otto`, add `website`
   to the end of `OTTO_APPS` and these three lines:

   ```ini
   [Service]
   Environment=OTTO_APPS=slate=Nikhil-Paleti/slate,kite=Nikhil-Paleti/kite,otto=Nikhil-Paleti/otto,website=Nikhil-Paleti/nikhil-paleti.github.io
   Environment=OTTO_PRIVATE_APPS=website
   LoadCredential=github-token:/etc/otto/github-token
   Environment=OTTO_GITHUB_TOKEN_FILE=%d/github-token
   ```

   ```sh
   sudo systemctl restart otto
   curl -s http://127.0.0.1:8003/healthz    # {"ok":true}
   ```

6. **Deploy it** from otto's page. The site stays up while it switches.

7. **Close the old way in.** Stop copying files into
   `/var/www/nikhilpaleti.com`: with the symlink, a copy would land inside a
   release. Remove the site's `rrsync` line from the `deploy` user's
   `~/.ssh/authorized_keys`.

The newest 5 old folders are kept in `/var/www/nikhilpaleti.com.releases`.
otto never deletes `by-hand`; do that yourself once a few deploys went well.

## Agents (MCP)

otto is also a read-only MCP server at `https://otto.example.com/mcp`, so
Claude and other agents can see what each app runs, which releases GitHub
has, the deploy history and each deploy's log, and have otto check GitHub
again. No tool deploys or rolls back: that stays a press on the page, and
an agent's token is refused on the page and its API.

`/mcp` sits behind tessera like slate's: Claude's custom connector signs in
with tessera's OAuth, and a script uses an agent token. otto takes only
the owner, and only as an agent. To turn it on:

1. Add `https://otto.example.com` to `TESSERA_MCP_RESOURCES` in tessera's
   env file (comma-separated, next to slate's), then restart tessera:

   ```sh
   sudo systemctl restart tessera
   ```

2. Replace otto's site in the server's Caddyfile with the one in
   `deploy/Caddyfile`: it adds the `/.well-known/oauth-protected-resource*`
   and `/mcp` blocks above the catch-all `handle`. Then:

   ```sh
   sudo caddy validate --config /etc/caddy/Caddyfile
   sudo systemctl restart caddy
   ```

3. Check it from the server. Without a token tessera turns it away, and
   the discovery document names tessera:

   ```sh
   curl -s -o /dev/null -w '%{http_code}\n' -X POST https://otto.example.com/mcp   # 401
   curl -s https://otto.example.com/.well-known/oauth-protected-resource/mcp
   ```

4. In Claude, add a custom connector with the URL
   `https://otto.example.com/mcp` and sign in with your passkey when tessera
   asks. Ask it "what does slate run, and is there a newer release?"

For a script, make a token on tessera's admin site for
`https://otto.example.com` and send it as `Authorization: Bearer tsr_…`.
It has to be read-write: every MCP call is a POST, and tessera lets a read
token send only GETs. otto still offers it nothing that writes.

## Adding an app later

1. Install it by hand once, with its own user, service and Caddy site.
2. Give its repository the release workflow (copy slate's).
3. Add it to the `case $app in` block in `otto-install` and reinstall the
   script (step 4). otto can't change this script; it stays a step by hand.
   For another static site, copy `website`'s block and follow section 10.
4. Add `name=owner/repo` to `OTTO_APPS` (`sudo systemctl edit otto`) and
   restart otto.
