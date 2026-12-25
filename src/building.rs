//! Building an app on GitHub and deploying what comes out.
//!
//! A press of Build and deploy starts the repository's Release workflow on
//! main, with the owner's build token. otto then follows that run until it
//! has published its release, and installs the release as any other deploy
//! does. A run that fails or is cancelled changes nothing on the server.
//!
//! All of it is one deploy (src/deploy.rs), from the press to the health
//! check. While GitHub builds, its status is `building`, it says in its log
//! what GitHub does, and it doesn't keep other apps from being deployed. The
//! run's id is in the database, so otto follows it again after a restart.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::apps::{App, Apps, is_release_tag};
use crate::deploy::{Deployer, Kind};
use crate::error::{ApiError, ApiResult};
use crate::now_ms;
use crate::releases::{Releases, WORKFLOW};
use crate::token::GithubToken;

/// The version of GitHub's API these requests are written for: the first one
/// where starting a workflow always answers with the run it started.
const API_VERSION: &str = "2026-03-10";
/// How long otto follows a run, waiting for a machine on GitHub included.
const LONGEST: Duration = Duration::from_secs(60 * 60);
/// How many looks in a row may go wrong before otto gives up: five minutes.
const MOST_FAILURES: u32 = 60;

/// Starts builds on GitHub and follows them.
#[derive(Clone)]
pub struct Builds {
    releases: Releases,
    deployer: Deployer,
    /// Held while a build is started, so two presses can't start two.
    starting: Arc<tokio::sync::Mutex<()>>,
    /// How often otto looks at a run.
    poll: Duration,
}

/// How a run stands.
enum Look {
    Building,
    /// Its release, by tag, is there to install.
    Published(String),
    /// Why there won't be one.
    Failed(String),
}

/// One job of a run.
#[derive(Deserialize)]
struct Job {
    name: String,
    status: String,
    conclusion: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    conclusion: Option<String>,
}

impl Job {
    /// What to say about it; nothing before it starts, or when it had nothing
    /// to do.
    fn line(&self) -> Option<String> {
        let short = |s: &str| s.chars().take(100).collect::<String>();
        // A job of the checks is called "ci / check" there.
        let name = short(self.name.rsplit(" / ").next().unwrap_or_default());
        Some(match (self.status.as_str(), self.conclusion.as_deref()) {
            ("in_progress", _) => format!("{name} started"),
            (_, None | Some("skipped")) => return None,
            (_, Some("success")) => format!("{name} passed"),
            (_, Some("cancelled")) => format!("{name} was cancelled"),
            _ => {
                let mut steps = self.steps.iter();
                match steps.find(|s| s.conclusion.as_deref() == Some("failure")) {
                    Some(step) => format!("{name} failed at \"{}\"", short(&step.name)),
                    None => format!("{name} failed"),
                }
            }
        })
    }
}

/// A build's part of its deploy's log, where nothing is said twice.
struct Log<'a> {
    deployer: &'a Deployer,
    id: i64,
    said: HashSet<String>,
}

impl Log<'_> {
    async fn say(&mut self, text: &str) {
        if self.said.insert(text.to_owned()) {
            self.deployer.say_next(self.id, text).await;
        }
    }
}

impl Builds {
    pub fn new(releases: Releases, deployer: Deployer) -> Self {
        Self {
            releases,
            deployer,
            starting: Arc::default(),
            poll: Duration::from_secs(5),
        }
    }

    /// Looks at a run this often (tests look often).
    #[cfg(test)]
    pub(crate) fn poll_every(mut self, every: Duration) -> Self {
        self.poll = every;
        self
    }

    /// Puts main's newest commit live: from its release if there is one, and
    /// otherwise by having GitHub build it first. Returns the deploy's id.
    pub async fn start(&self, app: &App, user: &str) -> ApiResult<i64> {
        let refused = |e: anyhow::Error| ApiError::BadRequest(format!("{e:#}"));
        let _held = self.starting.lock().await;
        self.deployer.free_of_builds(&app.name).await?;
        let token = self.token().map_err(refused)?;
        let newest = self.releases.newest_commit(app).await.map_err(refused)?;
        if self.deployer.current(&app.name).as_deref() == Some(&newest) {
            return Err(ApiError::Conflict(format!(
                "{} already runs main's newest commit, {newest}",
                app.shown_name
            )));
        }
        let release = self.releases.release(app, &newest).await;
        if release.map_err(refused)?.is_some() {
            let kind = Kind::Deploy;
            return self.deployer.start(&app.name, &newest, kind, user).await;
        }

        #[derive(Deserialize)]
        struct Dispatched {
            workflow_run_id: i64,
            html_url: String,
        }
        let path = format!("workflows/{WORKFLOW}/dispatches");
        let run: Dispatched = self
            .github(app, &token, &path, Some(json!({ "ref": "main" })))
            .await
            .map_err(refused)?;
        let (id, started_at) = self
            .deployer
            .start_build(&app.name, &newest, run.workflow_run_id, &run.html_url, user)
            .await?;
        self.spawn_watch(app.clone(), id, run.workflow_run_id, started_at);
        Ok(id)
    }

    /// Follows the builds again that were under way when otto last stopped.
    /// Returns how many.
    pub async fn resume(&self, apps: &Apps) -> anyhow::Result<usize> {
        let builds = self.deployer.builds().await?;
        let count = builds.len();
        for (deploy, run) in builds {
            match apps.get(&deploy.app) {
                Some(app) => self.spawn_watch(app, deploy.id, run, deploy.started_at),
                None => {
                    let why = format!("otto doesn't deploy {} any more", deploy.app);
                    self.deployer.build_failed(deploy.id, &why).await;
                }
            }
        }
        Ok(count)
    }

    fn token(&self) -> anyhow::Result<GithubToken> {
        let token = self.releases.tokens().and_then(|t| t.build());
        token.context("otto has no build token; save one in Settings, under GitHub")
    }

    /// Follows a run in the background, then installs what it published.
    fn spawn_watch(&self, app: App, id: i64, run: i64, started_at: i64) {
        let this = self.clone();
        tokio::spawn(async move {
            match this.watch(&app, id, run, started_at).await {
                Ok(release) => this.deployer.install_build(id, &app.name, &release).await,
                Err(why) => this.deployer.build_failed(id, &why).await,
            }
        });
    }

    /// Follows a run until its release is out and returns the release's tag,
    /// or says why there won't be one.
    async fn watch(&self, app: &App, id: i64, run: i64, started_at: i64) -> Result<String, String> {
        // After a restart, what it said before isn't said again.
        let mut log = Log {
            deployer: &self.deployer,
            id,
            said: self.deployer.said(id).await,
        };
        let mut failures = 0;
        loop {
            match self.look(app, id, run, &mut log).await {
                Ok(Look::Published(release)) => return Ok(release),
                Ok(Look::Failed(why)) => return Err(why),
                Ok(Look::Building) => failures = 0,
                Err(e) => {
                    failures += 1;
                    if failures >= MOST_FAILURES {
                        return Err(format!("otto stopped following the build: {e:#}"));
                    }
                }
            }
            if now_ms() >= started_at.saturating_add(LONGEST.as_millis() as i64) {
                let minutes = LONGEST.as_secs() / 60;
                return Err(format!(
                    "otto stopped waiting for the build after {minutes} minutes"
                ));
            }
            tokio::time::sleep(self.poll).await;
        }
    }

    /// Looks at a run once and writes down what's new.
    async fn look(&self, app: &App, id: i64, run: i64, log: &mut Log<'_>) -> anyhow::Result<Look> {
        #[derive(Deserialize)]
        struct Run {
            status: String,
            conclusion: Option<String>,
            head_sha: String,
        }
        #[derive(Deserialize)]
        struct Jobs {
            jobs: Vec<Job>,
        }
        let token = self.token()?;
        let got: Run = self
            .github(app, &token, &format!("runs/{run}"), None)
            .await?;
        // Main can have moved on between otto's look at it and the start.
        let tag = format!("main-{}", got.head_sha.get(..7).unwrap_or_default());
        if !is_release_tag(&tag) {
            bail!("GitHub didn't say which commit it builds");
        }
        log.say(&format!("==> Building {tag} on GitHub")).await;
        self.deployer.set_release(id, &tag).await?;

        let path = format!("runs/{run}/jobs?per_page=100");
        let jobs: Jobs = self.github(app, &token, &path, None).await?;
        for line in jobs.jobs.iter().filter_map(Job::line) {
            log.say(&line).await;
        }
        if got.status != "completed" {
            return Ok(Look::Building);
        }
        match got.conclusion.as_deref() {
            Some("success") => {}
            Some("cancelled") => {
                return Ok(Look::Failed("The build was cancelled on GitHub".into()));
            }
            Some("failure") => return Ok(Look::Failed("The build failed on GitHub".into())),
            other => {
                let other = other.unwrap_or("no result").replace('_', " ");
                return Ok(Look::Failed(format!("The build ended on GitHub: {other}")));
            }
        }
        // It can take GitHub a moment to list what it just published.
        let release = self.releases.release(app, &tag).await?;
        release.with_context(|| {
            format!("GitHub built {tag}, but has no release of it that otto can install")
        })?;
        log.say(&format!("GitHub published {tag}")).await;
        Ok(Look::Published(tag))
    }

    /// Asks GitHub's Actions API about `app`'s repository, or, with a body,
    /// has it do something.
    async fn github<T: DeserializeOwned>(
        &self,
        app: &App,
        token: &GithubToken,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> anyhow::Result<T> {
        let path = format!("actions/{path}");
        let res = self
            .releases
            .send(app, &path, Some(token), API_VERSION, body)
            .await?;
        let status = res.status();
        // GitHub says 404, too, for what a token may not see or do.
        if status == reqwest::StatusCode::NOT_FOUND {
            bail!(
                "the build token can't start builds in {}; give it that repository, with \
                 Actions set to Read and write",
                app.repo
            );
        }
        if status == reqwest::StatusCode::UNPROCESSABLE_ENTITY {
            #[derive(Deserialize)]
            struct Said {
                message: String,
            }
            let said: Said = res.json().await.context("reading GitHub's answer")?;
            let said: String = said.message.chars().take(200).collect();
            bail!("GitHub didn't start the build: {said}");
        }
        let res = crate::releases::answered(res, app, true)?;
        res.json().await.context("reading GitHub's answer")
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::{TestApp, wait_for_end};
    use axum::http::{Method, StatusCode};
    use serde_json::{Value, json};
    use std::time::Duration;

    const TOKEN: &str = "github_pat_0123456789";
    const SLATE: &str = "Nikhil-Paleti/slate";
    const OLD: &str = "main-d89888c";
    const NEW: &str = "main-abcdef1";

    /// slate runs a release from before main's newest commit, and otto has
    /// the build token.
    async fn ready() -> TestApp {
        let app = TestApp::new().await;
        app.github.add_workflow(SLATE, TOKEN);
        app.github.set_releases(SLATE, &[OLD]);
        let newest = "abcdef1".repeat(6)[..40].to_owned();
        app.github.set_commits(SLATE, &[(&newest, "Fold the menu")]);
        app.set_current("slate", OLD);
        let body = Some(json!({ "token": TOKEN }));
        app.request_with(Method::PUT, "/api/build-token", body, &[])
            .await;
        app
    }

    async fn press(app: &TestApp) -> (StatusCode, Value) {
        app.post("/api/apps/slate/build", None).await
    }

    async fn deploy(app: &TestApp, name: &str, release: &str) -> (StatusCode, Value) {
        let path = format!("/api/apps/{name}/deploy");
        app.post(&path, Some(json!({ "release": release }))).await
    }

    fn texts(deploy: &Value) -> Vec<&str> {
        let lines = deploy["lines"].as_array().unwrap();
        lines.iter().map(|l| l["text"].as_str().unwrap()).collect()
    }

    /// Waits until the deploy's log has this line.
    async fn wait_for_line(app: &TestApp, id: i64, line: &str) -> Value {
        for _ in 0..200 {
            let got = app.get(&format!("/api/deploys/{id}")).await.1;
            if texts(&got).contains(&line) {
                return got;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never said {line:?}");
    }

    async fn runs(app: &TestApp) -> Value {
        app.get("/api/apps").await.1[0]["current"].clone()
    }

    #[tokio::test]
    async fn builds_on_github_and_installs_the_release() {
        let app = ready().await;
        let (code, body) = press(&app).await;
        assert_eq!(
            (code, &body["kind"]),
            (StatusCode::ACCEPTED, &json!("deploy")),
            "{body}"
        );
        let id = body["id"].as_i64().unwrap();
        let got = wait_for_line(&app, id, "==> Building main-abcdef1 on GitHub").await;
        let d = &got["deploy"];
        assert_eq!(
            (&d["status"], &d["release"]),
            (&json!("building"), &json!(NEW))
        );
        assert_eq!(
            d["build_url"],
            "https://github.com/Nikhil-Paleti/slate/actions/runs/1000"
        );

        // Meanwhile slate waits for its build, and kite doesn't.
        assert_eq!(press(&app).await.0, StatusCode::CONFLICT);
        assert_eq!(deploy(&app, "slate", OLD).await.0, StatusCode::CONFLICT);
        app.github
            .set_releases("Nikhil-Paleti/kite", &["main-1234567"]);
        let (code, kite) = deploy(&app, "kite", "main-1234567").await;
        assert_eq!(code, StatusCode::ACCEPTED, "{kite}");
        app.wait_for_end(kite["id"].as_i64().unwrap()).await;

        app.github.set_build(
            "running",
            json!([
                {"name": "look", "status": "completed", "conclusion": "success"},
                {"name": "ci / check", "status": "in_progress", "conclusion": null},
                {"name": "ci / web", "status": "queued", "conclusion": null},
            ]),
        );
        wait_for_line(&app, id, "check started").await;
        assert_eq!(runs(&app).await, OLD, "nothing changes until it's built");

        // The run ends a moment before GitHub lists its release.
        app.github.set_build(
            "success",
            json!([{"name": "ci / check", "status": "completed", "conclusion": "success"}]),
        );
        wait_for_line(&app, id, "check passed").await;
        app.github.set_releases(SLATE, &[NEW, OLD]);
        let done = app.wait_for_end(id).await;
        assert_eq!(done["deploy"]["status"], "ok");
        assert_eq!(done["deploy"]["previous"], OLD);
        assert_eq!(
            texts(&done),
            [
                "==> Building main-abcdef1 on GitHub",
                "look passed",
                "check started",
                "check passed",
                "GitHub published main-abcdef1",
                "==> slate main-abcdef1",
                "done",
            ]
        );
        assert_eq!(done["lines"][5]["seq"], 1001);
        let apps = app.get("/api/apps").await.1;
        assert_eq!(
            (&apps[0]["current"], &apps[0]["latest"]["tag"]),
            (&json!(NEW), &json!(NEW))
        );
        assert_eq!(apps[0]["built_at"], json!(null), "a release like any other");
        assert_eq!(app.github.builds(), 1);
    }

    #[tokio::test]
    async fn a_build_that_fails_or_is_cancelled_changes_nothing_and_says_why() {
        let app = ready().await;
        let step = |name: &str, how: &str| json!({"name": name, "conclusion": how});
        let failed = json!([{
            "name": "ci / check", "status": "completed", "conclusion": "failure",
            "steps": [step("Set up job", "success"), step("Run cargo test", "failure")],
        }]);
        for (how, jobs, why) in [
            ("failure", failed, "The build failed on GitHub"),
            ("cancelled", json!([]), "The build was cancelled on GitHub"),
            (
                "timed_out",
                json!([]),
                "The build ended on GitHub: timed out",
            ),
        ] {
            let id = press(&app).await.1["id"].as_i64().unwrap();
            app.github.set_build(how, jobs);
            let done = app.wait_for_end(id).await;
            assert_eq!(done["deploy"]["status"], "build_failed");
            assert_eq!(texts(&done).last(), Some(&why));
            if how == "failure" {
                assert!(
                    texts(&done).contains(&"check failed at \"Run cargo test\""),
                    "{done}"
                );
            }
            assert_eq!(runs(&app).await, OLD);
        }
        assert_eq!(app.github.builds(), 3, "free for the next one each time");
    }

    #[tokio::test]
    async fn starts_no_build_it_doesnt_need() {
        let app = ready().await;
        app.github.set_releases(SLATE, &[NEW, OLD]);
        let (code, body) = press(&app).await;
        assert_eq!(code, StatusCode::ACCEPTED, "{body}");
        let done = app.wait_for_end(body["id"].as_i64().unwrap()).await;
        assert_eq!(
            (&done["deploy"]["status"], &done["deploy"]["release"]),
            (&json!("ok"), &json!(NEW))
        );
        assert_eq!(done["deploy"]["build_url"], json!(null));

        let (code, body) = press(&app).await;
        assert_eq!(code, StatusCode::CONFLICT);
        assert!(body.to_string().contains("already runs"), "{body}");
        assert_eq!(app.github.builds(), 0);
    }

    #[tokio::test]
    async fn says_whats_missing_when_it_cant_start_one() {
        let app = ready().await;
        // The token works, but not for slate.
        app.github.add_workflow("Nikhil-Paleti/kite", TOKEN);
        app.github.add_workflow(SLATE, "github_pat_another000");
        let (code, body) = press(&app).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(
            body.to_string().contains("Actions set to Read and write"),
            "{body}"
        );

        app.request_with(Method::DELETE, "/api/build-token", None, &[])
            .await;
        let (code, body) = press(&app).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(body.to_string().contains("no build token"), "{body}");
        assert_eq!(app.get("/api/deploys").await.1, json!([]));

        let (_, body) = app.post("/api/apps/kite/build", None).await;
        assert!(body.to_string().contains("no Release workflow"), "{body}");
    }

    #[tokio::test]
    async fn two_presses_at_once_start_one_build() {
        let app = ready().await;
        let (one, two) = tokio::join!(press(&app), press(&app));
        let mut codes = [one.0, two.0];
        codes.sort();
        assert_eq!(codes, [StatusCode::ACCEPTED, StatusCode::CONFLICT]);
        assert_eq!(app.github.builds(), 1);
    }

    #[tokio::test]
    async fn follows_a_build_again_after_a_restart() {
        let app = ready().await;
        let (deployer, builds) = (&app.state.deployer, &app.state.builds);
        // As a stopped otto leaves it: started, with one line said.
        let slate = app.state.apps.get("slate").unwrap();
        let token = builds.token().unwrap();
        let start = "workflows/release.yml/dispatches";
        let body = Some(json!({ "ref": "main" }));
        let run: Value = builds.github(&slate, &token, start, body).await.unwrap();
        let (run, url) = (run["workflow_run_id"].as_i64().unwrap(), "https://x");
        let (id, _) = deployer
            .start_build("slate", NEW, run, url, "n")
            .await
            .unwrap();
        deployer
            .say_next(id, "==> Building main-abcdef1 on GitHub")
            .await;

        assert_eq!(deployer.resume().await.unwrap(), (0, 0), "not an install");
        assert_eq!(builds.resume(&app.state.apps).await.unwrap(), 1);
        app.github.set_releases(SLATE, &[NEW, OLD]);
        app.github.set_build("success", json!([]));
        let (deploy, lines) = wait_for_end(deployer, id).await;
        assert_eq!(deploy.status, "ok");
        let texts: Vec<_> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "==> Building main-abcdef1 on GitHub",
                "GitHub published main-abcdef1",
                "==> slate main-abcdef1",
                "done",
            ],
            "nothing twice"
        );
        assert_eq!(builds.resume(&app.state.apps).await.unwrap(), 0);
    }
}
