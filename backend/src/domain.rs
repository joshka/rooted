//! Domain types shared across repository, API, scanner, and frontend integration layers.
//!
//! The application revolves around a small set of concepts: scans, stored filesystem entries,
//! progress updates, and merged views that combine a running scan with the previous completed scan.
//! Keeping those concepts in one module makes API payloads and persistence records easy to line up.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Persisted lifecycle state for a scan job.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    Running,
    Completed,
    Failed,
    Abandoned,
    Cancelled,
}

impl ScanStatus {
    /// Return the database representation used in SQLite rows.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Abandoned => "abandoned",
            Self::Cancelled => "cancelled",
        }
    }

    /// Parse a database value into a typed scan status.
    pub fn from_db(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "abandoned" => Self::Abandoned,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

/// Stored filesystem entry type.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryType {
    Root,
    Directory,
    File,
    Symlink,
    /// A socket, pipe or device.
    Other,
}

impl EntryType {
    /// Return the database representation for this entry type.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Directory => "directory",
            Self::File => "file",
            Self::Symlink => "symlink",
            Self::Other => "other",
        }
    }

    /// Parse a persisted entry type.
    pub fn from_db(value: &str) -> Self {
        match value {
            "root" => Self::Root,
            "directory" => Self::Directory,
            "file" => Self::File,
            "symlink" => Self::Symlink,
            "other" => Self::Other,
            _ => Self::File,
        }
    }
}

/// Freshness of a node in a merged running-scan view.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Fresh,
    Stale,
    Scanning,
    Unknown,
}

/// Stored scan metadata.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scan {
    pub id: i64,
    pub root_path: String,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub status: ScanStatus,
    pub label: Option<String>,
    pub previous_scan_id: Option<i64>,
    pub error_message: Option<String>,
}

/// Persisted aggregate entry for a file or completed subtree.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub scan_id: i64,
    pub path: String,
    pub parent_path: Option<String>,
    pub name: String,
    pub entry_type: EntryType,
    /// Disk space allocated to this entry and everything inside it.
    pub size_bytes: u64,
    /// Length of the contents, which is larger for sparse files and smaller for small ones.
    pub apparent_size_bytes: u64,
    pub file_count: u64,
    pub child_count: u64,
    pub modified_at: Option<DateTime<Utc>>,
}

/// Live counters for a running scan.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanProgress {
    pub scan_id: i64,
    pub current_path: Option<String>,
    pub files_processed: u64,
    pub dirs_processed: u64,
    pub bytes_observed: u64,
    pub updated_at: DateTime<Utc>,
}

/// Non-fatal issue captured during scanning.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanIssue {
    pub id: i64,
    pub scan_id: i64,
    pub path: String,
    pub message: String,
    pub created_at: DateTime<Utc>,
}

/// A filesystem node prepared for the UI.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PathNode {
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    /// Disk space allocated to this entry and everything inside it.
    pub size_bytes: u64,
    /// Length of the contents, which is larger for sparse files and smaller for small ones.
    pub apparent_size_bytes: u64,
    pub file_count: u64,
    pub child_count: u64,
    pub modified_at: Option<DateTime<Utc>>,
    pub freshness: Freshness,
    pub source_scan_id: Option<i64>,
}

/// Breadcrumb segment for path navigation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Breadcrumb {
    pub path: String,
    pub name: String,
}

/// Effective scan context used by merge endpoints.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectiveScan {
    pub requested_scan_id: Option<i64>,
    pub current_scan: Option<Scan>,
    pub previous_scan: Option<Scan>,
    pub progress: Option<ScanProgress>,
}

/// Summary of size changes between two snapshots.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiffSummary {
    pub path: String,
    pub from_scan_id: i64,
    pub to_scan_id: i64,
    pub previous_size_bytes: u64,
    pub current_size_bytes: u64,
    pub size_delta_bytes: i64,
    pub previous_file_count: u64,
    pub current_file_count: u64,
    pub file_count_delta: i64,
}

/// Child diff entry returned by `/api/diff`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiffItem {
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    pub previous_size_bytes: u64,
    pub current_size_bytes: u64,
    pub size_delta_bytes: i64,
    pub previous_file_count: u64,
    pub current_file_count: u64,
    pub file_count_delta: i64,
}

/// Response payload for merged overview queries.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewResponse {
    pub effective_scan: EffectiveScan,
    pub root_path: String,
    pub summary: PathNode,
    pub children: Vec<PathNode>,
    pub comparison: Option<DiffSummary>,
    pub issues: Vec<ScanIssue>,
}

/// Response payload for a path detail page.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PathResponse {
    pub effective_scan: EffectiveScan,
    pub path: String,
    pub breadcrumbs: Vec<Breadcrumb>,
    pub summary: PathNode,
    pub children: Vec<PathNode>,
    pub issues: Vec<ScanIssue>,
}

/// Response payload for a treemap drill-down query.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreemapResponse {
    pub effective_scan: EffectiveScan,
    pub path: String,
    pub summary: PathNode,
    pub children: Vec<PathNode>,
}

/// Scan progress endpoint payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProgressResponse {
    pub effective_scan: EffectiveScan,
    pub issues: Vec<ScanIssue>,
}

/// Diff endpoint payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiffResponse {
    pub path: String,
    pub summary: DiffSummary,
    pub children: Vec<DiffItem>,
}

/// Payload accepted by `POST /api/scans/run`.
#[derive(Clone, Debug, Deserialize)]
pub struct RunScanRequest {
    pub root_path: Option<String>,
    pub label: Option<String>,
}

/// Payload returned by `POST /api/scans/run`.
#[derive(Clone, Debug, Serialize)]
pub struct RunScanResponse {
    pub scan: Scan,
}
