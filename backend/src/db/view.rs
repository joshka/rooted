//! One root as it was at a scan, or as it is now while a scan is running.
//!
//! A running scan replaces the previous one a branch at a time, where a branch is a direct child
//! folder of the root:
//!
//! - a branch the scan has finished comes from the scan alone, so items deleted from it are gone,
//! - a branch it has not finished comes from the previous scan alone,
//! - a branch the previous scan did not have shows what has been found so far,
//! - files directly in the root count as one more branch, finished when the scan is.

use std::collections::HashSet;
use std::path::{Component, Path};
use std::sync::RwLockReadGuard;

use jiff::Timestamp;
use rusqlite::Connection;

use super::items::{self, Item, ItemId, Kind, NO_PARENT, State};
use super::running::FoundSoFar;
use super::save::state_of;
use crate::domain::{EntryType, Freshness, PathNode, SmallFiles};
use crate::scanner::tree::NodeId;

/// A root at one moment. Everything is read on demand, one folder at a time.
pub struct View<'a> {
    pub connection: &'a Connection,
    pub root_path: &'a str,
    /// The completed scan to read, if there is one.
    pub saved_scan: Option<i64>,
    /// Whether `saved_scan` is the scan that was asked for, rather than standing in for it.
    pub saved_is_current: bool,
    pub running: Option<Running<'a>>,
    /// Files below this size are not listed while a scan is running.
    pub small_file_bytes: u64,
}

/// The scan in progress, for a [`View`] of the present.
pub struct Running<'a> {
    pub scan_id: i64,
    pub found: RwLockReadGuard<'a, FoundSoFar>,
    /// A folder being read at the moment.
    pub current_path: Option<String>,
}

/// A file or folder in a [`View`].
#[derive(Clone, Debug)]
pub struct ViewNode {
    pub node: PathNode,
    /// The scan in which it, or anything inside it, last changed. `None` if that is not known,
    /// because it comes from a running scan.
    pub changed_in: Option<i64>,
    place: Place,
}

/// Where a node's contents are.
#[derive(Clone, Copy, Debug)]
enum Place {
    Saved(ItemId),
    Found(NodeId),
    /// The root while a scan is running, which mixes both.
    Merged,
}

/// The contents of a folder. Together they add up to its total.
#[derive(Debug, Default)]
pub struct Contents {
    /// In no particular order.
    pub listed: Vec<ViewNode>,
    pub small_files: SmallFiles,
}

impl ViewNode {
    /// The stored item, for a node read from a saved scan.
    pub(super) fn item_id(&self) -> Option<ItemId> {
        match self.place {
            Place::Saved(id) => Some(id),
            Place::Found(_) | Place::Merged => None,
        }
    }
}

impl View<'_> {
    /// The root, or `None` before its first scan has found anything.
    pub fn root(&self) -> rusqlite::Result<Option<ViewNode>> {
        let Some(running) = self.running_root() else {
            return self.saved_root();
        };
        let contents = self.merged_contents(running)?;
        let mut root = self.found_node(running, 0, self.root_path.into(), Freshness::Scanning);
        root.place = Place::Merged;
        root.node.entry_type = EntryType::Root;
        let small = contents.small_files;
        let sum = |figure: fn(&PathNode) -> u64| {
            let listed = contents.listed.iter();
            listed.map(|child| figure(&child.node)).sum::<u64>()
        };
        root.node.size_bytes = small.size_bytes + sum(|node| node.size_bytes);
        root.node.apparent_size_bytes =
            small.apparent_size_bytes + sum(|node| node.apparent_size_bytes);
        root.node.file_count = small.file_count + sum(|node| node.file_count);
        root.node.unreadable_count =
            self.unreadable_in_root(running)? + sum(|node| node.unreadable_count);
        root.node.child_count = small.count + contents.listed.len() as u64;
        Ok(Some(root))
    }

    /// How much could not be read directly in the root, which belongs to no branch.
    fn unreadable_in_root(&self, running: &Running<'_>) -> rusqlite::Result<u64> {
        let Some(root) = self.saved_root()? else {
            return Ok(running.found.tree.unreadable_directly_in(0));
        };
        let listed = self.contents(&root)?.listed;
        let inside = listed.iter().map(|child| child.node.unreadable_count);
        Ok(root
            .node
            .unreadable_count
            .saturating_sub(inside.sum::<u64>()))
    }

    /// Find a file or folder by its full path. Small files are not found.
    pub fn find(&self, path: &str) -> rusqlite::Result<Option<ViewNode>> {
        let Some(names) = names_below(self.root_path, path) else {
            return Ok(None);
        };
        let mut node = self.root()?;
        for name in names {
            let Some(parent) = node else {
                return Ok(None);
            };
            node = self.child(&parent, &name)?;
        }
        Ok(node)
    }

    /// List what is directly inside a folder.
    pub fn contents(&self, folder: &ViewNode) -> rusqlite::Result<Contents> {
        match (folder.place, &self.running) {
            (Place::Merged, Some(running)) => self.merged_contents(running),
            (Place::Found(id), Some(running)) => Ok(self.found_contents(running, id, &folder.node)),
            (Place::Saved(id), _) => self.saved_contents(id, &folder.node),
            _ => Ok(Contents::default()),
        }
    }

    fn child(&self, parent: &ViewNode, name: &str) -> rusqlite::Result<Option<ViewNode>> {
        match (parent.place, &self.running, self.saved_scan) {
            (Place::Saved(id), _, Some(scan_id)) => {
                let item = items::child(self.connection, id, name, scan_id)?;
                let item = item.filter(|item| item.state.exists());
                Ok(item.map(|item| self.saved_node(item, join(&parent.node.path, name))))
            }
            (Place::Found(id), Some(running), _) => {
                let nodes = running.found.tree.nodes();
                let mut children = running.found.tree.children(id);
                Ok(children.find(|&id| *nodes[id].name == *name).map(|id| {
                    let path = join(&parent.node.path, name);
                    self.found_node(running, id, path, parent.node.freshness)
                }))
            }
            _ => {
                let contents = self.contents(parent)?;
                Ok(contents
                    .listed
                    .into_iter()
                    .find(|child| child.node.name == name))
            }
        }
    }

    /// The running scan, once it has found the root.
    fn running_root(&self) -> Option<&Running<'_>> {
        let running = self.running.as_ref()?;
        (!running.found.tree.nodes().is_empty()).then_some(running)
    }

    fn merged_contents(&self, running: &Running<'_>) -> rusqlite::Result<Contents> {
        let saved_root = self.saved_root()?;
        let saved = match &saved_root {
            Some(root) => self.contents(root)?,
            None => Contents::default(),
        };
        let saved_folders: HashSet<&str> = saved
            .listed
            .iter()
            .filter(|child| child.node.entry_type == EntryType::Directory)
            .map(|child| child.node.name.as_str())
            .collect();

        let mut contents = Contents::default();
        for id in running.found.tree.children(0) {
            let node = &running.found.tree.nodes()[id];
            let state = state_of(node);
            let finished = running.found.finished.contains(&id);
            if state.kind == Kind::Folder {
                if finished || !saved_folders.contains(&*node.name) {
                    let freshness = match finished {
                        true => Freshness::Fresh,
                        false => Freshness::Scanning,
                    };
                    let path = join(self.root_path, &node.name);
                    let child = self.found_node(running, id, path, freshness);
                    contents.listed.push(child);
                }
            } else if saved_root.is_none() {
                if state.size_bytes < self.small_file_bytes {
                    contents.small_files.add(&state);
                } else {
                    let path = join(self.root_path, &node.name);
                    let child = self.found_node(running, id, path, Freshness::Fresh);
                    contents.listed.push(child);
                }
            }
        }

        let replaced: HashSet<String> = contents
            .listed
            .iter()
            .map(|child| child.node.name.clone())
            .collect();
        let kept = saved.listed.into_iter();
        let kept = kept.filter(|child| !replaced.contains(&child.node.name));
        contents.listed.extend(kept);
        if saved_root.is_some() {
            contents.small_files = saved.small_files;
        }
        Ok(contents)
    }

    fn found_contents(&self, running: &Running<'_>, id: NodeId, folder: &PathNode) -> Contents {
        let mut contents = Contents::default();
        for id in running.found.tree.children(id) {
            let node = &running.found.tree.nodes()[id];
            let state = state_of(node);
            if state.kind != Kind::Folder && state.size_bytes < self.small_file_bytes {
                contents.small_files.add(&state);
            } else {
                let path = join(&folder.path, &node.name);
                let child = self.found_node(running, id, path, folder.freshness);
                contents.listed.push(child);
            }
        }
        contents
    }

    fn found_node(
        &self,
        running: &Running<'_>,
        id: NodeId,
        path: String,
        freshness: Freshness,
    ) -> ViewNode {
        let node = &running.found.tree.nodes()[id];
        let name = match id {
            0 => name_of(&path),
            _ => node.name.to_string(),
        };
        ViewNode {
            node: path_node(path, name, &state_of(node), freshness, running.scan_id),
            changed_in: None,
            place: Place::Found(id),
        }
    }

    fn saved_root(&self) -> rusqlite::Result<Option<ViewNode>> {
        let Some(scan_id) = self.saved_scan else {
            return Ok(None);
        };
        let root = items::child(self.connection, NO_PARENT, self.root_path, scan_id)?;
        let root = root.filter(|root| root.state.exists());
        Ok(root.map(|mut root| {
            root.name = name_of(self.root_path);
            let mut root = self.saved_node(root, self.root_path.into());
            root.node.entry_type = EntryType::Root;
            root
        }))
    }

    fn saved_contents(&self, id: ItemId, folder: &PathNode) -> rusqlite::Result<Contents> {
        let Some(scan_id) = self.saved_scan else {
            return Ok(Contents::default());
        };
        // Whatever the listed items do not account for is in files too small to store.
        let mut small_files = SmallFiles {
            count: folder.child_count,
            size_bytes: folder.size_bytes,
            apparent_size_bytes: folder.apparent_size_bytes,
            file_count: folder.file_count,
        };
        let mut listed = Vec::new();
        for item in items::children(self.connection, id, scan_id)? {
            if item.state.exists() {
                small_files.subtract(&item.state);
                let path = join(&folder.path, &item.name);
                listed.push(self.saved_node(item, path));
            }
        }
        Ok(Contents {
            listed,
            small_files,
        })
    }

    fn saved_node(&self, item: Item, path: String) -> ViewNode {
        let running = self.running.as_ref();
        let current_path = running.and_then(|running| running.current_path.as_deref());
        let freshness = if self.saved_is_current {
            Freshness::Fresh
        } else if current_path.is_some_and(|current| Path::new(current).starts_with(&path)) {
            Freshness::Scanning
        } else {
            Freshness::Stale
        };
        let scan_id = self.saved_scan.unwrap_or_default();
        ViewNode {
            node: path_node(path, item.name, &item.state, freshness, scan_id),
            changed_in: Some(item.changed_in),
            place: Place::Saved(item.id),
        }
    }
}

impl SmallFiles {
    fn add(&mut self, state: &State) {
        self.count += 1;
        self.size_bytes += state.size_bytes;
        self.apparent_size_bytes += state.apparent_size_bytes;
        self.file_count += state.file_count;
    }

    fn subtract(&mut self, state: &State) {
        self.count -= 1;
        self.size_bytes -= state.size_bytes;
        self.apparent_size_bytes -= state.apparent_size_bytes;
        self.file_count -= state.file_count;
    }
}

fn path_node(
    path: String,
    name: String,
    state: &State,
    freshness: Freshness,
    scan_id: i64,
) -> PathNode {
    PathNode {
        path,
        name,
        entry_type: match state.kind {
            Kind::Folder => EntryType::Directory,
            Kind::Symlink => EntryType::Symlink,
            Kind::Other => EntryType::Other,
            Kind::File | Kind::Removed => EntryType::File,
        },
        size_bytes: state.size_bytes,
        apparent_size_bytes: state.apparent_size_bytes,
        file_count: state.file_count,
        child_count: state.child_count,
        unreadable_count: state.unreadable_count,
        modified_at: state
            .modified_at
            .and_then(|time| Timestamp::from_millisecond(time).ok()),
        freshness,
        source_scan_id: Some(scan_id),
    }
}

fn join(folder: &str, name: &str) -> String {
    let separator = if folder.ends_with('/') { "" } else { "/" };
    format!("{folder}{separator}{name}")
}

/// The names leading from a root down to a path, or `None` if it is not below the root.
pub fn names_below(root_path: &str, path: &str) -> Option<Vec<String>> {
    let relative = Path::new(path).strip_prefix(root_path).ok()?;
    let names = relative.components().map(|component| match component {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    });
    names.collect()
}

/// The last part of a path, or all of it for `/`.
pub fn name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.into(), |name| name.to_string_lossy().into_owned())
}
