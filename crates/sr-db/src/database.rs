//! SQLite connection bootstrap, pragmas, WAL checkpointing, and transaction-wrapped migrations.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::Utc;
use rusqlite::{params, Connection};
use tracing::info;

use crate::backup::backup_connection_to_path;
use crate::error::{now_iso, DbError, DbResult};

const PREPARED_STATEMENT_CACHE_CAPACITY: usize = 64;

/// Mode passed to `PRAGMA wal_checkpoint(<mode>)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalCheckpointMode {
    Passive,
    Full,
    Restart,
    Truncate,
}

impl WalCheckpointMode {
    const fn as_sql(self) -> &'static str {
        match self {
            Self::Passive => "PASSIVE",
            Self::Full => "FULL",
            Self::Restart => "RESTART",
            Self::Truncate => "TRUNCATE",
        }
    }
}

/// Result row returned by SQLite `PRAGMA wal_checkpoint(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalCheckpointResult {
    pub busy: i64,
    pub log_frames: i64,
    pub checkpointed_frames: i64,
}

/// Thread-safe cloneable handle around a single SQLite writer connection.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    pub fn new(conn: Connection) -> Self {
        Self {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    pub fn lock(&self) -> DbResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| DbError::LockPoisoned("sqlite connection"))
    }

    /// Runs `PRAGMA wal_checkpoint(<mode>)`.
    pub fn wal_checkpoint(&self, mode: WalCheckpointMode) -> DbResult<WalCheckpointResult> {
        let conn = self.lock()?;
        let sql = format!("PRAGMA wal_checkpoint({});", mode.as_sql());
        let result = conn.query_row(&sql, [], |row| {
            Ok(WalCheckpointResult {
                busy: row.get(0)?,
                log_frames: row.get(1)?,
                checkpointed_frames: row.get(2)?,
            })
        })?;
        Ok(result)
    }

    /// Runs `PRAGMA wal_checkpoint(TRUNCATE)` for graceful shutdown.
    pub fn checkpoint_wal_truncate(&self) -> DbResult<WalCheckpointResult> {
        self.wal_checkpoint(WalCheckpointMode::Truncate)
    }
}

/// Opens SQLite, configures WAL/memory pragmas, creates a pre-migration backup when
/// upgrading an existing file database, and applies pending `*.sql` migrations in sorted order.
pub fn init_database(
    db_path: impl AsRef<Path>,
    migrations_dir: impl AsRef<Path>,
    backups_dir: Option<&Path>,
) -> DbResult<Database> {
    let db_path = db_path.as_ref();
    let migrations_dir = migrations_dir.as_ref();
    let is_memory = db_path.as_os_str() == ":memory:";
    let existed_before_open = !is_memory
        && db_path.exists()
        && fs::metadata(db_path).map(|m| m.len() > 0).unwrap_or(false);

    if !is_memory {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        if let Some(dir) = backups_dir {
            fs::create_dir_all(dir)?;
        }
    }

    let mut conn = if is_memory {
        Connection::open_in_memory()?
    } else {
        Connection::open(db_path)?
    };
    conn.set_prepared_statement_cache_capacity(PREPARED_STATEMENT_CACHE_CAPACITY);

    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -2000;",
    )?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version TEXT PRIMARY KEY,
           applied_at TEXT NOT NULL
         );",
    )?;

    let mut migration_files = Vec::new();
    for entry in fs::read_dir(migrations_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(file_name) = name.to_str() {
            if file_name.ends_with(".sql") {
                migration_files.push(file_name.to_owned());
            }
        }
    }
    migration_files.sort();

    let applied: HashSet<String> = {
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        set
    };

    let pending: Vec<String> = migration_files
        .into_iter()
        .filter(|file| !applied.contains(file))
        .collect();

    if !pending.is_empty() && existed_before_open {
        if let Some(dir) = backups_dir {
            let next_version = pending[0].strip_suffix(".sql").unwrap_or("unknown");
            let backup_file = dir.join(format!(
                "pre_migration_{next_version}_{}.db",
                Utc::now().timestamp_millis()
            ));
            backup_connection_to_path(&conn, &backup_file)?;
            info!(
                backup_file = %backup_file.display(),
                pending_count = pending.len(),
                "Created pre-migration SQLite backup"
            );
        }
    }

    for file in pending {
        let sql = fs::read_to_string(migrations_dir.join(&file))?;
        let tx = conn.transaction()?;
        tx.execute_batch(&sql)?;
        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![file, now_iso()],
        )?;
        tx.commit()?;
        info!(migration = %file, "Applied database migration");
    }

    Ok(Database::new(conn))
}
