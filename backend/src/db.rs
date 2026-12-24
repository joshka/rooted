//! SQLite persistence and merged query logic.
//!
//! The repository owns three things:
//! - schema lifecycle,
//! - simple record-level persistence for scans, entries, progress, and issues,
//! - merge helpers that combine a running scan with the previous completed scan.
//!
//! The code stays concrete rather than introducing a generic data-access layer because the schema is
//! intentionally small and tightly coupled to the product behavior.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::{
    Breadcrumb, DiffItem, DiffResponse, DiffSummary, EffectiveScan, Entry, EntryType, Freshness,
    OverviewResponse, PathNode, PathResponse, ProgressResponse, RunScanResponse, Scan, ScanIssue,
    ScanProgress, ScanStatus, TreemapResponse,
};

/// Single-process repository backed by one SQLite connection protected with a mutex.
pub struct Repository {
    connection: Mutex<Connection>,
}

impl Repository {
    /// Open the SQLite database, creating directories and schema when needed.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create database directory {}", parent.display()))?;
        }

        let connection = Connection::open(path)
            .with_context(|| format!("open sqlite database {}", path.display()))?;
        let repository = Self {
            connection: Mutex::new(connection),
        };
        repository.init_schema()?;
        Ok(repository)
    }

    /// Mark scans left running by a previous process as abandoned.
    pub fn mark_running_scans_abandoned(&self) -> anyhow::Result<()> {
        self.connection()?
            .execute(
                "UPDATE scan
                 SET status = 'abandoned', completed_at = ?1, error_message = COALESCE(error_message, 'process exited before scan finished')
                 WHERE status = 'running'",
                params![Utc::now().to_rfc3339()],
            )
            .context("mark running scans abandoned")?;
        Ok(())
    }

    /// Insert a new scan record and its initial progress row.
    pub fn start_scan(&self, root_path: &str, label: Option<String>) -> anyhow::Result<Scan> {
        let previous_scan_id = self.latest_completed_scan(root_path)?.map(|scan| scan.id);
        let started_at = Utc::now();
        let conn = self.connection()?;

        conn.execute(
            "INSERT INTO scan (root_path, started_at, status, label, previous_scan_id)
             VALUES (?1, ?2, 'running', ?3, ?4)",
            params![root_path, started_at.to_rfc3339(), label, previous_scan_id],
        )
        .context("insert scan")?;
        let id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO scan_progress (scan_id, current_path, files_processed, dirs_processed, bytes_observed, updated_at)
             VALUES (?1, NULL, 0, 0, 0, ?2)",
            params![id, started_at.to_rfc3339()],
        )
        .context("insert scan progress")?;
        drop(conn);

        self.get_scan(id)?
            .ok_or_else(|| anyhow!("scan {id} was inserted but not readable"))
    }

    /// Save entries in one transaction, replacing any saved earlier in the same scan.
    pub fn save_entries(&self, entries: &[Entry]) -> anyhow::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut conn = self.connection()?;
        let transaction = conn.transaction().context("begin saving entries")?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO entry (
                    scan_id, path, parent_path, name, entry_type, size_bytes, apparent_size_bytes,
                    file_count, child_count, modified_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(scan_id, path) DO UPDATE SET
                    parent_path = excluded.parent_path,
                    name = excluded.name,
                    entry_type = excluded.entry_type,
                    size_bytes = excluded.size_bytes,
                    apparent_size_bytes = excluded.apparent_size_bytes,
                    file_count = excluded.file_count,
                    child_count = excluded.child_count,
                    modified_at = excluded.modified_at",
            )?;
            for entry in entries {
                statement
                    .execute(params![
                        entry.scan_id,
                        entry.path,
                        entry.parent_path,
                        entry.name,
                        entry.entry_type.as_str(),
                        entry.size_bytes,
                        entry.apparent_size_bytes,
                        entry.file_count,
                        entry.child_count,
                        entry.modified_at.map(|value| value.to_rfc3339()),
                    ])
                    .with_context(|| format!("save entry {}", entry.path))?;
            }
        }
        transaction.commit().context("save entries")
    }

    /// Persist live progress counters for a running scan.
    pub fn update_progress(&self, progress: &ScanProgress) -> anyhow::Result<()> {
        self.connection()?
            .execute(
                "UPDATE scan_progress
                 SET current_path = ?2, files_processed = ?3, dirs_processed = ?4, bytes_observed = ?5, updated_at = ?6
                 WHERE scan_id = ?1",
                params![
                    progress.scan_id,
                    progress.current_path,
                    progress.files_processed,
                    progress.dirs_processed,
                    progress.bytes_observed,
                    progress.updated_at.to_rfc3339(),
                ],
            )
            .with_context(|| format!("update progress for scan {}", progress.scan_id))?;
        Ok(())
    }

    /// Record non-fatal scan issues, given as paths and messages, in one transaction.
    pub fn add_issues(&self, scan_id: i64, issues: &[(String, String)]) -> anyhow::Result<()> {
        if issues.is_empty() {
            return Ok(());
        }
        let mut conn = self.connection()?;
        let transaction = conn.transaction().context("begin saving scan issues")?;
        for (path, message) in issues {
            transaction
                .execute(
                    "INSERT INTO scan_issue (scan_id, path, message, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![scan_id, path, message, Utc::now().to_rfc3339()],
                )
                .with_context(|| format!("insert scan issue for {path}"))?;
        }
        transaction.commit().context("save scan issues")
    }

    /// Complete a scan successfully.
    pub fn complete_scan(&self, scan_id: i64) -> anyhow::Result<()> {
        self.connection()?
            .execute(
                "UPDATE scan SET status = 'completed', completed_at = ?2 WHERE id = ?1",
                params![scan_id, Utc::now().to_rfc3339()],
            )
            .with_context(|| format!("complete scan {scan_id}"))?;
        Ok(())
    }

    /// Mark a scan as failed and retain the error for the UI.
    pub fn fail_scan(&self, scan_id: i64, error_message: &str) -> anyhow::Result<()> {
        self.connection()?
            .execute(
                "UPDATE scan
                 SET status = 'failed', completed_at = ?2, error_message = ?3
                 WHERE id = ?1",
                params![scan_id, Utc::now().to_rfc3339(), error_message],
            )
            .with_context(|| format!("fail scan {scan_id}"))?;
        Ok(())
    }

    /// Record that a scan was stopped on purpose, and throw away what it had saved.
    pub fn cancel_scan(&self, scan_id: i64) -> anyhow::Result<()> {
        let mut conn = self.connection()?;
        let transaction = conn.transaction().context("begin cancelling a scan")?;
        transaction.execute(
            "UPDATE scan SET status = 'cancelled', completed_at = ?2 WHERE id = ?1",
            params![scan_id, Utc::now().to_rfc3339()],
        )?;
        transaction.execute("DELETE FROM entry WHERE scan_id = ?1", params![scan_id])?;
        transaction
            .commit()
            .with_context(|| format!("cancel scan {scan_id}"))
    }

    /// Return the scan row for an id when it exists.
    pub fn get_scan(&self, scan_id: i64) -> anyhow::Result<Option<Scan>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT id, root_path, started_at, completed_at, status, label, previous_scan_id, error_message
             FROM scan WHERE id = ?1",
        )?;

        statement
            .query_row(params![scan_id], |row| Self::map_scan(row))
            .optional()
            .context("load scan")
    }

    /// Return recent scans for a root or for all configured roots.
    pub fn list_scans(&self, root_path: Option<&str>) -> anyhow::Result<Vec<Scan>> {
        let conn = self.connection()?;
        let sql = if root_path.is_some() {
            "SELECT id, root_path, started_at, completed_at, status, label, previous_scan_id, error_message
             FROM scan WHERE root_path = ?1 ORDER BY started_at DESC"
        } else {
            "SELECT id, root_path, started_at, completed_at, status, label, previous_scan_id, error_message
             FROM scan ORDER BY started_at DESC"
        };
        let mut statement = conn.prepare(sql)?;
        let scans = if let Some(root_path) = root_path {
            statement
                .query_map(params![root_path], Self::map_scan)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            statement
                .query_map([], Self::map_scan)?
                .collect::<Result<Vec<_>, _>>()?
        };
        Ok(scans)
    }

    /// Return the latest running scan for a root if one exists.
    pub fn latest_running_scan(&self, root_path: &str) -> anyhow::Result<Option<Scan>> {
        self.find_scan_by_status(root_path, ScanStatus::Running)
    }

    /// Return the latest completed scan for a root if one exists.
    pub fn latest_completed_scan(&self, root_path: &str) -> anyhow::Result<Option<Scan>> {
        self.find_scan_by_status(root_path, ScanStatus::Completed)
    }

    /// Return scan progress for a scan id.
    pub fn get_progress(&self, scan_id: i64) -> anyhow::Result<Option<ScanProgress>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT scan_id, current_path, files_processed, dirs_processed, bytes_observed, updated_at
             FROM scan_progress WHERE scan_id = ?1",
        )?;
        statement
            .query_row(params![scan_id], |row| Self::map_progress(row))
            .optional()
            .context("load scan progress")
    }

    /// Return stored non-fatal issues for a scan.
    pub fn list_issues(&self, scan_id: i64, limit: usize) -> anyhow::Result<Vec<ScanIssue>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT id, scan_id, path, message, created_at
             FROM scan_issue
             WHERE scan_id = ?1
             ORDER BY created_at DESC
             LIMIT ?2",
        )?;
        let issues = statement
            .query_map(params![scan_id, limit as i64], |row| Self::map_issue(row))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(issues)
    }

    /// Resolve the effective scan context for merged endpoints.
    pub fn effective_scan(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<EffectiveScan> {
        let current_scan = match requested_scan_id {
            Some(scan_id) => self.get_scan(scan_id)?,
            None => self
                .latest_running_scan(root_path)?
                .or(self.latest_completed_scan(root_path)?),
        };
        let previous_scan = match current_scan.as_ref() {
            Some(scan) if scan.status == ScanStatus::Running => match scan.previous_scan_id {
                Some(previous_scan_id) => self.get_scan(previous_scan_id)?,
                None => None,
            },
            Some(scan) => match scan.previous_scan_id {
                Some(previous_scan_id) => self.get_scan(previous_scan_id)?,
                None => None,
            },
            None => None,
        };
        let progress = match current_scan.as_ref() {
            Some(scan) if scan.status == ScanStatus::Running => self.get_progress(scan.id)?,
            _ => None,
        };

        Ok(EffectiveScan {
            requested_scan_id,
            current_scan,
            previous_scan,
            progress,
        })
    }

    /// Build the overview response for a root.
    pub fn overview(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<OverviewResponse> {
        let effective_scan = self.effective_scan(root_path, requested_scan_id)?;
        let summary = self.merged_node(root_path, &effective_scan)?;
        let children = self.merged_children(root_path, &effective_scan)?;
        let comparison = match (&effective_scan.previous_scan, &effective_scan.current_scan) {
            (Some(previous_scan), Some(current_scan)) => Some(
                self.diff_between(previous_scan.id, current_scan.id, root_path)?
                    .summary,
            ),
            _ => None,
        };
        let issues = match effective_scan.current_scan.as_ref() {
            Some(scan) => self.list_issues(scan.id, 20)?,
            None => Vec::new(),
        };

        Ok(OverviewResponse {
            effective_scan,
            root_path: root_path.to_string(),
            summary,
            children,
            comparison,
            issues,
        })
    }

    /// Build a path detail response with breadcrumbs and merged child rows.
    pub fn path_detail(
        &self,
        root_path: &str,
        path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<PathResponse> {
        let effective_scan = self.effective_scan(root_path, requested_scan_id)?;
        let summary = self.merged_node(path, &effective_scan)?;
        let children = self.merged_children(path, &effective_scan)?;
        let issues = match effective_scan.current_scan.as_ref() {
            Some(scan) => self.list_issues(scan.id, 20)?,
            None => Vec::new(),
        };

        Ok(PathResponse {
            effective_scan,
            path: path.to_string(),
            breadcrumbs: build_breadcrumbs(root_path, path),
            summary,
            children,
            issues,
        })
    }

    /// Build a treemap response for the current drill-down path.
    pub fn treemap(
        &self,
        root_path: &str,
        path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<TreemapResponse> {
        let effective_scan = self.effective_scan(root_path, requested_scan_id)?;
        let summary = self.merged_node(path, &effective_scan)?;
        let children = self.merged_children(path, &effective_scan)?;

        Ok(TreemapResponse {
            effective_scan,
            path: path.to_string(),
            summary,
            children,
        })
    }

    /// Build the progress payload for the active scan context.
    pub fn progress(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<ProgressResponse> {
        let effective_scan = self.effective_scan(root_path, requested_scan_id)?;
        let issues = match effective_scan.current_scan.as_ref() {
            Some(scan) => self.list_issues(scan.id, 20)?,
            None => Vec::new(),
        };
        Ok(ProgressResponse {
            effective_scan,
            issues,
        })
    }

    /// Compare two scans for a path and its direct children.
    pub fn diff_between(
        &self,
        from_scan_id: i64,
        to_scan_id: i64,
        path: &str,
    ) -> anyhow::Result<DiffResponse> {
        let previous = self.get_entry(from_scan_id, path)?;
        let current = self.get_entry(to_scan_id, path)?;
        let children_from = self.list_children(from_scan_id, path)?;
        let children_to = self.list_children(to_scan_id, path)?;
        let summary = build_diff_summary(
            path,
            from_scan_id,
            to_scan_id,
            previous.as_ref(),
            current.as_ref(),
        );
        let mut items = Vec::new();
        let mut keys = BTreeSet::new();
        for entry in &children_from {
            keys.insert(entry.path.clone());
        }
        for entry in &children_to {
            keys.insert(entry.path.clone());
        }

        let from_map = children_from
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect::<BTreeMap<_, _>>();
        let to_map = children_to
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect::<BTreeMap<_, _>>();

        for key in keys {
            let previous = from_map.get(&key);
            let current = to_map.get(&key);
            let entry_type = current
                .map(|entry| entry.entry_type)
                .or_else(|| previous.map(|entry| entry.entry_type))
                .unwrap_or(EntryType::File);
            let name = current
                .map(|entry| entry.name.clone())
                .or_else(|| previous.map(|entry| entry.name.clone()))
                .unwrap_or_else(|| key.clone());
            items.push(DiffItem {
                path: key,
                name,
                entry_type,
                previous_size_bytes: previous.map(|entry| entry.size_bytes).unwrap_or(0),
                current_size_bytes: current.map(|entry| entry.size_bytes).unwrap_or(0),
                size_delta_bytes: current.map(|entry| entry.size_bytes as i64).unwrap_or(0)
                    - previous.map(|entry| entry.size_bytes as i64).unwrap_or(0),
                previous_file_count: previous.map(|entry| entry.file_count).unwrap_or(0),
                current_file_count: current.map(|entry| entry.file_count).unwrap_or(0),
                file_count_delta: current.map(|entry| entry.file_count as i64).unwrap_or(0)
                    - previous.map(|entry| entry.file_count as i64).unwrap_or(0),
            });
        }

        Ok(DiffResponse {
            path: path.to_string(),
            summary,
            children: items,
        })
    }

    /// Helper used by the run-scan endpoint response.
    pub fn run_scan_response(
        &self,
        root_path: &str,
        label: Option<String>,
    ) -> anyhow::Result<RunScanResponse> {
        Ok(RunScanResponse {
            scan: self.start_scan(root_path, label)?,
        })
    }

    fn init_schema(&self) -> anyhow::Result<()> {
        self.connection()?
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS scan (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     root_path TEXT NOT NULL,
                     started_at TEXT NOT NULL,
                     completed_at TEXT,
                     status TEXT NOT NULL,
                     label TEXT,
                     previous_scan_id INTEGER,
                     error_message TEXT
                 );
                 CREATE TABLE IF NOT EXISTS entry (
                     scan_id INTEGER NOT NULL,
                     path TEXT NOT NULL,
                     parent_path TEXT,
                     name TEXT NOT NULL,
                     entry_type TEXT NOT NULL,
                     size_bytes INTEGER NOT NULL,
                     apparent_size_bytes INTEGER,
                     file_count INTEGER NOT NULL,
                     child_count INTEGER NOT NULL,
                     modified_at TEXT,
                     PRIMARY KEY (scan_id, path)
                 );
                 CREATE INDEX IF NOT EXISTS idx_entry_scan_parent ON entry (scan_id, parent_path);
                 CREATE TABLE IF NOT EXISTS scan_progress (
                     scan_id INTEGER PRIMARY KEY,
                     current_path TEXT,
                     files_processed INTEGER NOT NULL,
                     dirs_processed INTEGER NOT NULL,
                     bytes_observed INTEGER NOT NULL,
                     updated_at TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS scan_issue (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     scan_id INTEGER NOT NULL,
                     path TEXT NOT NULL,
                     message TEXT NOT NULL,
                     created_at TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_scan_root_started ON scan (root_path, started_at DESC);",
            )
            .context("initialize database schema")?;
        self.add_apparent_size_column()
    }

    /// Upgrade databases from 0.1.0, which stored the apparent size as `size_bytes`.
    ///
    /// Old rows keep a null here, and reading them falls back to `size_bytes`.
    fn add_apparent_size_column(&self) -> anyhow::Result<()> {
        let conn = self.connection()?;
        let exists = conn
            .prepare("SELECT 1 FROM pragma_table_info('entry') WHERE name = 'apparent_size_bytes'")?
            .exists([])?;
        if !exists {
            conn.execute(
                "ALTER TABLE entry ADD COLUMN apparent_size_bytes INTEGER",
                [],
            )
            .context("add apparent size to stored entries")?;
        }
        Ok(())
    }

    fn connection(&self) -> anyhow::Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| anyhow!("sqlite connection mutex is poisoned"))
    }

    fn find_scan_by_status(
        &self,
        root_path: &str,
        status: ScanStatus,
    ) -> anyhow::Result<Option<Scan>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT id, root_path, started_at, completed_at, status, label, previous_scan_id, error_message
             FROM scan
             WHERE root_path = ?1 AND status = ?2
             ORDER BY started_at DESC
             LIMIT 1",
        )?;
        statement
            .query_row(params![root_path, status.as_str()], Self::map_scan)
            .optional()
            .context("find scan by status")
    }

    fn get_entry(&self, scan_id: i64, path: &str) -> anyhow::Result<Option<Entry>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT scan_id, path, parent_path, name, entry_type, size_bytes,
                    COALESCE(apparent_size_bytes, size_bytes), file_count, child_count, modified_at
             FROM entry WHERE scan_id = ?1 AND path = ?2",
        )?;
        statement
            .query_row(params![scan_id, path], |row| Self::map_entry(row))
            .optional()
            .context("load entry")
    }

    fn list_children(&self, scan_id: i64, parent_path: &str) -> anyhow::Result<Vec<Entry>> {
        let conn = self.connection()?;
        let mut statement = conn.prepare(
            "SELECT scan_id, path, parent_path, name, entry_type, size_bytes,
                    COALESCE(apparent_size_bytes, size_bytes), file_count, child_count, modified_at
             FROM entry WHERE scan_id = ?1 AND parent_path = ?2 ORDER BY size_bytes DESC, name ASC",
        )?;
        let entries = statement
            .query_map(params![scan_id, parent_path], |row| Self::map_entry(row))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    fn merged_node(&self, path: &str, effective_scan: &EffectiveScan) -> anyhow::Result<PathNode> {
        let current_entry = effective_scan
            .current_scan
            .as_ref()
            .and_then(|scan| self.get_entry(scan.id, path).transpose())
            .transpose()?;
        let previous_entry = effective_scan
            .previous_scan
            .as_ref()
            .and_then(|scan| self.get_entry(scan.id, path).transpose())
            .transpose()?;
        let merged_children = self.merged_children(path, effective_scan)?;

        if let Some(entry) = current_entry.as_ref() {
            return Ok(entry_to_node(entry, Freshness::Fresh, Some(entry.scan_id)));
        }

        if !merged_children.is_empty() {
            let entry_type = previous_entry
                .as_ref()
                .map(|entry| entry.entry_type)
                .unwrap_or(EntryType::Directory);
            let modified_at = previous_entry.as_ref().and_then(|entry| entry.modified_at);
            let freshness = if is_scanning_path(effective_scan.progress.as_ref(), path) {
                Freshness::Scanning
            } else if previous_entry.is_some() {
                Freshness::Stale
            } else {
                Freshness::Unknown
            };

            return Ok(PathNode {
                path: path.to_string(),
                name: name_for_path(path),
                entry_type,
                size_bytes: merged_children.iter().map(|child| child.size_bytes).sum(),
                apparent_size_bytes: merged_children
                    .iter()
                    .map(|child| child.apparent_size_bytes)
                    .sum(),
                file_count: merged_children.iter().map(|child| child.file_count).sum(),
                child_count: merged_children.len() as u64,
                modified_at,
                freshness,
                source_scan_id: effective_scan.current_scan.as_ref().map(|scan| scan.id),
            });
        }

        if let Some(entry) = previous_entry.as_ref() {
            let freshness = if is_scanning_path(effective_scan.progress.as_ref(), path) {
                Freshness::Scanning
            } else {
                Freshness::Stale
            };
            return Ok(entry_to_node(entry, freshness, Some(entry.scan_id)));
        }

        Ok(PathNode {
            path: path.to_string(),
            name: name_for_path(path),
            entry_type: EntryType::Directory,
            size_bytes: 0,
            apparent_size_bytes: 0,
            file_count: 0,
            child_count: 0,
            modified_at: None,
            freshness: Freshness::Unknown,
            source_scan_id: None,
        })
    }

    fn merged_children(
        &self,
        path: &str,
        effective_scan: &EffectiveScan,
    ) -> anyhow::Result<Vec<PathNode>> {
        let current_children = match effective_scan.current_scan.as_ref() {
            Some(scan) => self.list_children(scan.id, path)?,
            None => Vec::new(),
        };
        let previous_children = match effective_scan.previous_scan.as_ref() {
            Some(scan) => self.list_children(scan.id, path)?,
            None => Vec::new(),
        };

        let current_map = current_children
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect::<BTreeMap<_, _>>();
        let previous_map = previous_children
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect::<BTreeMap<_, _>>();

        let mut keys = BTreeSet::new();
        keys.extend(current_map.keys().cloned());
        keys.extend(previous_map.keys().cloned());

        let mut children = Vec::new();
        for key in keys {
            if let Some(entry) = current_map.get(&key) {
                children.push(entry_to_node(entry, Freshness::Fresh, Some(entry.scan_id)));
                continue;
            }
            if let Some(entry) = previous_map.get(&key) {
                let freshness = if is_scanning_path(effective_scan.progress.as_ref(), &entry.path) {
                    Freshness::Scanning
                } else {
                    Freshness::Stale
                };
                children.push(entry_to_node(entry, freshness, Some(entry.scan_id)));
            }
        }

        children.sort_by(|left, right| {
            right
                .size_bytes
                .cmp(&left.size_bytes)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(children)
    }

    fn map_scan(row: &rusqlite::Row<'_>) -> rusqlite::Result<Scan> {
        Ok(Scan {
            id: row.get(0)?,
            root_path: row.get(1)?,
            started_at: parse_datetime(row.get::<_, String>(2)?),
            completed_at: row.get::<_, Option<String>>(3)?.map(parse_datetime),
            status: ScanStatus::from_db(&row.get::<_, String>(4)?),
            label: row.get(5)?,
            previous_scan_id: row.get(6)?,
            error_message: row.get(7)?,
        })
    }

    fn map_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
        Ok(Entry {
            scan_id: row.get(0)?,
            path: row.get(1)?,
            parent_path: row.get(2)?,
            name: row.get(3)?,
            entry_type: EntryType::from_db(&row.get::<_, String>(4)?),
            size_bytes: row.get(5)?,
            apparent_size_bytes: row.get(6)?,
            file_count: row.get(7)?,
            child_count: row.get(8)?,
            modified_at: row.get::<_, Option<String>>(9)?.map(parse_datetime),
        })
    }

    fn map_progress(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScanProgress> {
        Ok(ScanProgress {
            scan_id: row.get(0)?,
            current_path: row.get(1)?,
            files_processed: row.get(2)?,
            dirs_processed: row.get(3)?,
            bytes_observed: row.get(4)?,
            updated_at: parse_datetime(row.get::<_, String>(5)?),
        })
    }

    fn map_issue(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScanIssue> {
        Ok(ScanIssue {
            id: row.get(0)?,
            scan_id: row.get(1)?,
            path: row.get(2)?,
            message: row.get(3)?,
            created_at: parse_datetime(row.get::<_, String>(4)?),
        })
    }
}

fn parse_datetime(input: String) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&input)
        .expect("stored timestamps are valid RFC3339")
        .with_timezone(&Utc)
}

fn entry_to_node(entry: &Entry, freshness: Freshness, source_scan_id: Option<i64>) -> PathNode {
    PathNode {
        path: entry.path.clone(),
        name: entry.name.clone(),
        entry_type: entry.entry_type,
        size_bytes: entry.size_bytes,
        apparent_size_bytes: entry.apparent_size_bytes,
        file_count: entry.file_count,
        child_count: entry.child_count,
        modified_at: entry.modified_at,
        freshness,
        source_scan_id,
    }
}

fn is_scanning_path(progress: Option<&ScanProgress>, candidate: &str) -> bool {
    let Some(current_path) = progress.and_then(|progress| progress.current_path.as_deref()) else {
        return false;
    };
    current_path == candidate
        || current_path.starts_with(&(candidate.to_string() + std::path::MAIN_SEPARATOR_STR))
}

fn name_for_path(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn build_breadcrumbs(root_path: &str, path: &str) -> Vec<Breadcrumb> {
    let root = Path::new(root_path);
    let target = Path::new(path);
    let relative = target.strip_prefix(root).ok();
    let mut breadcrumbs = vec![Breadcrumb {
        path: root_path.to_string(),
        name: name_for_path(root_path),
    }];

    if let Some(relative) = relative {
        let mut current = root.to_path_buf();
        for component in relative.components() {
            current.push(component.as_os_str());
            breadcrumbs.push(Breadcrumb {
                path: current.to_string_lossy().to_string(),
                name: component.as_os_str().to_string_lossy().to_string(),
            });
        }
    }

    breadcrumbs
}

fn build_diff_summary(
    path: &str,
    from_scan_id: i64,
    to_scan_id: i64,
    previous: Option<&Entry>,
    current: Option<&Entry>,
) -> DiffSummary {
    let previous_size = previous.map(|entry| entry.size_bytes).unwrap_or(0);
    let current_size = current.map(|entry| entry.size_bytes).unwrap_or(0);
    let previous_file_count = previous.map(|entry| entry.file_count).unwrap_or(0);
    let current_file_count = current.map(|entry| entry.file_count).unwrap_or(0);

    DiffSummary {
        path: path.to_string(),
        from_scan_id,
        to_scan_id,
        previous_size_bytes: previous_size,
        current_size_bytes: current_size,
        size_delta_bytes: current_size as i64 - previous_size as i64,
        previous_file_count,
        current_file_count,
        file_count_delta: current_file_count as i64 - previous_file_count as i64,
    }
}
