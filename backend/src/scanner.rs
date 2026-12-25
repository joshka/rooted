//! Runs a scan: walks a root, adds up the results, and saves them.
//!
//! The work is split by concept:
//! - [`walk`] reads the disk in parallel and reports what it finds,
//! - [`tree`] adds that up in memory,
//! - [`mounts`] and [`exclusions`] decide what is left out,
//! - this module fills the shared [`RunningScan`] and saves it once the walk ends.
//!
//! Partial results are visible during a scan, because queries read the same tree while it grows.

pub mod cancel;
pub mod exclusions;
pub mod mounts;
pub mod partial;
pub mod queue;
pub mod speed;
pub mod tree;
pub mod walk;

use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use tracing::{debug, info, warn};

use self::cancel::{CancelFlag, Cancelled};
use self::exclusions::Exclusions;
use self::mounts::{SkippedMounts, read_mounts};
use self::speed::{Speed, lower_priority};
use self::tree::{NodeId, ScanTree};
use self::walk::{FoundKind, WalkEvent, WalkRules, walk};
use crate::db::Repository;
use crate::db::issues::NewIssues;
use crate::db::running::RunningScan;
use crate::domain::{IssueCause, ScanProgress};

/// How often live counters are updated and newly found issues are saved.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// What a scan covers and how fast it goes, from the configuration.
#[derive(Clone, Debug)]
pub struct ScanRules {
    /// Files and folders to leave out.
    pub exclusions: Exclusions,
    /// Also scan other disks and network shares mounted below the root.
    pub cross_filesystems: bool,
    pub speed: Speed,
}

/// Run one full scan to completion on a blocking thread.
///
/// A scan that is asked to stop is recorded as cancelled and its results are thrown away.
#[cfg(test)]
pub fn run_scan(
    repository: Arc<Repository>,
    scan_id: i64,
    root_path: PathBuf,
    rules: ScanRules,
    cancel: CancelFlag,
) -> anyhow::Result<()> {
    run(repository, scan_id, root_path, None, rules, cancel)
}

/// [`run_scan`] for one folder inside the root, or for all of it if `folder` is `None`.
pub fn run(
    repository: Arc<Repository>,
    scan_id: i64,
    root_path: PathBuf,
    folder: Option<PathBuf>,
    rules: ScanRules,
    cancel: CancelFlag,
) -> anyhow::Result<()> {
    let scan = || {
        let folder = folder.as_deref();
        scan_and_save(
            &repository,
            scan_id,
            &root_path,
            folder,
            rules.clone(),
            &cancel,
        )
    };
    let result = match rules.speed {
        Speed::Normal => scan(),
        // A priority cannot be raised again, so a gentle scan gets a thread of its own.
        Speed::Gentle => thread::scope(|scope| {
            let worker = scope.spawn(|| {
                lower_priority();
                scan()
            });
            worker.join().unwrap_or_else(|panic| resume_unwind(panic))
        }),
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.is::<Cancelled>() => {
            info!("scan {scan_id} was cancelled");
            repository.cancel_scan(scan_id)
        }
        Err(error) => {
            repository.fail_scan(scan_id, &format!("{error:#}"))?;
            Err(error)
        }
    }
}

/// Walk the root, sharing what is found on the way, then save it all.
fn scan_and_save(
    repository: &Repository,
    scan_id: i64,
    root: &Path,
    folder: Option<&Path>,
    rules: ScanRules,
    cancel: &CancelFlag,
) -> anyhow::Result<()> {
    cancel.check()?;
    let started = Instant::now();
    let running = repository.running_scan(scan_id)?;
    let mounts = SkippedMounts::choose(&read_mounts()?, root, rules.cross_filesystems);
    let mut walk_rules = WalkRules {
        mounts,
        exclusions: rules.exclusions,
        speed: rules.speed,
    };
    // A rescan reads one folder, or nothing if that folder has gone.
    let target = match folder {
        Some(folder) => {
            let found = partial::locate(repository, root, folder, &walk_rules)?;
            repository.set_partial_path(scan_id, &lossy(&found.path))?;
            let below = found.path.strip_prefix(root)?;
            walk_rules.exclusions = walk_rules.exclusions.within(below);
            found.exists.then_some(found.path)
        }
        None => Some(root.to_path_buf()),
    };
    let start = target.as_deref().unwrap_or(root);
    let events = match &target {
        Some(target) => Some(walk(target, walk_rules)?.cancel_with(cancel.clone())),
        None => None,
    };
    let mut progress = Progress::new(repository, &running, scan_id, start);

    for event in events.into_iter().flatten() {
        match event? {
            WalkEvent::Found(entry) => {
                let kind = entry.kind;
                let id = running.write()?.tree.add(entry)?;
                progress.found(id, kind);
            }
            WalkEvent::Unreadable {
                path,
                directory,
                cause,
                message,
            } => {
                debug!("skipping {}: {message}", path.display());
                if cause != IssueCause::Disappeared {
                    running.write()?.tree.add_unreadable(directory)?;
                }
                progress.issues.add(|| lossy(&path), cause, message);
            }
            WalkEvent::BranchFinished(directory) => {
                let mut found = running.write()?;
                let id = found.tree.directory(directory)?;
                found.finished.insert(id);
            }
        }
        if progress.saved_at.elapsed() >= PROGRESS_INTERVAL {
            progress.save()?;
        }
    }

    let walked = started.elapsed();
    progress.save()?;
    let (entries, unreadable) = {
        let found = running.read()?;
        let nodes = found.tree.nodes();
        let unreadable = nodes.first().map_or(0, |root| root.counted.unreadable);
        (nodes.len(), unreadable)
    };
    repository.complete_scan(scan_id, cancel)?;
    info!(
        "scanned {entries} entries in {walked:.2?}, finished in {:.2?}",
        started.elapsed()
    );
    if unreadable > 0 {
        warn!("{unreadable} files and folders could not be read, so sizes are too low");
    }
    Ok(())
}

/// Live counters and issues that have not been saved yet.
struct Progress<'a> {
    repository: &'a Repository,
    running: &'a RunningScan,
    scan_id: i64,
    root: &'a Path,
    files: u64,
    directories: u64,
    current_directory: NodeId,
    issues: NewIssues,
    saved_at: Instant,
}

impl<'a> Progress<'a> {
    fn new(
        repository: &'a Repository,
        running: &'a RunningScan,
        scan_id: i64,
        root: &'a Path,
    ) -> Self {
        Self {
            repository,
            running,
            scan_id,
            root,
            files: 0,
            directories: 0,
            current_directory: 0,
            issues: NewIssues::default(),
            saved_at: Instant::now(),
        }
    }

    fn found(&mut self, id: NodeId, kind: FoundKind) {
        match kind {
            FoundKind::Directory(_) => {
                self.directories += 1;
                self.current_directory = id;
            }
            FoundKind::File { .. } => self.files += 1,
            FoundKind::Symlink | FoundKind::Other => {}
        }
    }

    fn save(&mut self) -> anyhow::Result<()> {
        self.repository
            .save_issues(self.scan_id, &mut self.issues)?;
        let (current_path, bytes_observed) = {
            let found = self.running.read()?;
            // Nothing is read for a rescan of a folder that has gone.
            if found.tree.nodes().is_empty() {
                return Ok(());
            }
            (
                path_of(&found.tree, self.root, self.current_directory),
                found.tree.nodes()[0].counted.allocated_bytes,
            )
        };
        *self.running.progress()? = ScanProgress {
            scan_id: self.scan_id,
            current_path: Some(current_path),
            files_processed: self.files,
            dirs_processed: self.directories,
            bytes_observed,
            updated_at: Utc::now(),
        };
        self.saved_at = Instant::now();
        Ok(())
    }
}

fn path_of(tree: &ScanTree, root: &Path, id: NodeId) -> String {
    let mut path = lossy(root);
    for name in tree.names(id) {
        if !path.ends_with('/') {
            path.push('/');
        }
        path.push_str(name);
    }
    path
}

fn lossy(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
