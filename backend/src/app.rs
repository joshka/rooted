//! Application state and router construction.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::{get, post};
use tower_http::trace::TraceLayer;
use tracing::{error, info};

use crate::api;
use crate::config::{Config, Root};
use crate::db::Repository;
use crate::frontend;
use crate::scanner::{self, cancel::RunningScans};

/// Shared application state used by handlers and background jobs.
pub struct AppState {
    /// Immutable runtime configuration.
    pub config: Config,
    /// SQLite-backed repository used by both API handlers and the scanner.
    pub repository: Arc<Repository>,
    /// Scans in progress.
    pub running: Arc<RunningScans>,
}

impl AppState {
    /// Create a new shared state container.
    pub fn new(config: Config, repository: Arc<Repository>) -> Self {
        Self {
            config,
            repository,
            running: Arc::default(),
        }
    }

    /// Convert an optional API root override into a validated configured root path string.
    pub fn resolve_root(&self, root: Option<&str>) -> anyhow::Result<String> {
        Ok(self
            .config
            .resolve_requested_root(root)?
            .to_string_lossy()
            .to_string())
    }

    /// Return configured roots as strings for API responses.
    pub fn configured_roots(&self) -> Vec<String> {
        self.config
            .roots
            .iter()
            .map(|root| root.path.to_string_lossy().to_string())
            .collect()
    }

    /// Start the optional fixed-interval scheduler.
    pub fn spawn_scheduler(self: &Arc<Self>) {
        let Some(interval_seconds) = self.config.scan_interval_seconds else {
            return;
        };

        let state = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(interval_seconds));
            loop {
                ticker.tick().await;
                for Root {
                    path: root, rules, ..
                } in state.config.roots.clone()
                {
                    let root_string = root.to_string_lossy().to_string();
                    match state.repository.latest_running_scan(&root_string) {
                        Ok(Some(_)) => continue,
                        Ok(None) => {}
                        Err(error) => {
                            error!(
                                "unable to inspect running scans for {}: {error:#}",
                                root.display()
                            );
                            continue;
                        }
                    }

                    match state
                        .repository
                        .start_scan(&root_string, Some("scheduled scan".into()))
                    {
                        Ok(scan) => {
                            info!("starting scheduled scan {} for {}", scan.id, root.display());
                            let repository = Arc::clone(&state.repository);
                            let running = Arc::clone(&state.running);
                            scanner::spawn_scan(repository, running, scan.id, root, rules);
                        }
                        Err(error) => error!(
                            "unable to start scheduled scan for {}: {error:#}",
                            root.display()
                        ),
                    }
                }
            }
        });
    }
}

/// Build the full Axum router, including API routes and frontend asset serving.
pub fn build_router(state: Arc<AppState>) -> anyhow::Result<Router> {
    let router = Router::new()
        .route("/api/scans", get(api::list_scans))
        .route("/api/scans/run", post(api::run_scan))
        .route("/api/scans/{id}/cancel", post(api::cancel_scan))
        .route("/api/scans/{id}/progress", get(api::progress))
        .route("/api/overview", get(api::overview))
        .route("/api/path", get(api::path_detail))
        .route("/api/treemap", get(api::treemap))
        .route("/api/diff", get(api::diff))
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    Ok(frontend::attach_frontend(
        router,
        state.config.static_dir.clone(),
    ))
}
