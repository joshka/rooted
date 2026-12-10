//! Filesystem scanner that persists completed subtrees incrementally.
//!
//! The scanner is intentionally simple:
//! - walk one configured root recursively,
//! - persist file rows immediately,
//! - persist a directory row when that subtree is complete,
//! - update progress counters as traversal advances,
//! - record non-fatal issues instead of aborting the entire scan for one unreadable path.
//!
//! This shape supports the product requirement for partial results during a rescan. Completed
//! subtrees appear as fresh rows in the current scan, while query-time merge logic falls back to the
//! previous completed scan for paths that have not been revisited yet.

// The parallel scanner, which is not used by `run_scan` yet.
#[cfg_attr(not(test), expect(dead_code))]
pub mod exclusions;
#[cfg_attr(not(test), expect(dead_code))]
pub mod mounts;
#[cfg_attr(not(test), expect(dead_code))]
pub mod tree;
#[cfg_attr(not(test), expect(dead_code))]
pub mod walk;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use tracing::{error, warn};

use crate::db::Repository;
use crate::domain::{Entry, EntryType, ScanProgress};

/// Run one scan to completion on a blocking thread.
pub fn run_scan(
    repository: Arc<Repository>,
    scan_id: i64,
    root_path: PathBuf,
) -> anyhow::Result<()> {
    let mut walker = Walker::new(repository, scan_id, root_path.clone());
    match walker.scan_path(&root_path, true) {
        Ok(_) => {
            walker.repository.complete_scan(scan_id)?;
            Ok(())
        }
        Err(error) => {
            walker.repository.fail_scan(scan_id, &error.to_string())?;
            Err(error)
        }
    }
}

/// Mutable scanner state carried through a single recursive walk.
struct Walker {
    repository: Arc<Repository>,
    scan_id: i64,
    files_processed: u64,
    dirs_processed: u64,
    bytes_observed: u64,
}

impl Walker {
    /// Create a new scanner for one scan record.
    fn new(repository: Arc<Repository>, scan_id: i64, root_path: PathBuf) -> Self {
        let _ = root_path;
        Self {
            repository,
            scan_id,
            files_processed: 0,
            dirs_processed: 0,
            bytes_observed: 0,
        }
    }

    /// Recursively scan a path and return the aggregate entry for it.
    fn scan_path(&mut self, path: &Path, is_root: bool) -> anyhow::Result<Entry> {
        self.update_progress(Some(path))?;
        let metadata = fs::symlink_metadata(path)
            .with_context(|| format!("read metadata for {}", path.display()))?;
        let modified_at = system_time_to_utc(metadata.modified().ok());

        if metadata.file_type().is_symlink() {
            let entry = Entry {
                scan_id: self.scan_id,
                path: path.to_string_lossy().to_string(),
                parent_path: path
                    .parent()
                    .map(|parent| parent.to_string_lossy().to_string()),
                name: file_name_for_path(path, is_root),
                entry_type: EntryType::Symlink,
                size_bytes: 0,
                file_count: 0,
                child_count: 0,
                modified_at,
            };
            self.repository.upsert_entry(&entry)?;
            return Ok(entry);
        }

        if metadata.is_file() {
            self.files_processed += 1;
            self.bytes_observed += metadata.len();
            let entry = Entry {
                scan_id: self.scan_id,
                path: path.to_string_lossy().to_string(),
                parent_path: path
                    .parent()
                    .map(|parent| parent.to_string_lossy().to_string()),
                name: file_name_for_path(path, is_root),
                entry_type: EntryType::File,
                size_bytes: metadata.len(),
                file_count: 1,
                child_count: 0,
                modified_at,
            };
            self.repository.upsert_entry(&entry)?;
            self.update_progress(path.parent())?;
            return Ok(entry);
        }

        if !metadata.is_dir() {
            return Err(anyhow!("unsupported filesystem entry {}", path.display()));
        }

        self.dirs_processed += 1;

        let mut child_entries = Vec::new();
        let mut children = fs::read_dir(path)
            .with_context(|| format!("read directory {}", path.display()))?
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("iterate directory {}", path.display()))?;
        children.sort_by_key(|entry| entry.file_name());

        for child in children {
            let child_path = child.path();
            match self.scan_path(&child_path, false) {
                Ok(entry) => child_entries.push(entry),
                Err(error) => {
                    warn!("skipping path {}: {}", child_path.display(), error);
                    self.repository.add_issue(
                        self.scan_id,
                        &child_path.to_string_lossy(),
                        &error.to_string(),
                    )?;
                }
            }
        }

        let entry_type = if is_root {
            EntryType::Root
        } else {
            EntryType::Directory
        };
        let entry = Entry {
            scan_id: self.scan_id,
            path: path.to_string_lossy().to_string(),
            parent_path: path
                .parent()
                .map(|parent| parent.to_string_lossy().to_string()),
            name: file_name_for_path(path, is_root),
            entry_type,
            size_bytes: child_entries.iter().map(|entry| entry.size_bytes).sum(),
            file_count: child_entries.iter().map(|entry| entry.file_count).sum(),
            child_count: child_entries.len() as u64,
            modified_at,
        };
        self.repository.upsert_entry(&entry)?;
        self.update_progress(Some(path))?;
        Ok(entry)
    }

    /// Persist the latest counters and focus path.
    fn update_progress(&self, current_path: Option<&Path>) -> anyhow::Result<()> {
        self.repository.update_progress(&ScanProgress {
            scan_id: self.scan_id,
            current_path: current_path.map(|path| path.to_string_lossy().to_string()),
            files_processed: self.files_processed,
            dirs_processed: self.dirs_processed,
            bytes_observed: self.bytes_observed,
            updated_at: Utc::now(),
        })
    }
}

fn file_name_for_path(path: &Path, is_root: bool) -> String {
    if is_root {
        path.file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string())
    } else {
        path.file_name()
            .expect("non-root paths have a file name")
            .to_string_lossy()
            .to_string()
    }
}

fn system_time_to_utc(value: Option<SystemTime>) -> Option<DateTime<Utc>> {
    value.map(DateTime::<Utc>::from)
}

/// Spawn a scan on Tokio's blocking pool and log the terminal error.
pub async fn spawn_scan(repository: Arc<Repository>, scan_id: i64, root_path: PathBuf) {
    let display_path = root_path.display().to_string();
    let join_result =
        tokio::task::spawn_blocking(move || run_scan(repository, scan_id, root_path)).await;
    match join_result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => error!("scan {scan_id} for {display_path} failed: {error:#}"),
        Err(error) => error!("scan task {scan_id} for {display_path} panicked: {error}"),
    }
}
