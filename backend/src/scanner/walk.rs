//! Walks a folder in parallel and reports what it finds as plain events.
//!
//! [`WalkEvent`] is the boundary between reading the disk and adding up the results. `dua-core`
//! does the reading and is used only in this file, so it can be replaced here, and tests can hand
//! [`ScanTree`](super::tree::ScanTree) a list of events instead of a real folder.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
#[cfg(not(target_os = "macos"))]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, SystemTime};

use anyhow::{Context, anyhow};
use dua_core::{Entry, MultiWalk, Options, Order, RootEvent};

use super::cancel::{CancelFlag, Cancelled};
use super::exclusions::Exclusions;
use super::mounts::SkippedMounts;
use super::speed::{Pacer, Speed};

/// How often a walk that is waiting for the disk looks for a request to stop.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// Identifies a folder within one walk. The scan root is always [`ROOT`].
pub type DirectoryId = usize;

/// The scan root's identifier.
pub const ROOT: DirectoryId = 0;

/// Something a walk reports.
///
/// The root comes first, and every folder comes before its contents. Order is otherwise arbitrary
/// and differs between walks of the same folder.
#[derive(Debug)]
pub enum WalkEvent {
    /// A file, folder or other entry.
    Found(FoundEntry),
    /// Something could not be read. The walk carries on without it.
    Unreadable { path: PathBuf, message: String },
    /// Everything inside this direct child of the root has been reported.
    BranchFinished(DirectoryId),
}

/// One entry, described without following symlinks.
#[derive(Debug)]
pub struct FoundEntry {
    pub name: OsString,
    /// The containing folder, or `None` for the root.
    pub parent: Option<DirectoryId>,
    pub kind: FoundKind,
    /// Disk space allocated to this entry. Zero for folders, whose own blocks are not counted.
    pub allocated_bytes: u64,
    /// Length of the contents. Zero for folders.
    pub apparent_bytes: u64,
    pub modified_at: Option<SystemTime>,
}

/// What kind of entry was found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FoundKind {
    Directory(DirectoryId),
    File {
        /// Set when the file has other hard links, which report the same value.
        hard_link: Option<FileId>,
    },
    Symlink,
    /// A socket, pipe or device.
    Other,
}

/// Identifies a file's contents, whatever name it was reached by.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FileId {
    pub device: u64,
    pub inode: u64,
}

/// What a walk leaves out.
#[derive(Clone, Debug)]
pub struct WalkRules {
    /// Mount points that are reported as empty folders.
    pub mounts: SkippedMounts,
    /// Entries that are not reported at all.
    pub exclusions: Exclusions,
    pub speed: Speed,
}

/// Start walking `root`, which must be canonical for the mount rules to match.
///
/// Fails if the root itself cannot be read. An `Err` from the iterator means the walk broke down
/// and its results are incomplete.
pub fn walk(root: &Path, rules: WalkRules) -> anyhow::Result<Walk> {
    let metadata = fs::symlink_metadata(root)
        .with_context(|| format!("read metadata for {}", root.display()))?;
    if !metadata.is_dir() {
        return Err(anyhow!("{} is not a folder", root.display()));
    }
    let mut ready = VecDeque::from([WalkEvent::Found(FoundEntry {
        name: root.file_name().unwrap_or(root.as_os_str()).to_owned(),
        parent: None,
        kind: FoundKind::Directory(ROOT),
        allocated_bytes: 0,
        apparent_bytes: 0,
        modified_at: metadata.modified().ok(),
    })]);

    // Each direct child becomes its own `dua-core` root, which is how it reports finished branches.
    let mut children = Vec::new();
    let listing =
        fs::read_dir(root).with_context(|| format!("read directory {}", root.display()))?;
    for child in listing {
        match child {
            Ok(child) => children.push(child.path()),
            Err(error) => ready.push_back(unreadable(root, &error)),
        }
    }

    let rules = Arc::new(rules);
    let root = root.to_path_buf();
    let mut options = Options::default();
    let mut pacer = None;
    let workers = match rules.speed {
        Speed::Normal => std::thread::available_parallelism().map_or(1, usize::from),
        Speed::Gentle => {
            // Little read-ahead, so that resting here also stops the reading thread.
            options.queued_batches_per_worker = 1;
            pacer = Some(Pacer::new());
            1
        }
    };
    let walk = MultiWalk::prepare(workers, Order::ParentFirst, options).start_paths(
        children.into_iter().enumerate(),
        {
            let rules = Arc::clone(&rules);
            let root = root.clone();
            move |_, entry: &Entry| {
                !rules.mounts.contains(&entry.parent_path, &entry.file_name)
                    && !rules
                        .exclusions
                        .matches(&root, &entry.parent_path, &entry.file_name)
            }
        },
    );
    Ok(Walk {
        walk,
        root,
        rules,
        branches: HashMap::new(),
        ready,
        pacer,
        cancel: CancelFlag::default(),
        failed: false,
    })
}

/// A running walk. Dropping it stops the workers.
pub struct Walk {
    walk: MultiWalk,
    root: PathBuf,
    rules: Arc<WalkRules>,
    /// The folder each unfinished `dua-core` root stands for.
    branches: HashMap<usize, DirectoryId>,
    ready: VecDeque<WalkEvent>,
    cancel: CancelFlag,
    pacer: Option<Pacer>,
    failed: bool,
}

impl Iterator for Walk {
    type Item = anyhow::Result<WalkEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if !self.failed && self.cancel.is_cancelled() {
                self.failed = true;
                self.ready.clear();
                return Some(Err(Cancelled.into()));
            }
            if let Some(event) = self.ready.pop_front() {
                return Some(Ok(event));
            }
            if self.failed {
                return None;
            }
            if let Some(pacer) = &mut self.pacer {
                pacer.rest_if_due(&self.cancel);
                if self.cancel.is_cancelled() {
                    continue;
                }
            }
            match self.walk.recv(Some(CANCEL_POLL)) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Some((branch, RootEvent::Entries(entries)))) => {
                    for entry in entries {
                        self.receive(branch, entry);
                    }
                }
                Ok(Some((branch, RootEvent::Finished))) => {
                    if let Some(directory) = self.branches.remove(&branch) {
                        self.ready.push_back(WalkEvent::BranchFinished(directory));
                    }
                }
                Ok(Some((_, RootEvent::WorkerFailed(error)))) => {
                    self.failed = true;
                    return Some(Err(anyhow!("filesystem walk failed: {error}")));
                }
                Ok(None) => return None,
                Err(error) => {
                    self.failed = true;
                    return Some(Err(anyhow!("filesystem walk stopped early: {error}")));
                }
            }
        }
    }
}

impl Walk {
    /// End the walk with [`Cancelled`] once `cancel` is set.
    pub fn cancel_with(mut self, cancel: CancelFlag) -> Self {
        self.cancel = cancel;
        self
    }

    /// Translate one `dua-core` result into zero, one or two events.
    fn receive(&mut self, branch: usize, entry: Result<Entry, dua_core::Error>) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let path = error.path().unwrap_or(&self.root);
                // Files come and go while a scan runs. One that has gone is not a problem.
                if error.io_error().kind() != io::ErrorKind::NotFound {
                    self.ready.push_back(unreadable(path, error.io_error()));
                }
                return;
            }
        };
        let excluded =
            self.rules
                .exclusions
                .matches(&self.root, &entry.parent_path, &entry.file_name);
        if excluded {
            return;
        }

        let metadata = match entry.metadata.as_ref() {
            Some(Ok(metadata)) => Some(metadata),
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                self.ready.push_back(unreadable(&entry.path(), error));
                None
            }
            _ => None,
        };
        // A folder is kept without metadata, because its contents may still be reported.
        if metadata.is_none() && !entry.file_type.is_dir() {
            return;
        }

        let kind = if let Some(id) = entry.directory_id {
            let directory = directory_id(id);
            if entry.parent_directory_id.is_none() {
                self.branches.insert(branch, directory);
            }
            FoundKind::Directory(directory)
        } else if entry.file_type.is_file() {
            FoundKind::File {
                hard_link: metadata
                    .filter(|metadata| metadata.nlink() > 1)
                    .map(|metadata| FileId {
                        device: metadata.dev(),
                        inode: metadata.ino(),
                    }),
            }
        } else if entry.file_type.is_symlink() {
            FoundKind::Symlink
        } else {
            FoundKind::Other
        };
        // A single file can be a mount point too, as Docker does with `/etc/hosts`.
        let counted = metadata.filter(|_| {
            !matches!(kind, FoundKind::Directory(_))
                && !self
                    .rules
                    .mounts
                    .contains(&entry.parent_path, &entry.file_name)
        });
        self.ready.push_back(WalkEvent::Found(FoundEntry {
            parent: Some(entry.parent_directory_id.map_or(ROOT, directory_id)),
            kind,
            allocated_bytes: counted.map_or(0, |metadata| metadata.blocks() * 512),
            apparent_bytes: counted.map_or(0, |metadata| metadata.len()),
            modified_at: metadata.and_then(|metadata| metadata.modified().ok()),
            name: entry.file_name,
        }));
    }
}

/// `dua-core` numbers folders from zero, which is taken by the scan root here.
fn directory_id(id: dua_core::DirectoryId) -> DirectoryId {
    id.index() + 1
}

fn unreadable(path: &Path, error: &io::Error) -> WalkEvent {
    WalkEvent::Unreadable {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}
