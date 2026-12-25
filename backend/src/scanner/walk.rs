//! Walks a folder in parallel and reports what it finds as plain events.
//!
//! [`WalkEvent`] is the boundary between reading the disk and adding up the results. `dua-core`
//! does the reading and is used only in this file, so it can be replaced here, and tests can hand
//! [`ScanTree`](super::tree::ScanTree) a list of events instead of a real folder.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{BuildHasher, RandomState};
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
use crate::domain::IssueCause;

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
    ///
    /// Each path is reported once. When a folder's permissions hide everything in it, that is the
    /// folder's problem, and nothing inside is reported.
    Unreadable {
        path: PathBuf,
        /// The folder itself, or for a file the folder it is in.
        directory: DirectoryId,
        cause: IssueCause,
        message: String,
    },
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
    if let Some(error) = enter_error(root) {
        return Err(error).with_context(|| format!("enter directory {}", root.display()));
    }
    let mut listing_error = None;
    for child in listing {
        match child {
            Ok(child) => children.push(child.path()),
            Err(error) => listing_error = Some(error),
        }
    }
    if let Some(error) = listing_error {
        // Part of a root is worth showing. Nothing at all would look like an empty disk.
        if children.is_empty() {
            return Err(error).with_context(|| format!("read directory {}", root.display()));
        }
        ready.push_back(WalkEvent::Unreadable {
            path: root.to_path_buf(),
            directory: ROOT,
            cause: cause_of(&error),
            message: error.to_string(),
        });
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
        directories: Directories::default(),
        reported: HashSet::new(),
        hidden: HashMap::new(),
        dropped: HashSet::new(),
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
    /// Finds the folder an error is about, because `dua-core` only gives its path.
    directories: Directories,
    /// Hashes of the paths reported as unreadable.
    reported: HashSet<u64>,
    /// Folders with an error inside, and whether their permissions hide everything in them.
    hidden: HashMap<DirectoryId, bool>,
    /// Folders left out because they are inside a hidden one.
    dropped: HashSet<DirectoryId>,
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
                let path = error.path().unwrap_or(&self.root).to_path_buf();
                self.unreadable(path, error.io_error());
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

        let directory = entry.directory_id.map(directory_id);
        let parent = entry.parent_directory_id.map_or(ROOT, directory_id);
        // Its folder can only be missing if permissions changed at this very moment.
        let mut is_hidden = self.dropped.contains(&parent);
        let metadata = match entry.metadata.as_ref() {
            Some(Ok(metadata)) => Some(metadata),
            Some(Err(error)) if !is_hidden => {
                is_hidden = self.unreadable(entry.path(), error);
                None
            }
            _ => None,
        };
        if is_hidden {
            self.dropped.extend(directory);
            return;
        }
        // A folder is kept without metadata, because its contents may still be reported.
        if metadata.is_none() && !entry.file_type.is_dir() {
            return;
        }

        let kind = if let Some(directory) = directory {
            self.directories
                .insert(&entry.parent_path, &entry.file_name, directory);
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
            parent: Some(parent),
            kind,
            allocated_bytes: counted.map_or(0, |metadata| metadata.blocks() * 512),
            apparent_bytes: counted.map_or(0, |metadata| metadata.len()),
            modified_at: metadata.and_then(|metadata| metadata.modified().ok()),
            name: entry.file_name,
        }));
    }

    /// Report an error for a path, unless it only repeats what has been reported.
    ///
    /// Returns whether the path is inside a folder that hides everything in it.
    fn unreadable(&mut self, path: PathBuf, error: &io::Error) -> bool {
        let cause = cause_of(error);
        if cause == IssueCause::PermissionDenied
            && path != self.root
            && let Some(folder) = path.parent()
        {
            let directory = self.folder_of(folder);
            let is_new = !self.hidden.contains_key(&directory);
            let is_hidden = *self
                .hidden
                .entry(directory)
                .or_insert_with(|| enter_error(folder).is_some());
            if is_hidden {
                if is_new {
                    self.report(folder.to_path_buf(), directory, cause, error);
                }
                return true;
            }
        }
        let directory = self.folder_of(&path);
        self.report(path, directory, cause, error);
        false
    }

    fn report(
        &mut self,
        path: PathBuf,
        directory: DirectoryId,
        cause: IssueCause,
        error: &io::Error,
    ) {
        if self.reported.insert(self.directories.hash(&path)) {
            self.ready.push_back(WalkEvent::Unreadable {
                path,
                directory,
                cause,
                message: error.to_string(),
            });
        }
    }

    /// The folder at this path, or the closest one above it.
    fn folder_of(&self, path: &Path) -> DirectoryId {
        path.ancestors()
            .take_while(|path| *path != self.root)
            .find_map(|path| self.directories.get(path))
            .unwrap_or(ROOT)
    }
}

/// Folders by path. It keeps only hashes, because a scan can have millions of folders and few
/// errors. Two paths sharing a 64-bit hash would at worst mark the wrong folder.
#[derive(Default)]
struct Directories {
    hasher: RandomState,
    ids: HashMap<u64, DirectoryId>,
}

impl Directories {
    fn insert(&mut self, parent: &Path, name: &OsStr, id: DirectoryId) {
        self.ids.insert(self.hasher.hash_one((parent, name)), id);
    }

    fn get(&self, path: &Path) -> Option<DirectoryId> {
        self.ids.get(&self.hash(path)).copied()
    }

    fn hash(&self, path: &Path) -> u64 {
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => self.hasher.hash_one((parent, name)),
            _ => self.hasher.hash_one(path),
        }
    }
}

/// Why nothing in a folder can be reached, if its permissions do not allow entering it.
///
/// A folder that may be read but not entered still lists names, and then every one of them fails.
fn enter_error(folder: &Path) -> Option<io::Error> {
    let error = fs::symlink_metadata(folder.join(".")).err()?;
    (error.kind() == io::ErrorKind::PermissionDenied).then_some(error)
}

fn cause_of(error: &io::Error) -> IssueCause {
    /// `EIO`, which has no stable [`io::ErrorKind`]. It is the same everywhere.
    const INPUT_OUTPUT_ERROR: i32 = 5;
    match error.kind() {
        // It can also have been replaced by a file.
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => IssueCause::Disappeared,
        io::ErrorKind::PermissionDenied => IssueCause::PermissionDenied,
        io::ErrorKind::TimedOut
        | io::ErrorKind::StaleNetworkFileHandle
        | io::ErrorKind::NotConnected
        | io::ErrorKind::HostUnreachable
        | io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::NetworkDown => IssueCause::ReadError,
        _ if error.raw_os_error() == Some(INPUT_OUTPUT_ERROR) => IssueCause::ReadError,
        _ => IssueCause::Other,
    }
}

/// `dua-core` numbers folders from zero, which is taken by the scan root here.
fn directory_id(id: dua_core::DirectoryId) -> DirectoryId {
    id.index() + 1
}
