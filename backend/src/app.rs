//! Application state and router construction.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::routing::{get, post};
use jiff::Timestamp;
use tower_http::trace::TraceLayer;
use tracing::error;

use crate::api;
use crate::auth::{self, Auth};
use crate::capacity;
use crate::config::Config;
use crate::db::Repository;
use crate::frontend;
use crate::health;
use crate::scanner::queue::{Job, ScanQueue};
use crate::scheduler::Timetable;

/// How often the scheduler looks at the clock. It does not sleep until the next scan, so that a
/// clock change is noticed.
const SCHEDULE_TICK: Duration = Duration::from_secs(15);

/// Shared application state used by handlers and background jobs.
pub struct AppState {
    /// Immutable runtime configuration.
    pub config: Config,
    /// SQLite-backed repository used by both API handlers and the scanner.
    pub repository: Arc<Repository>,
    /// The running scan and the ones waiting.
    pub queue: Arc<ScanQueue>,
    /// When each root is next due.
    pub timetable: Mutex<Timetable>,
}

impl AppState {
    /// Create a new shared state container.
    pub fn new(config: Config, repository: Arc<Repository>) -> Self {
        let timetable = Timetable::new(
            config
                .roots
                .iter()
                .map(|root| (root.path.clone(), root.schedule.clone())),
            config.time_zone.clone(),
            Timestamp::now(),
            |path| {
                let scans = repository.list_scans(path.to_str());
                scans.ok()?.first().map(|scan| scan.started_at)
            },
        );
        Self {
            config,
            queue: Arc::new(ScanQueue::new(Arc::clone(&repository))),
            repository,
            timetable: Mutex::new(timetable),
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

    /// The next scheduled scan of a root.
    pub fn next_scan(&self, root: &Path) -> Option<Timestamp> {
        self.timetable().next(root)
    }

    /// Queue scans as they fall due.
    pub fn spawn_scheduler(self: &Arc<Self>) {
        // Read the latest scans now, so that the first search after a restart is quick too.
        let state = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            for root in state.configured_roots() {
                if let Err(error) = state.repository.prepare_search(&root) {
                    error!("unable to prepare search for {root}: {error:#}");
                }
            }
        });
        let state = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(SCHEDULE_TICK);
            loop {
                ticker.tick().await;
                let due = state.timetable().due(Timestamp::now());
                for root in due.iter().filter_map(|path| state.config.root(path)) {
                    let job = Job {
                        root: root.path.clone(),
                        folder: None,
                        rules: root.rules_at(root.scheduled_speed),
                        label: Some("scheduled scan".into()),
                    };
                    if let Err(error) = state.queue.request(job) {
                        error!(
                            "unable to start a scheduled scan for {}: {error:#}",
                            root.path.display()
                        );
                    }
                }
            }
        });
    }

    /// Measure the disks now, and then at regular intervals.
    pub fn spawn_disk_sampler(self: &Arc<Self>) {
        let state = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(capacity::SAMPLE_EVERY);
            loop {
                ticker.tick().await;
                let state = Arc::clone(&state);
                // A network disk can be slow to answer, and saving waits for a finishing scan.
                let sampled = tokio::task::spawn_blocking(move || {
                    capacity::sample(&state.repository, &state.config.roots, Timestamp::now());
                });
                if let Err(error) = sampled.await {
                    error!("measuring the disks failed: {error}");
                }
            }
        });
    }

    fn timetable(&self) -> MutexGuard<'_, Timetable> {
        // Planned times stay usable after a panic.
        self.timetable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Build the full Axum router, including API routes and frontend asset serving.
///
/// Everything needs a session when sign-in is on, except the routes in `public`.
pub fn build_router(state: Arc<AppState>, auth: Arc<Auth>) -> anyhow::Result<Router> {
    let public = Router::new()
        .route("/health", get(health::health))
        .merge(auth::routes(Arc::clone(&auth)));
    let private = Router::new()
        .route("/api/scans", get(api::list_scans))
        .route("/api/scans/run", post(api::run_scan))
        .route("/api/scans/{id}/cancel", post(api::cancel_scan))
        .route("/api/scans/{id}/progress", get(api::progress))
        .route("/api/status", get(api::status))
        .route("/api/events", get(api::events))
        .route("/api/overview", get(api::overview))
        .route("/api/path", get(api::path_detail))
        .route("/api/tree", get(api::tree))
        .route("/api/changes", get(api::changes))
        .route("/api/issues", get(api::issues))
        .route("/api/history", get(api::history))
        .route("/api/treemap", get(api::treemap))
        .route("/api/diff", get(api::diff))
        .route("/api/disks", get(api::disks))
        .route("/api/search", get(api::search))
        .route("/api/suggestions", get(api::suggestions))
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    let private = frontend::attach_frontend(private, state.config.static_dir.clone());
    Ok(public.merge(auth::protect(private, auth)))
}
