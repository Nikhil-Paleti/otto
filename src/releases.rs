//! What GitHub has released for each app. otto asks GitHub's API for the
//! newest releases every few minutes (and when you press Refresh), keeps
//! only the ones it can install, and remembers the answer in memory.
//!
//! Only public repositories: otto sends no token. GitHub lets a server ask
//! 60 times an hour without one, and two apps every ten minutes is 12.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::apps::{App, Apps, asset_name, is_release_tag};

/// GitHub's API, unless a test points otto elsewhere.
pub const GITHUB_API: &str = "https://api.github.com";

/// How many releases otto keeps per app: enough to roll back a few.
const KEEP: usize = 20;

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
}

/// The last answer about one app.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Check {
    /// Newest first. Kept from the last good answer when a check fails.
    pub releases: Vec<Release>,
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
}

impl Releases {
    pub fn new(http: reqwest::Client, api: &str) -> Self {
        Self {
            http,
            api: api.trim_end_matches('/').into(),
            checks: Arc::default(),
        }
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

    /// Asks GitHub now and remembers the answer.
    pub async fn check(&self, app: &App) -> Check {
        let result = fetch(&self.http, &self.api, app).await;
        let mut checks = self.checks.write().unwrap_or_else(|e| e.into_inner());
        let check = checks.entry(app.name.clone()).or_default();
        check.checked_at = Some(crate::now_ms());
        match result {
            Ok(releases) => {
                check.releases = releases;
                check.error = None;
            }
            Err(e) => {
                tracing::warn!(
                    app = app.name,
                    error = format!("{e:#}"),
                    "release check failed"
                );
                check.error = Some(format!("{e:#}"));
            }
        }
        check.clone()
    }

    /// Checks every app now, then again every `every`, for as long as otto runs.
    pub fn spawn_poller(&self, apps: Apps, every: Duration) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                for app in &apps.0 {
                    this.check(app).await;
                }
            }
        });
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

async fn fetch(http: &reqwest::Client, api: &str, app: &App) -> anyhow::Result<Vec<Release>> {
    let url = format!("{api}/repos/{}/releases?per_page=50", app.repo);
    let res = http
        .get(&url)
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("couldn't reach GitHub")?;
    let status = res.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        anyhow::bail!("GitHub has no public repository {}", app.repo);
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        anyhow::bail!("GitHub turned otto away for asking too often; it will try again later");
    }
    if !status.is_success() {
        anyhow::bail!("GitHub answered {status}");
    }
    let all: Vec<GhRelease> = res.json().await.context("reading GitHub's answer")?;
    Ok(installable(&app.name, all))
}

/// The releases otto can install: published, tagged `main-<hash>`, with the
/// binary and its checksum attached. Newest first, as GitHub lists them.
fn installable(app: &str, all: Vec<GhRelease>) -> Vec<Release> {
    let binary = asset_name(app);
    let checksum = format!("{binary}.sha256");
    all.into_iter()
        .filter(|r| !r.draft && is_release_tag(&r.tag_name))
        .filter(|r| {
            let has = |n: &str| r.assets.iter().any(|a| a.name == n);
            has(&binary) && has(&checksum)
        })
        .take(KEEP)
        .map(|r| Release {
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
        assert_eq!(
            got[1].title, "main-ddddddd",
            "a blank name falls back to the tag"
        );
    }

    #[tokio::test]
    async fn remembers_the_last_good_answer_when_a_check_fails() {
        let gh = FakeGithub::start().await;
        let releases = Releases::new(reqwest::Client::new(), &gh.url);
        let slate = App {
            name: "slate".into(),
            repo: "Nikhil-Paleti/slate".into(),
        };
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
}
