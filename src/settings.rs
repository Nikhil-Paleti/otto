//! The settings the owner changes on otto's page, kept in the database.
//!
//! - `GET /api/settings`: every setting as it is now.
//! - `PATCH /api/settings` with `{"check_minutes": 30}`: change the ones
//!   given, all or none. `null` puts one back to what otto was started with.
//!
//! What decides what otto may do as root (which apps, the install command,
//! who the owner is) isn't here: that stays on the server.

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::{Connection, params};
use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::watch;

use crate::AppState;
use crate::auth::Caller;
use crate::db::Db;
use crate::error::{ApiError, ApiResult};

/// Without a token GitHub answers 60 requests an hour, and each app takes one.
const CHECK_MINUTES: (u64, u64) = (5, 1440);
/// The install ends itself after 15 minutes, and otto has to outwait it.
const DEPLOY_WAIT_MINUTES: (u64, u64) = (16, 240);
const BUILDS_LISTED: (u64, u64) = (1, MOST_BUILDS);
/// The most releases an app can list, and so how many otto keeps.
pub const MOST_BUILDS: u64 = 100;
/// mica's theme colors.
const THEME_COLORS: [&str; 8] = [
    "blue", "violet", "magenta", "red", "orange", "yellow", "green", "cyan",
];

/// The settings in use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// Minutes between asking GitHub for new releases.
    pub check_minutes: u64,
    /// Minutes otto waits for one deploy's result.
    pub deploy_wait_minutes: u64,
    /// Releases listed for each app, newest first.
    pub builds_listed: u64,
    /// Whether Deploy and Roll back say what will happen first.
    pub ask_before_deploy: bool,
    pub theme_color: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            check_minutes: 10,
            deploy_wait_minutes: 17,
            builds_listed: 20,
            ask_before_deploy: true,
            theme_color: THEME_COLORS[0].into(),
        }
    }
}

/// Settings to change: a missing one stays, and `Some(None)` clears one.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default, deserialize_with = "given")]
    check_minutes: Option<Option<u64>>,
    #[serde(default, deserialize_with = "given")]
    deploy_wait_minutes: Option<Option<u64>>,
    #[serde(default, deserialize_with = "given")]
    builds_listed: Option<Option<u64>>,
    #[serde(default, deserialize_with = "given")]
    ask_before_deploy: Option<Option<bool>>,
    #[serde(default, deserialize_with = "given")]
    theme_color: Option<Option<String>>,
}

/// Tells `null` from missing.
fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(d).map(Some)
}

impl Change {
    #[cfg(test)]
    pub(crate) fn from_json(json: serde_json::Value) -> Self {
        serde_json::from_value(json).unwrap()
    }

    fn check(&self) -> Result<(), String> {
        let whole = |name: &str, value: Option<Option<u64>>, (min, max): (u64, u64)| match value {
            Some(Some(n)) if n < min || n > max => {
                Err(format!("{name} must be a whole number from {min} to {max}"))
            }
            _ => Ok(()),
        };
        whole("check_minutes", self.check_minutes, CHECK_MINUTES)?;
        whole(
            "deploy_wait_minutes",
            self.deploy_wait_minutes,
            DEPLOY_WAIT_MINUTES,
        )?;
        whole("builds_listed", self.builds_listed, BUILDS_LISTED)?;
        match &self.theme_color {
            Some(Some(c)) if !THEME_COLORS.contains(&c.as_str()) => Err(format!(
                "theme_color must be one of {}",
                THEME_COLORS.join(", ")
            )),
            _ => Ok(()),
        }
    }

    fn write(&self, c: &mut Connection) -> rusqlite::Result<()> {
        let tx = c.transaction()?;
        let set = |column: &str, value: &dyn rusqlite::ToSql| {
            // The column names are the ones just below, never the request's.
            tx.execute(
                &format!("UPDATE settings SET {column} = ?1 WHERE id = 1"),
                params![value],
            )
        };
        if let Some(v) = self.check_minutes {
            set("check_minutes", &v)?;
        }
        if let Some(v) = self.deploy_wait_minutes {
            set("deploy_wait_minutes", &v)?;
        }
        if let Some(v) = self.builds_listed {
            set("builds_listed", &v)?;
        }
        if let Some(v) = self.ask_before_deploy {
            set("ask_before_deploy", &v)?;
        }
        if let Some(v) = &self.theme_color {
            set("theme_color", v)?;
        }
        tx.commit()
    }
}

/// The settings in the database, over what otto was started with for the
/// ones never set.
fn read(c: &Connection, start: &Settings) -> rusqlite::Result<Settings> {
    c.query_row(
        "SELECT check_minutes, deploy_wait_minutes, builds_listed, ask_before_deploy, theme_color \
         FROM settings WHERE id = 1",
        [],
        |r| {
            Ok(Settings {
                check_minutes: r.get::<_, Option<_>>(0)?.unwrap_or(start.check_minutes),
                deploy_wait_minutes: r
                    .get::<_, Option<_>>(1)?
                    .unwrap_or(start.deploy_wait_minutes),
                builds_listed: r.get::<_, Option<_>>(2)?.unwrap_or(start.builds_listed),
                ask_before_deploy: r.get::<_, Option<_>>(3)?.unwrap_or(start.ask_before_deploy),
                theme_color: r
                    .get::<_, Option<_>>(4)?
                    .unwrap_or_else(|| start.theme_color.clone()),
            })
        },
    )
}

/// The settings, shared by everything that uses them.
#[derive(Clone)]
pub struct SettingsStore {
    db: Db,
    /// What otto was started with.
    start: Settings,
    now: watch::Sender<Settings>,
}

impl SettingsStore {
    pub async fn open(db: Db, start: Settings) -> anyhow::Result<Self> {
        let first = start.clone();
        let now = db.call(move |c| Ok(read(c, &first)?)).await?;
        Ok(Self {
            db,
            start,
            now: watch::Sender::new(now),
        })
    }

    pub fn get(&self) -> Settings {
        self.now.borrow().clone()
    }

    /// The settings now, and word of each change to them.
    pub fn watch(&self) -> watch::Receiver<Settings> {
        self.now.subscribe()
    }

    pub(crate) async fn change(&self, change: Change) -> ApiResult<Settings> {
        change.check().map_err(ApiError::BadRequest)?;
        let (start, sender) = (self.start.clone(), self.now.clone());
        let now = self
            .db
            .call(move |c| {
                change.write(c)?;
                let now = read(c, &start)?;
                // Sent while the database is held, so two changes at once
                // can't leave the older one in use.
                sender.send_replace(now.clone());
                Ok(now)
            })
            .await?;
        Ok(now)
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/settings", get(one).patch(patch))
}

async fn one(_: Caller, State(state): State<AppState>) -> Json<Settings> {
    Json(state.settings.get())
}

async fn patch(
    caller: Caller,
    State(state): State<AppState>,
    body: Result<Json<Change>, JsonRejection>,
) -> ApiResult<Json<Settings>> {
    let Json(change) = body.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let now = state.settings.change(change).await?;
    tracing::info!(user = caller.user, "settings changed");
    Ok(Json(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestApp;
    use axum::http::{Method, StatusCode};
    use serde_json::{Value, json};

    async fn patch(app: &TestApp, body: Value) -> (StatusCode, Value) {
        app.request_with(Method::PATCH, "/api/settings", Some(body), &[])
            .await
    }

    #[tokio::test]
    async fn changes_only_what_is_given_and_null_puts_it_back() {
        let app = TestApp::new().await;
        let first = json!({
            "check_minutes": 10, "deploy_wait_minutes": 17, "builds_listed": 20,
            "ask_before_deploy": true, "theme_color": "blue",
        });
        assert_eq!(
            app.get("/api/settings").await,
            (StatusCode::OK, first.clone())
        );

        let (code, now) = patch(
            &app,
            json!({"check_minutes": 30, "ask_before_deploy": false, "theme_color": "green"}),
        )
        .await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            now,
            json!({
                "check_minutes": 30, "deploy_wait_minutes": 17, "builds_listed": 20,
                "ask_before_deploy": false, "theme_color": "green",
            })
        );
        assert_eq!(app.get("/api/settings").await.1, now);

        let clear = json!({"check_minutes": null, "ask_before_deploy": null, "theme_color": null});
        assert_eq!(patch(&app, clear).await.1, first);
    }

    #[tokio::test]
    async fn refuses_what_wont_do_and_changes_nothing() {
        let app = TestApp::new().await;
        for bad in [
            json!({"check_minutes": 4}),
            json!({"check_minutes": 1441}),
            json!({"check_minutes": "10"}),
            json!({"check_minutes": -10}),
            json!({"deploy_wait_minutes": 15}),
            json!({"builds_listed": 0}),
            json!({"builds_listed": 101}),
            json!({"ask_before_deploy": "no"}),
            json!({"theme_color": "teal"}),
            json!({"apps": "x=y/z"}),
            json!({"builds_listed": 50, "deploy_wait_minutes": 1}),
        ] {
            let (code, body) = patch(&app, bad.clone()).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");
            assert!(body["error"]["message"].is_string(), "{bad}: {body}");
        }
        assert_eq!(app.state.settings.get(), Settings::default());
    }

    #[tokio::test]
    async fn uses_what_otto_started_with_until_its_set_here() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("otto.db");
        let start = |check_minutes| Settings {
            check_minutes,
            ..Default::default()
        };
        let store = SettingsStore::open(Db::open(&path).unwrap(), start(3))
            .await
            .unwrap();
        assert_eq!(store.get().check_minutes, 3);
        let change = Change {
            check_minutes: Some(Some(60)),
            ..Default::default()
        };
        store.change(change).await.unwrap();
        drop(store);
        let store = SettingsStore::open(Db::open(&path).unwrap(), start(3))
            .await
            .unwrap();
        assert_eq!(store.get().check_minutes, 60, "kept over a restart");
    }

    #[tokio::test]
    async fn needs_the_owner_signed_in() {
        let app = TestApp::with_proxy().await;
        let (code, _) = app.get("/api/settings").await;
        assert_ne!(code, StatusCode::OK);
        let (code, _) = patch(&app, json!({"check_minutes": 30})).await;
        assert_ne!(code, StatusCode::OK);
        assert_eq!(app.state.settings.get(), Settings::default());
    }
}
