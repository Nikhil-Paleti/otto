//! Adding a site or an app on otto's page.
//!
//! - `GET /api/adding`: whose GitHub repositories can be added, or why
//!   nothing can be yet.
//! - `POST /api/apps` with `{"kind": "site", "name": "blog", "repository":
//!   "blog", "at": "blog.example.com", "private": false}`: add one. For an
//!   app, `at` is the port it answers `/healthz` on.
//!
//! otto only asks: the install script checks every value itself, reads the
//! owner from a file otto can't write, works out the paths and writes the new
//! app down. There's no such tool for agents (src/mcp.rs).

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::api::{AppView, view};
use crate::apps::{Added, App, is_repo};
use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/adding", get(adding))
        .route("/api/apps", post(add))
}

/// Whose repositories can be added, as the install script says.
async fn owner(state: &AppState) -> Result<String, String> {
    state.deployer.ask(&["--owner"]).await.map_err(|why| {
        // One from before --owner only says how to deploy.
        if why.starts_with("usage:") {
            "The install script on the server is too old to add anything. Install the new one \
             first (docs/setup.md in otto, step 4)."
                .into()
        } else {
            why
        }
    })
}

#[derive(Serialize)]
struct Adding {
    owner: Option<String>,
    problem: Option<String>,
}

async fn adding(_: Caller, State(state): State<AppState>) -> Json<Adding> {
    let owner = owner(&state).await;
    Json(Adding {
        problem: owner.as_ref().err().cloned(),
        owner: owner.ok(),
    })
}

#[derive(Deserialize)]
struct New {
    kind: Added,
    name: String,
    repository: String,
    at: String,
    private: bool,
}

async fn add(
    caller: Caller,
    State(state): State<AppState>,
    Json(new): Json<New>,
) -> ApiResult<(StatusCode, Json<AppView>)> {
    let owner = owner(&state).await.map_err(ApiError::BadRequest)?;
    let name = new.name.trim();
    // Pasted whole, a repository or an address still works.
    let repository = new.repository.trim().trim_end_matches('/');
    let repository = repository.trim_start_matches("https://github.com/");
    let repository = repository
        .strip_prefix(&format!("{owner}/"))
        .unwrap_or(repository);
    let at = new.at.trim().trim_end_matches('/').to_lowercase();
    let at = at.trim_start_matches("https://");

    // A public one GitHub doesn't have is a slip in the name, or private.
    let repo = format!("{owner}/{repository}");
    if !new.private && is_repo(&repo) {
        let app = App::new(name, &repo);
        let readable = state.releases.can_read(&app, None).await;
        readable.map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    }
    let kind = match new.kind {
        Added::Site => "site",
        Added::App => "app",
    };
    let access = if new.private { "private" } else { "public" };
    let args = ["--add", kind, name, repository, at, access];
    let added = state.deployer.ask(&args).await;
    added.map_err(ApiError::BadRequest)?;
    tracing::info!(user = caller.user, app = name, repo, at, "added");
    if let Some(app) = state.apps.get(name) {
        state.releases.check(&app).await;
    }
    Ok((StatusCode::CREATED, Json(view(&state, name).await?)))
}

#[cfg(test)]
mod tests {
    use crate::testutil::{OWNER, PROXY_SECRET, TestApp};
    use axum::http::{Method, StatusCode};
    use serde_json::{Value, json};

    /// Stands in for the script's --owner and --add: takes what it's given.
    const SCRIPT: &str = r#"
case $1 in
--owner) echo Nikhil-Paleti ;;
--add)
	if [ "$3" = taken ]; then echo "otto-install: otto already deploys taken" >&2; exit 12; fi
	mkdir -p "$STATE/apps"
	printf 'kind=%s\nrepo=Nikhil-Paleti/%s\nat=%s\naccess=%s\n' "$2" "$4" "$5" "$6" >"$STATE/apps/$3"
	echo "otto-install: added $3"
	;;
esac
"#;

    fn new(kind: &str, name: &str, repository: &str, at: &str, private: bool) -> Option<Value> {
        Some(
            json!({"kind": kind, "name": name, "repository": repository, "at": at, "private": private}),
        )
    }

    #[tokio::test]
    async fn adds_a_site_and_an_app() {
        let app = TestApp::with_script(SCRIPT).await;
        let (_, body) = app.get("/api/adding").await;
        assert_eq!(body, json!({"owner": "Nikhil-Paleti", "problem": null}));

        app.github
            .set_releases("Nikhil-Paleti/my.blog", &["main-90aac0b"]);
        let whole = "https://github.com/Nikhil-Paleti/my.blog/";
        let body = new("site", " blog ", whole, "https://Blog.example.com/", false);
        let (code, body) = app.post("/api/apps", body).await;
        assert_eq!(code, StatusCode::CREATED, "{body}");
        assert_eq!(body["shown_name"], "blog.example.com");
        assert_eq!(body["repo"], "Nikhil-Paleti/my.blog");
        assert_eq!(body["added"], "site");
        assert!(body["checked_at"].is_i64(), "checked at once");

        let body = new("app", "notes", "notes", "8004", true);
        let (code, body) = app.post("/api/apps", body).await;
        assert_eq!(code, StatusCode::CREATED, "{body}");
        assert_eq!(
            (&body["private"], &body["added"]),
            (&json!(true), &json!("app"))
        );
        let (_, apps) = app.get("/api/apps").await;
        assert_eq!(apps.as_array().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn says_why_it_adds_nothing() {
        let app = TestApp::with_script(SCRIPT).await;
        let refused = async |body| {
            let (code, body) = app.post("/api/apps", body).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
            body["error"]["message"].as_str().unwrap().to_owned()
        };
        let said = refused(new("site", "blog", "typo", "blog.example.com", false)).await;
        assert!(said.contains("no public repository Nikhil-Paleti/typo"));
        let said = refused(new("site", "taken", "x", "x.example.com", true)).await;
        assert_eq!(said, "otto already deploys taken", "the script's own words");
        let (code, _) = app
            .post("/api/apps", new("root", "x", "x", "x", true))
            .await;
        assert!(code.is_client_error());
        assert_eq!(app.get("/api/apps").await.1.as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_agent_cant_add_anything() {
        let app = TestApp::with_proxy().await;
        for via in ["token", "oauth"] {
            let headers = [
                ("x-otto-proxy-secret", PROXY_SECRET),
                ("x-auth-user", OWNER),
                ("x-auth-via", via),
            ];
            let body = new("site", "blog", "blog", "blog.example.com", true);
            for (method, path, body) in [
                (Method::POST, "/api/apps", body),
                (Method::GET, "/api/adding", None),
            ] {
                let (code, body) = app.request_with(method, path, body, &headers).await;
                assert!(code.is_client_error() && body["owner"].is_null(), "{body}");
                assert_eq!(code, StatusCode::FORBIDDEN, "{via} {path}");
            }
        }
    }

    #[tokio::test]
    async fn says_when_the_servers_script_is_too_old() {
        let usage = "usage: otto-install [--build] <app> <release> [<run>]";
        let app = TestApp::with_script(&format!("echo 'otto-install: {usage}' >&2; exit 12")).await;
        let (code, body) = app.get("/api/adding").await;
        assert_eq!((code, &body["owner"]), (StatusCode::OK, &json!(null)));
        assert!(body["problem"].as_str().unwrap().contains("too old"));
        let body = new("site", "blog", "blog", "blog.example.com", true);
        let (code, body) = app.post("/api/apps", body).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(body.to_string().contains("too old"));
    }
}
