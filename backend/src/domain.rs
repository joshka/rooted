//! Domain types shared across repository, API, scanner, and frontend integration layers.
//!
//! The application revolves around a small set of concepts: scans, files and folders, progress
//! updates, and merged views that combine a running scan with the previous completed scan.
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
    /// The completed scan before this one that is still kept.
    pub previous_scan_id: Option<i64>,
    /// The folder read, when this is a rescan of part of the root.
    pub partial_path: Option<String>,
    pub error_message: Option<String>,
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

/// Why something could not be read, taken from the system error.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCause {
    PermissionDenied,
    /// The disk or network failed.
    ReadError,
    Other,
    /// It was deleted or moved during the scan. That is normal, and nothing is missing.
    Disappeared,
}

impl IssueCause {
    /// Return the database representation used in SQLite rows.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::ReadError => "read_error",
            Self::Other => "other",
            Self::Disappeared => "disappeared",
        }
    }

    /// Parse a database value.
    pub fn from_db(value: &str) -> Self {
        match value {
            "permission_denied" => Self::PermissionDenied,
            "read_error" => Self::ReadError,
            "disappeared" => Self::Disappeared,
            _ => Self::Other,
        }
    }
}

/// Non-fatal issue captured during scanning.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanIssue {
    pub id: i64,
    pub scan_id: i64,
    pub path: String,
    pub message: String,
    pub cause: IssueCause,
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
    /// How many files and folders inside could not be read. The sizes leave those out.
    pub unreadable_count: u64,
    pub modified_at: Option<DateTime<Utc>>,
    pub freshness: Freshness,
    pub source_scan_id: Option<i64>,
}

/// What a folder holds besides the children listed for it.
///
/// Files below the size threshold are not stored one by one. This covers them, so a folder's
/// children and its small files add up to its total.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SmallFiles {
    /// Number of entries, including symlinks and other names of hard-linked files.
    pub count: u64,
    pub size_bytes: u64,
    pub apparent_size_bytes: u64,
    /// Regular files, with hard links to the same file counted once.
    pub file_count: u64,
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
    pub small_files: SmallFiles,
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
    pub small_files: SmallFiles,
    pub issues: Vec<ScanIssue>,
}

/// Response payload for a treemap drill-down query.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreemapResponse {
    pub effective_scan: EffectiveScan,
    pub path: String,
    pub summary: PathNode,
    pub children: Vec<PathNode>,
    pub small_files: SmallFiles,
}

/// Response payload for the nested treemap.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreeResponse {
    pub root_path: String,
    pub path: String,
    /// Folders that are newer than `scan`, when this shows the present.
    pub rescans: Vec<Rescan>,
    /// The completed scan being shown, or `None` before the first one.
    pub scan: Option<Scan>,
    /// The scan in progress, whose finished folders are shown in place of the completed scan's.
    pub running_scan: Option<Scan>,
    pub compare_scan: Option<Scan>,
    pub breadcrumbs: Vec<Breadcrumb>,
    pub node: TreeNode,
}

/// A file or folder with its largest children, down to a limited depth.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreeNode {
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    pub size_bytes: u64,
    pub file_count: u64,
    pub child_count: u64,
    /// How many files and folders inside could not be read. The size leaves those out.
    pub unreadable_count: u64,
    pub modified_at: Option<DateTime<Utc>>,
    pub freshness: Freshness,
    /// The size in the scan being compared with, or 0 if it did not exist then.
    pub previous_size_bytes: Option<u64>,
    /// Largest first. Always empty at the deepest level, where `child_count` tells whether there
    /// is more.
    pub children: Vec<Self>,
    pub other: Option<OtherNodes>,
}

/// Everything in a folder that is not listed as a child of it.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct OtherNodes {
    pub count: u64,
    pub size_bytes: u64,
    pub unreadable_count: u64,
    /// Includes items that have been deleted since.
    pub previous_size_bytes: Option<u64>,
}

/// Response payload for the largest changes between two scans.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangesResponse {
    pub root_path: String,
    pub path: String,
    pub scan: Scan,
    /// The scan that `previous_size_bytes` refers to. It can be the later of the two.
    pub compare_scan: Scan,
    pub size_bytes: u64,
    pub previous_size_bytes: u64,
    /// How many files and folders the two sizes leave out, as in [`TreeNode`].
    pub unreadable_count: u64,
    pub previous_unreadable_count: u64,
    /// Largest change first. None of them contains another.
    pub changes: Vec<Change>,
}

/// A file or folder that grew, shrank, appeared or was deleted.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    /// Zero if it does not exist in the scan being shown.
    pub size_bytes: u64,
    /// Zero if it does not exist in the scan being compared with.
    pub previous_size_bytes: u64,
    pub unreadable_count: u64,
    pub previous_unreadable_count: u64,
}

/// Response payload for the size of a path over time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryResponse {
    pub root_path: String,
    pub path: String,
    /// Oldest first.
    pub points: Vec<HistoryPoint>,
}

/// The size of a path at one scan.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryPoint {
    pub scan_id: i64,
    pub completed_at: DateTime<Utc>,
    /// `None` if it did not exist then.
    pub size_bytes: Option<u64>,
    /// How many files and folders the size leaves out because they could not be read.
    pub unreadable_count: u64,
}

/// Response payload for what could not be read.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssuesResponse {
    pub root_path: String,
    pub path: String,
    /// The scan that found these. For the present, later rescans are included.
    pub scan: Option<Scan>,
    /// How many files and folders are missing from the path's size. This is always exact.
    pub unreadable_count: u64,
    /// Counts for every cause, whichever one was asked for. Below the root they only cover the
    /// paths that were stored.
    pub causes: Vec<CauseCount>,
    /// How many stored issues match, of which `issues` is one page.
    pub listed_count: usize,
    /// Sorted by path.
    pub issues: Vec<ScanIssue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CauseCount {
    pub cause: IssueCause,
    pub count: u64,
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

/// A folder that has been read again since the last full scan.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rescan {
    pub path: String,
    pub completed_at: DateTime<Utc>,
}

/// A file or folder found by a search.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    pub size_bytes: u64,
    pub modified_at: Option<DateTime<Utc>>,
}

/// Search endpoint payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResponse {
    /// The completed scan searched, or null before the first one.
    pub scan: Option<Scan>,
    /// The folder searched.
    pub path: String,
    /// Largest first.
    pub results: Vec<SearchHit>,
    /// How many matched, including those not returned.
    pub total: u64,
    /// Smaller files are not stored by name, so they cannot be found.
    pub small_file_bytes: u64,
}

/// How sure rooted is that clearing something does no harm.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionLevel {
    UsuallySafe,
    CheckFirst,
}

/// Something that could be cleared.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuggestionView {
    pub path: String,
    pub size_bytes: u64,
    pub level: SuggestionLevel,
    pub reason: String,
    /// The tool's own way to clear it, with a note on what that removes.
    pub command: Option<String>,
    pub command_note: Option<String>,
}

/// Suggestions endpoint payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuggestionResponse {
    /// The completed scan they come from, or null before the first one.
    pub scan: Option<Scan>,
    /// Largest first. No two overlap.
    pub suggestions: Vec<SuggestionView>,
    pub usually_safe_bytes: u64,
    pub check_first_bytes: u64,
}

/// Payload accepted by `POST /api/scans/run`.
#[derive(Clone, Debug, Deserialize)]
pub struct RunScanRequest {
    pub root_path: Option<String>,
    /// A folder inside the root to rescan, in place of the whole root.
    pub path: Option<String>,
    pub label: Option<String>,
}
