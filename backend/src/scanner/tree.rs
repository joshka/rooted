//! The in-memory result of a scan, with folder totals kept up to date as entries arrive.
//!
//! Every entry adds its size to the folders above it straight away, so the tree is consistent
//! after each event and needs no final pass.
//!
//! A file with several hard links takes up space once, so it is counted under one of its names
//! only. That is always the name that sorts first, whichever the walk met first. Otherwise two
//! scans of an unchanged disk could report that space moving from one folder to another.

use std::collections::HashMap;
use std::collections::hash_map;
use std::time::SystemTime;

use anyhow::{Context, anyhow};

use super::walk::{DirectoryId, FileId, FoundEntry, FoundKind};

/// Position of a node in its tree. Parents always come before their children.
pub type NodeId = usize;

/// A file, or a folder with the totals of everything inside it.
#[derive(Clone, Debug)]
pub struct Node {
    /// The containing folder, or `None` for the root.
    pub parent: Option<NodeId>,
    pub name: Box<str>,
    pub kind: NodeKind,
    pub counted: Counted,
    /// Number of direct children.
    pub child_count: u64,
    pub modified_at: Option<SystemTime>,
    /// The child added last, or 0 for none. The root is nobody's child.
    last_child: NodeId,
    /// The child of the same folder added before this one, or 0 for none.
    previous_sibling: NodeId,
}

/// What kind of entry a node is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeKind {
    Directory,
    File,
    Symlink,
    /// A socket, pipe or device.
    Other,
}

/// What a node adds to the totals of the folders above it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counted {
    pub allocated_bytes: u64,
    pub apparent_bytes: u64,
    /// Regular files, with hard links to the same file counted once.
    pub files: u64,
    /// Files and folders that could not be read, and so are missing from the other figures.
    pub unreadable: u64,
}

/// Everything found so far by one walk.
#[derive(Debug, Default)]
pub struct ScanTree {
    nodes: Vec<Node>,
    /// Node for each folder, indexed by the walk's identifier.
    directories: Vec<Option<NodeId>>,
    /// The name each hard-linked file is counted under.
    hard_links: HashMap<FileId, NodeId>,
}

impl ScanTree {
    /// Add one entry and update the folders above it.
    ///
    /// Fails if the entry's folder has not been added yet, which means the walk broke its promise
    /// to report folders first.
    pub fn add(&mut self, entry: FoundEntry) -> anyhow::Result<NodeId> {
        let parent = match entry.parent {
            Some(directory) => Some(self.directory(directory).with_context(|| {
                format!(
                    "{} was reported before its folder",
                    entry.name.to_string_lossy()
                )
            })?),
            None => None,
        };
        let id = self.nodes.len();
        self.nodes.push(Node {
            parent,
            name: entry.name.to_string_lossy().into(),
            kind: match entry.kind {
                FoundKind::Directory(_) => NodeKind::Directory,
                FoundKind::File { .. } => NodeKind::File,
                FoundKind::Symlink => NodeKind::Symlink,
                FoundKind::Other => NodeKind::Other,
            },
            counted: Counted::default(),
            child_count: 0,
            modified_at: entry.modified_at,
            last_child: 0,
            previous_sibling: parent.map_or(0, |parent| self.nodes[parent].last_child),
        });
        if let Some(parent) = parent {
            self.nodes[parent].child_count += 1;
            self.nodes[parent].last_child = id;
        }
        let counted = Counted {
            allocated_bytes: entry.allocated_bytes,
            apparent_bytes: entry.apparent_bytes,
            files: u64::from(matches!(entry.kind, FoundKind::File { .. })),
            unreadable: 0,
        };
        match entry.kind {
            FoundKind::Directory(directory) => {
                if self.directories.len() <= directory {
                    self.directories.resize(directory + 1, None);
                }
                self.directories[directory] = Some(id);
            }
            FoundKind::File {
                hard_link: Some(file),
            } => self.add_hard_link(file, id, counted),
            _ => self.count(id, counted),
        }
        Ok(id)
    }

    /// Note that a folder, or something directly in it, could not be read.
    pub fn add_unreadable(&mut self, directory: DirectoryId) -> anyhow::Result<()> {
        let id = self.directory(directory)?;
        let unreadable = Counted {
            unreadable: 1,
            ..Counted::default()
        };
        self.count(id, unreadable);
        Ok(())
    }

    /// How often [`Self::add_unreadable`] was called for this folder itself.
    pub fn unreadable_directly_in(&self, id: NodeId) -> u64 {
        let inside = self
            .children(id)
            .map(|id| self.nodes[id].counted.unreadable);
        self.nodes[id].counted.unreadable - inside.sum::<u64>()
    }

    /// The node for a folder the walk has reported.
    pub fn directory(&self, directory: DirectoryId) -> anyhow::Result<NodeId> {
        self.directories
            .get(directory)
            .copied()
            .flatten()
            .ok_or_else(|| anyhow!("unknown folder {directory}"))
    }

    /// All nodes, parents first.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Direct children of a folder, in no particular order.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let present = |id: NodeId| (id != 0).then_some(id);
        std::iter::successors(present(self.nodes[id].last_child), move |&id| {
            present(self.nodes[id].previous_sibling)
        })
    }

    /// Names from just below the root down to `id`.
    pub fn names(&self, id: NodeId) -> Vec<&str> {
        let mut names = Vec::new();
        let mut node = &self.nodes[id];
        while let Some(parent) = node.parent {
            names.push(&*node.name);
            node = &self.nodes[parent];
        }
        names.reverse();
        names
    }

    /// Count a hard-linked file under whichever of its names sorts first.
    fn add_hard_link(&mut self, file: FileId, id: NodeId, counted: Counted) {
        let previous = match self.hard_links.entry(file) {
            hash_map::Entry::Vacant(vacant) => {
                vacant.insert(id);
                return self.count(id, counted);
            }
            hash_map::Entry::Occupied(occupied) => *occupied.get(),
        };
        if self.names(id) < self.names(previous) {
            self.hard_links.insert(file, id);
            // Move the original figures, in case the file has changed size since.
            let moved = self.nodes[previous].counted;
            self.uncount(previous, moved);
            self.count(id, moved);
        }
    }

    /// Add to a node and every folder above it.
    fn count(&mut self, id: NodeId, change: Counted) {
        self.update(id, |counted| {
            counted.allocated_bytes += change.allocated_bytes;
            counted.apparent_bytes += change.apparent_bytes;
            counted.files += change.files;
            counted.unreadable += change.unreadable;
        });
    }

    /// Undo [`Self::count`].
    fn uncount(&mut self, id: NodeId, change: Counted) {
        self.update(id, |counted| {
            counted.allocated_bytes -= change.allocated_bytes;
            counted.apparent_bytes -= change.apparent_bytes;
            counted.files -= change.files;
            counted.unreadable -= change.unreadable;
        });
    }

    fn update(&mut self, id: NodeId, change: impl Fn(&mut Counted)) {
        let mut next = Some(id);
        while let Some(id) = next {
            let node = &mut self.nodes[id];
            change(&mut node.counted);
            next = node.parent;
        }
    }
}
