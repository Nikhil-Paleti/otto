//! `/mcp`: otto as an MCP server, so the owner's agents can see what each
//! app runs, which releases GitHub has, and how each deploy went.
//!
//! Read-only, whatever the agent's token allows: no tool deploys, rolls
//! back or changes the server. Deploys stay a press on otto's page.
//!
//! Streamable HTTP, stateless, as in slate: every request is one JSON-RPC
//! message POSTed to `/mcp`, answered with one JSON body. No sessions and no
//! server-sent events. Callers come through the login proxy, which checks
//! the agent's token or connector (deploy/Caddyfile has the setup); otto
//! then takes only the owner, and only as an agent (`token` or `oauth`).

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{check_github, view};
use crate::auth::Caller;
use crate::error::ApiError;

/// MCP versions otto speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Lines a `get_deploy` answer holds at most; `after` reads on.
const MAX_LINES: usize = 500;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What the server tells a model when it connects.
const INSTRUCTIONS: &str = "otto deploys the owner's apps to their server from each app's \
GitHub releases (tags like main-90aac0b, after the commit on main each was built from); a release marked site is a \
static site's files, not a program. A deploy of kind build is one where the server built main's \
newest commit itself; one with a build_url had GitHub build it first. Through MCP otto only \
reads: list_apps shows what each app runs and the newest release GitHub has, get_app lists \
an app's releases, deploy_history and get_deploy show past and running deploys with their \
logs, and check_github asks GitHub again. You can't build, deploy or roll back from here; the owner \
does that on otto's page. A deploy's status is building (GitHub builds it; nothing has changed \
on the server yet), running, ok, rolled_back (the new version \
didn't come up and the old one is back), broken (putting the old one back failed too: tell \
the owner), refused (nothing changed), build_failed (nothing changed), failed or interrupted.";

pub fn routes() -> Router<AppState> {
    Router::new().route("/mcp", post(handle).get(no_stream).delete(no_stream))
}

/// otto never opens a server-sent event stream or keeps sessions.
async fn no_stream() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "POST")],
        "otto's MCP server answers POST only",
    )
        .into_response()
}

async fn handle(State(state): State<AppState>, _: Caller, body: Bytes) -> Response {
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(error(Value::Null, PARSE_ERROR, &e.to_string())),
            )
                .into_response();
        }
    };
    let Some(obj) = msg.as_object() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(error(
                Value::Null,
                INVALID_REQUEST,
                "send one JSON-RPC message per request; batches aren't supported",
            )),
        )
            .into_response();
    };
    // Notifications and responses to us need no answer.
    let (Some(id), Some(method)) = (obj.get("id"), obj.get("method").and_then(Value::as_str))
    else {
        return StatusCode::ACCEPTED.into_response();
    };
    let id = id.clone();
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    let answer = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(&state, &params).await,
        other => Err((METHOD_NOT_FOUND, format!("otto has no method {other:?}"))),
    };
    Json(match answer {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error(id, code, &message),
    })
    .into_response()
}

fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = PROTOCOL_VERSIONS
        .iter()
        .find(|v| **v == asked)
        .unwrap_or(&PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "otto", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Every tool otto offers. All of them only read; check_github asks
/// GitHub, which changes nothing on the server.
fn tools() -> Value {
    let app = json!({
        "type": "string",
        "description": "The app's name as list_apps gives it, like slate; not its shown_name.",
    });
    let reads = |open_world: bool| {
        json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": open_world,
        })
    };
    json!([
        {
            "name": "list_apps",
            "title": "Apps",
            "description": "Every app otto deploys: the release the server runs \
                (null until otto's first deploy of it), the newest release on GitHub, \
                when otto last checked GitHub, and the app's last deploy. \
                running_deploy is the id of the deploy that changes the server now, if any. shown_name is what \
                the owner calls the app on otto's page. main is the newest commit on main \
                of a site the server builds itself, and running in it says where what \
                runs is on main: newest, older or unknown.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": reads(false),
        },
        {
            "name": "get_app",
            "title": "App and its releases",
            "description": "One app with every release otto can install, newest first \
                (tag, title, when GitHub published it, its page), and which one runs.",
            "inputSchema": {
                "type": "object",
                "properties": { "app": app },
                "required": ["app"],
                "additionalProperties": false,
            },
            "annotations": reads(false),
        },
        {
            "name": "deploy_history",
            "title": "Deploy history",
            "description": "Deploys and rollbacks, newest first, of one app or all: \
                release, the release before, who started it, when, and how it ended.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "app": app,
                    "limit": {
                        "type": "integer", "minimum": 1, "maximum": 100, "default": 20,
                        "description": "How many deploys.",
                    },
                },
                "additionalProperties": false,
            },
            "annotations": reads(false),
        },
        {
            "name": "get_deploy",
            "title": "One deploy and its log",
            "description": format!(
                "One deploy and the lines its install printed after line `after`, \
                 {MAX_LINES} at most; next_after says where to read on. While it \
                 runs, call again with next_after for new lines."
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "description": "The deploy's id." },
                    "after": {
                        "type": "integer", "minimum": 0, "default": 0,
                        "description": "Only lines after this one.",
                    },
                },
                "required": ["id"],
                "additionalProperties": false,
            },
            "annotations": reads(false),
        },
        {
            "name": "check_github",
            "title": "Check GitHub again",
            "description": "Asks GitHub for an app's releases now instead of waiting for \
                otto's next check (it checks every few minutes, and at most once every \
                15 seconds from here), and returns the app as get_app does.",
            "inputSchema": {
                "type": "object",
                "properties": { "app": app },
                "required": ["app"],
                "additionalProperties": false,
            },
            "annotations": reads(true),
        },
    ])
}

/// Runs one tool. Bad arguments are a JSON-RPC error; a tool that ran and
/// failed (an app otto doesn't deploy, a deploy that isn't there) is a
/// result marked `isError`, so the model reads why.
async fn call(state: &AppState, params: &Value) -> Result<Value, (i64, String)> {
    let name = params["name"]
        .as_str()
        .ok_or((INVALID_PARAMS, "tools/call needs a tool name".to_owned()))?;
    let args = match &params["arguments"] {
        Value::Null => json!({}),
        Value::Object(_) => params["arguments"].clone(),
        _ => return Err((INVALID_PARAMS, "arguments must be an object".into())),
    };
    let out = match name {
        "list_apps" => list_apps(state).await,
        "get_app" => {
            let app = text_arg(&args, "app")?;
            view(state, &app).await.map(|v| json!(v))
        }
        "deploy_history" => {
            let app = optional_text_arg(&args, "app")?;
            let limit = int_arg(&args, "limit")?.unwrap_or(20).clamp(1, 100);
            deploy_history(state, app, limit).await
        }
        "get_deploy" => {
            let id = int_arg(&args, "id")?.ok_or((
                INVALID_PARAMS,
                "get_deploy needs the deploy's id".to_owned(),
            ))?;
            let after = int_arg(&args, "after")?.unwrap_or(0).max(0);
            get_deploy(state, id, after).await
        }
        "check_github" => {
            let app = text_arg(&args, "app")?;
            check_github(state, &app).await.map(|v| json!(v))
        }
        other => return Err((INVALID_PARAMS, format!("otto has no tool {other:?}"))),
    };
    Ok(match out {
        Ok(value) => json!({
            "content": [{ "type": "text", "text": value.to_string() }],
            "isError": false,
        }),
        Err(e) => {
            let message = match e {
                ApiError::BadRequest(m)
                | ApiError::Forbidden(m)
                | ApiError::NotFound(m)
                | ApiError::Conflict(m) => m,
                ApiError::Unauthorized => "not signed in".into(),
                ApiError::Internal(e) => {
                    tracing::error!(error = format!("{e:#}"), tool = name, "MCP tool failed");
                    "otto hit an internal error; try again".into()
                }
            };
            json!({
                "content": [{ "type": "text", "text": message }],
                "isError": true,
            })
        }
    })
}

fn optional_text_arg(args: &Value, key: &str) -> Result<Option<String>, (i64, String)> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.trim().to_owned())),
        _ => Err((INVALID_PARAMS, format!("{key} must be a string"))),
    }
}

fn text_arg(args: &Value, key: &str) -> Result<String, (i64, String)> {
    optional_text_arg(args, key)?.ok_or((INVALID_PARAMS, format!("{key} is required")))
}

fn int_arg(args: &Value, key: &str) -> Result<Option<i64>, (i64, String)> {
    match &args[key] {
        Value::Null => Ok(None),
        v => v
            .as_i64()
            .map(Some)
            .ok_or((INVALID_PARAMS, format!("{key} must be a whole number"))),
    }
}

async fn list_apps(state: &AppState) -> Result<Value, ApiError> {
    let mut apps = Vec::new();
    for app in state.apps.all() {
        let mut v = json!(view(state, &app.name).await?);
        // The full list is get_app's; here, only what list_apps promises.
        if let Some(o) = v.as_object_mut() {
            o.remove("releases");
        }
        apps.push(v);
    }
    Ok(json!({ "apps": apps, "running_deploy": state.deployer.running() }))
}

async fn deploy_history(
    state: &AppState,
    app: Option<String>,
    limit: i64,
) -> Result<Value, ApiError> {
    if let Some(name) = &app
        && state.apps.get(name).is_none()
    {
        return Err(ApiError::NotFound(format!("otto doesn't deploy {name:?}")));
    }
    let deploys = state.deployer.history(app, limit).await?;
    Ok(json!({ "deploys": deploys }))
}

async fn get_deploy(state: &AppState, id: i64, after: i64) -> Result<Value, ApiError> {
    let (deploy, mut lines) = state
        .deployer
        .get(id, after)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("there's no deploy {id}")))?;
    let more = lines.len() > MAX_LINES;
    lines.truncate(MAX_LINES);
    let next_after = lines.last().map_or(after, |l| l.seq);
    Ok(json!({
        "deploy": deploy,
        "lines": lines,
        "next_after": next_after,
        "more": more,
    }))
}

#[cfg(test)]
mod tests {
    use crate::testutil::{OWNER, PROXY_SECRET, TestApp};
    use axum::http::{Method, StatusCode};
    use serde_json::{Value, json};

    /// The owner's agent, through the proxy.
    const AGENT: [(&str, &str); 3] = [
        ("x-auth-user", OWNER),
        ("x-auth-via", "token"),
        ("x-otto-proxy-secret", PROXY_SECRET),
    ];

    /// Sends one JSON-RPC request and returns its `result`, or panics.
    async fn rpc(app: &TestApp, method: &str, params: Value) -> Value {
        let (status, body) = app
            .post(
                "/mcp",
                Some(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["id"], 1);
        assert!(body.get("error").is_none(), "{body}");
        body["result"].clone()
    }

    /// Calls a tool and returns its JSON answer, or panics if it failed.
    async fn tool(app: &TestApp, name: &str, args: Value) -> Value {
        let r = rpc(app, "tools/call", json!({"name": name, "arguments": args})).await;
        let text = r["content"][0]["text"].as_str().unwrap_or_default();
        assert_eq!(r["isError"], false, "{name}: {text}");
        serde_json::from_str(text).unwrap()
    }

    /// Calls a tool that should fail and returns its message.
    async fn tool_error(app: &TestApp, name: &str, args: Value) -> String {
        let r = rpc(app, "tools/call", json!({"name": name, "arguments": args})).await;
        assert_eq!(r["isError"], true, "{name} should fail: {r}");
        r["content"][0]["text"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn initialize_agrees_on_a_version() {
        let app = TestApp::new().await;
        let r = rpc(&app, "initialize", json!({"protocolVersion": "2025-03-26"})).await;
        assert_eq!(r["protocolVersion"], "2025-03-26");
        assert_eq!(r["serverInfo"]["name"], "otto");
        assert!(
            r["instructions"]
                .as_str()
                .unwrap()
                .contains("can't build, deploy")
        );
        let r = rpc(&app, "initialize", json!({"protocolVersion": "2099-01-01"})).await;
        assert_eq!(r["protocolVersion"], super::PROTOCOL_VERSIONS[0]);
        assert_eq!(rpc(&app, "ping", json!({})).await, json!({}));
    }

    #[tokio::test]
    async fn every_tool_only_reads() {
        let app = TestApp::new().await;
        let r = rpc(&app, "tools/list", json!({})).await;
        let tools = r["tools"].as_array().unwrap();
        let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "list_apps",
                "get_app",
                "deploy_history",
                "get_deploy",
                "check_github"
            ]
        );
        for t in tools {
            assert_eq!(t["annotations"]["readOnlyHint"], true, "{}", t["name"]);
            assert_eq!(t["annotations"]["destructiveHint"], false, "{}", t["name"]);
        }
        let err = app
            .post(
                "/mcp",
                Some(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                            "params": {"name": "deploy", "arguments": {"app": "slate"}}})),
            )
            .await
            .1;
        assert_eq!(err["error"]["code"], -32602, "{err}");
    }

    #[tokio::test]
    async fn shows_apps_releases_and_deploys() {
        let app = TestApp::new().await;
        app.github
            .set_releases("Nikhil-Paleti/slate", &["main-90aac0b", "main-d89888c"]);
        app.set_current("slate", "main-d89888c");

        let out = tool(&app, "check_github", json!({"app": "slate"})).await;
        assert_eq!(out["current"], "main-d89888c");
        assert_eq!(out["latest"]["tag"], "main-90aac0b");
        assert_eq!(out["releases"].as_array().unwrap().len(), 2);

        let out = tool(&app, "list_apps", json!({})).await;
        assert_eq!(out["apps"][0]["name"], "slate");
        assert_eq!(out["apps"][0]["latest"]["tag"], "main-90aac0b");
        assert!(out["apps"][0].get("releases").is_none());
        let shown = |i: usize| (&out["apps"][i]["name"], &out["apps"][i]["shown_name"]);
        assert_eq!(shown(0), (&json!("slate"), &json!("slate")));
        assert_eq!(shown(1), (&json!("kite"), &json!("My kite")));
        assert_eq!(out["running_deploy"], Value::Null);

        let out = tool(&app, "get_app", json!({"app": "slate"})).await;
        assert_eq!(out["releases"][1]["tag"], "main-d89888c");

        // A deploy the owner started on the page.
        let (_, started) = app
            .post(
                "/api/apps/slate/deploy",
                Some(json!({"release": "main-90aac0b"})),
            )
            .await;
        let id = started["id"].as_i64().unwrap();
        app.wait_for_end(id).await;

        let out = tool(&app, "deploy_history", json!({"app": "slate"})).await;
        assert_eq!(out["deploys"][0]["id"], id);
        assert_eq!(out["deploys"][0]["status"], "ok");
        let out = tool(&app, "deploy_history", json!({"limit": 1})).await;
        assert_eq!(out["deploys"].as_array().unwrap().len(), 1);

        let out = tool(&app, "get_deploy", json!({"id": id})).await;
        assert_eq!(out["deploy"]["release"], "main-90aac0b");
        assert_eq!(out["lines"][0]["text"], "==> slate main-90aac0b");
        assert_eq!(out["next_after"], 2);
        assert_eq!(out["more"], false);
        let out = tool(&app, "get_deploy", json!({"id": id, "after": 1})).await;
        assert_eq!(out["lines"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn says_why_when_a_tool_cant_answer() {
        let app = TestApp::new().await;
        let m = tool_error(&app, "get_app", json!({"app": "tessera"})).await;
        assert!(m.contains("doesn't deploy"), "{m}");
        let m = tool_error(&app, "deploy_history", json!({"app": "tessera"})).await;
        assert!(m.contains("doesn't deploy"), "{m}");
        let m = tool_error(&app, "get_deploy", json!({"id": 999})).await;
        assert!(m.contains("no deploy 999"), "{m}");

        for (name, args) in [
            ("get_app", json!({})),
            ("get_deploy", json!({"id": "one"})),
            ("deploy_history", json!({"limit": "ten"})),
            ("list_apps", json!([])),
        ] {
            let (_, body) = app
                .post(
                    "/mcp",
                    Some(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                                "params": {"name": name, "arguments": args}})),
                )
                .await;
            assert_eq!(body["error"]["code"], -32602, "{name}: {body}");
        }
    }

    #[tokio::test]
    async fn bad_messages() {
        let app = TestApp::new().await;
        let (status, body) = app
            .post(
                "/mcp",
                Some(json!({"jsonrpc": "2.0", "id": 7, "method": "nope"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["id"], 7);
        assert_eq!(body["error"]["code"], -32601);

        let (status, body) = app.post("/mcp", Some(json!([{"jsonrpc": "2.0"}]))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], -32600);

        let (status, body) = app
            .post(
                "/mcp",
                Some(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
            )
            .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(body, Value::Null);

        let (status, _) = app.get("/mcp").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn only_the_owners_agents_get_in() {
        let app = TestApp::with_proxy().await;
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        let ask = |headers: Vec<(&'static str, &'static str)>| {
            let app = &app;
            let ping = ping.clone();
            async move {
                app.request_with(Method::POST, "/mcp", Some(ping), &headers)
                    .await
                    .0
            }
        };
        assert_eq!(ask(AGENT.to_vec()).await, StatusCode::OK);
        let oauth = vec![
            ("x-auth-user", OWNER),
            ("x-auth-via", "oauth"),
            ("x-otto-proxy-secret", PROXY_SECRET),
        ];
        assert_eq!(ask(oauth).await, StatusCode::OK);

        // A browser session uses the page, not /mcp.
        let session = vec![
            ("x-auth-user", OWNER),
            ("x-auth-via", "session"),
            ("x-otto-proxy-secret", PROXY_SECRET),
        ];
        assert_eq!(ask(session).await, StatusCode::FORBIDDEN);
        // Someone else's agent.
        let other = vec![
            ("x-auth-user", "Mallory"),
            ("x-auth-via", "token"),
            ("x-otto-proxy-secret", PROXY_SECRET),
        ];
        assert_eq!(ask(other).await, StatusCode::FORBIDDEN);
        // Not through the proxy.
        assert_eq!(
            ask(vec![("x-auth-user", OWNER), ("x-auth-via", "token")]).await,
            StatusCode::UNAUTHORIZED
        );
        // No one at all.
        assert_eq!(
            ask(vec![("x-otto-proxy-secret", PROXY_SECRET)]).await,
            StatusCode::UNAUTHORIZED
        );

        // And the agent still can't use the page's API, where deploys are.
        let (status, _) = app
            .request_with(
                Method::POST,
                "/api/apps/slate/deploy",
                Some(json!({"release": "main-90aac0b"})),
                &AGENT,
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = app
            .request_with(Method::GET, "/api/apps", None, &AGENT)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn other_sites_are_turned_away() {
        let app = TestApp::new().await;
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        let (status, _) = app
            .request_with(
                Method::POST,
                "/mcp",
                Some(ping),
                &[("origin", "https://evil.example"), ("host", "otto.example")],
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn answers_are_never_cached() {
        let app = TestApp::new().await;
        let req = axum::http::Request::post("/mcp")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string(),
            ))
            .unwrap();
        let res = tower::ServiceExt::oneshot(app.router.clone(), req)
            .await
            .unwrap();
        assert_eq!(res.headers()["cache-control"], "no-store");
    }
}
