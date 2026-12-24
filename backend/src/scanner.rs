//! Runs a scan: walks a root, adds up the results, and saves them.
//!
//! The work is split by concept:
//! - [`walk`] reads the disk in parallel and reports what it finds,
//! - [`tree`] adds that up in memory,
//! - [`mounts`] and [`exclusions`] decide what is left out,
//! - this module saves the results and the live progress.
//!
//! Partial results stay visible during a rescan. Once everything inside a direct child of the root
//! has been found, that branch is saved, and query-time merge logic prefers it over the previous
//! completed scan. The root's own row is saved last.

pub mod cancel;
pub mod exclusions;
pub mod mounts;
pub mod tree;
pub mod walk;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use tracing::{error, info, warn};

use self::cancel::{CancelFlag, Cancelled, RunningScans};
use self::exclusions::Exclusions;
use self::mounts::{SkippedMounts, read_mounts};
use self::tree::{Counted, NodeId, NodeKind, ScanTree};
use self::walk::{FoundKind, WalkEvent, WalkRules, walk};
use crate::db::Repository;
use crate::domain::{Entry, EntryType, ScanProgress};

/// How often live counters and newly found issues are saved.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// How often finished branches are saved while the walk is still going.
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// Entries saved per transaction. The UI waits for at most one of these.
const SAVE_BATCH: usize = 5_000;

/// What a scan covers, from the configuration.
#[derive(Clone, Debug)]
pub struct ScanRules {
    /// Files and folders to leave out.
    pub exclusions: Exclusions,
    /// Also scan other disks and network shares mounted below the root.
    pub cross_filesystems: bool,
}

/// Run one scan to completion on a blocking thread.
///
/// A scan that is asked to stop is recorded as cancelled and its results are thrown away.
pub fn run_scan(
    repository: Arc<Repository>,
    scan_id: i64,
    root_path: PathBuf,
    rules: ScanRules,
    cancel: CancelFlag,
) -> anyhow::Result<()> {
    let result = scan_and_save(&repository, scan_id, &root_path, rules, &cancel)
        .and_then(|()| cancel.finish(|| repository.complete_scan(scan_id)));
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

/// Walk the root, saving progress and finished branches on the way and everything else at the end.
fn scan_and_save(
    repository: &Repository,
    scan_id: i64,
    root: &Path,
    rules: ScanRules,
    cancel: &CancelFlag,
) -> anyhow::Result<()> {
    cancel.check()?;
    let started = Instant::now();
    let events = walk(
        root,
        WalkRules {
            mounts: SkippedMounts::choose(&read_mounts()?, root, rules.cross_filesystems),
            exclusions: rules.exclusions,
        },
    )?
    .cancel_with(cancel.clone());
    let mut tree = ScanTree::default();
    let mut results = Results::new(repository, scan_id, root);
    results.cancel = cancel.clone();
    let mut progress = Progress::new(repository, scan_id, root);

    for event in events {
        match event? {
            WalkEvent::Found(entry) => {
                let kind = entry.kind;
                let id = tree.add(entry)?;
                progress.found(id, kind);
            }
            WalkEvent::Unreadable { path, message } => {
                warn!("skipping {}: {message}", path.display());
                progress.issues.push((lossy(&path), message));
            }
            WalkEvent::BranchFinished(directory) => {
                results.finished.insert(tree.directory(directory)?);
            }
        }
        if progress.saved_at.elapsed() >= PROGRESS_INTERVAL {
            progress.save(&tree)?;
        }
        if !results.finished.is_empty() && results.saved_at.elapsed() >= SAVE_INTERVAL {
            results.save_finished(&tree)?;
        }
    }

    let walked = started.elapsed();
    progress.save(&tree)?;
    results.save_all(&tree)?;
    info!(
        "scanned {} entries in {walked:.2?}, finished in {:.2?}",
        tree.nodes().len(),
        started.elapsed()
    );
    Ok(())
}

/// Live counters and issues that have not been saved yet.
struct Progress<'a> {
    repository: &'a Repository,
    scan_id: i64,
    root: &'a Path,
    files: u64,
    directories: u64,
    current_directory: NodeId,
    issues: Vec<(String, String)>,
    saved_at: Instant,
}

impl<'a> Progress<'a> {
    fn new(repository: &'a Repository, scan_id: i64, root: &'a Path) -> Self {
        Self {
            repository,
            scan_id,
            root,
            files: 0,
            directories: 0,
            current_directory: 0,
            issues: Vec::new(),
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

    fn save(&mut self, tree: &ScanTree) -> anyhow::Result<()> {
        self.repository.add_issues(self.scan_id, &self.issues)?;
        self.issues.clear();
        self.repository.update_progress(&ScanProgress {
            scan_id: self.scan_id,
            current_path: Some(path_of(tree, self.root, self.current_directory)),
            files_processed: self.files,
            dirs_processed: self.directories,
            bytes_observed: tree.nodes()[0].counted.allocated_bytes,
            updated_at: Utc::now(),
        })?;
        self.saved_at = Instant::now();
        Ok(())
    }
}

/// Keeps the saved entries in step with the tree.
pub struct Results<'a> {
    repository: &'a Repository,
    scan_id: i64,
    root: &'a Path,
    /// Branches that have finished since the last save.
    pub finished: HashSet<NodeId>,
    /// The figures last saved for each node.
    ///
    /// A saved figure can still change: finding another hard link in a later branch may move a
    /// file's size there.
    saved: Vec<Option<(Counted, u64)>>,
    saved_at: Instant,
    /// Checked between batches, so that saving a large tree can be stopped.
    pub cancel: CancelFlag,
}

impl<'a> Results<'a> {
    pub fn new(repository: &'a Repository, scan_id: i64, root: &'a Path) -> Self {
        Self {
            repository,
            scan_id,
            root,
            finished: HashSet::new(),
            saved: Vec::new(),
            saved_at: Instant::now(),
            cancel: CancelFlag::default(),
        }
    }

    /// Save the branches that have finished, leaving out the root and anything still being walked.
    pub fn save_finished(&mut self, tree: &ScanTree) -> anyhow::Result<()> {
        // Parents come before children, so one pass can pass the answer down.
        let mut ready = vec![false; tree.nodes().len()];
        for (id, node) in tree.nodes().iter().enumerate() {
            ready[id] = self.finished.contains(&id) || node.parent.is_some_and(|id| ready[id]);
        }
        self.save(tree, |id| ready[id])?;
        self.finished.clear();
        self.saved_at = Instant::now();
        Ok(())
    }

    /// Save everything that is new or has changed, with the root last.
    pub fn save_all(&mut self, tree: &ScanTree) -> anyhow::Result<()> {
        self.save(tree, |id| id != 0)?;
        self.save(tree, |id| id == 0)
    }

    fn save(&mut self, tree: &ScanTree, include: impl Fn(NodeId) -> bool) -> anyhow::Result<()> {
        self.saved.resize(tree.nodes().len(), None);
        let mut batch = Vec::new();
        for (id, node) in tree.nodes().iter().enumerate() {
            let figures = Some((node.counted, node.child_count));
            if !include(id) || self.saved[id] == figures {
                continue;
            }
            self.saved[id] = figures;
            batch.push(self.entry(tree, id));
            if batch.len() == SAVE_BATCH {
                self.cancel.check()?;
                self.repository.save_entries(&batch)?;
                batch.clear();
            }
        }
        self.repository.save_entries(&batch)
    }

    fn entry(&self, tree: &ScanTree, id: NodeId) -> Entry {
        let node = &tree.nodes()[id];
        let path = path_of(tree, self.root, id);
        Entry {
            scan_id: self.scan_id,
            parent_path: Path::new(&path).parent().map(lossy),
            path,
            name: node.name.to_string(),
            entry_type: match node.kind {
                NodeKind::Directory if node.parent.is_none() => EntryType::Root,
                NodeKind::Directory => EntryType::Directory,
                NodeKind::File => EntryType::File,
                NodeKind::Symlink => EntryType::Symlink,
                NodeKind::Other => EntryType::Other,
            },
            size_bytes: node.counted.allocated_bytes,
            apparent_size_bytes: node.counted.apparent_bytes,
            file_count: node.counted.files,
            child_count: node.child_count,
            modified_at: node.modified_at.map(DateTime::<Utc>::from),
        }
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

/// Run a scan on Tokio's blocking pool and log the terminal error.
pub fn spawn_scan(
    repository: Arc<Repository>,
    running: Arc<RunningScans>,
    scan_id: i64,
    root_path: PathBuf,
    rules: ScanRules,
) {
    // Registered before returning, so the scan can be cancelled as soon as it has an ID.
    let cancel = running.add(scan_id);
    let display_path = root_path.display().to_string();
    let task = tokio::task::spawn_blocking(move || {
        run_scan(repository, scan_id, root_path, rules, cancel)
    });
    tokio::spawn(async move {
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => error!("scan {scan_id} for {display_path} failed: {error:#}"),
            Err(error) => error!("scan task {scan_id} for {display_path} panicked: {error}"),
        }
        running.remove(scan_id);
    });
}
