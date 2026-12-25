//! The JSON API the web app uses.
//!
//! - `GET /api/apps`: each app with what runs, what GitHub has, and its last deploy.
//! - `POST /api/apps/{app}/refresh`: ask GitHub again now.
//! - `POST /api/apps/{app}/deploy` with `{"release": "main-90aac0b"}`: start a deploy.
//! - `POST /api/apps/{app}/build`: build main's newest commit, here for a site and on
//!   GitHub for an app with a Release workflow, then deploy it.
//! - `PUT /api/apps/{app}/github-token` with `{"token": "github_pat_..."}`: check
//!   a private app's token and keep it.
//! - `DELETE /api/apps/{app}/github-token`: forget it.
//! - `GET /api/build-token`: whether otto has the token that starts builds on
//!   GitHub; `PUT` with `{"token": "github_pat_..."}` keeps one, `DELETE`
//!   forgets it.
//! - `GET /api/deploys?app=slate&limit=50&before=120`: the history, newest
//!   first, from before deploy 120.
//! - `GET /api/deploys/{id}?after=12`: one deploy and its log lines after line 12.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::apps::{Added, App};
use crate::auth::Caller;
use crate::deploy::{Deploy, Kind, Line};
use crate::error::{ApiError, ApiResult};
use crate::releases::{Commit, Place, Release};
use crate::token::{GithubToken, Tokens};

/// GitHub is asked at most this often per app from the Refresh button.
const REFRESH_EVERY_MS: i64 = 15_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/apps", get(list_apps))
        .route("/api/apps/{app}/refresh", post(refresh))
        .route("/api/apps/{app}/deploy", post(deploy))
        .route("/api/apps/{app}/build", post(build))
        .route(
            "/api/apps/{app}/github-token",
            put(save_token).delete(remove_token),
        )
        .route(
            "/api/build-token",
            get(build_token)
                .put(save_build_token)
                .delete(remove_build_token),
        )
        .route("/api/deploys", get(history))
        .route("/api/deploys/{id}", get(one_deploy))
}

async fn me(caller: Caller) -> Json<Caller> {
    Json(caller)
}

/// Main's newest commit, for a site the server builds.
#[derive(Debug, Serialize)]
pub struct MainView {
    #[serde(flatten)]
    newest: Commit,
    /// Where what runs is on main; `null` while otto doesn't know what runs.
    running: Option<Place>,
}

/// For an app whose repository has a Release workflow, whether otto can start
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubBuild {
    Ready,
    /// otto has no build token.
    NeedsToken,
}

/// One app as the page shows it.
#[derive(Debug, Serialize)]
pub struct AppView {
    name: String,
    /// What the page calls it, which can be something else.
    shown_name: String,
    repo: String,
    /// The release the install script last installed; `null` until otto's
    /// first deploy of this app.
    current: Option<String>,
    /// GitHub's newest installable release.
    latest: Option<Release>,
    /// Newest first, for rolling back.
    releases: Vec<Release>,
    checked_at: Option<i64>,
    check_error: Option<String>,
    /// Its repository is private, so otto reads it with a token of its own.
    private: bool,
    /// Whether otto has that token. Never the token, or any part of it.
    token_saved: bool,
    /// Whether the server can build this app itself.
    can_build: bool,
    /// Whether GitHub can build it when otto asks.
    github_build: Option<GithubBuild>,
    /// Main's newest commit, which a build takes; `null` for an app the
    /// server doesn't build, and until otto has read it.
    main: Option<MainView>,
    /// What it was added as on otto's page; `null` for one set up by hand.
    added: Option<Added>,
    /// When the server built what runs now, if it did; `null` when that
    /// came from a release.
    built_at: Option<String>,
    /// The app's newest deploy, running or not.
    last_deploy: Option<Deploy>,
}

/// One app as the page (and the MCP) shows it.
pub(crate) async fn view(state: &AppState, name: &str) -> ApiResult<AppView> {
    let app = state
        .apps
        .get(name)
        .ok_or_else(|| ApiError::NotFound(format!("otto doesn't deploy {name:?}")))?;
    let mut check = state.releases.get(&app.name);
    check
        .releases
        .truncate(state.settings.get().builds_listed as usize);
    let last_deploy = state
        .deployer
        .history(Some(app.name.clone()), 1)
        .await?
        .into_iter()
        .next();
    let current = state.deployer.current(&app.name);
    let built_at = match &current {
        Some(current) => state.deployer.built_at(&app.name, current).await?,
        None => None,
    };
    let main = check.main.map(|main| MainView {
        running: current.as_deref().map(|tag| main.place(tag)),
        newest: main.newest,
    });
    Ok(AppView {
        name: app.name.clone(),
        shown_name: app.shown_name.clone(),
        repo: app.repo.clone(),
        current,
        latest: check.releases.first().cloned(),
        releases: check.releases,
        checked_at: check.checked_at,
        check_error: check.error,
        private: app.private,
        token_saved: app.private
            && state
                .releases
                .tokens()
                .is_some_and(|t| t.get(&app.name).is_some()),
        can_build: app.can_build,
        github_build: check.has_workflow.then(|| {
            match state.releases.tokens().and_then(|t| t.build()) {
                Some(_) => GithubBuild::Ready,
                None => GithubBuild::NeedsToken,
            }
        }),
        main,
        added: app.added,
        built_at,
        last_deploy,
    })
}

async fn list_apps(_: Caller, State(state): State<AppState>) -> ApiResult<Json<Vec<AppView>>> {
    let mut out = Vec::new();
    for app in state.apps.all() {
        out.push(view(&state, &app.name).await?);
    }
    Ok(Json(out))
}

async fn refresh(
    _: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<Json<AppView>> {
    Ok(Json(check_github(&state, &name).await?))
}

/// Asks GitHub for an app's releases again, unless otto asked in the last
/// few seconds, and returns the app as the page shows it.
pub(crate) async fn check_github(state: &AppState, name: &str) -> ApiResult<AppView> {
    let app = state
        .apps
        .get(name)
        .ok_or_else(|| ApiError::NotFound(format!("otto doesn't deploy {name:?}")))?;
    let recent = state
        .releases
        .get(&app.name)
        .checked_at
        .is_some_and(|at| crate::now_ms() - at < REFRESH_EVERY_MS);
    if !recent {
        state.releases.check(&app).await;
    }
    view(state, &app.name).await
}

#[derive(Deserialize)]
struct DeployBody {
    release: String,
}

#[derive(Serialize)]
struct Started {
    id: i64,
    kind: &'static str,
}

async fn deploy(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<DeployBody>,
) -> ApiResult<(StatusCode, Json<Started>)> {
    let app = state
        .apps
        .get(&name)
        .ok_or_else(|| ApiError::NotFound(format!("otto doesn't deploy {name:?}")))?;
    let mut releases = state.releases.get(&app.name).releases;
    if releases.is_empty() {
        releases = state.releases.check(&app).await.releases;
    }
    // Only a release GitHub lists for this app, never a name typed in.
    let Some(at) = releases.iter().position(|r| r.tag == body.release) else {
        return Err(ApiError::BadRequest(format!(
            "{} has no release {:?} on GitHub that otto can install",
            app.shown_name, body.release
        )));
    };
    // Older than what runs now (the list is newest first): a rollback.
    let current = state.deployer.current(&app.name);
    let running_at = current
        .as_deref()
        .and_then(|c| releases.iter().position(|r| r.tag == c));
    let older = match (running_at, &current) {
        (Some(now), _) => at > now,
        // What the server built itself was main's newest commit then, so a
        // release published before that is older.
        (None, Some(current)) => {
            let built_at = state.deployer.built_at(&app.name, current).await?;
            built_at.is_some_and(|b| releases[at].published_at.as_ref().is_some_and(|p| *p < b))
        }
        (None, None) => false,
    };
    let kind = if older { Kind::Rollback } else { Kind::Deploy };
    let id = state
        .deployer
        .start(&app.name, &body.release, kind, &caller.user)
        .await?;
    let kind = kind.as_str();
    Ok((StatusCode::ACCEPTED, Json(Started { id, kind })))
}

/// Has main's newest commit built and puts it live: by GitHub for an app whose
/// repository has a Release workflow, and by the server for a site. Which
/// commit that is comes from GitHub, never from the request, and for a site
/// the install script asks GitHub again itself.
async fn build(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<(StatusCode, Json<Started>)> {
    let app = state
        .apps
        .get(&name)
        .ok_or_else(|| ApiError::NotFound(format!("otto doesn't deploy {name:?}")))?;
    if state.releases.get(&app.name).has_workflow && !app.can_build {
        let id = state.builds.start(&app, &caller.user).await?;
        let kind = Kind::Deploy.as_str();
        return Ok((StatusCode::ACCEPTED, Json(Started { id, kind })));
    }
    if !app.can_build {
        return Err(ApiError::BadRequest(format!(
            "{} has no Release workflow on GitHub, and the server doesn't build it; deploy a \
             release",
            app.shown_name
        )));
    }
    let check = state.releases.check(&app).await;
    let tag = match (check.main, check.error) {
        (Some(main), None) => main.newest.tag,
        (_, error) => return Err(ApiError::BadRequest(error.unwrap_or_default())),
    };
    if state.deployer.current(&app.name).as_deref() == Some(&tag) {
        return Err(ApiError::Conflict(format!(
            "{} already runs main's newest commit, {tag}",
            app.shown_name
        )));
    }
    let id = state
        .deployer
        .start(&app.name, &tag, Kind::Build, &caller.user)
        .await?;
    let kind = Kind::Build.as_str();
    Ok((StatusCode::ACCEPTED, Json(Started { id, kind })))
}

/// A private app and where its token is kept.
fn private_app<'a>(state: &'a AppState, name: &str) -> ApiResult<(App, &'a Tokens)> {
    let app = state
        .apps
        .get(name)
        .ok_or_else(|| ApiError::NotFound(format!("otto doesn't deploy {name:?}")))?;
    match state.releases.tokens() {
        Some(tokens) if app.private => Ok((app, tokens)),
        _ => Err(ApiError::BadRequest(format!(
            "{name}'s repository is public; otto needs no token for it"
        ))),
    }
}

/// No `Debug`: this holds the token.
#[derive(Deserialize)]
struct TokenBody {
    token: String,
}

/// Keeps an app's token once GitHub says it reads the app's repository. A
/// token that doesn't is refused, and the one before stays.
async fn save_token(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<AppView>> {
    let (app, tokens) = private_app(&state, &name)?;
    let refused = |e: anyhow::Error| ApiError::BadRequest(format!("{e:#}"));
    let token = GithubToken::new(&body.token).map_err(refused)?;
    state
        .releases
        .can_read(&app, Some(&token))
        .await
        .map_err(refused)?;
    tokens.save(&app.name, token)?;
    tracing::info!(user = caller.user, app = app.name, "GitHub token saved");
    state.releases.check(&app).await;
    Ok(Json(view(&state, &app.name).await?))
}

async fn remove_token(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<Json<AppView>> {
    let (app, tokens) = private_app(&state, &name)?;
    tokens.remove(&app.name)?;
    tracing::info!(user = caller.user, app = app.name, "GitHub token removed");
    state.releases.check(&app).await;
    Ok(Json(view(&state, &app.name).await?))
}

#[derive(Serialize)]
struct BuildToken {
    /// Never the token, or any part of it.
    saved: bool,
}

fn tokens(state: &AppState) -> ApiResult<&Tokens> {
    let missing = || ApiError::BadRequest("otto has nowhere to keep tokens".into());
    state.releases.tokens().ok_or_else(missing)
}

async fn build_token(_: Caller, State(state): State<AppState>) -> ApiResult<Json<BuildToken>> {
    let saved = tokens(&state)?.build().is_some();
    Ok(Json(BuildToken { saved }))
}

/// Keeps the token that starts builds once GitHub knows it, and looks with it
/// for each app's Release workflow. GitHub has no way to ask what a token may
/// do, so one that can't start a build is only found out by the first.
async fn save_build_token(
    caller: Caller,
    State(state): State<AppState>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<BuildToken>> {
    let tokens = tokens(&state)?;
    let refused = |e: anyhow::Error| ApiError::BadRequest(format!("{e:#}"));
    let token = GithubToken::new(&body.token).map_err(refused)?;
    for app in state.apps.all().iter().filter(|app| !app.can_build) {
        let found = state.releases.check_workflow(app, Some(&token)).await;
        found.map_err(refused)?;
    }
    tokens.save_build(token)?;
    tracing::info!(user = caller.user, "build token saved");
    Ok(Json(BuildToken { saved: true }))
}

async fn remove_build_token(
    caller: Caller,
    State(state): State<AppState>,
) -> ApiResult<Json<BuildToken>> {
    tokens(&state)?.remove_build()?;
    tracing::info!(user = caller.user, "build token removed");
    Ok(Json(BuildToken { saved: false }))
}

#[derive(Deserialize)]
struct HistoryQuery {
    app: Option<String>,
    limit: Option<i64>,
    before: Option<i64>,
}

async fn history(
    _: Caller,
    State(state): State<AppState>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Json<Vec<Deploy>>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let deploys = state.deployer.history_before(q.app, q.before, limit);
    Ok(Json(deploys.await?))
}

#[derive(Deserialize)]
struct LinesQuery {
    after: Option<i64>,
}

#[derive(Serialize)]
struct DeployWithLines {
    deploy: Deploy,
    lines: Vec<Line>,
}

async fn one_deploy(
    _: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<LinesQuery>,
) -> ApiResult<Json<DeployWithLines>> {
    let (deploy, lines) = state
        .deployer
        .get(id, q.after.unwrap_or(0))
        .await?
        .ok_or_else(|| ApiError::NotFound("no such deploy".into()))?;
    Ok(Json(DeployWithLines { deploy, lines }))
}

#[cfg(test)]
mod tests {
    use crate::deploy::Kind;
    use crate::testutil::TestApp;
    use axum::http::{Method, StatusCode};
    use serde_json::json;

    #[tokio::test]
    async fn lists_each_app_with_what_runs_and_what_github_has() {
        let app = TestApp::new().await;
        app.github
            .set_releases("Nikhil-Paleti/slate", &["main-90aac0b", "main-d89888c"]);
        app.set_current("slate", "main-d89888c");
        let (code, body) = app.post("/api/apps/slate/refresh", None).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(body["current"], "main-d89888c");
        assert_eq!(body["latest"]["tag"], "main-90aac0b");

        let (code, body) = app.get("/api/apps").await;
        assert_eq!(code, StatusCode::OK);
        let names: Vec<_> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].clone())
            .collect();
        assert_eq!(names, [json!("slate"), json!("kite")]);
        assert_eq!(body[1]["current"], json!(null));
        assert_eq!(body[1]["latest"], json!(null));

        let (code, _) = app.post("/api/apps/tessera/refresh", None).await;
        assert_eq!(code, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_added_app_is_like_any_other_with_a_token_of_its_own() {
        const TOKEN: &str = "github_pat_0123456789";
        let app = TestApp::new().await;
        app.write_added(
            "notes",
            "kind=app\nrepo=Nikhil-Paleti/notes\nat=8004\naccess=private\n",
        );
        app.write_added(
            "blog",
            "kind=site\nrepo=Nikhil-Paleti/blog\nat=blog.example.com\naccess=public\n",
        );
        let list = async || app.get("/api/apps").await.1;
        let apps = list().await;
        assert_eq!(apps[0]["added"], json!(null));
        assert_eq!(apps[2]["name"], "blog");
        assert_eq!(apps[2]["shown_name"], "blog.example.com");
        assert_eq!(
            (&apps[2]["added"], &apps[2]["can_build"]),
            (&json!("site"), &json!(true))
        );
        assert_eq!(
            (&apps[3]["added"], &apps[3]["can_build"]),
            (&json!("app"), &json!(false))
        );
        assert_eq!(apps[3]["token_saved"], false);

        app.github
            .set_releases("Nikhil-Paleti/notes", &["main-90aac0b"]);
        app.github.make_private("Nikhil-Paleti/notes", TOKEN);
        let body = Some(json!({ "token": TOKEN }));
        let path = "/api/apps/notes/github-token";
        let (code, body) = app.request_with(Method::PUT, path, body, &[]).await;
        assert_eq!((code, &body["token_saved"]), (StatusCode::OK, &json!(true)));
        let body = Some(json!({"release": "main-90aac0b"}));
        let (code, body) = app.post("/api/apps/notes/deploy", body).await;
        assert_eq!(code, StatusCode::ACCEPTED, "{body}");
        app.wait_for_end(body["id"].as_i64().unwrap()).await;
        assert_eq!(list().await[3]["current"], "main-90aac0b");
    }

    #[tokio::test]
    async fn lists_as_many_builds_as_the_settings_say() {
        let app = TestApp::new().await;
        let tags: Vec<String> = (0..30).map(|n| format!("main-{n:07x}")).collect();
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        app.github.set_releases("Nikhil-Paleti/slate", &tags);
        app.post("/api/apps/slate/refresh", None).await;
        let listed = async || {
            app.get("/api/apps").await.1[0]["releases"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(listed().await, 20);
        for (n, expect) in [(25, 25), (5, 5), (100, 30)] {
            let change = Some(json!({ "builds_listed": n }));
            app.request_with(Method::PATCH, "/api/settings", change, &[])
                .await;
            assert_eq!(listed().await, expect);
        }
    }

    #[tokio::test]
    async fn takes_a_token_that_works_and_never_shows_it() {
        const TOKEN: &str = "github_pat_0123456789";
        let app = TestApp::with_private_kite().await;
        app.github
            .set_releases("Nikhil-Paleti/kite", &["main-90aac0b"]);
        app.github.make_private("Nikhil-Paleti/kite", TOKEN);
        let put = |token: &str| {
            let body = json!({ "token": token });
            app.request_with(Method::PUT, "/api/apps/kite/github-token", Some(body), &[])
        };
        let kite = async || app.get("/api/apps").await.1[1].clone();

        assert_eq!(kite().await["private"], true);
        for bad in ["ghp_01234567890123456789", "github_pat_wrong00000"] {
            let (code, body) = put(bad).await;
            assert_eq!(code, StatusCode::BAD_REQUEST);
            assert!(!body.to_string().contains(bad), "{body}");
            assert_eq!(kite().await["token_saved"], false);
        }

        let (code, body) = put(TOKEN).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(body["token_saved"], true);
        assert_eq!(body["latest"]["tag"], "main-90aac0b", "checked at once");
        for text in [body, app.get("/api/apps").await.1] {
            assert!(!text.to_string().contains("github_pat"), "{text}");
        }

        // One that doesn't work leaves the good one.
        assert_eq!(
            put("github_pat_wrong00000").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(kite().await["token_saved"], true);

        let (code, body) = app
            .request_with(Method::DELETE, "/api/apps/kite/github-token", None, &[])
            .await;
        assert_eq!(
            (code, &body["token_saved"]),
            (StatusCode::OK, &json!(false))
        );
        let error = body["check_error"].as_str().unwrap();
        assert!(error.starts_with("My kite's repository"), "{error}");
        assert!(error.contains("needs a GitHub token"), "{error}");
    }

    #[tokio::test]
    async fn keeps_a_build_token_and_never_shows_it() {
        const TOKEN: &str = "github_pat_0123456789";
        let app = TestApp::new().await;
        app.github.add_workflow("Nikhil-Paleti/slate", TOKEN);
        let put = |token: &str| {
            let body = Some(json!({ "token": token }));
            app.request_with(Method::PUT, "/api/build-token", body, &[])
        };
        let builds = async || {
            let apps = app.get("/api/apps").await.1;
            assert!(!apps.to_string().contains("github_pat"), "{apps}");
            (
                apps[0]["github_build"].clone(),
                apps[1]["github_build"].clone(),
            )
        };
        assert_eq!(builds().await, (json!(null), json!(null)), "not asked yet");
        app.post("/api/apps/slate/refresh", None).await;
        app.post("/api/apps/kite/refresh", None).await;
        assert_eq!(builds().await, (json!("needs_token"), json!(null)));

        for bad in ["ghp_01234567890123456789", "github_pat_wrong00000"] {
            let (code, body) = put(bad).await;
            assert_eq!(code, StatusCode::BAD_REQUEST);
            assert!(!body.to_string().contains(bad), "{body}");
        }
        assert_eq!(app.get("/api/build-token").await.1, json!({"saved": false}));

        assert_eq!(put(TOKEN).await, (StatusCode::OK, json!({"saved": true})));
        assert_eq!(app.get("/api/build-token").await.1, json!({"saved": true}));
        assert_eq!(builds().await, (json!("ready"), json!(null)));

        let (code, body) = app
            .request_with(Method::DELETE, "/api/build-token", None, &[])
            .await;
        assert_eq!((code, body), (StatusCode::OK, json!({"saved": false})));
        assert_eq!(builds().await.0, json!("needs_token"));
    }

    #[tokio::test]
    async fn only_the_owner_in_a_browser_reaches_the_build_token() {
        use crate::testutil::{OWNER, PROXY_SECRET};
        let app = TestApp::with_proxy().await;
        app.github
            .add_workflow("Nikhil-Paleti/slate", "github_pat_0123456789");
        let as_via = |via| {
            [
                ("x-auth-user", OWNER),
                ("x-auth-via", via),
                ("x-otto-proxy-secret", PROXY_SECRET),
            ]
        };
        for method in [Method::GET, Method::PUT, Method::DELETE] {
            let body = (method == Method::PUT).then(|| json!({"token": "github_pat_0123456789"}));
            for via in ["token", "oauth"] {
                let (code, _) = app
                    .request_with(
                        method.clone(),
                        "/api/build-token",
                        body.clone(),
                        &as_via(via),
                    )
                    .await;
                assert!(code.is_client_error(), "{method} {via}: {code}");
            }
            let (code, _) = app
                .request_with(method, "/api/build-token", body, &as_via("session"))
                .await;
            assert_eq!(code, StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn builds_mains_newest_commit_once() {
        const COMMIT: &str = "abcdef1abcdef1abcdef1abcdef1abcdef1abcde";
        let app = TestApp::with_private_kite().await;
        app.github
            .set_releases("Nikhil-Paleti/kite", &["main-90aac0b"]);
        let (code, _) = app.post("/api/apps/slate/build", None).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "slate isn't built here");
        let (code, body) = app.post("/api/apps/kite/build", None).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(body.to_string().contains("needs a GitHub token"), "{body}");

        let token = json!({"token": "github_pat_0123456789"});
        app.github
            .make_private("Nikhil-Paleti/kite", "github_pat_0123456789");
        app.request_with(Method::PUT, "/api/apps/kite/github-token", Some(token), &[])
            .await;
        app.github
            .set_commits("Nikhil-Paleti/kite", &[(COMMIT, "Fly higher")]);
        let (code, body) = app.post("/api/apps/kite/build", None).await;
        assert_eq!(code, StatusCode::ACCEPTED, "{body}");
        assert_eq!(body["kind"], "build");
        let done = app.wait_for_end(body["id"].as_i64().unwrap()).await;
        assert_eq!(done["deploy"]["status"], "ok");
        assert_eq!(done["deploy"]["kind"], "build");
        assert_eq!(done["deploy"]["release"], "main-abcdef1");
        assert_eq!(done["lines"][0]["text"], "==> --build kite main-abcdef1");

        let (_, apps) = app.get("/api/apps").await;
        assert_eq!(apps[1]["current"], "main-abcdef1");
        assert!(apps[1]["built_at"].is_string() && apps[1]["can_build"] == true);
        let main = &apps[1]["main"];
        assert_eq!(
            (&main["tag"], &main["title"]),
            (&json!("main-abcdef1"), &json!("Fly higher"))
        );
        assert_eq!(main["running"], "newest");
        assert_eq!(apps[0]["can_build"], false);
        assert_eq!(apps[0]["main"], json!(null));

        let (code, body) = app.post("/api/apps/kite/build", None).await;
        assert_eq!(code, StatusCode::CONFLICT, "{body}");

        // Main moves on.
        let newer = "c".repeat(40);
        app.github.set_commits(
            "Nikhil-Paleti/kite",
            &[(&newer, "Land softly"), (COMMIT, "Fly higher")],
        );
        let kite = app.state.apps.get("kite").unwrap();
        app.state.releases.check(&kite).await;
        let main = async || app.get("/api/apps").await.1[1]["main"].clone();
        assert_eq!(main().await["title"], "Land softly");
        assert_eq!(main().await["running"], "older");

        // The release from before is older than what was built.
        let (_, body) = app
            .post(
                "/api/apps/kite/deploy",
                Some(json!({"release": "main-90aac0b"})),
            )
            .await;
        assert_eq!(body["kind"], "rollback", "{body}");
        app.wait_for_end(body["id"].as_i64().unwrap()).await;
        assert_eq!(app.get("/api/apps").await.1[1]["built_at"], json!(null));
        assert_eq!(main().await["running"], "unknown", "not on main");
    }

    #[tokio::test]
    async fn goes_back_through_the_history_a_page_at_a_time() {
        let app = TestApp::new().await;
        for name in ["slate", "kite", "slate", "kite", "slate"] {
            let deployer = &app.state.deployer;
            let id = deployer
                .start(name, "main-90aac0b", Kind::Deploy, "n")
                .await
                .unwrap();
            app.wait_for_end(id).await;
        }
        let ids = async |query: &str| {
            let body = app.get(&format!("/api/deploys?limit=2{query}")).await.1;
            let ids = body.as_array().unwrap().iter();
            ids.map(|d| d["id"].as_i64().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(ids("").await, [5, 4]);
        assert_eq!(ids("&before=4").await, [3, 2]);
        assert_eq!(ids("&before=2").await, [1]);
        assert_eq!(ids("&app=slate&before=5").await, [3, 1]);
        assert!(ids("&before=1").await.is_empty());
    }

    #[tokio::test]
    async fn takes_a_token_only_for_a_private_app() {
        let app = TestApp::with_private_kite().await;
        for (name, expect) in [
            ("slate", StatusCode::BAD_REQUEST),
            ("nope", StatusCode::NOT_FOUND),
        ] {
            let path = format!("/api/apps/{name}/github-token");
            let body = json!({"token": "github_pat_0123456789"});
            let (code, _) = app.request_with(Method::PUT, &path, Some(body), &[]).await;
            assert_eq!(code, expect, "{name}");
            let (code, _) = app.request_with(Method::DELETE, &path, None, &[]).await;
            assert_eq!(code, expect, "{name}");
        }
    }

    #[tokio::test]
    async fn deploys_and_rolls_back_only_releases_github_lists() {
        let app = TestApp::new().await;
        app.github
            .set_releases("Nikhil-Paleti/slate", &["main-90aac0b", "main-d89888c"]);
        app.set_current("slate", "main-d89888c");

        let (code, body) = app
            .post(
                "/api/apps/slate/deploy",
                Some(json!({"release": "main-1234567"})),
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");

        let (code, body) = app
            .post(
                "/api/apps/slate/deploy",
                Some(json!({"release": "main-90aac0b"})),
            )
            .await;
        assert_eq!(code, StatusCode::ACCEPTED, "{body}");
        assert_eq!(body["kind"], "deploy");
        let id = body["id"].as_i64().unwrap();
        let done = app.wait_for_end(id).await;
        assert_eq!(done["deploy"]["status"], "ok");
        assert_eq!(done["deploy"]["previous"], "main-d89888c");
        assert_eq!(done["deploy"]["by_user"], crate::testutil::OWNER);
        assert_eq!(done["lines"][0]["text"], "==> slate main-90aac0b");

        // The fake script records what it installed, like the real one.
        let (_, body) = app.get("/api/apps").await;
        assert_eq!(body[0]["current"], "main-90aac0b");
        assert_eq!(body[0]["last_deploy"]["id"], id);

        let (code, body) = app
            .post(
                "/api/apps/slate/deploy",
                Some(json!({"release": "main-d89888c"})),
            )
            .await;
        assert_eq!(code, StatusCode::ACCEPTED);
        assert_eq!(body["kind"], "rollback");
        app.wait_for_end(body["id"].as_i64().unwrap()).await;

        let (_, history) = app.get("/api/deploys?app=slate").await;
        let kinds: Vec<_> = history
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["kind"].clone())
            .collect();
        assert_eq!(kinds, [json!("rollback"), json!("deploy")]);
        let (_, lines) = app.get(&format!("/api/deploys/{id}?after=1")).await;
        assert_eq!(lines["lines"].as_array().unwrap().len(), 1);
        let (code, _) = app.get("/api/deploys/999").await;
        assert_eq!(code, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_release_of_another_app_wont_do() {
        let app = TestApp::new().await;
        app.github
            .set_releases("Nikhil-Paleti/slate", &["main-90aac0b"]);
        app.github.set_releases("Nikhil-Paleti/kite", &[]);
        let (code, _) = app
            .post(
                "/api/apps/kite/deploy",
                Some(json!({"release": "main-90aac0b"})),
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        let (code, _) = app
            .request_with(Method::POST, "/api/apps/kite/deploy", Some(json!({})), &[])
            .await;
        assert!(code.is_client_error());
    }
}
