//! The web app. `web/` is a Svelte app; `npm run build` there writes
//! `web/dist`, which is embedded in the binary at compile time, so the server
//! is still one file to copy. Debug builds read `web/dist` from disk instead,
//! so a rebuild of the app shows up without restarting otto.
//!
//! Every path outside `/api` and `/healthz` lands here: a built file if one
//! matches, otherwise `index.html`, and the app routes in the browser.

use std::borrow::Cow;

use axum::Extension;
use axum::Json;
use axum::http::header::{self, HeaderName};
use axum::http::{HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use serde::Serialize;

use crate::error::ApiError;

#[derive(RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Dist;

/// Only otto's own files run, and the page can only talk to otto. The
/// app is built to fit this: no inline scripts or styles, no CDNs. The one
/// exception from elsewhere is confetti's holiday themes (trailing slash so
/// lazy-loaded theme chunks under `/confetti/assets/` can load).
pub const CSP: &str = "default-src 'self'; \
     script-src 'self' https://nikhil-paleti.github.io/confetti/; style-src 'self'; \
     img-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; \
     worker-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
     frame-ancestors 'none'";

/// The login service's pages the web app links to. otto has no login of its
/// own, so it only knows them if it's told, and shows no link to one it
/// doesn't know.
#[derive(Clone, Debug, Default, Serialize)]
pub struct LoginPages {
    /// Where Sign out goes (`OTTO_SIGN_OUT_URL`).
    pub sign_out_url: Option<PageUrl>,
    /// Where the owner chooses which AI apps can sign in
    /// (`OTTO_LOGIN_ADMIN_URL`).
    pub login_admin_url: Option<PageUrl>,
}

/// An `http://` or `https://` address, or a path on this site (`/logout`).
/// Anything else, like `javascript:`, is refused at startup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageUrl(String);

impl std::str::FromStr for PageUrl {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        let bad = || {
            format!(
                "{s:?} isn't a page's address: use https://… (or http://…), or a path on \
                 this site starting with /"
            )
        };
        if s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad());
        }
        let ok = if let Some(rest) = s
            .strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
        {
            // A host must follow, before any path, query or fragment.
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            !host.is_empty() && !host.contains('\\')
        } else {
            // A path here; `//host` and `/\host` would leave the site.
            s.starts_with('/') && !s.starts_with("//") && !s.starts_with("/\\")
        };
        if ok {
            Ok(Self(s.to_owned()))
        } else {
            Err(bad())
        }
    }
}

/// What the web app needs to know about this server: the login service's
/// pages, each `null` when it isn't set.
pub async fn config(Extension(pages): Extension<LoginPages>) -> Json<LoginPages> {
    Json(pages)
}

/// A file to serve.
pub struct Asset {
    pub body: Cow<'static, [u8]>,
    pub mime: String,
}

/// The fallback handler: serves the embedded app.
pub async fn serve(method: Method, uri: Uri) -> Response {
    serve_from(&method, uri.path(), |path| {
        Dist::get(path).map(|f| Asset {
            mime: f.metadata.mimetype().to_owned(),
            body: f.data,
        })
    })
}

/// Serves `path` from whatever `lookup` finds. Split out for tests.
pub fn serve_from(method: &Method, path: &str, lookup: impl Fn(&str) -> Option<Asset>) -> Response {
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::NotFound("no such endpoint".into()).into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let file = path.trim_start_matches('/');
    let last = file.rsplit('/').next().unwrap_or_default();
    let (name, asset) = match lookup(file).filter(|_| !file.is_empty()) {
        Some(asset) => (file, asset),
        // A missing file (it has an extension) is a 404, not the app: a
        // stale script tag getting HTML back fails in confusing ways.
        None if last.contains('.') => return StatusCode::NOT_FOUND.into_response(),
        None => match lookup("index.html") {
            Some(index) => ("index.html", index),
            None => return not_built(),
        },
    };
    // Vite puts a content hash in every name under assets/, so those never
    // change; everything else is checked each time.
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut res = asset.body.into_owned().into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&asset.mime)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    for (k, v) in security_headers() {
        h.insert(k, v);
    }
    res
}

fn security_headers() -> [(HeaderName, HeaderValue); 4] {
    [
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        (
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ),
        (
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
        ),
    ]
}

fn not_built() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "This otto binary was built without its web app. Run `npm ci && npm run build` \
         in web/, then build otto again.\n",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Auth;
    use crate::testutil::TestApp;
    use axum::http::StatusCode;
    use serde_json::json;

    fn files(path: &str) -> Option<Asset> {
        let (body, mime): (&[u8], &str) = match path {
            "index.html" => (b"<!doctype html>app", "text/html"),
            "assets/index-abc123.js" => (b"console.log(1)", "text/javascript"),
            "manifest.webmanifest" => (b"{}", "application/manifest+json"),
            "apple-touch-icon.png" => (b"\x89PNG", "image/png"),
            _ => return None,
        };
        Some(Asset {
            body: Cow::Borrowed(body),
            mime: mime.into(),
        })
    }

    fn get(path: &str) -> Response {
        serve_from(&Method::GET, path, files)
    }

    fn header<'a>(res: &'a Response, name: &str) -> &'a str {
        res.headers()[name].to_str().unwrap()
    }

    #[test]
    fn serves_files_with_their_type_and_cache_rules() {
        let js = get("/assets/index-abc123.js");
        assert_eq!(js.status(), StatusCode::OK);
        assert_eq!(header(&js, "content-type"), "text/javascript");
        assert!(header(&js, "cache-control").contains("immutable"));

        let manifest = get("/manifest.webmanifest");
        assert_eq!(header(&manifest, "cache-control"), "no-cache");

        // iOS asks for the touch icon itself; it must get the PNG, not the app.
        let icon = get("/apple-touch-icon.png");
        assert_eq!(icon.status(), StatusCode::OK);
        assert_eq!(header(&icon, "content-type"), "image/png");
        assert_eq!(header(&icon, "cache-control"), "no-cache");
    }

    #[test]
    fn app_routes_get_the_app() {
        for path in ["/", "/apps/slate", "/history", "/index.html"] {
            let res = get(path);
            assert_eq!(res.status(), StatusCode::OK, "{path}");
            assert_eq!(header(&res, "content-type"), "text/html", "{path}");
            assert_eq!(header(&res, "cache-control"), "no-cache", "{path}");
        }
    }

    #[test]
    fn every_page_is_locked_down() {
        let res = get("/");
        assert_eq!(header(&res, "content-security-policy"), CSP);
        assert!(CSP.contains("script-src 'self' https://nikhil-paleti.github.io/confetti/;"));
        assert!(!CSP.contains("unsafe"));
        assert_eq!(header(&res, "x-content-type-options"), "nosniff");
        assert_eq!(header(&res, "referrer-policy"), "no-referrer");
    }

    #[test]
    fn missing_files_are_404_not_the_app() {
        assert_eq!(get("/assets/index-old.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("/favicon.ico").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn only_reads() {
        let res = serve_from(&Method::POST, "/", files);
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[test]
    fn says_so_when_the_app_was_not_built() {
        let res = serve_from(&Method::GET, "/", |_| None);
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn unknown_api_paths_stay_json() {
        let app = TestApp::new().await;
        let (status, body) = app.get("/api/nope").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "not_found");
        let (status, body) = app.get("/healthz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], true);
    }

    #[test]
    fn page_urls_must_be_web_addresses_or_paths_here() {
        for ok in [
            "https://login.example.com/",
            "https://login.example.com/logout?next=/",
            "http://127.0.0.1:9000/logout",
            "/logout",
            " https://login.example.com ",
        ] {
            assert!(ok.parse::<PageUrl>().is_ok(), "{ok}");
        }
        for bad in [
            "",
            "javascript:alert(1)",
            "data:text/html,x",
            "login.example.com",
            "https://",
            "https:///path",
            "//evil.example",
            "/\\evil.example",
            "https://a b",
            "ftp://login.example.com",
        ] {
            assert!(bad.parse::<PageUrl>().is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn config_says_where_the_login_pages_are_or_null() {
        let mut app = TestApp::new().await;
        let (status, body) = app.get("/api/config").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({ "sign_out_url": null, "login_admin_url": null })
        );

        let admin = "https://login-admin.example.com/";
        let pages = LoginPages {
            login_admin_url: Some(admin.parse().unwrap()),
            sign_out_url: Some("/logout".parse().unwrap()),
        };
        app.router = crate::app(app.state.clone(), Auth::Dev("n".into()), pages);
        let (_, body) = app.get("/api/config").await;
        assert_eq!(
            body,
            json!({ "sign_out_url": "/logout", "login_admin_url": admin })
        );
    }

    #[tokio::test]
    async fn config_needs_a_caller() {
        let app = TestApp::with_proxy().await;
        let (status, _) = app.get("/api/config").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}
