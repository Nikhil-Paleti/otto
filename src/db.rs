//! SQLite storage: opening the database, pragmas and schema migrations.
//!
//! One connection behind a mutex, as in slate and kite: otto is for one
//! person and writes a few rows per deploy.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, bail};
use rusqlite::Connection;

/// Schema migrations, applied in order. Index `i` moves the database from
/// `user_version = i` to `i + 1`. Never edit a migration that has shipped;
/// add a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_deploys.sql"),
    include_str!("../migrations/002_builds.sql"),
    include_str!("../migrations/003_settings.sql"),
    include_str!("../migrations/004_github_builds.sql"),
];

/// Handle to the database, cheap to clone.
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    /// Opens (or creates) the database at `path` and migrates it.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        Self::init(conn)
    }

    /// Opens a private in-memory database, for tests.
    pub fn open_in_memory() -> anyhow::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> anyhow::Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        run_migrations(&mut conn, MIGRATIONS)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs `f` with the connection on the blocking thread pool.
    pub async fn call<T, F>(&self, f: F) -> anyhow::Result<T>
    where
        F: FnOnce(&mut Connection) -> anyhow::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard)
        })
        .await?
    }
}

/// Current schema version stored in the database.
pub fn schema_version(conn: &Connection) -> rusqlite::Result<usize> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

fn run_migrations(conn: &mut Connection, migrations: &[&str]) -> anyhow::Result<()> {
    let current = schema_version(conn)?;
    if current > migrations.len() {
        bail!(
            "database schema is version {current}, newer than this otto binary knows ({}); \
             upgrade otto",
            migrations.len()
        );
    }
    for (i, sql) in migrations.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("applying migration {}", i + 1))?;
        tx.pragma_update(None, "user_version", i + 1)?;
        tx.commit()?;
        tracing::info!(version = i + 1, "applied migration");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: &[&str] = &["CREATE TABLE a (x INTEGER);", "CREATE TABLE b (y INTEGER);"];

    #[test]
    fn migrations_apply_once_in_order() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn, &TEST[..1]).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 1);
        run_migrations(&mut conn, TEST).unwrap();
        run_migrations(&mut conn, TEST).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 2);
    }

    #[test]
    fn refuses_a_newer_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn, TEST).unwrap();
        assert!(run_migrations(&mut conn, &TEST[..1]).is_err());
    }

    #[test]
    fn the_real_migrations_apply() {
        let db = Db::open_in_memory().unwrap();
        let v = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(db.call(|c| Ok(schema_version(c)?)))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len());
    }
}
