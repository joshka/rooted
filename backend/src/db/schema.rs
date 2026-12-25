//! Opening the database file and keeping its schema up to date.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use rusqlite::{Connection, OpenFlags};
use tracing::warn;

/// Every schema change since version 1, oldest first.
///
/// `PRAGMA user_version` holds how many have been applied. To change the schema, add a statement
/// batch at the end. Never edit one that has been released.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE scan (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        root_path TEXT NOT NULL,
        started_at TEXT NOT NULL,
        completed_at TEXT,
        status TEXT NOT NULL,
        label TEXT,
        error_message TEXT
    );
    CREATE INDEX scan_by_root ON scan (root_path, status);
    -- Changes are saved against the previous scan, so scans of one root must not overlap.
    CREATE UNIQUE INDEX one_running_scan_per_root ON scan (root_path) WHERE status = 'running';

    -- Every path once. A root has parent 0 and its full path as its name.
    CREATE TABLE item (
        parent_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        id INTEGER NOT NULL,
        PRIMARY KEY (parent_id, name)
    ) WITHOUT ROWID;

    -- What an item became in a scan. It stays that way until its next row.
    CREATE TABLE item_change (
        item_id INTEGER NOT NULL,
        scan_id INTEGER NOT NULL,
        -- 0 removed, 1 folder, 2 file, 3 symlink, 4 other
        kind INTEGER NOT NULL,
        size_bytes INTEGER NOT NULL,
        apparent_size_bytes INTEGER NOT NULL,
        file_count INTEGER NOT NULL,
        child_count INTEGER NOT NULL,
        -- Milliseconds since 1970
        modified_at INTEGER,
        PRIMARY KEY (item_id, scan_id)
    ) WITHOUT ROWID;

    CREATE TABLE scan_issue (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        scan_id INTEGER NOT NULL,
        path TEXT NOT NULL,
        message TEXT NOT NULL,
        created_at TEXT NOT NULL
    );
    CREATE INDEX scan_issue_by_scan ON scan_issue (scan_id);
",
    "
    CREATE TABLE disk_sample (
        root_path TEXT NOT NULL,
        -- Seconds since 1970
        taken_at INTEGER NOT NULL,
        total_bytes INTEGER NOT NULL,
        used_bytes INTEGER NOT NULL,
        available_bytes INTEGER NOT NULL,
        PRIMARY KEY (root_path, taken_at)
    ) WITHOUT ROWID;
",
    "
    -- The folder read by a rescan of part of a root, and NULL for a full scan.
    ALTER TABLE scan ADD COLUMN partial_path TEXT;
",
    "
    -- The path each configured root had, so that its history can follow it.
    CREATE TABLE root (
        id TEXT PRIMARY KEY,
        path TEXT NOT NULL
    );
",
    "
    -- What alerts have already been sent.
    CREATE TABLE alert_state (key TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
",
    "
    -- What each scan suggests clearing.
    CREATE TABLE suggestion (
        scan_id INTEGER NOT NULL,
        path TEXT NOT NULL,
        rule TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        PRIMARY KEY (scan_id, path)
    ) WITHOUT ROWID;
",
    "
    -- How many files and folders inside a folder could not be read.
    ALTER TABLE item_change ADD COLUMN unreadable_count INTEGER NOT NULL DEFAULT 0;

    ALTER TABLE scan_issue ADD COLUMN cause TEXT NOT NULL DEFAULT 'other';
    UPDATE scan_issue SET cause = 'permission_denied'
        WHERE message LIKE 'Permission denied%' OR message LIKE 'Operation not permitted%';
    -- Every issue, including those past the number of paths stored for a scan.
    CREATE TABLE scan_issue_count (
        scan_id INTEGER NOT NULL,
        cause TEXT NOT NULL,
        count INTEGER NOT NULL,
        PRIMARY KEY (scan_id, cause)
    ) WITHOUT ROWID;
    INSERT INTO scan_issue_count
        SELECT scan_id, cause, count(*) FROM scan_issue GROUP BY scan_id, cause;
",
];

/// How long to wait for a lock held by another process, such as a backup.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Open the one connection that writes, creating or upgrading the database first.
pub fn open_writer(path: &Path) -> anyhow::Result<Connection> {
    set_old_database_aside(path)?;
    let mut connection = Connection::open(path)
        .with_context(|| format!("open sqlite database {}", path.display()))?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // With a write-ahead log, NORMAL can lose the last scan in a power cut but never corrupts.
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA journal_size_limit = 16777216;",
    )?;
    migrate(&mut connection).context("upgrade the database schema")?;
    Ok(connection)
}

/// Open a connection for reading, which is never blocked by the writer.
pub fn open_reader(path: &Path) -> anyhow::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)
        .with_context(|| format!("open sqlite database {} for reading", path.display()))?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    Ok(connection)
}

fn migrate(connection: &mut Connection) -> anyhow::Result<()> {
    let version = schema_version(connection)?;
    if version > MIGRATIONS.len() {
        bail!("the database was written by a newer version of rooted");
    }
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(version) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(migration)?;
        transaction.pragma_update(None, "user_version", index as i64 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}

fn schema_version(connection: &Connection) -> anyhow::Result<usize> {
    let version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(version)
}

/// Rename a database from before schema versions, whose scans are not converted.
fn set_old_database_aside(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let connection = Connection::open(path)
        .with_context(|| format!("open sqlite database {}", path.display()))?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    let has_tables = connection
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table'")?
        .exists([])?;
    if schema_version(&connection)? > 0 || !has_tables {
        return Ok(());
    }
    // Leaving write-ahead mode moves everything into the main file and removes the log files. It
    // fails if another process still has the database open.
    connection
        .query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))
        .context("prepare the old database for renaming")?;
    drop(connection);

    let kept = unused_name(path);
    fs::rename(path, &kept)
        .with_context(|| format!("rename the old database to {}", kept.display()))?;
    warn!(
        "scans from earlier versions are not converted. The old database is now {}, and a new one \
         was started",
        kept.display()
    );
    Ok(())
}

/// `rooted.old.db` next to `rooted.db`, or `rooted.old-2.db` if that exists, and so on.
fn unused_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|number| match number {
            1 => path.with_file_name(format!("{stem}.old{extension}")),
            _ => path.with_file_name(format!("{stem}.old-{number}{extension}")),
        })
        .find(|candidate| !candidate.exists())
        .expect("some number is unused")
}
