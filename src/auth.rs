//! Who is calling. otto has no login of its own: tessera, through Caddy's
//! `forward_auth`, signs the person in and passes on who they are in a
//! header, after dropping any the client sent. deploy/Caddyfile has the
//! setup.
//!
//! That header only means something if it came from the proxy, so the proxy
//! also sends a shared secret in `X-Otto-Proxy-Secret`. Every request but
//! `/healthz` needs it, the web app's files included; anything else that can
//! reach otto's port is refused before otto looks at who it says it is.
//!
//! otto is for one person, named by `OTTO_OWNER` exactly as the proxy names
//! them. The page and its API take that person signed in in a browser: the
//! proxy must say so in `X-Tessera-Via` (`session`). A deploy restarts a
//! live app, so agents' tokens are refused there even when the proxy lets
//! them through. `/mcp` is the other way round: it is for the owner's
//! agents (`token` or `oauth`), and everything it offers only reads.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, ensure};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;

/// The header the proxy proves itself with.
pub const PROXY_SECRET_HEADER: &str = "x-otto-proxy-secret";

/// How otto learns who is calling.
#[derive(Clone, Debug)]
pub enum Auth {
    /// Trust the identity headers on requests that carry the proxy's
    /// secret, and let in only the owner, as a person.
    Proxy {
        secrets: ProxySecrets,
        owner: Arc<str>,
        headers: IdentityHeaders,
    },
    /// Local development: every request is this user, no headers needed.
    /// Debug builds only, so a release binary can't run without login.
    #[cfg(any(debug_assertions, test))]
    Dev(String),
}

/// Which request headers say who is calling. The proxy must set them and
/// drop any the client sent; otto refuses a request that has one twice.
#[derive(Clone, Debug)]
pub struct IdentityHeaders {
    /// The signed-in person, matched against the owner.
    pub user: HeaderName,
    /// How they signed in. When set, the page and its API take only
    /// `session` (a browser) and `/mcp` only `token` or `oauth` (an agent);
    /// anything else, or nothing, is refused.
    pub via: Option<HeaderName>,
}

/// Which way into otto a request is using.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// The page and its API: the owner, signed in in a browser.
    Person,
    /// `/mcp`: the owner's agents, reading only.
    Agent,
}

impl Door {
    fn admits(self, via: &str) -> bool {
        match self {
            Door::Person => via == "session",
            Door::Agent => matches!(via, "token" | "oauth"),
        }
    }

    fn refusal(self) -> ApiError {
        ApiError::Forbidden(match self {
            Door::Person => "otto takes deploys from a person signed in, not from tokens".into(),
            Door::Agent => {
                "otto's MCP is for agents (a token or a connector); in a browser, use the page"
                    .into()
            }
        })
    }
}

impl IdentityHeaders {
    pub fn new(user: &str, via: Option<&str>) -> anyhow::Result<Self> {
        let name = |n: &str| {
            HeaderName::from_bytes(n.trim().as_bytes())
                .with_context(|| format!("{n:?} is not a header name"))
        };
        let h = IdentityHeaders {
            user: name(user)?,
            via: via.filter(|n| !n.trim().is_empty()).map(name).transpose()?,
        };
        for n in std::iter::once(&h.user).chain(&h.via) {
            ensure!(
                n.as_str() != PROXY_SECRET_HEADER,
                "{PROXY_SECRET_HEADER} carries the proxy's secret, not who is calling"
            );
        }
        ensure!(
            h.via.as_ref() != Some(&h.user),
            "the user and via headers must differ"
        );
        Ok(h)
    }

    /// The person these headers name, or why they name no one or came the
    /// wrong way in.
    fn person(&self, h: &HeaderMap, door: Door) -> Result<String, ApiError> {
        let one = |name: &HeaderName| {
            let mut all = h.get_all(name).iter();
            match (all.next(), all.next()) {
                (None, _) => Ok(None),
                (Some(v), None) => Ok(v
                    .to_str()
                    .ok()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)),
                _ => Err(ApiError::Unauthorized),
            }
        };
        let user = one(&self.user)?.ok_or(ApiError::Unauthorized)?;
        if let Some(via) = &self.via
            && !one(via)?.is_some_and(|v| door.admits(&v))
        {
            return Err(door.refusal());
        }
        Ok(user)
    }
}

/// The secrets the proxy may send: the current one and, while you rotate it,
/// the next. Never printed, logged or sent back.
#[derive(Clone)]
pub struct ProxySecrets(Arc<Vec<Vec<u8>>>);

impl std::fmt::Debug for ProxySecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ProxySecrets({} hidden)", self.0.len())
    }
}

impl ProxySecrets {
    /// Shortest secret otto takes: 32 bytes, like `openssl rand -hex 32`
    /// (which gives 64 characters).
    pub const MIN_LEN: usize = 32;

    /// One or two secrets, each at least [`Self::MIN_LEN`] bytes of
    /// printable ASCII (they travel in a header).
    pub fn new(secrets: Vec<String>) -> anyhow::Result<Self> {
        ensure!(
            matches!(secrets.len(), 1 | 2),
            "give one proxy secret, or two while you rotate (got {})",
            secrets.len()
        );
        for s in &secrets {
            ensure!(
                s.len() >= Self::MIN_LEN,
                "a proxy secret must be at least {} bytes; make one with `openssl rand -hex 32`",
                Self::MIN_LEN
            );
            ensure!(
                s.bytes().all(|b| b.is_ascii_graphic()),
                "a proxy secret may only hold printable ASCII with no spaces"
            );
        }
        Ok(Self(Arc::new(
            secrets.into_iter().map(String::into_bytes).collect(),
        )))
    }

    /// Reads the secret file: one secret per line (two while you rotate),
    /// blank lines ignored. The file must not be readable by group or
    /// others, except that systemd's credentials directory
    /// (`$CREDENTIALS_DIRECTORY`, from `LoadCredential=`) may hand it over
    /// group-readable: only the service can reach that directory.
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let creds = std::env::var_os("CREDENTIALS_DIRECTORY").map(std::path::PathBuf::from);
        Self::from_file_in(path, creds.as_deref())
    }

    fn from_file_in(path: &Path, credentials: Option<&Path>) -> anyhow::Result<Self> {
        let text = read_private(path, credentials)?;
        let secrets = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        Self::new(secrets).with_context(|| format!("in {}", path.display()))
    }

    /// Whether `given` is one of the secrets, compared in time that doesn't
    /// depend on where the bytes differ.
    fn matches(&self, given: &[u8]) -> bool {
        self.0
            .iter()
            .fold(false, |found, s| found | constant_time_eq(s, given))
    }
}

/// Reads a file that holds a secret. It must not be readable by group or
/// others, except in systemd's credentials directory, `credentials`.
fn read_private(path: &Path, credentials: Option<&Path>) -> anyhow::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .with_context(|| format!("reading {}", path.display()))?
            .permissions()
            .mode();
        let in_credentials = credentials.is_some_and(|dir| {
            match (std::fs::canonicalize(dir), std::fs::canonicalize(path)) {
                (Ok(dir), Ok(file)) => file.parent() == Some(dir.as_path()),
                _ => false,
            }
        });
        let private = if in_credentials { 0o007 } else { 0o077 };
        if mode & private != 0 {
            anyhow::bail!(
                "{} is readable by others (mode {:o}); run `chmod 600` on it",
                path.display(),
                mode & 0o777
            );
        }
    }
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// A read-only GitHub token, for the apps whose repositories are private.
/// It has no `Debug`, and the header it makes is marked so nothing prints it.
#[derive(Clone)]
pub struct GithubToken(HeaderValue);

impl GithubToken {
    pub fn new(token: &str) -> anyhow::Result<Self> {
        ensure!(
            token.len() >= 20
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "that isn't a GitHub token"
        );
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))?;
        value.set_sensitive(true);
        Ok(Self(value))
    }

    /// Reads the token file, with the same rules as the proxy secret's.
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let creds = std::env::var_os("CREDENTIALS_DIRECTORY").map(std::path::PathBuf::from);
        Self::new(read_private(path, creds.as_deref())?.trim())
            .with_context(|| format!("in {}", path.display()))
    }

    /// The `Authorization` header to send GitHub.
    pub fn header(&self) -> HeaderValue {
        self.0.clone()
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// Refuses every request that didn't come through the proxy, before routing,
/// and drops the secret so nothing after this sees it. `/healthz` stays open
/// so you can check otto is up; it says nothing else.
pub async fn proxy_gate(State(auth): State<Auth>, mut req: Request, next: Next) -> Response {
    let secrets = match &auth {
        Auth::Proxy { secrets, .. } => secrets,
        #[cfg(any(debug_assertions, test))]
        Auth::Dev(_) => return next.run(req).await,
    };
    let mut sent = req.headers().get_all(PROXY_SECRET_HEADER).iter();
    let ok = match (sent.next(), sent.next()) {
        (Some(secret), None) => secrets.matches(secret.as_bytes()),
        _ => false,
    };
    req.headers_mut().remove(PROXY_SECRET_HEADER);
    if ok || req.uri().path() == "/healthz" {
        next.run(req).await
    } else {
        ApiError::Unauthorized.into_response()
    }
}

/// The person calling. `GET /api/me` sends this back.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Caller {
    pub user: String,
}

/// Finds the caller on the page and its API, and refuses anyone but the
/// owner signed in in a browser.
pub async fn identify(State(auth): State<Auth>, req: Request, next: Next) -> Response {
    let_in(&auth, Door::Person, req, next).await
}

/// Finds the caller on `/mcp`, and refuses anyone but the owner's agents.
pub async fn identify_agent(State(auth): State<Auth>, req: Request, next: Next) -> Response {
    let_in(&auth, Door::Agent, req, next).await
}

async fn let_in(auth: &Auth, door: Door, mut req: Request, next: Next) -> Response {
    let caller = match auth {
        #[cfg(any(debug_assertions, test))]
        Auth::Dev(user) => Caller { user: user.clone() },
        Auth::Proxy { owner, headers, .. } => match headers.person(req.headers(), door) {
            Ok(user) if *user == **owner => Caller { user },
            Ok(_) => {
                return ApiError::Forbidden("this otto belongs to someone else".into())
                    .into_response();
            }
            Err(e) => return e.into_response(),
        },
    };
    req.extensions_mut().insert(caller);
    next.run(req).await
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Caller>()
            .cloned()
            .ok_or(ApiError::Unauthorized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{OWNER, PROXY_SECRET, TestApp};
    use axum::http::{Method, StatusCode};

    const ME: [(&str, &str); 2] = [("x-auth-user", OWNER), ("x-auth-via", "session")];

    fn with_secret<'a>(h: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut v = h.to_vec();
        v.push((PROXY_SECRET_HEADER, PROXY_SECRET));
        v
    }

    #[tokio::test]
    async fn every_request_but_healthz_needs_the_proxy_secret() {
        let app = TestApp::with_proxy().await;
        for path in ["/", "/api/apps", "/api/me"] {
            let (code, _) = app.request_with(Method::GET, path, None, &ME).await;
            assert_eq!(code, StatusCode::UNAUTHORIZED, "{path}");
        }
        let wrong = [("x-auth-user", OWNER), (PROXY_SECRET_HEADER, "nope")];
        let (code, _) = app.request_with(Method::GET, "/api/me", None, &wrong).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);
        let (code, body) = app.request_with(Method::GET, "/healthz", None, &[]).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(body, serde_json::json!({"ok": true}));
    }

    #[tokio::test]
    async fn only_the_owner_signed_in_as_a_person_gets_in() {
        let app = TestApp::with_proxy().await;
        let (code, body) = app
            .request_with(Method::GET, "/api/me", None, &with_secret(&ME))
            .await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(body["user"], OWNER);

        let someone = with_secret(&[("x-auth-user", "Mallory")]);
        let (code, _) = app
            .request_with(Method::GET, "/api/me", None, &someone)
            .await;
        assert_eq!(code, StatusCode::FORBIDDEN);

        for via in ["token", "oauth", ""] {
            let token = with_secret(&[("x-auth-user", OWNER), ("x-auth-via", via)]);
            let (code, _) = app.request_with(Method::GET, "/api/me", None, &token).await;
            assert_eq!(code, StatusCode::FORBIDDEN, "via {via:?} is refused");
        }
        let unsaid = with_secret(&[("x-auth-user", OWNER)]);
        let (code, _) = app
            .request_with(Method::GET, "/api/me", None, &unsaid)
            .await;
        assert_eq!(
            code,
            StatusCode::FORBIDDEN,
            "no via header at all is refused"
        );

        let nobody = with_secret(&[]);
        let (code, _) = app
            .request_with(Method::GET, "/api/me", None, &nobody)
            .await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);

        let twice = with_secret(&[
            ("x-auth-user", OWNER),
            ("x-auth-user", OWNER),
            ("x-auth-via", "session"),
        ]);
        let (code, _) = app.request_with(Method::GET, "/api/me", None, &twice).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED, "a header sent twice");
    }

    #[test]
    fn secrets_must_be_long_and_plain() {
        assert!(ProxySecrets::new(vec!["short".into()]).is_err());
        assert!(ProxySecrets::new(vec![format!("{} x", "a".repeat(40))]).is_err());
        assert!(ProxySecrets::new(vec![]).is_err());
        let s = ProxySecrets::new(vec!["a".repeat(32), "b".repeat(40)]).unwrap();
        assert!(s.matches("a".repeat(32).as_bytes()));
        assert!(s.matches("b".repeat(40).as_bytes()));
        assert!(!s.matches("a".repeat(31).as_bytes()));
        assert_eq!(format!("{s:?}"), "ProxySecrets(2 hidden)");
    }

    #[cfg(unix)]
    #[test]
    fn the_secret_file_must_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, format!("{}\n\n", "s".repeat(64))).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(ProxySecrets::from_file_in(&path, None).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(ProxySecrets::from_file_in(&path, Some(dir.path())).is_ok());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(ProxySecrets::from_file_in(&path, None).is_ok());
    }

    #[test]
    fn identity_headers_must_make_sense() {
        assert!(IdentityHeaders::new("X-Tessera-User", Some("X-Tessera-Via")).is_ok());
        assert!(IdentityHeaders::new("X-Tessera-User", Some(" ")).is_ok());
        assert!(IdentityHeaders::new("x-otto-proxy-secret", None).is_err());
        assert!(IdentityHeaders::new("a", Some("a")).is_err());
        assert!(IdentityHeaders::new("not a header", None).is_err());
    }
}
