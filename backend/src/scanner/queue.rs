//! Runs one scan at a time, in the order they were asked for.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing::{error, info};

use super::cancel::{CancelFlag, lock};
use super::{ScanRules, run};
use crate::db::Repository;
use crate::domain::Scan;

/// A scan that has been asked for.
#[derive(Clone, Debug)]
pub struct Job {
    pub root: PathBuf,
    /// A folder inside the root to rescan, in place of the whole root.
    pub folder: Option<PathBuf>,
    pub rules: ScanRules,
    pub label: Option<String>,
}

/// What happened to a [`Job`].
#[derive(Debug)]
pub enum Requested {
    Started(Scan),
    /// Another scan is running, so this one waits its turn.
    Queued,
    /// The root is already being scanned or waiting to be.
    Duplicate,
}

/// The running scan and the ones waiting behind it.
pub struct ScanQueue {
    repository: Arc<Repository>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    waiting: VecDeque<Job>,
    stopping: bool,
}

struct Running {
    root: PathBuf,
    folder: Option<PathBuf>,
    scan_id: i64,
    cancel: CancelFlag,
}

impl ScanQueue {
    pub fn new(repository: Arc<Repository>) -> Self {
        Self {
            repository,
            state: Mutex::default(),
        }
    }

    /// Start a scan now if nothing else is running, or else queue it.
    pub fn request(self: &Arc<Self>, job: Job) -> anyhow::Result<Requested> {
        let mut state = lock(&self.state);
        // A full scan covers any folder, but a folder's rescan does not stand in for a full scan.
        let covers = |root: &PathBuf, folder: &Option<PathBuf>| {
            *root == job.root && (folder.is_none() || *folder == job.folder)
        };
        let running = state.running.as_ref();
        let duplicate = running.is_some_and(|r| covers(&r.root, &r.folder))
            || state.waiting.iter().any(|w| covers(&w.root, &w.folder));
        if duplicate {
            return Ok(Requested::Duplicate);
        }
        if state.running.is_some() || state.stopping {
            state.waiting.push_back(job);
            return Ok(Requested::Queued);
        }
        self.start(&mut state, job).map(Requested::Started)
    }

    /// Whether a root is waiting its turn.
    pub fn is_queued(&self, root: &Path) -> bool {
        lock(&self.state).waiting.iter().any(|job| job.root == root)
    }

    /// Ask a scan to stop. Returns `false` if it is no longer running.
    pub fn cancel(&self, scan_id: i64) -> bool {
        lock(&self.state)
            .running
            .as_ref()
            .is_some_and(|running| running.scan_id == scan_id && running.cancel.cancel())
    }

    /// Stop the running scan and start no more, because the server is shutting down.
    pub fn stop_all(&self) {
        let mut state = lock(&self.state);
        state.stopping = true;
        state.waiting.clear();
        if let Some(running) = &state.running {
            running.cancel.cancel();
        }
    }

    /// Whether the server is shutting down.
    pub fn is_stopping(&self) -> bool {
        lock(&self.state).stopping
    }

    fn start(self: &Arc<Self>, state: &mut State, job: Job) -> anyhow::Result<Scan> {
        let root = job.root.to_string_lossy();
        let folder = job.folder.as_deref().map(Path::to_string_lossy);
        let scan = self
            .repository
            .start_partial_scan(&root, folder.as_deref(), job.label)?;
        let scan_id = scan.id;
        info!("starting scan {scan_id} for {root}");
        let cancel = CancelFlag::default();
        state.running = Some(Running {
            root: job.root.clone(),
            folder: job.folder.clone(),
            scan_id,
            cancel: cancel.clone(),
        });
        let repository = Arc::clone(&self.repository);
        let task = tokio::task::spawn_blocking(move || {
            run(repository, scan_id, job.root, job.folder, job.rules, cancel)
        });
        let queue = Arc::clone(self);
        tokio::spawn(async move {
            match task.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => error!("scan {scan_id} failed: {error:#}"),
                Err(error) => {
                    error!("scan task {scan_id} panicked: {error}");
                    // Otherwise the root counts as being scanned until a restart.
                    let reason = "the scan stopped unexpectedly";
                    if let Err(error) = queue.repository.fail_scan(scan_id, reason) {
                        error!("unable to record that scan {scan_id} failed: {error:#}");
                    }
                }
            }
            queue.advance();
        });
        Ok(scan)
    }

    /// Start the next waiting scan once one has ended.
    fn advance(self: &Arc<Self>) {
        let mut state = lock(&self.state);
        state.running = None;
        while let Some(job) = state.waiting.pop_front() {
            match self.start(&mut state, job) {
                Ok(_) => return,
                Err(error) => error!("unable to start a queued scan: {error:#}"),
            }
        }
    }
}
