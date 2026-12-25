//! What GitHub has released for each app. otto reads every release of each
//! app every few minutes (and when you press Refresh), keeps only the ones it
//! can install, newest first by publish date, and remembers the answer in
//! memory. GitHub's own list isn't newest first, so otto can't just take the
//! first page.
//!
//! For the sites the server builds itself, it also reads the newest commits
//! on main, since a build takes the newest one.
//!
//! For the others it finds out whether the repository has a Release workflow
//! (`.github/workflows/release.yml`), which builds main on GitHub when it's
//! started.
//!
//! otto sends no token to read releases, except for the apps listed as
//! private: it reads each of those with a read-only one of its own. GitHub
//! lets a server ask 60 times an hour without one. Each check asks once per
//! 100 releases, so three apps with under 100 releases each, every ten
//! minutes, is 18. The workflow is looked for with the build token, and
//! without one only once an hour until it's there.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::apps::{App, Apps, asset_name, is_release_tag, site_asset_name};
use crate::settings::{MOST_BUILDS, Settings, SettingsStore};
use crate::token::{GithubToken, Tokens};

/// GitHub's API, unless a test points otto elsewhere.
pub const GITHUB_API: &str = "https://api.github.com";

/// The version of GitHub's API that otto reads.
const API_VERSION: &str = "2022-11-28";

/// How many releases otto keeps per app: the most the owner can have listed.
const KEEP: usize = MOST_BUILDS as usize;

/// Releases per page, the most GitHub gives.
const PER_PAGE: usize = 100;

/// The workflow that builds an app on GitHub, in every repository.
pub const WORKFLOW: &str = "release.yml";

/// Without the build token, a repository that has no Release workflow is
/// asked again after this long.
const WORKFLOW_EVERY_MS: i64 = 60 * 60 * 1000;

/// Pages otto reads at most per check, so a huge repository can't use up
/// GitHub's hourly allowance.
const MAX_PAGES: usize = 10;

/// A release otto can install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Release {
    /// `main-90aac0b`.
    pub tag: String,
    /// The release's name: the workflows use the commit's subject.
    pub title: String,
    /// When GitHub published it, as GitHub wrote it (RFC 3339).
    pub published_at: Option<String>,
    /// The release's page on GitHub.
    pub url: String,
    /// It's a static site's files, not a program: deploying it swaps a
    /// folder and stops nothing.
    pub site: bool,
}

/// How many of main's newest commits otto reads: one page, the most GitHub
/// gives.
const COMMITS: usize = 100;

/// A commit on main.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    /// What a build of it is called: `main-90aac0b`.
    pub tag: String,
    /// Its subject, or for a merged pull request, that one's title.
    pub title: String,
    /// When it went in, as GitHub wrote it (RFC 3339).
    pub committed_at: Option<String>,
}

/// Where a build is on main.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// It's the newest commit.
    Newest,
    /// It's one of the newest 100 commits, and newer ones came after it.
    Older,
    /// It's further back, or not on main at all.
    Unknown,
}

/// The newest commits on an app's main branch.
#[derive(Clone, Debug, Serialize)]
pub struct Main {
    pub newest: Commit,
    /// Their full hashes, newest first.
    #[serde(skip)]
    hashes: Vec<String>,
}

impl Main {
    /// Where the commit that `tag` was built from is.
    pub fn place(&self, tag: &str) -> Place {
        let hash = tag.strip_prefix("main-").unwrap_or(tag);
        match self.hashes.iter().position(|h| h.starts_with(hash)) {
            Some(0) => Place::Newest,
            Some(_) => Place::Older,
            None => Place::Unknown,
        }
    }
}

/// The last answer about one app.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Check {
    /// Newest first. Kept from the last good answer when a check fails.
    pub releases: Vec<Release>,
    /// For a site the server builds, and kept the same way.
    pub main: Option<Main>,
    /// Whether the repository has a Release workflow that can be started.
    pub has_workflow: bool,
    /// When otto last looked for that, in milliseconds since the epoch.
    #[serde(skip)]
    workflow_at: Option<i64>,
    /// When otto last asked, in milliseconds since the epoch.
    pub checked_at: Option<i64>,
    /// Why the last check failed, in words for the page.
    pub error: Option<String>,
}

/// The releases of every app, shared by the poller and the API.
#[derive(Clone)]
pub struct Releases {
    http: reqwest::Client,
    api: Arc<str>,
    checks: Arc<RwLock<HashMap<String, Check>>>,
    /// The tokens of the apps whose repositories are private, and the one
    /// that starts builds.
    tokens: Option<Tokens>,
}

impl Releases {
    pub fn new(http: reqwest::Client, api: &str) -> Self {
        Self {
            http,
            api: api.trim_end_matches('/').into(),
            checks: Arc::default(),
            tokens: None,
        }
    }

    /// Reads each private app's releases with its own token, and no other
    /// app's.
    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = Some(tokens);
        self
    }

    /// Where the tokens are.
    pub fn tokens(&self) -> Option<&Tokens> {
        self.tokens.as_ref()
    }

    /// The token to read `app` with: none for a public app, and an error
    /// for a private one until the owner adds a token.
    fn token_for(&self, app: &App) -> anyhow::Result<Option<GithubToken>> {
        if !app.private {
            return Ok(None);
        }
        let token = self.tokens.as_ref().and_then(|t| t.get(&app.name));
        anyhow::ensure!(
            token.is_some(),
            "{}'s repository is private; otto needs a GitHub token to read it",
            app.shown_name
        );
        Ok(token)
    }

    /// Whether `app`'s releases can be read, with `token` or without one,
    /// asked of GitHub.
    pub async fn can_read(&self, app: &App, token: Option<&GithubToken>) -> anyhow::Result<()> {
        fetch_page(&self.http, &self.api, app, token, 1)
            .await
            .map(|_| ())
    }

    /// The last answer for `app`; empty before the first check.
    pub fn get(&self, app: &str) -> Check {
        self.checks
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(app)
            .cloned()
            .unwrap_or_default()
    }

    /// Asks GitHub now and remembers the answer. When only main's commits
    /// can't be read, it still takes in the releases.
    pub async fn check(&self, app: &App) -> Check {
        self.look_for_workflow(app).await;
        let (releases, main) = self.read(app).await;
        let mut checks = self.checks.write().unwrap_or_else(|e| e.into_inner());
        let check = checks.entry(app.name.clone()).or_default();
        check.checked_at = Some(crate::now_ms());
        let error = match (releases, main) {
            (Ok(releases), main) => {
                check.releases = releases;
                main.map(|main| check.main = main).err()
            }
            (Err(e), _) => Some(e),
        };
        check.error = error.map(|e| format!("{e:#}"));
        if let Some(error) = &check.error {
            tracing::warn!(app = app.name, error, "release check failed");
        }
        check.clone()
    }

    /// Finds out whether `app` can be built on GitHub, if it's time to ask.
    /// When GitHub doesn't say, what otto knew stays.
    async fn look_for_workflow(&self, app: &App) {
        if app.can_build {
            return;
        }
        let token = self.tokens.as_ref().and_then(|t| t.build());
        let known = self.get(&app.name);
        let lately = known
            .workflow_at
            .is_some_and(|at| crate::now_ms() - at < WORKFLOW_EVERY_MS);
        if token.is_none() && (known.has_workflow || lately) {
            return;
        }
        if let Err(e) = self.check_workflow(app, token.as_ref()).await {
            let error = format!("{e:#}");
            tracing::warn!(
                app = app.name,
                error,
                "couldn't look for a Release workflow"
            );
        }
    }

    /// Asks GitHub whether `app` has a Release workflow, with the build
    /// token or without one, and remembers the answer.
    pub async fn check_workflow(
        &self,
        app: &App,
        token: Option<&GithubToken>,
    ) -> anyhow::Result<bool> {
        #[derive(Deserialize)]
        struct GhWorkflow {
            state: String,
        }
        let url = format!(
            "{}/repos/{}/actions/workflows/{WORKFLOW}",
            self.api, app.repo
        );
        let res = send(&self.http, &url, token, API_VERSION, None).await;
        let found = match res {
            Ok(res) if res.status() == reqwest::StatusCode::NOT_FOUND => Ok(false),
            Ok(res) => {
                let workflow = answered(res, app, token.is_some())?;
                let workflow: GhWorkflow =
                    workflow.json().await.context("reading GitHub's answer")?;
                Ok(workflow.state == "active")
            }
            Err(e) => Err(e),
        };
        let mut checks = self.checks.write().unwrap_or_else(|e| e.into_inner());
        let check = checks.entry(app.name.clone()).or_default();
        check.workflow_at = Some(crate::now_ms());
        if let Ok(found) = found {
            check.has_workflow = found;
        }
        found
    }

    /// Sends a request about `app`'s repository to GitHub's API: `path` is
    /// what comes after the repository.
    pub(crate) async fn send(
        &self,
        app: &App,
        path: &str,
        token: Option<&GithubToken>,
        version: &str,
        body: Option<serde_json::Value>,
    ) -> anyhow::Result<reqwest::Response> {
        let url = format!("{}/repos/{}/{path}", self.api, app.repo);
        send(&self.http, &url, token, version, body).await
    }

    /// The token to read `app`'s commits and releases with outside the usual
    /// checks. A public repository is read with the build token, if there is
    /// one: any token reads those, and may ask far more often than none.
    fn reader(&self, app: &App) -> anyhow::Result<Option<GithubToken>> {
        match app.private {
            true => self.token_for(app),
            false => Ok(self.tokens.as_ref().and_then(|t| t.build())),
        }
    }

    /// What a build of main's newest commit is called, asked of GitHub.
    pub async fn newest_commit(&self, app: &App) -> anyhow::Result<String> {
        let token = self.reader(app)?;
        let main = fetch_main(&self.http, &self.api, app, token.as_ref()).await?;
        Ok(main.newest.tag)
    }

    /// `app`'s release with this tag, asked of GitHub and added to the ones
    /// the page lists; `None` when there's none that otto can install.
    pub async fn release(&self, app: &App, tag: &str) -> anyhow::Result<Option<Release>> {
        let token = self.reader(app)?;
        let path = format!("releases/tags/{tag}");
        let res = self
            .send(app, &path, token.as_ref(), API_VERSION, None)
            .await?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let release: GhRelease = answered(res, app, token.is_some())?
            .json()
            .await
            .context("reading GitHub's answer")?;
        let Some(release) = installable(&app.name, vec![release]).pop() else {
            return Ok(None);
        };
        let mut checks = self.checks.write().unwrap_or_else(|e| e.into_inner());
        let listed = &mut checks.entry(app.name.clone()).or_default().releases;
        if listed.iter().all(|r| r.tag != release.tag) {
            listed.push(release.clone());
            listed.sort_by(|a, b| b.published_at.cmp(&a.published_at));
            listed.truncate(KEEP);
        }
        Ok(Some(release))
    }

    /// The app's releases and, for a site the server builds, main's newest
    /// commits.
    async fn read(
        &self,
        app: &App,
    ) -> (anyhow::Result<Vec<Release>>, anyhow::Result<Option<Main>>) {
        let token = match self.token_for(app) {
            Ok(token) => token,
            Err(e) => return (Err(e), Ok(None)),
        };
        let releases = fetch(&self.http, &self.api, app, token.as_ref()).await;
        let main = match app.can_build && releases.is_ok() {
            true => fetch_main(&self.http, &self.api, app, token.as_ref())
                .await
                .map(Some),
            false => Ok(None),
        };
        (releases, main)
    }

    /// Checks every app now, then again as often as the settings say, for as
    /// long as otto runs. A new setting counts from the last check.
    pub fn spawn_poller(&self, apps: Apps, settings: SettingsStore) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut changes = settings.watch();
            loop {
                let last = Instant::now();
                for app in apps.all() {
                    this.check(&app).await;
                }
                next_check(last, &mut changes).await;
            }
        });
    }
}

/// Waits until it's time to check again after `last`, as the settings say
/// by then.
async fn next_check(last: Instant, settings: &mut watch::Receiver<Settings>) {
    loop {
        let every = Duration::from_secs(settings.borrow_and_update().check_minutes * 60);
        tokio::select! {
            () = tokio::time::sleep_until(last + every) => return,
            // Never an error: the poller holds the settings too.
            _ = settings.changed() => {}
        }
    }
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    #[serde(default)]
    draft: bool,
    published_at: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
}

async fn fetch(
    http: &reqwest::Client,
    api: &str,
    app: &App,
    token: Option<&GithubToken>,
) -> anyhow::Result<Vec<Release>> {
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let batch = fetch_page(http, api, app, token, page).await?;
        let last = batch.len() < PER_PAGE;
        all.extend(batch);
        if last {
            break;
        }
        if page == MAX_PAGES {
            tracing::warn!(
                app = app.name,
                pages = MAX_PAGES,
                "read the most pages otto reads; older releases were left out"
            );
        }
    }
    Ok(installable(&app.name, all))
}

/// One page of the app's releases, in GitHub's order.
async fn fetch_page(
    http: &reqwest::Client,
    api: &str,
    app: &App,
    token: Option<&GithubToken>,
    page: usize,
) -> anyhow::Result<Vec<GhRelease>> {
    let url = format!(
        "{api}/repos/{}/releases?per_page={PER_PAGE}&page={page}",
        app.repo
    );
    let res = ask(http, &url, app, token).await?;
    res.json().await.context("reading GitHub's answer")
}

#[derive(Deserialize)]
struct GhCommit {
    sha: String,
    commit: GhCommitText,
}

#[derive(Deserialize)]
struct GhCommitText {
    message: String,
    committer: Option<GhCommitter>,
}

#[derive(Deserialize)]
struct GhCommitter {
    date: Option<String>,
}

/// The newest commits on the app's main branch.
async fn fetch_main(
    http: &reqwest::Client,
    api: &str,
    app: &App,
    token: Option<&GithubToken>,
) -> anyhow::Result<Main> {
    let url = format!(
        "{api}/repos/{}/commits?sha=main&per_page={COMMITS}",
        app.repo
    );
    let res = ask(http, &url, app, token).await?;
    let all: Vec<GhCommit> = res.json().await.context("reading GitHub's answer")?;
    let newest = all
        .first()
        .filter(|c| c.sha.len() == 40 && is_release_tag(&format!("main-{}", c.sha)))
        .with_context(|| format!("GitHub didn't say what {}'s newest commit is", app.repo))?;
    Ok(Main {
        newest: Commit {
            tag: format!("main-{}", &newest.sha[..7]),
            title: commit_title(&newest.commit.message),
            committed_at: newest
                .commit
                .committer
                .as_ref()
                .and_then(|c| c.date.clone()),
        },
        hashes: all.into_iter().map(|c| c.sha).collect(),
    })
}

/// A commit's subject. GitHub's merge commits say only which pull request
/// went in there, and that one's title under it.
fn commit_title(message: &str) -> String {
    let mut lines = message.lines().map(str::trim).filter(|l| !l.is_empty());
    let subject = lines.next().unwrap_or_default();
    let title = match subject.starts_with("Merge pull request #") {
        true => lines.next().unwrap_or(subject),
        false => subject,
    };
    title.chars().take(200).collect()
}

/// Asks GitHub's API about `app`, and says in words for the page what went
/// wrong if it won't answer.
async fn ask(
    http: &reqwest::Client,
    url: &str,
    app: &App,
    token: Option<&GithubToken>,
) -> anyhow::Result<reqwest::Response> {
    let res = send(http, url, token, API_VERSION, None).await?;
    answered(res, app, token.is_some())
}

/// Sends one request to GitHub's API: a GET, or a POST when it has a body.
async fn send(
    http: &reqwest::Client,
    url: &str,
    token: Option<&GithubToken>,
    version: &str,
    body: Option<serde_json::Value>,
) -> anyhow::Result<reqwest::Response> {
    let mut req = match body {
        Some(body) => http.post(url).json(&body),
        None => http.get(url),
    };
    if let Some(token) = token {
        req = req.header(reqwest::header::AUTHORIZATION, token.header());
    }
    req.header("accept", "application/vnd.github+json")
        .header("x-github-api-version", version)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("couldn't reach GitHub")
}

/// GitHub's answer about `app`, or in words what it didn't like.
pub(crate) fn answered(
    res: reqwest::Response,
    app: &App,
    token: bool,
) -> anyhow::Result<reqwest::Response> {
    let status = res.status();
    if token && status == reqwest::StatusCode::UNAUTHORIZED {
        anyhow::bail!("GitHub doesn't accept the token; it may have expired. Make a new one");
    }
    if token && status == reqwest::StatusCode::NOT_FOUND {
        anyhow::bail!(
            "the token can't read {}; give it that repository, with Contents set to Read-only",
            app.repo
        );
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        anyhow::bail!("GitHub has no public repository {}", app.repo);
    }
    let says = |header: &str| res.headers().get(header).map(|v| v.as_bytes().to_owned());
    let too_often =
        says("retry-after").is_some() || says("x-ratelimit-remaining").is_some_and(|n| n == b"0");
    if token && status == reqwest::StatusCode::FORBIDDEN && !too_often {
        anyhow::bail!(
            "the token isn't allowed to do that in {}; give it that repository and the \
             permission otto asks for",
            app.repo
        );
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        anyhow::bail!("GitHub turned otto away for asking too often; it will try again later");
    }
    if !status.is_success() {
        anyhow::bail!("GitHub answered {status}");
    }
    Ok(res)
}

/// The releases otto can install: published, tagged `main-<hash>`, with the
/// app's binary or, for a static site, its archive attached, and that file's
/// checksum. Newest first by publish date, whatever order GitHub listed them
/// in.
fn installable(app: &str, all: Vec<GhRelease>) -> Vec<Release> {
    let has_with_checksum = |r: &GhRelease, file: &str| {
        let has = |n: &str| r.assets.iter().any(|a| a.name == n);
        has(file) && has(&format!("{file}.sha256"))
    };
    let binary = asset_name(app);
    let archive = site_asset_name(app);
    let mut ok: Vec<GhRelease> = all
        .into_iter()
        .filter(|r| !r.draft && is_release_tag(&r.tag_name))
        .filter(|r| has_with_checksum(r, &binary) || has_with_checksum(r, &archive))
        .collect();
    // GitHub writes every time in UTC with a Z, so the text sorts as the
    // time does. A release with no date goes last.
    ok.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    ok.into_iter()
        .take(KEEP)
        .map(|r| Release {
            site: !has_with_checksum(&r, &binary),
            title: r
                .name
                .map(|n| n.trim().chars().take(200).collect::<String>())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| r.tag_name.clone()),
            tag: r.tag_name,
            published_at: r.published_at,
            url: r.html_url,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::settings::Change;
    use crate::testutil::FakeGithub;

    fn gh(json: serde_json::Value) -> Vec<GhRelease> {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn keeps_only_what_otto_can_install() {
        let assets = serde_json::json!([
            {"name": "slate-x86_64-linux-musl"},
            {"name": "slate-x86_64-linux-musl.sha256"}
        ]);
        let all = gh(serde_json::json!([
            {"tag_name": "main-aaaaaaa", "name": "Newest", "draft": false,
             "published_at": "2026-12-17T10:00:00Z", "html_url": "https://x/1", "assets": assets},
            {"tag_name": "main-bbbbbbb", "name": "A draft", "draft": true,
             "html_url": "https://x/2", "assets": assets},
            {"tag_name": "cli-v0.1.0", "name": "The CLI", "html_url": "https://x/3", "assets": assets},
            {"tag_name": "main-ccccccc", "name": "No checksum", "html_url": "https://x/4",
             "assets": [{"name": "slate-x86_64-linux-musl"}]},
            {"tag_name": "main-ddddddd", "name": " ", "html_url": "https://x/5", "assets": assets}
        ]));
        let got = installable("slate", all);
        let tags: Vec<_> = got.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["main-aaaaaaa", "main-ddddddd"]);
        assert_eq!(got[0].title, "Newest");
        assert!(!got[0].site);
        assert_eq!(
            got[1].title, "main-ddddddd",
            "a blank name falls back to the tag"
        );
    }

    #[test]
    fn lists_a_static_sites_archives() {
        let all = gh(serde_json::json!([
            {"tag_name": "main-aaaaaaa", "html_url": "https://x/1", "assets": [
                {"name": "website.tar.gz"}, {"name": "website.tar.gz.sha256"}]},
            {"tag_name": "main-bbbbbbb", "html_url": "https://x/2", "assets": [
                {"name": "website.tar.gz"}]},
            {"tag_name": "main-ccccccc", "html_url": "https://x/3", "assets": [
                {"name": "slate.tar.gz"}, {"name": "slate.tar.gz.sha256"}]}
        ]));
        let got = installable("website", all);
        assert_eq!(got.len(), 1, "only the one with its archive and checksum");
        assert_eq!(got[0].tag, "main-aaaaaaa");
        assert!(got[0].site);
    }

    #[test]
    fn newest_first_by_publish_date_whatever_githubs_order() {
        let assets = serde_json::json!([
            {"name": "slate-x86_64-linux-musl"},
            {"name": "slate-x86_64-linux-musl.sha256"}
        ]);
        // As GitHub lists them: by tag name, last first.
        let all = gh(serde_json::json!([
            {"tag_name": "main-ff6cae1", "published_at": "2026-12-21T00:21:33Z",
             "html_url": "https://x/1", "assets": assets},
            {"tag_name": "main-f9f3fbc", "published_at": "2026-12-21T05:22:31Z",
             "html_url": "https://x/2", "assets": assets},
            {"tag_name": "main-aaaaaaa", "html_url": "https://x/3", "assets": assets},
            {"tag_name": "main-6910134", "published_at": "2026-12-21T05:48:09Z",
             "html_url": "https://x/4", "assets": assets}
        ]));
        let tags: Vec<_> = installable("slate", all)
            .into_iter()
            .map(|r| r.tag)
            .collect();
        assert_eq!(
            tags,
            [
                "main-6910134",
                "main-f9f3fbc",
                "main-ff6cae1",
                "main-aaaaaaa"
            ],
            "newest first, and a release with no date last"
        );
    }

    #[tokio::test]
    async fn reads_a_private_app_with_the_token_and_no_other_app() {
        const TOKEN: &str = "github_pat_0123456789";
        let app = |name: &str| App {
            private: name == "website",
            ..App::new(name, &format!("Nikhil-Paleti/{name}"))
        };
        let gh = FakeGithub::start().await;
        gh.set_releases("Nikhil-Paleti/website", &["main-aaaaaaa"]);
        gh.set_releases("Nikhil-Paleti/slate", &["main-bbbbbbb"]);
        gh.make_private("Nikhil-Paleti/website", TOKEN);
        let dir = tempfile::tempdir().unwrap();
        let private = ["website".to_owned()].into();
        let tokens = Tokens::open(&dir.path().join("github-token"), private);
        let releases = Releases::new(reqwest::Client::new(), &gh.url).with_tokens(tokens.clone());

        let c = releases.check(&app("website")).await;
        assert!(c.error.unwrap().contains("needs a GitHub token"));

        let save = |token| {
            tokens
                .save("website", GithubToken::new(token).unwrap())
                .unwrap()
        };
        save("github_pat_expired0000");
        let error = releases.check(&app("website")).await.error.unwrap();
        assert!(error.contains("may have expired"), "{error}");
        assert!(!error.contains("github_pat"), "{error}");

        save(TOKEN);
        assert_eq!(releases.check(&app("website")).await.releases.len(), 1);
        // The fake refuses a token sent to a public repository.
        assert_eq!(releases.check(&app("slate")).await.releases.len(), 1);
    }

    #[tokio::test]
    async fn without_the_build_token_looks_for_a_workflow_once_an_hour() {
        const TOKEN: &str = "github_pat_0123456789";
        let gh = FakeGithub::start().await;
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(&dir.path().join("github-token"), Default::default());
        let releases = Releases::new(reqwest::Client::new(), &gh.url).with_tokens(tokens.clone());
        let slate = App::new("slate", "Nikhil-Paleti/slate");
        assert!(!releases.check(&slate).await.has_workflow);
        gh.add_workflow("Nikhil-Paleti/slate", TOKEN);
        assert!(!releases.check(&slate).await.has_workflow, "not asked");

        tokens.save_build(GithubToken::new(TOKEN).unwrap()).unwrap();
        assert!(releases.check(&slate).await.has_workflow);
        tokens.remove_build().unwrap();
        assert!(releases.check(&slate).await.has_workflow, "remembered");

        let mut site = App::new("site", "Nikhil-Paleti/slate");
        site.can_build = true;
        assert!(!releases.check(&site).await.has_workflow, "built here");
    }

    #[tokio::test]
    async fn a_shorter_time_between_checks_counts_from_the_last_one() {
        let start = Settings {
            check_minutes: 60,
            ..Default::default()
        };
        let settings = SettingsStore::open(Db::open_in_memory().unwrap(), start)
            .await
            .unwrap();
        let ten_minutes_ago = Instant::now() - Duration::from_secs(600);
        let soon = async || {
            let mut changes = settings.watch();
            let next = next_check(ten_minutes_ago, &mut changes);
            tokio::time::timeout(Duration::from_millis(100), next).await
        };
        assert!(soon().await.is_err(), "not for 50 minutes");
        let change = Change::from_json(serde_json::json!({"check_minutes": 5}));
        let (waited, changed) = tokio::join!(soon(), settings.change(change));
        changed.unwrap();
        assert!(waited.is_ok(), "due since it became 5");
    }

    #[tokio::test]
    async fn reads_every_page_to_find_the_newest() {
        let gh = FakeGithub::start().await;
        let releases = Releases::new(reqwest::Client::new(), &gh.url);
        let slate = App::new("slate", "Nikhil-Paleti/slate");
        // 150 releases, newest first. GitHub lists by tag name, so the
        // newest few, with the lowest tags, are on the second page.
        let tags: Vec<String> = (0..150).map(|n| format!("main-{n:07x}")).collect();
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        gh.set_releases("Nikhil-Paleti/slate", &tags);
        let c = releases.check(&slate).await;
        assert!(c.error.is_none());
        let got: Vec<_> = c.releases.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(got, tags[..KEEP]);
    }

    #[tokio::test]
    async fn remembers_the_last_good_answer_when_a_check_fails() {
        let gh = FakeGithub::start().await;
        let releases = Releases::new(reqwest::Client::new(), &gh.url);
        let slate = App::new("slate", "Nikhil-Paleti/slate");
        assert!(releases.get("slate").checked_at.is_none());
        gh.set_releases("Nikhil-Paleti/slate", &["main-aaaaaaa", "main-bbbbbbb"]);
        let c = releases.check(&slate).await;
        assert_eq!(c.releases.len(), 2);
        assert!(c.error.is_none());

        gh.fail("Nikhil-Paleti/slate");
        let c = releases.check(&slate).await;
        assert_eq!(c.releases.len(), 2, "kept");
        assert!(c.error.unwrap().contains("public repository"));
        assert_eq!(releases.get("slate").releases[0].tag, "main-aaaaaaa");
    }

    #[tokio::test]
    async fn reads_mains_newest_commits_for_a_site_the_server_builds() {
        let gh = FakeGithub::start().await;
        let releases = Releases::new(reqwest::Client::new(), &gh.url);
        let hash = |c: &str| c.repeat(40);
        gh.set_releases("Nikhil-Paleti/site", &[]);
        gh.set_commits(
            "Nikhil-Paleti/site",
            &[
                (
                    &hash("c"),
                    "Merge pull request #7 from Nikhil-Paleti/x\n\nA new photo",
                ),
                (&hash("b"), "Fix a link\n\nIt was broken."),
                (&hash("a"), "Start"),
            ],
        );
        let mut site = App::new("site", "Nikhil-Paleti/site");
        assert!(releases.check(&site).await.main.is_none(), "not built here");

        site.can_build = true;
        let main = releases.check(&site).await.main.unwrap();
        assert_eq!(main.newest.tag, "main-ccccccc");
        assert_eq!(main.newest.title, "A new photo");
        assert_eq!(
            main.newest.committed_at.as_deref(),
            Some("2026-12-17T12:00:00Z")
        );
        assert_eq!(main.place("main-ccccccc"), Place::Newest);
        assert_eq!(main.place("main-aaaaaaa"), Place::Older);
        assert_eq!(main.place(&format!("main-{}", hash("b"))), Place::Older);
        assert_eq!(main.place("main-ddddddd"), Place::Unknown);

        // Releases still come in when only the commits can't be read.
        gh.set_releases("Nikhil-Paleti/site", &["main-aaaaaaa"]);
        gh.set_commits("Nikhil-Paleti/site", &[]);
        let check = releases.check(&site).await;
        assert_eq!(check.releases.len(), 1);
        assert!(check.error.unwrap().contains("newest commit"));

        // Kept when a later check fails.
        gh.fail("Nikhil-Paleti/site");
        let check = releases.check(&site).await;
        assert!(check.error.is_some());
        assert_eq!(check.main.unwrap().newest.title, "A new photo");
    }

    #[test]
    fn a_commit_goes_by_its_subject() {
        for (message, title) in [
            ("Fix a link", "Fix a link"),
            ("Fix a link\n\nMore words", "Fix a link"),
            (
                "Merge pull request #7 from a/b\n\nA new photo",
                "A new photo",
            ),
            (
                "Merge pull request #7 from a/b",
                "Merge pull request #7 from a/b",
            ),
            ("", ""),
        ] {
            assert_eq!(commit_title(message), title);
        }
    }
}
