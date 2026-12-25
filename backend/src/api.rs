//! HTTP API handlers and request parsing.
//!
//! The API stays intentionally boring: JSON in, JSON out, predictable query parameters, and thin
//! handlers that delegate to the repository or scanner.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::app::AppState;
use crate::capacity;
use crate::config::Root;
use crate::db::search::Search;
use crate::domain::RunScanRequest;
use crate::domain::{
    ChangesResponse, HistoryResponse, IssueCause, IssuesResponse, Scan, SearchResponse,
    SuggestionResponse, TreeResponse,
};
use crate::live::{self, StatusReader};
use crate::scanner::partial;
use crate::scanner::queue::{Job, Requested};
use crate::time::days;

/// Query parameters shared by endpoints that can target a specific root or scan.
#[derive(Debug, Deserialize)]
pub struct ScanQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
}

/// Query parameters for endpoints about the present state of a root.
#[derive(Debug, Deserialize)]
pub struct RootQuery {
    pub root_path: Option<String>,
}

/// Query parameters that also include a filesystem path.
#[derive(Debug, Deserialize)]
pub struct PathQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub path: Option<String>,
}

/// Query parameters for a path that can be compared with another scan.
#[derive(Debug, Deserialize)]
pub struct CompareQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub compare_scan_id: Option<i64>,
    pub path: Option<String>,
}

/// Query parameters for the size of a path over time.
#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub root_path: Option<String>,
    pub path: Option<String>,
    #[serde(default)]
    pub range: HistoryRange,
}

/// How far back to look.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub enum HistoryRange {
    #[default]
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "90d")]
    Quarter,
    #[serde(rename = "1y")]
    Year,
}

impl HistoryRange {
    fn days(self) -> i64 {
        match self {
            Self::Month => 30,
            Self::Quarter => 90,
            Self::Year => 365,
        }
    }
}

/// Query parameters for a search below a path.
#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub path: Option<String>,
    pub q: Option<String>,
    pub min_size: Option<u64>,
    pub extension: Option<String>,
}

/// Query parameters for diff requests.
#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    pub from_scan: i64,
    pub to_scan: i64,
    pub path: String,
}

/// A configured root and how its scans stand.
#[derive(Serialize)]
struct RootStatus<'a> {
    #[serde(flatten)]
    root: &'a Root,
    /// The last completed scan, whose start and end give how long it took.
    last_scan: Option<Scan>,
    next_scan_at: Option<Timestamp>,
    queued: bool,
}

fn root_statuses(state: &AppState) -> anyhow::Result<Vec<RootStatus<'_>>> {
    state
        .config
        .roots
        .iter()
        .map(|root| {
            Ok(RootStatus {
                root,
                last_scan: state
                    .repository
                    .latest_completed_scan(&root.path.to_string_lossy())?,
                next_scan_at: state.next_scan(&root.path),
                queued: state.queue.is_queued(&root.path),
            })
        })
        .collect()
}

/// Return the recent scan list for a root.
pub async fn list_scans(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScanQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let root = query
        .root_path
        .as_deref()
        .map(|_| state.resolve_root(query.root_path.as_deref()))
        .transpose()
        .map_err(ApiError::from)?;
    let scans = state
        .repository
        .list_scans(root.as_deref())
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!({
        "configured_roots": state.configured_roots(),
        "roots": root_statuses(&state).map_err(ApiError::from)?,
        "scans": scans,
    })))
}

/// Create a scan record and launch the in-process scanner.
pub async fn run_scan(
    State(state): State<Arc<AppState>>,
    Json(request): Json<RunScanRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let root_path = state
        .resolve_root(request.root_path.as_deref())
        .map_err(ApiError::from)?;
    let root = state
        .config
        .root(std::path::Path::new(&root_path))
        .ok_or_else(|| ApiError::not_found(format!("{root_path} is not a configured root")))?;
    let folder = match request.path.as_deref() {
        Some(path) => folder_to_rescan(&state, &root.path, std::path::Path::new(path))?,
        None => None,
    };
    let job = Job {
        root: root.path.clone(),
        folder,
        rules: root.rules_at(root.manual_speed),
        label: request.label,
    };
    match state.queue.request(job).map_err(ApiError::from)? {
        Requested::Started(scan) => Ok(Json(serde_json::json!({ "scan": scan, "queued": false }))),
        Requested::Queued => Ok(Json(serde_json::json!({ "scan": null, "queued": true }))),
        Requested::Duplicate => Err(ApiError::conflict(format!(
            "that scan of {root_path} is already running or waiting"
        ))),
    }
}

/// Check a path given for a rescan. `None` means it is the root, which gets a full scan.
fn folder_to_rescan(
    state: &AppState,
    root: &std::path::Path,
    path: &std::path::Path,
) -> Result<Option<std::path::PathBuf>, ApiError> {
    partial::check_path(root, path).map_err(ApiError::from)?;
    if path == root {
        return Ok(None);
    }
    let scanned = state
        .repository
        .latest_completed_scan(&root.to_string_lossy())
        .map_err(ApiError::from)?;
    if scanned.is_none() {
        return Err(ApiError::conflict(
            "the whole root has to be scanned before one folder can be rescanned",
        ));
    }
    Ok(Some(path.to_path_buf()))
}

/// Ask a running scan to stop.
pub async fn cancel_scan(
    State(state): State<Arc<AppState>>,
    Path(scan_id): Path<i64>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let scan = state
        .repository
        .get_scan(scan_id)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found(format!("scan {scan_id} was not found")))?;
    if !state.queue.cancel(scan_id) {
        return Err(ApiError::conflict(format!(
            "scan {scan_id} is no longer running"
        )));
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "scan": scan })),
    ))
}

/// Return live progress for the effective scan context.
pub async fn progress(
    State(state): State<Arc<AppState>>,
    Path(scan_id): Path<i64>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let scan = state
        .repository
        .get_scan(scan_id)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found(format!("scan {scan_id} was not found")))?;
    let payload = state
        .repository
        .progress(&scan.root_path, Some(scan_id))
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!(payload)))
}

/// Return what is happening to a root right now.
pub async fn status(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RootQuery>,
) -> Result<Json<live::Status>, ApiError> {
    Ok(Json(status_reader(&state, query)?.read()?))
}

/// Send the same status whenever it changes, as server-sent events.
pub async fn events(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RootQuery>,
) -> Result<impl IntoResponse, ApiError> {
    // Ask nginx not to hold events back. Other proxies need no hint or have their own settings.
    let headers = [("x-accel-buffering", "no")];
    Ok((headers, live::events(status_reader(&state, query)?)))
}

fn status_reader(state: &AppState, query: RootQuery) -> anyhow::Result<StatusReader> {
    let root_path = state.resolve_root(query.root_path.as_deref())?;
    Ok(StatusReader::new(
        Arc::clone(&state.repository),
        Arc::clone(&state.queue),
        root_path,
    ))
}

/// Return the merged overview for the chosen root.
pub async fn overview(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScanQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let payload = state
        .repository
        .overview(&root_path, query.scan_id)
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!(payload)))
}

/// Return a merged path detail view.
pub async fn path_detail(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PathQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    let payload = state
        .repository
        .path_detail(&root_path, &path, query.scan_id)
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!(payload)))
}

/// Query parameters for a folder with two levels of children.
#[derive(Debug, Deserialize)]
pub struct TreeQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub compare_scan_id: Option<i64>,
    pub path: Option<String>,
    /// How many of the largest children to skip.
    #[serde(default)]
    pub from: usize,
}

/// Return a folder with two levels of children.
pub async fn tree(
    State(state): State<Arc<AppState>>,
    Query(query): Query<TreeQuery>,
) -> Result<Json<TreeResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    state
        .repository
        .tree(
            &root_path,
            &path,
            query.scan_id,
            query.compare_scan_id,
            query.from,
        )
        .map_err(ApiError::from)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("{path} was not found in that scan")))
}

/// Query parameters for what could not be read.
#[derive(Debug, Deserialize)]
pub struct IssuesQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub path: Option<String>,
    pub cause: Option<IssueCause>,
    /// How many issues to skip.
    #[serde(default)]
    pub from: usize,
}

/// Return what could not be read, and why.
pub async fn issues(
    State(state): State<Arc<AppState>>,
    Query(query): Query<IssuesQuery>,
) -> Result<Json<IssuesResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    state
        .repository
        .issues(&root_path, &path, query.scan_id, query.cause, query.from)
        .map_err(ApiError::from)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("{path} was not found in that scan")))
}

/// Return the largest changes between two scans.
pub async fn changes(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CompareQuery>,
) -> Result<Json<ChangesResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    state
        .repository
        .changes(&root_path, &path, query.scan_id, query.compare_scan_id)
        .map_err(ApiError::from)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("no two scans to compare for {path}")))
}

/// Return the size of a path at each scan in a range.
pub async fn history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<HistoryResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    let since = Timestamp::now() - days(query.range.days());
    state
        .repository
        .history(&root_path, &path, since)
        .map_err(ApiError::from)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("no scan has {path}")))
}

/// Return what the latest scan of a root suggests clearing.
pub async fn suggestions(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScanQuery>,
) -> Result<Json<SuggestionResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let response = state
        .repository
        .suggestions(&root_path)
        .map_err(ApiError::from)?;
    Ok(Json(response))
}

/// Search names below a folder, or list its largest files.
pub async fn search(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    let search = Search {
        text: query.q.unwrap_or_default(),
        min_size_bytes: query.min_size.unwrap_or(0),
        extension: query.extension.unwrap_or_default(),
    };
    // Reading a large scan takes long enough to keep off the async threads.
    let repository = Arc::clone(&state.repository);
    let folder = path.clone();
    let response = tokio::task::spawn_blocking(move || {
        repository.search(&root_path, &folder, query.scan_id, &search)
    })
    .await
    .map_err(anyhow::Error::from)??;
    response
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("{path} was not found in that scan")))
}

/// Return a merged treemap view.
pub async fn treemap(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PathQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let root_path = state
        .resolve_root(query.root_path.as_deref())
        .map_err(ApiError::from)?;
    let path = query.path.unwrap_or_else(|| root_path.clone());
    let payload = state
        .repository
        .treemap(&root_path, &path, query.scan_id)
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!(payload)))
}

/// Return the direct diff between two scans at a path.
pub async fn diff(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DiffQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let payload = state
        .repository
        .diff_between(query.from_scan, query.to_scan, &query.path)
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!(payload)))
}

/// Return how full each disk with a root on it is.
pub async fn disks(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let disks = capacity::disks(&state.repository, &state.config.roots, Timestamp::now())
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!({ "disks": disks })))
}

/// Small JSON API error type shared by all handlers.
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({
                "error": self.message,
            })),
        )
            .into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self::bad_request(error.to_string())
    }
}
