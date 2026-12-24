//! HTTP API handlers and request parsing.
//!
//! The API stays intentionally boring: JSON in, JSON out, predictable query parameters, and thin
//! handlers that delegate to the repository or scanner.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::app::AppState;
use crate::domain::RunScanRequest;
use crate::scanner;

/// Query parameters shared by endpoints that can target a specific root or scan.
#[derive(Debug, Deserialize)]
pub struct ScanQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
}

/// Query parameters that also include a filesystem path.
#[derive(Debug, Deserialize)]
pub struct PathQuery {
    pub root_path: Option<String>,
    pub scan_id: Option<i64>,
    pub path: Option<String>,
}

/// Query parameters for diff requests.
#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    pub from_scan: i64,
    pub to_scan: i64,
    pub path: String,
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
        "roots": state.config.roots,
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
    if let Some(running) = state
        .repository
        .latest_running_scan(&root_path)
        .map_err(ApiError::from)?
        .filter(|scan| scan.status == crate::domain::ScanStatus::Running)
    {
        return Err(ApiError::conflict(format!(
            "scan {} is already running for {}",
            running.id, root_path
        )));
    }

    let rules = state
        .config
        .root(std::path::Path::new(&root_path))
        .ok_or_else(|| ApiError::not_found(format!("{root_path} is not a configured root")))?
        .rules
        .clone();
    let response = state
        .repository
        .run_scan_response(&root_path, request.label.clone())
        .map_err(ApiError::from)?;
    let repository = Arc::clone(&state.repository);
    let path = std::path::PathBuf::from(root_path);
    let scan_id = response.scan.id;
    scanner::spawn_scan(repository, Arc::clone(&state.running), scan_id, path, rules);
    Ok(Json(serde_json::json!(response)))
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
    if !state.running.cancel(scan_id) {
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
