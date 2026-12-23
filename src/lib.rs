//! otto: one button to deploy an app's latest GitHub release to my server.
//!
//! otto lists each app's releases from GitHub next to what the server runs,
//! and a press of Deploy (or Rollback) runs one root-owned install script
//! that does the work and undoes it when the new version won't come up.

pub mod api;
pub mod apps;
pub mod auth;
pub mod db;
pub mod deploy;
pub mod error;
pub mod mcp;
pub mod releases;
pub mod same_site;
pub mod settings;
pub mod token;
pub mod web;

#[cfg(test)]
pub mod testutil;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, extract::Extension};
use serde_json::json;

/// What every handler can reach.
#[derive(Clone)]
pub struct AppState {
    pub apps: apps::Apps,
    pub releases: releases::Releases,
    pub deployer: deploy::Deployer,
    pub settings: settings::SettingsStore,
    /// The apps the server may build itself, by name.
    pub builds: std::sync::Arc<std::collections::HashSet<String>>,
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// An HTTP client that trusts the system's certificates, or the Mozilla
/// roots built into otto where the system has none.
pub fn http_client() -> anyhow::Result<reqwest::Client> {
    let b = || reqwest::Client::builder().user_agent(concat!("otto/", env!("CARGO_PKG_VERSION")));
    match b().build() {
        Ok(c) => Ok(c),
        Err(e) => {
            tracing::warn!(error = %e, "no system certificates; using otto's built-in roots");
            let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .map(|c| reqwest::Certificate::from_der(c))
                .collect::<reqwest::Result<Vec<_>>>()?;
            Ok(b().tls_certs_only(roots).build()?)
        }
    }
}

/// Builds the HTTP router. Every request but `/healthz` needs the proxy's
/// secret, everything under `/api` also needs the owner signed in in a
/// browser, `/mcp` needs the owner's agent, and writes must come from
/// otto's own pages or from programs that aren't browsers.
pub fn app(state: AppState, auth: auth::Auth, sign_out: Option<web::SignOutUrl>) -> Router {
    let mut api = api::routes()
        .merge(settings::routes())
        .route("/api/config", get(web::config))
        .route_layer(axum::middleware::from_fn_with_state(
            auth.clone(),
            auth::identify,
        ));
    if let Some(url) = sign_out {
        api = api.layer(Extension(url));
    }
    let mcp = mcp::routes().route_layer(axum::middleware::from_fn_with_state(
        auth.clone(),
        auth::identify_agent,
    ));
    Router::new()
        .route("/healthz", get(healthz))
        .merge(api)
        .merge(mcp)
        .fallback(web::serve)
        .with_state(state)
        .layer(axum::middleware::from_fn(same_site::guard))
        .layer(axum::middleware::from_fn_with_state(auth, auth::proxy_gate))
        .layer(axum::middleware::from_fn(locked_down))
}

/// Whether otto is up and its database answers. It needs no login, so it
/// says nothing else.
async fn healthz(State(state): State<AppState>) -> Response {
    match state.deployer.history(None, 1).await {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false })),
        )
            .into_response(),
    }
}

/// Headers every answer gets, refusals from the proxy gate included. Data
/// (`/api`, `/mcp`, `/healthz`) is never kept by a browser or a cache in between;
/// the web app's files keep their own cache rules and content policy.
async fn locked_down(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let data = path == "/api" || path.starts_with("/api/") || path == "/mcp" || path == "/healthz";
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if data {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    } else {
        h.entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    }
    h.entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(
            "default-src 'none'; frame-ancestors 'none'",
        ));
    h.entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    h.entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("no-referrer"));
    h.entry(header::X_FRAME_OPTIONS)
        .or_insert(HeaderValue::from_static("DENY"));
    res
}

#[cfg(test)]
mod tests {
    use crate::testutil::TestApp;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn data_is_never_cached_and_every_answer_is_locked_down() {
        let app = TestApp::new().await;
        for (path, no_store) in [
            ("/api/apps", true),
            ("/api/nope", true),
            ("/healthz", true),
            ("/", false),
        ] {
            let req = Request::get(path).body(Body::empty()).unwrap();
            let res = app.router.clone().oneshot(req).await.unwrap();
            let no_store = no_store || res.status() != axum::http::StatusCode::OK;
            let h = res.headers();
            let cache = h.get("cache-control").map(|v| v.to_str().unwrap());
            assert_eq!(cache == Some("no-store"), no_store, "{path}: {cache:?}");
            assert_eq!(h["x-content-type-options"], "nosniff", "{path}");
            assert_eq!(h["x-frame-options"], "DENY", "{path}");
        }
    }
}
