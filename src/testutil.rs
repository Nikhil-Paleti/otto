//! Test helpers: an app with a fake GitHub and a fake install script.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::apps::Apps;
use crate::auth::{Auth, IdentityHeaders, ProxySecrets};
use crate::building::Builds;
use crate::db::Db;
use crate::deploy::{Deploy, Deployer, Line};
use crate::releases::Releases;
use crate::settings::{Settings, SettingsStore};
use crate::token::Tokens;
use crate::{AppState, app};

pub const OWNER: &str = "Nikhil";
pub const PROXY_SECRET: &str = "0123456789abcdef0123456789abcdef";

/// Each repository's release tags, newest first; `None` answers 404. The
/// fake lists them as GitHub does, by tag name, so not newest first.
type Repos = Arc<Mutex<HashMap<String, Option<Vec<String>>>>>;

/// The private repositories, and the token that reads each.
type Private = Arc<Mutex<HashMap<String, String>>>;

/// Each repository's commits on main, newest first: hash and message.
type Commits = Arc<Mutex<HashMap<String, Vec<(String, String)>>>>;

/// The repositories with a Release workflow, and the token that starts each.
type Workflows = Arc<Mutex<HashMap<String, String>>>;

/// The runs otto started, oldest first: the repository, the run and its jobs.
type Runs = Arc<Mutex<Vec<(String, Value, Value)>>>;

/// GitHub's releases API for a few repositories, on a local port.
#[derive(Clone)]
pub struct FakeGithub {
    pub url: String,
    repos: Repos,
    private: Private,
    commits: Commits,
    workflows: Workflows,
    runs: Runs,
}

impl FakeGithub {
    pub async fn start() -> Self {
        let repos: Repos = Arc::default();
        let private: Private = Arc::default();
        let commits: Commits = Arc::default();
        let c = commits.clone();
        let list = move |UrlPath((owner, repo)): UrlPath<(String, String)>| async move {
            let all = c.lock().unwrap().get(&format!("{owner}/{repo}")).cloned();
            let all = all.unwrap_or_default().into_iter().map(|(sha, message)| {
                let committer = json!({ "date": "2026-12-17T12:00:00Z" });
                json!({ "sha": sha, "commit": { "message": message, "committer": committer } })
            });
            axum::Json(Value::Array(all.collect()))
        };
        let workflows: Workflows = Arc::default();
        let w = workflows.clone();
        let workflow = move |UrlPath((owner, repo)): UrlPath<(String, String)>,
                             headers: HeaderMap| async move {
            // GitHub refuses a token it doesn't know, whatever it's asked.
            let known = |t: &str| w.lock().unwrap().values().any(|k| k == t);
            if headers
                .get("authorization")
                .is_some_and(|t| !known(t.to_str().unwrap()))
            {
                return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
            }
            match w.lock().unwrap().contains_key(&format!("{owner}/{repo}")) {
                true => (StatusCode::OK, axum::Json(json!({ "state": "active" }))),
                false => (StatusCode::NOT_FOUND, axum::Json(json!({}))),
            }
        };
        let runs: Runs = Arc::default();
        let router = Router::new()
            .route(
                "/repos/{owner}/{repo}/actions/workflows/release.yml",
                get(workflow),
            )
            .route("/repos/{owner}/{repo}/releases", get(releases))
            .route("/repos/{owner}/{repo}/releases/tags/{tag}", get(by_tag))
            .route("/repos/{owner}/{repo}/commits", get(list))
            .with_state((repos.clone(), private.clone()))
            .merge(actions(workflows.clone(), runs.clone(), commits.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            url,
            repos,
            private,
            commits,
            workflows,
            runs,
        }
    }

    /// How many builds otto has started.
    pub fn builds(&self) -> usize {
        self.runs.lock().unwrap().len()
    }

    /// How the newest build stands now: `running`, or how it ended.
    pub fn set_build(&self, now: &str, jobs: Value) {
        let mut runs = self.runs.lock().unwrap();
        let (_, run, its_jobs) = runs.last_mut().unwrap();
        (run["status"], run["conclusion"]) = match now {
            "running" => (json!("in_progress"), Value::Null),
            ended => (json!("completed"), json!(ended)),
        };
        *its_jobs = jobs;
    }

    /// The repository has a Release workflow, which `token` starts.
    pub fn add_workflow(&self, repo: &str, token: &str) {
        self.workflows
            .lock()
            .unwrap()
            .insert(repo.into(), format!("Bearer {token}"));
    }

    /// The repository's commits on main, newest first: hash and message.
    pub fn set_commits(&self, repo: &str, commits: &[(&str, &str)]) {
        let commits = commits.iter().map(|(c, m)| (c.to_string(), m.to_string()));
        self.commits
            .lock()
            .unwrap()
            .insert(repo.into(), commits.collect());
    }

    /// Only `token` reads the repository from now on.
    pub fn make_private(&self, repo: &str, token: &str) {
        self.private
            .lock()
            .unwrap()
            .insert(repo.into(), format!("Bearer {token}"));
    }

    /// The repository's releases, newest first, each with both files.
    pub fn set_releases(&self, repo: &str, tags: &[&str]) {
        let tags = tags.iter().map(|t| t.to_string()).collect();
        self.repos.lock().unwrap().insert(repo.into(), Some(tags));
    }

    /// The repository answers 404 from now on.
    pub fn fail(&self, repo: &str) {
        self.repos.lock().unwrap().insert(repo.into(), None);
    }
}

/// GitHub's Actions API: starting a repository's Release workflow, and the
/// runs. Everything needs the token that starts it.
fn actions(workflows: Workflows, runs: Runs, commits: Commits) -> Router {
    type Repo = UrlPath<(String, String)>;
    let allowed = move |repo: &str, headers: &HeaderMap| {
        assert_eq!(headers["x-github-api-version"], "2026-03-10");
        let sent = headers["authorization"].to_str().unwrap();
        workflows
            .lock()
            .unwrap()
            .get(repo)
            .is_some_and(|t| t == sent)
    };
    let no = || {
        (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"message": "Not Found"})),
        )
    };
    let (r, may) = (runs.clone(), allowed.clone());
    let start = move |UrlPath((owner, repo)): Repo,
                      headers: HeaderMap,
                      axum::Json(body): axum::Json<Value>| async move {
        let repo = format!("{owner}/{repo}");
        if !may(&repo, &headers) {
            return no();
        }
        assert_eq!(body, json!({ "ref": "main" }));
        let sha = commits.lock().unwrap()[&repo][0].0.clone();
        let mut runs = r.lock().unwrap();
        let id = 1000 + runs.len();
        let run = json!({"id": id, "status": "queued", "conclusion": null, "head_sha": sha});
        runs.push((repo.clone(), run, json!([])));
        let url = format!("https://github.com/{repo}/actions/runs/{id}");
        (
            StatusCode::OK,
            axum::Json(json!({ "workflow_run_id": id, "html_url": url })),
        )
    };
    let look = move |owner: String, repo: String, id: usize, headers: HeaderMap| {
        let repo = format!("{owner}/{repo}");
        let runs = runs.lock().unwrap();
        let found = runs.get(id - 1000).filter(|(r, ..)| *r == repo);
        found.filter(|_| allowed(&repo, &headers)).cloned()
    };
    let l = look.clone();
    let one = move |UrlPath((o, r, id)): UrlPath<(String, String, usize)>, h: HeaderMap| async move {
        l(o, r, id, h).map_or_else(no, |(_, run, _)| (StatusCode::OK, axum::Json(run)))
    };
    let jobs = move |UrlPath((o, r, id)): UrlPath<(String, String, usize)>, h: HeaderMap| async move {
        look(o, r, id, h).map_or_else(no, |(_, _, jobs)| {
            (StatusCode::OK, axum::Json(json!({ "jobs": jobs })))
        })
    };
    Router::new()
        .route(
            "/repos/{owner}/{repo}/actions/workflows/release.yml/dispatches",
            axum::routing::post(start),
        )
        .route("/repos/{owner}/{repo}/actions/runs/{id}", get(one))
        .route("/repos/{owner}/{repo}/actions/runs/{id}/jobs", get(jobs))
}

/// One release by its tag. Any token reads a public repository's.
async fn by_tag(
    State((repos, _)): State<(Repos, Private)>,
    UrlPath((owner, repo, tag)): UrlPath<(String, String, String)>,
) -> (StatusCode, axum::Json<Value>) {
    let tags = repos
        .lock()
        .unwrap()
        .get(&format!("{owner}/{repo}"))
        .cloned();
    match tags.flatten().unwrap_or_default().contains(&tag) {
        true => {
            let published = "2026-12-17T23:59:30Z";
            (
                StatusCode::OK,
                axum::Json(release(&owner, &repo, &tag, published)),
            )
        }
        false => (StatusCode::NOT_FOUND, axum::Json(json!({}))),
    }
}

/// A release as GitHub sends it, with both files.
fn release(owner: &str, repo: &str, tag: &str, published: &str) -> Value {
    json!({
        "tag_name": tag,
        "name": format!("Release {tag}"),
        "draft": false,
        "published_at": published,
        "html_url": format!("https://github.com/{owner}/{repo}/releases/tag/{tag}"),
        "assets": [
            {"name": format!("{repo}-x86_64-linux-musl")},
            {"name": format!("{repo}-x86_64-linux-musl.sha256")},
        ],
    })
}

async fn releases(
    State((repos, private)): State<(Repos, Private)>,
    headers: HeaderMap,
    UrlPath((owner, repo)): UrlPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> (StatusCode, axum::Json<Value>) {
    let needs = private
        .lock()
        .unwrap()
        .get(&format!("{owner}/{repo}"))
        .cloned();
    let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
    let refused = match (needs.as_deref(), sent) {
        (Some(_), None) => Some(StatusCode::NOT_FOUND),
        (needs, sent) if needs != sent => Some(StatusCode::UNAUTHORIZED),
        _ => None,
    };
    if let Some(status) = refused {
        return (status, axum::Json(json!({"message": "no"})));
    }
    let Some(Some(tags)) = repos
        .lock()
        .unwrap()
        .get(&format!("{owner}/{repo}"))
        .cloned()
    else {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"message": "Not Found"})),
        );
    };
    // The first tag is the newest: each one is published a minute before
    // the one ahead of it.
    let mut list: Vec<(String, String)> = tags
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let m = 24 * 60 - 1 - i;
            (t, format!("2026-12-17T{:02}:{:02}:00Z", m / 60, m % 60))
        })
        .collect();
    // GitHub lists releases by tag name, last first, not by date.
    list.sort_by(|a, b| b.0.cmp(&a.0));
    let num = |k: &str, d: usize| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (per_page, page) = (num("per_page", 30), num("page", 1).max(1));
    let list = list
        .into_iter()
        .skip(per_page * (page - 1))
        .take(per_page)
        .map(|(t, published)| release(&owner, &repo, &t, &published))
        .collect();
    (StatusCode::OK, axum::Json(Value::Array(list)))
}

/// Writes an executable shell script with `body` into `dir`.
pub fn fake_script(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let n = std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
    let path = dir.join(format!("install-{n}.sh"));
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Writes a stand-in for otto-install into `dir`, as otto sees it: given
/// an app, a release and a run id, it makes `<state>/runs/<run>`, starts
/// `body` in the background with its output going to the run's log, and
/// returns. When `body` ends, its exit code goes into the run's
/// result.json, as the real script's unit does.
pub fn fake_install(dir: &Path, state: &Path, body: &str) -> PathBuf {
    fake_script(
        dir,
        &format!(
            r#"mode=
if [ "$1" = --build ]; then mode="$1 "; shift; fi
run="{state}/runs/$3"
mkdir -p "$run" || exit 12
(
  ( {body}
  ) >"$run/log" 2>&1
  code=$?
  printf '{{"app":"%s","release":"%s","code":%d,"finished_at":0}}
' "$1" "$2" "$code" >"$run/result.json.new"
  mv "$run/result.json.new" "$run/result.json"
) </dev/null >/dev/null 2>&1 &
echo "otto-install: started"
"#,
            state = state.display()
        ),
    )
}

/// Waits for a deploy to end and returns it with all its lines.
pub async fn wait_for_end(d: &Deployer, id: i64) -> (Deploy, Vec<Line>) {
    for _ in 0..200 {
        let (deploy, lines) = d.get(id, 0).await.unwrap().unwrap();
        let going = ["building", "running"].contains(&deploy.status.as_str());
        if !going && d.running() != Some(id) {
            return (deploy, lines);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("deploy {id} never ended");
}

/// The whole app, with a fake GitHub and an install script that prints
/// what it was asked and records it, as the real one does.
pub struct TestApp {
    pub router: Router,
    pub github: FakeGithub,
    pub state: AppState,
    dir: tempfile::TempDir,
}

impl TestApp {
    /// No login: every request is the owner.
    pub async fn new() -> Self {
        Self::build(Auth::Dev(OWNER.into()), false, None).await
    }

    /// No login, and kite's repository is private.
    pub async fn with_private_kite() -> Self {
        Self::build(Auth::Dev(OWNER.into()), true, None).await
    }

    /// No login, and `body` in place of the install script; `$STATE` is
    /// where it writes.
    pub async fn with_script(body: &str) -> Self {
        Self::build(Auth::Dev(OWNER.into()), false, Some(body)).await
    }

    /// Behind the proxy, with `x-auth-user` and `x-auth-via` headers.
    pub async fn with_proxy() -> Self {
        Self::build(
            Auth::Proxy {
                secrets: ProxySecrets::new(vec![PROXY_SECRET.into()]).unwrap(),
                owner: OWNER.into(),
                headers: IdentityHeaders::new("x-auth-user", Some("x-auth-via")).unwrap(),
            },
            false,
            None,
        )
        .await
    }

    async fn build(auth: Auth, private_kite: bool, script: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let s = state_dir.display();
        let script = match script {
            Some(body) => fake_script(dir.path(), &format!("STATE='{s}'\n{body}")),
            None => fake_install(
                dir.path(),
                &state_dir,
                &format!(
                    "echo \"==> $mode$1 $2\"\necho done\nmkdir -p {s}/$1 && echo \"$2\" > {s}/$1/current\n"
                ),
            ),
        };
        let github = FakeGithub::start().await;
        let releases = Releases::new(reqwest::Client::new(), &github.url);
        let private: Vec<String> = private_kite.then(|| "kite".into()).into_iter().collect();
        let path = dir.path().join("github-token");
        let sharing = private.iter().cloned().collect();
        let releases = releases.with_tokens(Tokens::open(&path, sharing));
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsStore::open(db.clone(), Settings::default())
            .await
            .unwrap();
        let deployer = Deployer::new(
            db,
            vec![script.display().to_string()],
            state_dir.clone(),
            || Duration::from_secs(10),
        )
        .poll_every(Duration::from_millis(10));
        let builds = Builds::new(releases.clone(), deployer.clone());
        let state = AppState {
            builds: builds.poll_every(Duration::from_millis(10)),
            apps: "slate=Nikhil-Paleti/slate,kite=Nikhil-Paleti/kite"
                .parse::<Apps>()
                .unwrap()
                .show_as(&["kite=My kite".to_owned()])
                .unwrap()
                .mark(&private, |app| app.private = true)
                .unwrap()
                .mark(&private, |app| app.can_build = true)
                .unwrap()
                .with_added(state_dir.join("apps")),
            releases,
            deployer,
            settings,
        };
        Self {
            router: app(state.clone(), auth, Default::default()),
            github,
            state,
            dir,
        }
    }

    /// Pretends the install script last installed `tag` for `app`.
    pub fn set_current(&self, app: &str, tag: &str) {
        let dir = self.dir.path().join("state").join(app);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("current"), format!("{tag}\n")).unwrap();
    }

    /// Writes down an added app, as the install script does.
    pub fn write_added(&self, name: &str, text: &str) {
        let dir = self.dir.path().join("state/apps");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    pub async fn get(&self, uri: &str) -> (StatusCode, Value) {
        self.request_with(Method::GET, uri, None, &[]).await
    }

    pub async fn post(&self, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.request_with(Method::POST, uri, body, &[]).await
    }

    pub async fn request_with(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    /// Waits for a deploy to end and returns `GET /api/deploys/{id}`.
    pub async fn wait_for_end(&self, id: i64) -> Value {
        wait_for_end(&self.state.deployer, id).await;
        self.get(&format!("/api/deploys/{id}")).await.1
    }
}
