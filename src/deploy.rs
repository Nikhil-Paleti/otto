//! Running a deploy: otto starts the install script for one app and one
//! release, follows what it prints, and records how it ended.
//!
//! otto itself can't change anything on the server. The script
//! (deploy/otto-install) runs as root through one sudoers rule, takes only
//! an app name, a release tag and a run id, downloads that release from
//! the app's own repository, checks it, backs up, swaps, restarts, checks
//! health, and puts the old version back by itself when anything fails.
//!
//! The script starts the install as its own systemd unit and returns at
//! once. The unit writes its output to `<state dir>/runs/<run>/log` and,
//! once that is complete, `<state dir>/runs/<run>/result.json` with its
//! exit code: 0 installed, 10 rolled back, 11 couldn't roll back, 12
//! refused before changing anything, 13 the build failed. otto reads that folder, so an install
//! carries on while otto restarts, and otto picks it up again when it
//! comes back. That is what lets otto install itself.
//!
//! One deploy runs at a time, across all apps. A deploy that GitHub builds
//! first (src/building.rs) waits for that without holding up the others.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::apps::is_release_tag;
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::now_ms;

/// Lines kept per deploy, and characters per line. A deploy prints a few
/// dozen; these only stop a runaway script from filling the disk.
const MAX_LINES: i64 = 5000;
const MAX_LINE: usize = 2000;
/// Where the install's log starts in a deploy that GitHub built first. The
/// lines before it say how the build went.
const BUILD_LINES: i64 = 1000;
/// How long the script may take to start the install's unit and return.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);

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
    /// The page of the run on GitHub that builds or built it, if otto
    /// started one.
    pub build_url: Option<String>,
}

/// One line the script printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub seq: i64,
    pub at: i64,
    pub text: String,
}

/// Whether a deploy moves forward, back to an older release, or puts live
/// what the server first builds itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Deploy,
    Rollback,
    Build,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Deploy => "deploy",
            Kind::Rollback => "rollback",
            Kind::Build => "build",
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
    /// How long after a deploy starts otto stops waiting for its result,
    /// asked again while it waits.
    wait: Arc<dyn Fn() -> Duration + Send + Sync>,
    /// How often otto looks at a running install's folder.
    poll: Duration,
}

impl Deployer {
    pub fn new(
        db: Db,
        command: Vec<String>,
        state_dir: PathBuf,
        wait: impl Fn() -> Duration + Send + Sync + 'static,
    ) -> Self {
        assert!(!command.is_empty(), "the install command is empty");
        Self {
            db,
            command: Arc::new(command),
            state_dir: Arc::new(state_dir),
            busy: Arc::default(),
            wait: Arc::new(wait),
            poll: Duration::from_millis(500),
        }
    }

    /// Looks at a running install's folder this often (tests look often).
    #[cfg(test)]
    pub(crate) fn poll_every(mut self, every: Duration) -> Self {
        self.poll = every;
        self
    }

    /// Picks up the deploy that was running when otto last stopped, as when
    /// otto installs itself: if its install left a folder, otto follows it
    /// to the end again. Any other deploy left running never started an
    /// install otto can follow, so the page says it was interrupted. One that
    /// GitHub still builds is left alone. Returns how many were picked up and
    /// how many marked.
    pub async fn resume(&self) -> anyhow::Result<(usize, usize)> {
        let running = self
            .db
            .call(|c| {
                let mut stmt = c.prepare(&format!(
                    "SELECT {COLUMNS} FROM deploys WHERE status = 'running' AND NOT {BUILDING} ORDER BY id DESC"
                ))?;
                let rows = stmt
                    .query_map([], |r| {
                        let d = deploy_from_row(r)?;
                        // Only what GitHub built has a time its install began.
                        let (first, since) = match r.get("installing_at")? {
                            Some(at) => (BUILD_LINES, at),
                            None => (0, d.started_at),
                        };
                        Ok((d, first, since))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await?;
        let mut resumed = 0;
        let mut lost = Vec::new();
        for (d, first, since) in running {
            let run = run_id(d.id, d.started_at);
            if resumed == 0 && self.run_dir(&run).is_dir() {
                *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = Some(d.id);
                tracing::info!(
                    id = d.id,
                    app = d.app,
                    release = d.release,
                    "following a deploy again"
                );
                self.spawn_follow(d.id, run, since, first, d.app, d.release);
                resumed += 1;
            } else {
                lost.push(d.id);
            }
        }
        let marked = lost.len();
        let now = now_ms();
        self.db
            .call(move |c| {
                for id in lost {
                    c.execute(
                        "UPDATE deploys SET status = 'interrupted', finished_at = ?2 \
                         WHERE id = ?1 AND status = 'running'",
                        params![id, now],
                    )?;
                }
                Ok(())
            })
            .await?;
        Ok((resumed, marked))
    }

    fn run_dir(&self, run: &str) -> PathBuf {
        self.state_dir.join("runs").join(run)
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
        self.free_of_builds(app).await?;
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
        let started_at = now_ms();
        let row = (
            app.to_owned(),
            release.to_owned(),
            self.current(app),
            // A build is stored as a deploy with `built` set.
            if kind == Kind::Rollback {
                "rollback"
            } else {
                "deploy"
            },
            user.to_owned(),
            started_at,
            kind == Kind::Build,
        );
        let inserted = self
            .db
            .call(move |c| {
                c.execute(
                    "INSERT INTO deploys (app, release, previous, kind, by_user, started_at, status, built) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7)",
                    params![row.0, row.1, row.2, row.3, row.4, row.5, row.6],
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
        let run = run_id(id, started_at);
        tokio::spawn(async move {
            match this.launch(id, kind, 0, &app, &release, &run).await {
                Ok(()) => this.spawn_follow(id, run, started_at, 0, app, release),
                Err((status, code)) => this.end(id, &app, &release, status, code).await,
            }
        });
        Ok(id)
    }

    /// The deploys that GitHub builds now, each with its run's id.
    pub async fn builds(&self) -> anyhow::Result<Vec<(Deploy, i64)>> {
        self.db
            .call(|c| {
                let mut stmt =
                    c.prepare(&format!("SELECT {COLUMNS} FROM deploys WHERE {BUILDING}"))?;
                let rows = stmt
                    .query_map([], |r| Ok((deploy_from_row(r)?, r.get("github_run")?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
    }

    /// Refuses while GitHub builds `app`: that build goes live by itself, over
    /// anything put live in the meantime.
    pub async fn free_of_builds(&self, app: &str) -> ApiResult<()> {
        match self.builds().await?.iter().any(|(d, _)| d.app == app) {
            true => Err(ApiError::Conflict(format!(
                "GitHub is building {app}, and otto deploys it when it's ready; to stop that, \
                 cancel the build on GitHub"
            ))),
            false => Ok(()),
        }
    }

    /// Writes down a deploy that GitHub has just started building. Returns
    /// its id and when it started.
    pub async fn start_build(
        &self,
        app: &str,
        release: &str,
        run: i64,
        url: &str,
        user: &str,
    ) -> anyhow::Result<(i64, i64)> {
        let started_at = now_ms();
        let current = self.current(app);
        tracing::info!(app, release, run, user, "build started on GitHub");
        let (app, release) = (app.to_owned(), release.to_owned());
        let (url, user) = (url.to_owned(), user.to_owned());
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO deploys (app, release, previous, kind, by_user, started_at, \
                     status, github_run, github_run_url) \
                     VALUES (?1, ?2, ?3, 'deploy', ?4, ?5, 'running', ?6, ?7)",
                    params![app, release, current, user, started_at, run, url],
                )?;
                Ok((c.last_insert_rowid(), started_at))
            })
            .await
    }

    /// Says which release a deploy that GitHub builds is of.
    pub async fn set_release(&self, id: i64, release: &str) -> anyhow::Result<()> {
        let release = release.to_owned();
        self.db
            .call(move |c| {
                c.execute(
                    "UPDATE deploys SET release = ?2 WHERE id = ?1 AND release <> ?2",
                    params![id, release],
                )?;
                Ok(())
            })
            .await
    }

    /// Installs what GitHub built, once no other deploy runs, and follows it
    /// to the end.
    pub async fn install_build(&self, id: i64, app: &str, release: &str) {
        while !self.take(id) {
            tokio::time::sleep(self.poll).await;
        }
        let (since, current) = (now_ms(), self.current(app));
        let started_at = self
            .db
            .call(move |c| {
                Ok(c.query_row(
                    "UPDATE deploys SET installing_at = ?2, previous = COALESCE(?3, previous) \
                     WHERE id = ?1 RETURNING started_at",
                    params![id, since, current],
                    |r| r.get(0),
                )?)
            })
            .await;
        let started = match started_at {
            Ok(started_at) => {
                let run = run_id(id, started_at);
                let launched = self.launch(id, Kind::Deploy, BUILD_LINES, app, release, &run);
                launched.await.map(|()| run)
            }
            Err(e) => {
                self.say_next(id, &format!("otto couldn't start the install: {e:#}"))
                    .await;
                Err(("failed", None))
            }
        };
        match started {
            Ok(run) => {
                self.spawn_follow(id, run, since, BUILD_LINES, app.into(), release.into());
            }
            Err((status, code)) => self.end(id, app, release, status, code).await,
        }
    }

    /// Makes this the deploy that runs now, unless another does.
    fn take(&self, id: i64) -> bool {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        *busy.get_or_insert(id) == id
    }

    /// Ends a deploy whose build didn't come to anything. Nothing changed.
    pub async fn build_failed(&self, id: i64, why: &str) {
        self.say_next(id, why).await;
        let failed = self.finish(id, "refused", Some(BUILD_FAILED as i32)).await;
        if let Err(e) = failed {
            tracing::error!(
                id,
                error = format!("{e:#}"),
                "couldn't record a failed build"
            );
        }
        tracing::info!(id, why, "build failed");
    }

    /// Every line of a deploy's log so far.
    pub async fn said(&self, id: i64) -> HashSet<String> {
        let lines = self.get(id, 0).await.ok().flatten().map(|(_, lines)| lines);
        let lines = lines.unwrap_or_default().into_iter();
        lines.map(|line| line.text).collect()
    }

    /// Adds a line to a deploy's log.
    pub async fn say_next(&self, id: i64, text: &str) {
        self.say(id, self.last_seq(id).await + 1, text).await;
    }

    /// Runs the script, which starts the install and returns. Its output
    /// goes into the log, after line `first`, only when it didn't start one,
    /// to say why.
    async fn launch(
        &self,
        id: i64,
        kind: Kind,
        first: i64,
        app: &str,
        release: &str,
        run: &str,
    ) -> Result<(), (&'static str, Option<i32>)> {
        let mut args = vec![app, release, run];
        if kind == Kind::Build {
            args.insert(0, "--build");
        }
        let output = match self.run(&args).await {
            Ok(output) => output,
            Err(why) => {
                self.say(id, first + 1, &why).await;
                return Err(("failed", None));
            }
        };
        let code = output.status.code();
        if code == Some(0) {
            return Ok(());
        }
        let mut seq = 0;
        for text in [&output.stdout, &output.stderr] {
            for line in String::from_utf8_lossy(text).lines() {
                seq += 1;
                if seq <= MAX_LINES {
                    self.say(id, first + seq, line).await;
                }
            }
        }
        Err((status_of(code), code))
    }

    /// Runs the script with these arguments until it returns; when it can't,
    /// says why.
    async fn run(&self, args: &[&str]) -> Result<Output, String> {
        let child = Command::new(&self.command[0])
            .args(&self.command[1..])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("otto couldn't start {}: {e}", self.command.join(" ")))?;
        match tokio::time::timeout(LAUNCH_TIMEOUT, child.wait_with_output()).await {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(e)) => Err(format!("otto lost the install script: {e}")),
            Err(_) => Err(format!(
                "the install script didn't answer within {}s",
                LAUNCH_TIMEOUT.as_secs()
            )),
        }
    }

    /// Asks the script for something that isn't a deploy, and returns what it
    /// answers or, in its own words, why it refuses.
    pub async fn ask(&self, args: &[&str]) -> Result<String, String> {
        let output = self.run(args).await?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        let why = said.lines().rfind(|l| !l.trim().is_empty());
        Err(why
            .map(|l| l.trim_start_matches("otto-install: ").to_owned())
            .unwrap_or_else(|| format!("the install script ended with {}", output.status)))
    }

    /// Follows a started install in the background until it ends.
    fn spawn_follow(
        &self,
        id: i64,
        run: String,
        since: i64,
        first: i64,
        app: String,
        release: String,
    ) {
        let this = self.clone();
        tokio::spawn(async move {
            let (status, code) = this.follow(id, &run, since, first, &app, &release).await;
            this.end(id, &app, &release, status, code).await;
        });
    }

    /// Copies the install's log into the deploy's lines as it grows, until
    /// its result appears or it takes too long, counted from `since`. Line n
    /// of the log is line `first` + n of the deploy, so after a restart otto
    /// adds only what it hadn't seen.
    async fn follow(
        &self,
        id: i64,
        run: &str,
        since: i64,
        first: i64,
        app: &str,
        release: &str,
    ) -> (&'static str, Option<i32>) {
        let dir = self.run_dir(run);
        let seen = self.last_seq(id).await - first;
        let mut log = LogReader::default();
        loop {
            // The result is written after the log is complete, so look for
            // it first: if it's there, the log read next is whole.
            let result = std::fs::read(dir.join("result.json")).ok();
            let trouble = match log.read(&dir.join("log"), result.is_some()) {
                Ok(lines) => {
                    for text in lines {
                        log.count += 1;
                        if log.count > seen && log.count <= MAX_LINES {
                            self.say(id, first + log.count, &text).await;
                        }
                    }
                    None
                }
                Err(e) => Some(e.to_string()),
            };
            let next = first + log.count.max(seen).max(0) + 1;
            if let Some(bytes) = result {
                return match serde_json::from_slice::<RunResult>(&bytes) {
                    Ok(r) if r.app == app && r.release == release => {
                        (status_of(Some(r.code)), Some(r.code))
                    }
                    Ok(r) => {
                        let line = format!(
                            "the install's result is for {} {}, not this deploy",
                            r.app, r.release
                        );
                        self.say(id, next, &line).await;
                        ("failed", None)
                    }
                    Err(e) => {
                        let line = format!("otto couldn't read the install's result: {e}");
                        self.say(id, next, &line).await;
                        ("failed", None)
                    }
                };
            }
            let wait = (self.wait)();
            if now_ms() >= since.saturating_add(wait.as_millis() as i64) {
                let mut line = format!(
                    "otto stopped waiting for the install after {} minutes; check {app} on the server",
                    wait.as_secs() / 60
                );
                if let Some(why) = &trouble {
                    line.push_str(&format!(" (otto couldn't read its log: {why})"));
                }
                self.say(id, next, &line).await;
                return ("failed", None);
            }
            tokio::time::sleep(self.poll).await;
        }
    }

    /// The last line saved for a deploy, 0 if none.
    async fn last_seq(&self, id: i64) -> i64 {
        self.db
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT COALESCE(MAX(seq), 0) FROM deploy_lines WHERE deploy_id = ?1",
                    [id],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap_or(0)
    }

    /// Records how a deploy ended and frees otto for the next one.
    async fn end(
        &self,
        id: i64,
        app: &str,
        release: &str,
        status: &'static str,
        code: Option<i32>,
    ) {
        if let Err(e) = self.finish(id, status, code).await {
            tracing::error!(
                id,
                error = format!("{e:#}"),
                "couldn't record how a deploy ended"
            );
        }
        tracing::info!(id, app, release, status, "deploy finished");
        *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
        self.history_before(app, None, limit).await
    }

    /// The newest deploys from before the one with id `before`.
    pub async fn history_before(
        &self,
        app: Option<String>,
        before: Option<i64>,
        limit: i64,
    ) -> anyhow::Result<Vec<Deploy>> {
        self.db
            .call(move |c| {
                let mut stmt = c.prepare(&format!(
                    "SELECT {COLUMNS} FROM deploys \
                     WHERE (?1 IS NULL OR app = ?1) AND (?2 IS NULL OR id < ?2) \
                     ORDER BY id DESC LIMIT ?3"
                ))?;
                let rows = stmt
                    .query_map(params![app, before, limit], deploy_from_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
    }

    /// When the server started building what `app` runs now, as GitHub
    /// writes times; `None` when `current` came from a release or by hand.
    pub async fn built_at(&self, app: &str, current: &str) -> anyhow::Result<Option<String>> {
        let (app, current) = (app.to_owned(), current.to_owned());
        self.db
            .call(move |c| {
                let newest = c
                    .query_row(
                        "SELECT built, release, strftime('%Y-%m-%dT%H:%M:%SZ', started_at / 1000, 'unixepoch') \
                         FROM deploys WHERE app = ?1 AND status = 'ok' ORDER BY id DESC LIMIT 1",
                        [app],
                        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?, r.get(2)?)),
                    )
                    .optional()?;
                Ok(newest
                    .filter(|(built, release, _)| *built && *release == current)
                    .map(|(_, _, at)| at))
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

const COLUMNS: &str = "id, app, release, previous, kind, by_user, started_at, finished_at, \
     status, exit_code, built, github_run, github_run_url, installing_at";

/// The deploys that GitHub still builds.
const BUILDING: &str = "(status = 'running' AND github_run IS NOT NULL AND installing_at IS NULL)";

fn deploy_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Deploy> {
    let (mut kind, mut status): (String, String) = (r.get(4)?, r.get(8)?);
    let exit_code = r.get(9)?;
    if r.get(10)? {
        kind = Kind::Build.as_str().into();
    }
    // Stored as refused, since both changed nothing.
    if status == "refused" && exit_code == Some(BUILD_FAILED) {
        status = "build_failed".into();
    }
    // Stored as running, since it's under way.
    let run: Option<i64> = r.get(11)?;
    if status == "running" && run.is_some() && r.get::<_, Option<i64>>(13)?.is_none() {
        status = "building".into();
    }
    Ok(Deploy {
        id: r.get(0)?,
        app: r.get(1)?,
        release: r.get(2)?,
        previous: r.get(3)?,
        kind,
        by_user: r.get(5)?,
        started_at: r.get(6)?,
        finished_at: r.get(7)?,
        status,
        exit_code,
        build_url: r.get(12)?,
    })
}

/// A run's folder name: the deploy's id and when it started, so a run
/// never reuses the folder of an older one, even after otto's database is
/// started afresh.
fn run_id(id: i64, started_at: i64) -> String {
    format!("{id}-{started_at}")
}

/// The script's exit code when the build failed.
const BUILD_FAILED: i64 = 13;

/// What the script's exit code means, as stored.
fn status_of(code: Option<i32>) -> &'static str {
    match code {
        Some(0) => "ok",
        Some(10) => "rolled_back",
        Some(11) => "broken",
        Some(12 | 13) => "refused",
        _ => "failed",
    }
}

/// How an install ended, as the install writes it in `result.json`.
#[derive(Deserialize)]
struct RunResult {
    app: String,
    release: String,
    code: i32,
}

/// Reads a growing log a piece at a time and hands back whole lines.
#[derive(Default)]
struct LogReader {
    /// Bytes read so far.
    offset: u64,
    /// The start of a line whose end hasn't been written yet.
    partial: Vec<u8>,
    /// Lines handed out so far, which the caller counts.
    count: i64,
}

impl LogReader {
    /// The lines added since the last read. A last line with no newline is
    /// kept back until `to_end`, when the log is known to be complete. A
    /// log that isn't there yet has no lines.
    fn read(&mut self, path: &Path, to_end: bool) -> std::io::Result<Vec<String>> {
        let mut bytes = Vec::new();
        match std::fs::File::open(path) {
            Ok(mut f) => {
                f.seek(SeekFrom::Start(self.offset))?;
                f.read_to_end(&mut bytes)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.offset += bytes.len() as u64;
        self.partial.extend_from_slice(&bytes);
        let mut lines = Vec::new();
        while let Some(end) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            lines.push(text_of(&line));
        }
        if to_end && !self.partial.is_empty() {
            lines.push(text_of(&std::mem::take(&mut self.partial)));
        }
        Ok(lines)
    }
}

/// One line of the log as text, even when it isn't UTF-8.
fn text_of(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_end_matches(['\n', '\r'])
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{fake_install, fake_script, wait_for_end};

    fn deployer(script: &Path, state: &Path) -> Deployer {
        Deployer::new(
            Db::open_in_memory().unwrap(),
            vec![script.display().to_string()],
            state.to_owned(),
            || Duration::from_secs(10),
        )
        .poll_every(Duration::from_millis(10))
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[tokio::test]
    async fn a_failed_build_has_its_own_status() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(dir.path(), dir.path(), "exit 13");
        let d = deployer(&script, dir.path());
        let id = d
            .start("website", "main-90aac0b", Kind::Build, "n")
            .await
            .unwrap();
        let (deploy, _) = wait_for_end(&d, id).await;
        assert_eq!(
            (deploy.kind.as_str(), deploy.status.as_str()),
            ("build", "build_failed")
        );
    }

    #[tokio::test]
    async fn keeps_every_line_and_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(
            dir.path(),
            dir.path(),
            "echo \"==> Installing $1 $2\"; echo oops >&2; printf 'no newline'; exit 0",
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
        assert_eq!(
            texts(&lines),
            ["==> Installing slate main-90aac0b", "oops", "no newline"]
        );
        assert_eq!(
            lines.iter().map(|l| l.seq).collect::<Vec<_>>(),
            [1, 2, 3],
            "line n of the log is line n of the deploy"
        );
        assert!(d.running().is_none());
    }

    #[tokio::test]
    async fn passes_the_app_the_release_and_a_run_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(dir.path(), dir.path(), "echo \"$1 $2\"");
        let d = deployer(&script, dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(texts(&lines), ["slate main-90aac0b"]);
        let run = dir
            .path()
            .join("runs")
            .join(format!("{id}-{}", deploy.started_at));
        assert!(run.join("result.json").is_file(), "{run:?}");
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
            let script = fake_install(dir.path(), dir.path(), &format!("exit {code}"));
            let d = deployer(&script, dir.path());
            let id = d
                .start("slate", "main-90aac0b", Kind::Deploy, "n")
                .await
                .unwrap();
            let (deploy, _) = wait_for_end(&d, id).await;
            assert_eq!(deploy.status, status, "exit {code}");
            assert_eq!(deploy.exit_code, Some(code));
        }
    }

    #[tokio::test]
    async fn a_script_that_refuses_to_start_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(
            dir.path(),
            "echo \"otto-install: run $3 already exists\" >&2\nexit 12\n",
        );
        let d = deployer(&script, dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "refused");
        assert_eq!(deploy.exit_code, Some(12));
        assert!(lines[0].text.contains("already exists"), "{lines:?}");
    }

    #[tokio::test]
    async fn one_deploy_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(dir.path(), dir.path(), "sleep 1");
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
    async fn shows_lines_while_the_install_runs() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(dir.path(), dir.path(), "echo first; sleep 1; echo second");
        let d = deployer(&script, dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let mut saw_first_alone = false;
        for _ in 0..40 {
            let (deploy, lines) = d.get(id, 0).await.unwrap().unwrap();
            if deploy.status == "running" && texts(&lines) == ["first"] {
                saw_first_alone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_first_alone);
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "ok");
        assert_eq!(texts(&lines), ["first", "second"]);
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
    async fn stops_waiting_for_an_install_that_never_ends() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_install(dir.path(), dir.path(), "echo starting; sleep 30");
        let mut d = deployer(&script, dir.path());
        let wait = Arc::new(Mutex::new(Duration::from_secs(60)));
        let now = wait.clone();
        d.wait = Arc::new(move || *now.lock().unwrap());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(d.running(), Some(id));
        // A new setting counts for a deploy that's already running.
        *wait.lock().unwrap() = Duration::from_millis(300);
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "failed");
        assert_eq!(lines[0].text, "starting");
        assert!(lines.last().unwrap().text.contains("stopped waiting"));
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
    async fn a_result_for_another_deploy_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        // Writes a result naming another release.
        let script = fake_script(
            dir.path(),
            &format!(
                "mkdir -p {s}/runs/$3 && echo hi > {s}/runs/$3/log && \
                 echo '{{\"app\":\"slate\",\"release\":\"main-1111111\",\"code\":0}}' > {s}/runs/$3/result.json\n",
                s = dir.path().display()
            ),
        );
        let d = deployer(&script, dir.path());
        let id = d
            .start("slate", "main-90aac0b", Kind::Deploy, "n")
            .await
            .unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "failed");
        assert_eq!(texts(&lines)[0], "hi");
        assert!(lines[1].text.contains("not this deploy"), "{lines:?}");
    }

    #[tokio::test]
    async fn reads_what_the_script_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "exit 0\n");
        let d = deployer(&script, dir.path());
        assert_eq!(d.current("slate"), None);
        std::fs::create_dir_all(dir.path().join("slate")).unwrap();
        std::fs::write(dir.path().join("slate/current"), "main-d89888c\n").unwrap();
        assert_eq!(d.current("slate").as_deref(), Some("main-d89888c"));
        std::fs::write(dir.path().join("slate/current"), "garbage\n").unwrap();
        assert_eq!(d.current("slate"), None);
    }

    async fn insert_running(d: &Deployer, release: &'static str, started_at: i64) -> i64 {
        d.db.call(move |c| {
            c.execute(
                "INSERT INTO deploys (app, release, kind, by_user, started_at, status) \
                 VALUES ('otto', ?1, 'deploy', 'n', ?2, 'running')",
                params![release, started_at],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn picks_up_an_install_that_outlived_otto() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "exit 0\n");
        let d = deployer(&script, dir.path());
        let now = now_ms();
        // One otto lost track of (no folder), and the one it was following
        // when it stopped, with one line already saved.
        let lost = insert_running(&d, "main-1111111", now).await;
        let id = insert_running(&d, "main-2222222", now).await;
        d.say(id, 1, "==> Downloading").await;
        let run = dir.path().join("runs").join(format!("{id}-{now}"));
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(
            run.join("log"),
            "==> Downloading\n==> Stopping otto\n==> Done: otto runs main-2222222\n",
        )
        .unwrap();
        std::fs::write(
            run.join("result.json"),
            r#"{"app":"otto","release":"main-2222222","code":0,"finished_at":1}"#,
        )
        .unwrap();

        assert_eq!(d.resume().await.unwrap(), (1, 1));
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "ok");
        assert_eq!(
            texts(&lines),
            [
                "==> Downloading",
                "==> Stopping otto",
                "==> Done: otto runs main-2222222"
            ],
            "nothing twice"
        );
        let (gone, _) = d.get(lost, 0).await.unwrap().unwrap();
        assert_eq!(gone.status, "interrupted");
    }

    #[tokio::test]
    async fn picks_up_the_install_of_what_github_built() {
        let dir = tempfile::tempdir().unwrap();
        let d = deployer(&fake_script(dir.path(), "exit 0\n"), dir.path());
        // GitHub took longer than otto waits for an install.
        let (id, started_at) = d
            .start_build("otto", "main-2222222", 7, "https://x", "n")
            .await
            .unwrap();
        d.db.call(move |c| {
            let sql = "UPDATE deploys SET started_at = started_at - 60000, installing_at = ?2 \
                       WHERE id = ?1";
            c.execute(sql, params![id, now_ms()])?;
            Ok(())
        })
        .await
        .unwrap();
        d.say_next(id, "==> Building main-2222222 on GitHub").await;
        d.say(id, 1001, "==> Downloading").await;
        let run = dir.path().join(format!("runs/{id}-{}", started_at - 60000));
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("log"), "==> Downloading\n").unwrap();

        assert_eq!(d.resume().await.unwrap(), (1, 0));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            d.running(),
            Some(id),
            "the time for the install starts later"
        );
        std::fs::write(run.join("log"), "==> Downloading\n==> Done\n").unwrap();
        let result = r#"{"app":"otto","release":"main-2222222","code":0}"#;
        std::fs::write(run.join("result.json"), result).unwrap();
        let (deploy, lines) = wait_for_end(&d, id).await;
        assert_eq!(deploy.status, "ok");
        assert_eq!(
            texts(&lines),
            [
                "==> Building main-2222222 on GitHub",
                "==> Downloading",
                "==> Done"
            ]
        );
        assert_eq!(lines[2].seq, 1002);
    }

    #[tokio::test]
    async fn a_deploy_from_before_runs_had_folders_was_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_script(dir.path(), "exit 0\n");
        let d = deployer(&script, dir.path());
        let id = insert_running(&d, "main-1111111", 1).await;
        assert_eq!(d.resume().await.unwrap(), (0, 1));
        let (deploy, _) = d.get(id, 0).await.unwrap().unwrap();
        assert_eq!(deploy.status, "interrupted");
        assert!(d.running().is_none());
    }

    #[test]
    fn hands_out_whole_lines_and_the_last_one_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let mut r = LogReader::default();
        assert!(r.read(&log, false).unwrap().is_empty(), "no log yet");
        std::fs::write(&log, "one\ntw").unwrap();
        assert_eq!(r.read(&log, false).unwrap(), ["one"]);
        std::fs::write(&log, b"one\ntwo\r\nthr\xff").unwrap();
        assert_eq!(r.read(&log, false).unwrap(), ["two"]);
        assert_eq!(r.read(&log, true).unwrap(), ["thr\u{fffd}"]);
        assert!(r.read(&log, true).unwrap().is_empty());
    }
}
