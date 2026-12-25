//! Scan history in SQLite, and the queries behind the API.
//!
//! - [`schema`] opens the file and upgrades it,
//! - [`running`] holds scans in progress, in memory,
//! - [`save`] stores a finished scan as the changes since the previous one,
//! - [`items`] reads files and folders back as they were at any scan,
//! - [`disk_samples`] keeps how full each disk has been,
//! - `figures` reads what metrics report about a root,
//! - `alert_state` remembers which alerts have been sent,
//! - [`view`] combines the running and saved scans into what a root looks like,
//! - [`changes`] names what grew or shrank between two scans,
//! - [`history`] follows the size of one path over time,
//! - [`tree`] builds the nested response for the treemap,
//! - [`retention`] removes old scans,
//! - this module keeps the scan records and builds the API responses.
//!
//! One connection writes. Queries use their own connections, each inside a read transaction, so
//! they see one consistent state and are never blocked by a scan being saved.

mod alert_state;
mod changes;
pub mod disk_samples;
mod figures;
pub mod history;
mod items;
mod partial;
pub mod retention;
mod roots;
pub mod running;
mod save;
mod schema;
pub mod search;
mod suggestions;
mod tree;
pub mod view;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, anyhow, ensure};
use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use tracing::error;

use self::retention::Retention;
use self::running::RunningScan;
use self::view::{Contents, Running, View, name_of};
use crate::domain::{
    Breadcrumb, DiffItem, DiffResponse, DiffSummary, EffectiveScan, EntryType, Freshness,
    OverviewResponse, PathNode, PathResponse, ProgressResponse, Scan, ScanIssue, ScanProgress,
    ScanStatus, SmallFiles, TreemapResponse,
};
use crate::scanner::cancel::CancelFlag;

/// What is stored, and for how long.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageRules {
    /// Files below this size are not stored one by one, only as part of their folder's total.
    pub small_file_bytes: u64,
    pub retention: Retention,
}

impl Default for StorageRules {
    fn default() -> Self {
        Self {
            small_file_bytes: 1024 * 1024,
            retention: Retention::default(),
        }
    }
}

/// Everything rooted remembers about its scans.
pub struct Repository {
    path: PathBuf,
    rules: StorageRules,
    /// Connections for queries that are not in use. More are opened as needed.
    ///
    /// These close before the writer. The last connection to close clears the write-ahead log, and
    /// a read-only one cannot.
    readers: Mutex<Vec<Connection>>,
    writer: Mutex<Connection>,
    /// The latest scan of each root, as searches see it.
    search_indexes: Mutex<HashMap<String, Arc<search::Index>>>,
    running: Mutex<HashMap<i64, Arc<RunningScan>>>,
}

/// Columns read by [`read_scan`].
const SCAN_COLUMNS: &str =
    "id, root_path, started_at, completed_at, status, label, error_message, partial_path, (
        SELECT max(id) FROM scan AS previous
        WHERE previous.root_path = scan.root_path AND previous.status = 'completed'
            AND previous.partial_path IS NULL
            AND previous.id < scan.id
    ) AS previous_scan_id";

impl Repository {
    /// Open the database with default rules, creating it when needed.
    #[cfg(test)]
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::open_with(path, StorageRules::default())
    }

    /// Open the database, creating it and its directory when needed.
    ///
    /// A database from version 0.1.0 is renamed, and a new one is started.
    pub fn open_with(path: &Path, rules: StorageRules) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create database directory {}", parent.display()))?;
        }
        Ok(Self {
            writer: Mutex::new(schema::open_writer(path)?),
            path: path.to_path_buf(),
            rules,
            readers: Mutex::default(),
            search_indexes: Mutex::default(),
            running: Mutex::default(),
        })
    }

    /// Mark scans left running by a previous process as abandoned.
    pub fn mark_running_scans_abandoned(&self) -> anyhow::Result<()> {
        self.writer()?
            .execute(
                "UPDATE scan
                 SET status = 'abandoned', completed_at = ?1,
                     error_message = COALESCE(error_message, 'process exited before scan finished')
                 WHERE status = 'running'",
                [Utc::now().to_rfc3339()],
            )
            .context("mark running scans abandoned")?;
        Ok(())
    }

    /// Record a new scan. Fails if the root is already being scanned.
    ///
    /// This waits while another scan is being saved, so call it where blocking is allowed.
    #[cfg(test)]
    pub fn start_scan(&self, root_path: &str, label: Option<String>) -> anyhow::Result<Scan> {
        self.start_partial_scan(root_path, None, label)
    }

    /// [`Self::start_scan`] for a rescan of one folder, or a full scan if `partial_path` is `None`.
    pub fn start_partial_scan(
        &self,
        root_path: &str,
        partial_path: Option<&str>,
        label: Option<String>,
    ) -> anyhow::Result<Scan> {
        let started_at = Utc::now();
        let id = {
            let writer = self.writer()?;
            writer
                .execute(
                    "INSERT INTO scan (root_path, started_at, status, label, partial_path)
                     VALUES (?1, ?2, 'running', ?3, ?4)",
                    params![root_path, started_at.to_rfc3339(), label, partial_path],
                )
                .context("insert scan")?;
            writer.last_insert_rowid()
        };
        let progress = ScanProgress {
            scan_id: id,
            current_path: None,
            files_processed: 0,
            dirs_processed: 0,
            bytes_observed: 0,
            updated_at: started_at,
        };
        self.running()?
            .insert(id, Arc::new(RunningScan::new(progress)));
        self.get_scan(id)?
            .ok_or_else(|| anyhow!("scan {id} was inserted but not readable"))
    }

    /// The in-memory results of a scan that has been started and not finished.
    pub fn running_scan(&self, scan_id: i64) -> anyhow::Result<Arc<RunningScan>> {
        self.running()?
            .get(&scan_id)
            .cloned()
            .ok_or_else(|| anyhow!("scan {scan_id} is not running"))
    }

    /// Record non-fatal scan issues, given as paths and messages, in one transaction.
    pub fn add_issues(&self, scan_id: i64, issues: &[(String, String)]) -> anyhow::Result<()> {
        if issues.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer()?;
        let transaction = writer.transaction().context("begin saving scan issues")?;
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

    /// Save the results of a running scan and complete it, in one transaction, then remove scans
    /// that are past their time.
    ///
    /// If `cancel` is used before the end, nothing is saved, and the caller still has to record how
    /// the scan ended.
    pub fn complete_scan(&self, scan_id: i64, cancel: &CancelFlag) -> anyhow::Result<()> {
        let running = self.running_scan(scan_id)?;
        let scan = self
            .get_scan(scan_id)?
            .with_context(|| format!("scan {scan_id} was not found"))?;
        {
            let found = running.read()?;
            ensure!(
                scan.partial_path.is_some() || !found.tree.nodes().is_empty(),
                "the scan found nothing"
            );
            let mut writer = self.writer()?;
            let transaction = writer
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .context("begin saving the scan")?;
            let small = self.rules.small_file_bytes;
            let (root, check) = (&scan.root_path, || cancel.check());
            match &scan.partial_path {
                Some(path) => {
                    let previous = latest_completed_id(&transaction, root)?;
                    let before = match previous {
                        Some(id) => self.saved_view(&transaction, root, id).find(path)?,
                        None => None,
                    };
                    partial::save_subtree(
                        &transaction,
                        scan_id,
                        root,
                        Path::new(path),
                        &found.tree,
                        small,
                        check,
                    )?;
                    if let Some(previous) = previous {
                        let before = before.map_or(0, |folder| folder.node.size_bytes);
                        suggestions::save_rescan(
                            &transaction,
                            scan_id,
                            previous,
                            path,
                            &found.tree,
                            before,
                        )?;
                    }
                }
                None => {
                    save::save_tree(&transaction, scan_id, root, &found.tree, small, check)?;
                    suggestions::save(&transaction, scan_id, root, &found.tree)?;
                }
            }
            finish(&transaction, scan_id, ScanStatus::Completed, None)?;
            cancel.finish(|| transaction.commit().context("save the scan"))?;
        }
        self.running()?.remove(&scan_id);

        // The scan itself is safe by now, and the next one tries this again.
        if let Err(error) = self.remove_expired_scans(&scan.root_path, Utc::now()) {
            error!(
                "unable to remove old scans of {}: {error:#}",
                scan.root_path
            );
        }
        if let Err(error) = self.prepare_search(&scan.root_path) {
            error!("unable to prepare search for {}: {error:#}", scan.root_path);
        }
        Ok(())
    }

    /// Mark a running scan as failed, keeping the error for the UI and discarding its results.
    pub fn fail_scan(&self, scan_id: i64, error_message: &str) -> anyhow::Result<()> {
        let status = ScanStatus::Failed;
        finish(&*self.writer()?, scan_id, status, Some(error_message))?;
        self.running()?.remove(&scan_id);
        Ok(())
    }

    /// Record that a running scan was stopped on purpose, discarding its results.
    pub fn cancel_scan(&self, scan_id: i64) -> anyhow::Result<()> {
        finish(&*self.writer()?, scan_id, ScanStatus::Cancelled, None)?;
        self.running()?.remove(&scan_id);
        Ok(())
    }

    /// Remove a root's scans that are no longer kept under the retention rules.
    pub fn remove_expired_scans(&self, root_path: &str, now: DateTime<Utc>) -> anyhow::Result<()> {
        let retention = self.rules.retention;
        let completed: Vec<_> = self
            .list_scans(Some(root_path))?
            .into_iter()
            .rev()
            .filter(|scan| scan.status == ScanStatus::Completed)
            .filter_map(|scan| Some((scan.id, scan.completed_at?)))
            .collect();
        let mut expired = retention.expired(&completed, now);
        // A full scan makes the rescans before it part of history, so they are folded into it.
        if let Some((latest, _)) = completed.last() {
            let folded = self.read(|connection| {
                let ids = connection
                    .prepare(
                        "SELECT id FROM scan WHERE root_path = ?1 AND id < ?2
                             AND status = 'completed' AND partial_path IS NOT NULL",
                    )?
                    .query_map(params![root_path, latest], |row| row.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                Ok(ids)
            })?;
            expired.extend(folded);
        }
        let mut writer = self.writer()?;
        let transaction = writer.transaction()?;
        retention::remove_scans(&transaction, root_path, &expired)?;
        let cutoff = now - TimeDelta::days(retention.keep_all_days.into());
        retention::remove_leftovers(&transaction, root_path, cutoff)?;
        transaction.commit().context("remove old scans")
    }

    /// Return a scan by id.
    pub fn get_scan(&self, scan_id: i64) -> anyhow::Result<Option<Scan>> {
        self.read(|connection| get_scan(connection, scan_id))
    }

    /// Return scans of one root, or of all roots, newest first. Rescans of a folder are listed
    /// only while they run.
    pub fn list_scans(&self, root_path: Option<&str>) -> anyhow::Result<Vec<Scan>> {
        self.read(|connection| {
            let scans = connection
                .prepare_cached(&format!(
                    "SELECT {SCAN_COLUMNS} FROM scan
                     WHERE (?1 IS NULL OR root_path = ?1)
                         AND (partial_path IS NULL OR status = 'running')
                     ORDER BY id DESC"
                ))?
                .query_map([root_path], read_scan)?
                .collect::<Result<_, _>>()?;
            Ok(scans)
        })
    }

    /// Return the last scan of a root that completed, if any.
    pub fn latest_completed_scan(&self, root_path: &str) -> anyhow::Result<Option<Scan>> {
        self.read(|connection| latest_scan(connection, root_path, ScanStatus::Completed))
    }

    /// Build the overview response for a root.
    pub fn overview(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<OverviewResponse> {
        self.view(root_path, requested_scan_id, |effective_scan, view| {
            let (summary, children, small_files) = describe(view, root_path)?;
            let current = effective_scan.current_scan.as_ref();
            let comparison = match (&effective_scan.previous_scan, current) {
                (Some(previous), Some(current)) => {
                    let before = self.saved_view(view.connection, root_path, previous.id);
                    let before = before.root()?.map(|root| root.node);
                    Some(diff_summary(
                        root_path,
                        previous.id,
                        current.id,
                        before.as_ref(),
                        Some(&summary),
                    ))
                }
                _ => None,
            };
            Ok(OverviewResponse {
                issues: recent_issues(view.connection, current)?,
                effective_scan,
                root_path: root_path.to_string(),
                summary,
                children,
                small_files,
                comparison,
            })
        })
    }

    /// Build a path detail response with breadcrumbs and direct children.
    pub fn path_detail(
        &self,
        root_path: &str,
        path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<PathResponse> {
        self.view(root_path, requested_scan_id, |effective_scan, view| {
            let (summary, children, small_files) = describe(view, path)?;
            Ok(PathResponse {
                issues: recent_issues(view.connection, effective_scan.current_scan.as_ref())?,
                effective_scan,
                path: path.to_string(),
                breadcrumbs: build_breadcrumbs(root_path, path),
                summary,
                children,
                small_files,
            })
        })
    }

    /// Build a treemap response for the current drill-down path.
    pub fn treemap(
        &self,
        root_path: &str,
        path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<TreemapResponse> {
        self.view(root_path, requested_scan_id, |effective_scan, view| {
            let (summary, children, small_files) = describe(view, path)?;
            Ok(TreemapResponse {
                effective_scan,
                path: path.to_string(),
                summary,
                children,
                small_files,
            })
        })
    }

    /// Build the progress payload for the active scan context.
    pub fn progress(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
    ) -> anyhow::Result<ProgressResponse> {
        self.view(root_path, requested_scan_id, |effective_scan, view| {
            Ok(ProgressResponse {
                issues: recent_issues(view.connection, effective_scan.current_scan.as_ref())?,
                effective_scan,
            })
        })
    }

    /// Compare a path and its direct children between two scans of the same root, in either order.
    pub fn diff_between(
        &self,
        from_scan_id: i64,
        to_scan_id: i64,
        path: &str,
    ) -> anyhow::Result<DiffResponse> {
        let root_of = |scan_id| {
            let scan = self.get_scan(scan_id)?;
            let scan = scan.with_context(|| format!("scan {scan_id} was not found"))?;
            ensure!(
                scan.partial_path.is_none(),
                "scan {scan_id} is a rescan of one folder, which cannot be compared"
            );
            anyhow::Ok(scan.root_path)
        };
        let root_path = root_of(from_scan_id)?;
        ensure!(
            root_of(to_scan_id)? == root_path,
            "scans {from_scan_id} and {to_scan_id} are of different roots"
        );
        let side = |scan_id| {
            self.view(&root_path, Some(scan_id), |_, view| {
                let Some(node) = view.find(path)? else {
                    return Ok((None, HashMap::new()));
                };
                let children = view.contents(&node)?.listed.into_iter();
                let children = children.map(|child| (child.node.name.clone(), child.node));
                Ok((Some(node.node), children.collect::<HashMap<_, _>>()))
            })
        };
        let (previous, from) = side(from_scan_id)?;
        let (current, to) = side(to_scan_id)?;

        let names: BTreeSet<_> = from.keys().chain(to.keys()).collect();
        let children = names
            .into_iter()
            .filter_map(|name| {
                let (previous, current) = (from.get(name), to.get(name));
                let shown = current.or(previous)?;
                let diff = diff_summary(&shown.path, from_scan_id, to_scan_id, previous, current);
                Some(DiffItem {
                    path: diff.path,
                    name: shown.name.clone(),
                    entry_type: shown.entry_type,
                    previous_size_bytes: diff.previous_size_bytes,
                    current_size_bytes: diff.current_size_bytes,
                    size_delta_bytes: diff.size_delta_bytes,
                    previous_file_count: diff.previous_file_count,
                    current_file_count: diff.current_file_count,
                    file_count_delta: diff.file_count_delta,
                })
            })
            .collect();
        Ok(DiffResponse {
            path: path.to_string(),
            summary: diff_summary(
                path,
                from_scan_id,
                to_scan_id,
                previous.as_ref(),
                current.as_ref(),
            ),
            children,
        })
    }

    /// Look at a root as it was at a scan, or as it is now.
    pub fn view<T>(
        &self,
        root_path: &str,
        requested_scan_id: Option<i64>,
        look: impl FnOnce(EffectiveScan, &View<'_>) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        // Take the running scans before the database state. A scan that finishes in between is
        // then read from the database, and one that finishes later is still held here.
        let running_scans: HashMap<_, _> = self.running()?.clone();
        self.read(|connection| {
            let current_scan = match requested_scan_id {
                Some(scan_id) => {
                    get_scan(connection, scan_id)?.filter(|scan| scan.root_path == root_path)
                }
                None => match latest_scan(connection, root_path, ScanStatus::Running)? {
                    Some(running) => Some(running),
                    None => latest_scan(connection, root_path, ScanStatus::Completed)?,
                },
            };
            let previous_scan_id = current_scan.as_ref().and_then(|scan| scan.previous_scan_id);
            let previous_scan = match previous_scan_id {
                Some(scan_id) => get_scan(connection, scan_id)?,
                None => None,
            };
            let is_running = |scan: &&Scan| scan.status == ScanStatus::Running;
            let in_progress = current_scan.as_ref().filter(is_running);
            let running = in_progress.and_then(|scan| running_scans.get(&scan.id));
            let progress = match running {
                Some(running) => Some(running.progress()?.clone()),
                None => None,
            };
            let completed = current_scan
                .as_ref()
                .filter(|scan| scan.status == ScanStatus::Completed);
            let is_rescan = in_progress.is_some_and(|scan| scan.partial_path.is_some());
            // The present includes rescans made since the last full scan. A past scan does not.
            let saved_scan = match (requested_scan_id, completed) {
                (Some(_), Some(scan)) => Some(scan.id),
                (Some(_), None) if in_progress.is_none() => previous_scan_id,
                _ => latest_completed_id(connection, root_path)?,
            };
            let view = View {
                connection,
                root_path,
                saved_scan,
                saved_is_current: completed.is_some(),
                // A rescan of one folder changes nothing until it is saved.
                running: match (running.filter(|_| !is_rescan), &progress) {
                    (Some(running), Some(progress)) => Some(Running {
                        scan_id: progress.scan_id,
                        found: running.read()?,
                        current_path: progress.current_path.clone(),
                    }),
                    _ => None,
                },
                small_file_bytes: self.rules.small_file_bytes,
            };
            let effective_scan = EffectiveScan {
                requested_scan_id,
                current_scan,
                previous_scan,
                progress,
            };
            look(effective_scan, &view)
        })
    }

    /// Look at a root as it was at a completed scan.
    fn saved_view<'a>(
        &self,
        connection: &'a Connection,
        root_path: &'a str,
        scan_id: i64,
    ) -> View<'a> {
        View {
            connection,
            root_path,
            saved_scan: Some(scan_id),
            saved_is_current: true,
            running: None,
            small_file_bytes: self.rules.small_file_bytes,
        }
    }

    /// Run queries that all see the same state of the database.
    fn read<T>(&self, query: impl FnOnce(&Connection) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let idle = self.readers()?.pop();
        let mut connection = match idle {
            Some(connection) => connection,
            None => schema::open_reader(&self.path)?,
        };
        let transaction = connection.transaction().context("begin reading")?;
        let result = query(&transaction)?;
        transaction.finish()?;
        self.readers()?.push(connection);
        Ok(result)
    }

    fn writer(&self) -> anyhow::Result<MutexGuard<'_, Connection>> {
        self.writer
            .lock()
            .map_err(|_| anyhow!("the writing connection is poisoned"))
    }

    fn readers(&self) -> anyhow::Result<MutexGuard<'_, Vec<Connection>>> {
        self.readers
            .lock()
            .map_err(|_| anyhow!("the reading connections are poisoned"))
    }

    fn running(&self) -> anyhow::Result<MutexGuard<'_, HashMap<i64, Arc<RunningScan>>>> {
        self.running
            .lock()
            .map_err(|_| anyhow!("the running scans are poisoned"))
    }
}

/// Record how a scan ended.
fn finish(
    connection: &Connection,
    scan_id: i64,
    status: ScanStatus,
    error_message: Option<&str>,
) -> anyhow::Result<()> {
    connection
        .execute(
            "UPDATE scan SET status = ?2, completed_at = ?3, error_message = ?4 WHERE id = ?1",
            params![
                scan_id,
                status.as_str(),
                Utc::now().to_rfc3339(),
                error_message
            ],
        )
        .with_context(|| format!("finish scan {scan_id}"))?;
    Ok(())
}

fn get_scan(connection: &Connection, scan_id: i64) -> anyhow::Result<Option<Scan>> {
    connection
        .prepare_cached(&format!("SELECT {SCAN_COLUMNS} FROM scan WHERE id = ?1"))?
        .query_row([scan_id], read_scan)
        .optional()
        .context("load scan")
}

fn latest_scan(
    connection: &Connection,
    root_path: &str,
    status: ScanStatus,
) -> anyhow::Result<Option<Scan>> {
    connection
        .prepare_cached(&format!(
            "SELECT {SCAN_COLUMNS} FROM scan
             WHERE root_path = ?1 AND status = ?2 AND partial_path IS NULL
             ORDER BY id DESC LIMIT 1"
        ))?
        .query_row([root_path, status.as_str()], read_scan)
        .optional()
        .context("find scan by status")
}

/// The newest completed scan of any kind, which is what the present is read from.
fn latest_completed_id(connection: &Connection, root_path: &str) -> anyhow::Result<Option<i64>> {
    let id = connection
        .prepare_cached("SELECT max(id) FROM scan WHERE root_path = ?1 AND status = 'completed'")?
        .query_row([root_path], |row| row.get(0))?;
    Ok(id)
}

fn read_scan(row: &Row<'_>) -> rusqlite::Result<Scan> {
    Ok(Scan {
        id: row.get("id")?,
        root_path: row.get("root_path")?,
        started_at: row.get("started_at")?,
        completed_at: row.get("completed_at")?,
        status: ScanStatus::from_db(&row.get::<_, String>("status")?),
        label: row.get("label")?,
        previous_scan_id: row.get("previous_scan_id")?,
        partial_path: row.get("partial_path")?,
        error_message: row.get("error_message")?,
    })
}

/// The latest non-fatal issues of a scan.
fn recent_issues(connection: &Connection, scan: Option<&Scan>) -> anyhow::Result<Vec<ScanIssue>> {
    let Some(scan) = scan else {
        return Ok(Vec::new());
    };
    let issues = connection
        .prepare_cached(
            "SELECT id, scan_id, path, message, created_at FROM scan_issue
             WHERE scan_id = ?1 ORDER BY id DESC LIMIT 20",
        )?
        .query_map([scan.id], |row| {
            Ok(ScanIssue {
                id: row.get(0)?,
                scan_id: row.get(1)?,
                path: row.get(2)?,
                message: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(issues)
}

/// A path's own figures and its contents, largest first. An unknown path is shown as empty.
fn describe(view: &View<'_>, path: &str) -> anyhow::Result<(PathNode, Vec<PathNode>, SmallFiles)> {
    let Some(node) = view.find(path)? else {
        let unknown = PathNode {
            path: path.to_string(),
            name: name_of(path),
            entry_type: EntryType::Directory,
            size_bytes: 0,
            apparent_size_bytes: 0,
            file_count: 0,
            child_count: 0,
            modified_at: None,
            freshness: Freshness::Unknown,
            source_scan_id: None,
        };
        return Ok((unknown, Vec::new(), SmallFiles::default()));
    };
    let Contents {
        listed,
        small_files,
    } = view.contents(&node)?;
    let mut children: Vec<_> = listed.into_iter().map(|child| child.node).collect();
    children.sort_by(|left, right| {
        let by_size = right.size_bytes.cmp(&left.size_bytes);
        by_size.then_with(|| left.name.cmp(&right.name))
    });
    Ok((node.node, children, small_files))
}

fn build_breadcrumbs(root_path: &str, path: &str) -> Vec<Breadcrumb> {
    let root = Path::new(root_path);
    let target = Path::new(path);
    let relative = target.strip_prefix(root).ok();
    let mut breadcrumbs = vec![Breadcrumb {
        path: root_path.to_string(),
        name: name_of(root_path),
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

fn diff_summary(
    path: &str,
    from_scan_id: i64,
    to_scan_id: i64,
    previous: Option<&PathNode>,
    current: Option<&PathNode>,
) -> DiffSummary {
    let previous_size = previous.map_or(0, |node| node.size_bytes);
    let current_size = current.map_or(0, |node| node.size_bytes);
    let previous_file_count = previous.map_or(0, |node| node.file_count);
    let current_file_count = current.map_or(0, |node| node.file_count);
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
