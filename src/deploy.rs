//! Running a deploy: otto starts the install script for one app and one
//! release, keeps every line it prints, and records how it ended.
//!
//! otto itself can't change anything on the server. The script
//! (deploy/otto-install) runs as root through one sudoers rule, takes only
//! an app name and a release tag, downloads that release from the app's own
//! repository, checks it, backs up, swaps, restarts, checks health, and puts
//! the old version back by itself when anything fails. Its exit code says
//! which way it went: 0 installed, 10 rolled back, 11 couldn't roll back,
//! 12 refused before changing anything.
//!
//! One deploy runs at a time, across all apps.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::apps::is_release_tag;
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::now_ms;

/// Lines kept per deploy, and characters per line. A deploy prints a few
/// dozen; these only stop a runaway script from filling the disk.
const MAX_LINES: i64 = 5000;
const MAX_LINE: usize = 2000;

/// A deploy as the history shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Deploy {
    pub id: i64,
    pub app: String,
    pub release: String,
    pub previous: Option<String>,
    pub kind: String,
    pub by_user: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub status: String,
    pub exit_code: Option<i64>,
}

/// One line the script printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub seq: i64,
    pub at: i64,
    pub text: String,
}

/// Whether a deploy moves forward or back to an older release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Deploy,
    Rollback,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Deploy => "deploy",
            Kind::Rollback => "rollback",
        }
    }
}

/// Starts deploys and answers questions about them.
#[derive(Clone)]
pub struct Deployer {
    db: Db,
    /// The program and its first arguments: by default
    /// `sudo -n /usr/local/sbin/otto-install`. otto adds the app and tag.
    command: Arc<Vec<String>>,
    /// Where the install script records what each app runs
    /// (`<dir>/<app>/current`).
    state_dir: Arc<PathBuf>,
    /// The deploy running now, if any.
    busy: Arc<Mutex<Option<i64>>>,
    /// How long otto waits for the script before stopping it.
    timeout: Duration,
}

impl Deployer {
    pub fn new(db: Db, command: Vec<String>, state_dir: PathBuf, timeout: Duration) -> Self {
        assert!(!command.is_empty(), "the install command is empty");
        Self {
            db,
            command: Arc::new(command),
            state_dir: Arc::new(state_dir),
            busy: Arc::default(),
            timeout,
        }
    }

    /// Marks deploys that were running when otto last stopped: otto never
    /// heard how they ended, so the page says so instead of "running".
    pub async fn mark_interrupted(&self) -> anyhow::Result<usize> {
        let now = now_ms();
        self.db
            .call(move |c| {
                Ok(c.execute(
                    "UPDATE deploys SET status = 'interrupted', finished_at = ?1 \
                     WHERE status = 'running'",
                    [now],
                )?)
            })
            .await
    }

    /// The release the install script last installed for `app`, if it has.
    /// An app deployed by hand has none until otto's first deploy.
    pub fn current(&self, app: &str) -> Option<String> {
        let path = self.state_dir.join(app).join("current");
        let text = std::fs::read_to_string(path).ok()?;
        let tag = text.trim();
        is_release_tag(tag).then(|| tag.to_owned())
    }

    /// The deploy running now, if any.
    pub fn running(&self) -> Option<i64> {
        self.busy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .filter(|id| *id > 0)
    }

    /// Starts deploying `release` of `app` and returns the deploy's id at
    /// once; the script runs on in the background. Refused while another
    /// deploy runs.
    pub async fn start(&self, app: &str, release: &str, kind: Kind, user: &str) -> ApiResult<i64> {
        if !is_release_tag(release) {
            return Err(ApiError::BadRequest(format!(
                "{release:?} isn't a release otto installs"
            )));
        }
        {
            let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
            if busy.is_some() {
                return Err(ApiError::Conflict(
                    "another deploy is running; wait for it to finish".into(),
                ));
            }
            // Held (with no id yet) until the row exists.
            *busy = Some(0);
        }
        let row = (
            app.to_owned(),
            release.to_owned(),
            self.current(app),
            kind.as_str(),
            user.to_owned(),
            now_ms(),
        );
        let inserted = self
            .db
            .call(move |c| {
                c.execute(
                    "INSERT INTO deploys (app, release, previous, kind, by_user, started_at, status) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running')",
                    params![row.0, row.1, row.2, row.3, row.4, row.5],
                )?;
                Ok(c.last_insert_rowid())
            })
            .await;
        let id = match inserted {
            Ok(id) => id,
            Err(e) => {
                *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Err(e.into());
            }
        };
        *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        tracing::info!(
            id,
            app,
            release,
            kind = kind.as_str(),
            user,
            "deploy started"
        );
        let this = self.clone();
        let (app, release) = (app.to_owned(), release.to_owned());
        tokio::spawn(async move {
            let (status, code) = this.run(id, &app, &release).await;
            if let Err(e) = this.finish(id, status, code).await {
                tracing::error!(
                    id,
                    error = format!("{e:#}"),
                    "couldn't record how a deploy ended"
                );
            }
            tracing::info!(id, app, release, status, "deploy finished");
            *this.busy.lock().unwrap_or_else(|e| e.into_inner()) = None;
        });
        Ok(id)
    }

    /// Runs the script to the end and says how it went.
    async fn run(&self, id: i64, app: &str, release: &str) -> (&'static str, Option<i32>) {
        let mut child = match Command::new(&self.command[0])
            .args(&self.command[1..])
            .arg(app)
            .arg(release)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                let line = format!("otto couldn't start {}: {e}", self.command.join(" "));
                self.say(id, 1, &line).await;
                return ("failed", None);
            }
        };
        let (tx, mut rx) = mpsc::channel::<String>(256);
        if let Some(out) = child.stdout.take() {
            forward(out, tx.clone());
        }
        if let Some(err) = child.stderr.take() {
            forward(err, tx.clone());
        }
        drop(tx);

        let deadline = tokio::time::Instant::now() + self.timeout;
        let mut seq = 0;
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(line)) => {
                    seq += 1;
                    if seq <= MAX_LINES {
                        self.say(id, seq, &line).await;
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    let _ = child.kill().await;
                    let line = format!(
                        "otto stopped the script after {} minutes without an end; \
                         check the app on the server",
                        self.timeout.as_secs() / 60
                    );
                    self.say(id, seq + 1, &line).await;
                    return ("failed", None);
                }
            }
        }
        let waited = tokio::time::timeout_at(deadline, child.wait()).await;
        let code = match waited {
            Ok(Ok(status)) => status.code(),
            _ => {
                let _ = child.kill().await;
                None
            }
        };
        let status = match code {
            Some(0) => "ok",
            Some(10) => "rolled_back",
            Some(11) => "broken",
            Some(12) => "refused",
            _ => "failed",
        };
        (status, code)
    }

    /// Records one line of the deploy's log.
    async fn say(&self, id: i64, seq: i64, text: &str) {
        let text: String = text.chars().take(MAX_LINE).collect();
        let at = now_ms();
        let saved = self
            .db
            .call(move |c| {
                c.execute(
                    "INSERT OR REPLACE INTO deploy_lines (deploy_id, seq, at, text) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![id, seq, at, text],
                )?;
                Ok(())
            })
            .await;
        if let Err(e) = saved {
            tracing::error!(id, error = format!("{e:#}"), "couldn't save a deploy line");
        }
    }

    async fn finish(&self, id: i64, status: &'static str, code: Option<i32>) -> anyhow::Result<()> {
        let now = now_ms();
        self.db
            .call(move |c| {
                c.execute(
                    "UPDATE deploys SET status = ?2, exit_code = ?3, finished_at = ?4 WHERE id = ?1",
                    params![id, status, code, now],
                )?;
                Ok(())
            })
            .await
    }

    /// The newest deploys, of one app or all.
    pub async fn history(&self, app: Option<String>, limit: i64) -> anyhow::Result<Vec<Deploy>> {
        self.db
            .call(move |c| {
                let mut stmt = c.prepare(&format!(
                    "SELECT {COLUMNS} FROM deploys WHERE ?1 IS NULL OR app = ?1 \
                     ORDER BY id DESC LIMIT ?2"
                ))?;
                let rows = stmt
                    .query_map(params![app, limit], deploy_from_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
    }

    /// One deploy and the lines it printed after `after`.
    pub async fn get(&self, id: i64, after: i64) -> anyhow::Result<Option<(Deploy, Vec<Line>)>> {
        self.db
            .call(move |c| {
                let Some(deploy) = c
                    .query_row(
                        &format!("SELECT {COLUMNS} FROM deploys WHERE id = ?1"),
                        [id],
                        deploy_from_row,
                    )
                    .optional()?
                else {
                    return Ok(None);
                };
                let mut stmt = c.prepare(
                    "SELECT seq, at, text FROM deploy_lines WHERE deploy_id = ?1 AND seq > ?2 \
                     ORDER BY seq",
                )?;
                let lines = stmt
                    .query_map(params![id, after], |r| {
                        Ok(Line {
                            seq: r.get(0)?,
                            at: r.get(1)?,
                            text: r.get(2)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(Some((deploy, lines)))
            })
            .await
    }
}

const COLUMNS: &str =
    "id, app, release, previous, kind, by_user, started_at, finished_at, status, exit_code";

fn deploy_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Deploy> {
    Ok(Deploy {
        id: r.get(0)?,
        app: r.get(1)?,
        release: r.get(2)?,
        previous: r.get(3)?,
        kind: r.get(4)?,
        by_user: r.get(5)?,
        started_at: r.get(6)?,
        finished_at: r.get(7)?,
        status: r.get(8)?,
        exit_code: r.get(9)?,
    })
}

/// Sends each line `from` prints down `to`, as text even when it isn't UTF-8.
fn forward(from: impl AsyncRead + Unpin + Send + 'static, to: mpsc::Sender<String>) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(from);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim_end_matches(['\n', '\r']).to_owned();
                    if to.send(line).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{fake_script, wait_for_end};

    fn deployer(script: &std::path::Path, state: &std::path::Path) -> Deployer {
        Deployer::new(
            Db::open_in_memory().unwrap(),
            vec![script.display().to_string()],
            state.to_owned(),
            Duration::from_secs(10),
        )
    }

    #[tokio::test]
    async fn keeps_every_line_and_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(
            dir.path(),
            "echo \"==> Installing $1 $2\"\necho oops >&2\nprintf 'no newline'\nexit 0\n",
        );
        let d = deployer(&script, dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "Nikhil")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "ok");
        assert_eq!(deploy.exit_code, Some(0));
        assert_eq!(deploy.by_user, "Nikhil");
        let mut texts: Vec<_> = lines.iter().map(|l| l.text.as_str()).collect();
        texts.sort_unstable();
        assert_eq!(
            texts,
            ["==> Installing slate main-90aac0b", "no newline", "oops"]
        );
        assert!(d.running().is_none());
    }

    #[tokio::test]
    async fn the_exit_code_says_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        for (code, status) in [
            (10, "rolled_back"),
            (11, "broken"),
            (12, "refused"),
            (1, "failed"),
        ] {
            let script = fake_script(dir.path(), &format!("exit {code}\n"));
            let d = deployer(&script, dir.path());
            let id = d
                .start("slate", "main-90aac0b", Kind::Deploy, "n")
                .await
                .unwrap();
            let (deploy, _) = wait_for_end(&d, id).await;
            assert_eq!(deploy.status, status, "exit {code}");
        }
    }

    #[tokio::test]
    async fn one_deploy_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "sleep 1\n");
        let d = deployer(&script, dir.path());
        let first = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        assert_eq!(d.running(), Some(first));
        let again = d.start("kite", "main-1234567", Kind::Deploy, "n").await;
        assert!(matches!(again, Err(ApiError::Conflict(_))));
        wait_for_end(&d, first).await;
        let next = d.start("kite", "main-1234567", Kind::Deploy, "n").await;
        assert!(next.is_ok(), "free again once the first ended");
    }

    #[tokio::test]
    async fn refuses_a_tag_that_isnt_a_release_before_running_anything() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "touch ran\n");
        let d = deployer(&script, dir.path());
        for bad in ["main-90aac0b; rm -rf /", "../../etc", "-h"] {
            let r = d.start("slate", bad, Kind::Deploy, "n").await;
            assert!(matches!(r, Err(ApiError::BadRequest(_))), "{bad}");
        }
        assert!(d.history(None, 10).await.unwrap().is_empty());
        assert!(d.running().is_none());
    }

    #[tokio::test]
    async fn stops_a_script_that_never_ends() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "echo starting\nexec sleep 30\n");
        let mut d = deployer(&script, dir.path());
        d.timeout = Duration::from_millis(300);
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "failed");
        assert!(lines.last().unwrap().text.contains("stopped the script"));
    }

    #[tokio::test]
    async fn a_missing_script_is_a_failed_deploy_that_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let d = deployer(&dir.path().join("nope"), dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "failed");
        assert!(lines[0].text.contains("couldn't start"));
    }

    #[tokio::test]
    async fn reads_what_the_script_recorded_and_marks_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "exit 0\n");
        let d = deployer(&script, dir.path());
        assert_eq!(d.current("slate"), None);
        std::fs::create_dir_all(dir.path().join("slate")).unwrap();
        std::fs::write(dir.path().join("slate/current"), "main-d89888c\n").unwrap();
        assert_eq!(d.current("slate").as_deref(), Some("main-d89888c"));
        std::fs::write(dir.path().join("slate/current"), "garbage\n").unwrap();
        assert_eq!(d.current("slate"), None);

        d.db.call(|c| {
            c.execute(
                "INSERT INTO deploys (app, release, kind, by_user, started_at, status) \
                     VALUES ('slate', 'main-1234567', 'deploy', 'n', 1, 'running')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(d.mark_interrupted().await.unwrap(), 1);
        let h = d.history(Some("slate".into()), 10).await.unwrap();
        assert_eq!(h[0].status, "interrupted");
        assert!(d.history(Some("kite".into()), 10).await.unwrap().is_empty());
    }
}
