//! Saving a finished scan as the changes since the one before it.

use std::collections::{HashMap, HashSet};
use std::time::UNIX_EPOCH;

use anyhow::Context;
use rusqlite::{Transaction, params};

use super::items::{self, Item, ItemId, Kind, NO_PARENT, State};
use crate::scanner::tree::{Node, NodeId, NodeKind, ScanTree};

/// Save everything in `tree` that differs from the latest scan of the same root.
///
/// Every folder is stored. Other entries are stored from `small_file_bytes` up, and once stored
/// they are followed until they are removed, whatever size they become. The rest only count
/// towards their folder's total.
///
/// `scan_id` must be newer than every saved scan of this root. `check` runs once per folder, and
/// its error ends the save.
pub fn save_tree(
    transaction: &Transaction<'_>,
    scan_id: i64,
    root_path: &str,
    tree: &ScanTree,
    small_file_bytes: u64,
    check: impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    // Every item has at least one change, so this finds the highest item too.
    let last_id: Option<ItemId> =
        transaction.query_row("SELECT max(item_id) FROM item_change", [], |row| row.get(0))?;
    let mut save = Save {
        transaction,
        scan_id,
        next_id: last_id.unwrap_or(NO_PARENT) + 1,
        written: 0,
        unchanged: HashMap::new(),
        changed_inside: HashSet::new(),
    };

    let known = items::child(transaction, NO_PARENT, root_path, scan_id)?;
    let root = &tree.nodes()[0];
    let mut folders = Vec::new();
    if let Some(id) = save.update(NO_PARENT, root_path, root, known.as_ref())? {
        if save.written == 0 {
            save.unchanged.insert(0, id);
        }
        folders.push((0, id, known.is_some()));
    }
    while let Some((folder, folder_id, was_known)) = folders.pop() {
        check()?;
        let written = save.written;
        save.folder(
            tree,
            folder,
            folder_id,
            was_known,
            small_file_bytes,
            &mut folders,
        )?;
        if save.written > written {
            save.mark_changed_inside(tree, folder);
        }
    }
    save.repeat_folders_changed_inside(tree)
}

struct Save<'a> {
    transaction: &'a Transaction<'a>,
    scan_id: i64,
    next_id: ItemId,
    /// Number of changes saved so far.
    written: u64,
    /// Folders whose own figures are the same as before.
    unchanged: HashMap<NodeId, ItemId>,
    /// Folders with a change anywhere inside.
    changed_inside: HashSet<NodeId>,
}

impl Save<'_> {
    /// Save a folder's direct children, and queue the folders among them.
    fn folder(
        &mut self,
        tree: &ScanTree,
        folder: NodeId,
        folder_id: ItemId,
        was_known: bool,
        small_file_bytes: u64,
        queue: &mut Vec<(NodeId, ItemId, bool)>,
    ) -> anyhow::Result<()> {
        let mut known: HashMap<String, Item> = if was_known {
            items::children(self.transaction, folder_id, self.scan_id)?
                .into_iter()
                .map(|item| (item.name.clone(), item))
                .collect()
        } else {
            HashMap::new()
        };
        for id in tree.children(folder) {
            let node = &tree.nodes()[id];
            let is_folder = node.kind == NodeKind::Directory;
            let before = known.remove(&*node.name);
            let is_followed = before.as_ref().is_some_and(|item| item.state.exists());
            if !is_folder && !is_followed && node.counted.allocated_bytes < small_file_bytes {
                continue;
            }
            let written = self.written;
            let Some(item_id) = self.update(folder_id, &node.name, node, before.as_ref())? else {
                continue;
            };
            if is_folder {
                if self.written == written {
                    self.unchanged.insert(id, item_id);
                }
                queue.push((id, item_id, before.is_some()));
            } else if before.is_some_and(|item| item.state.kind == Kind::Folder) {
                self.remove_contents(item_id)?;
            }
        }
        for item in known.into_values().filter(|item| item.state.exists()) {
            self.remove(&item)?;
        }
        Ok(())
    }

    /// Note that something directly inside a folder has changed.
    fn mark_changed_inside(&mut self, tree: &ScanTree, folder: NodeId) {
        let mut next = Some(folder);
        while let Some(folder) = next {
            if !self.changed_inside.insert(folder) {
                break;
            }
            next = tree.nodes()[folder].parent;
        }
    }

    /// Give every folder with a change inside a row of its own, even if its figures came out the
    /// same, as they do when something moves within it.
    ///
    /// Comparing two scans can then skip any folder that has no row between them.
    fn repeat_folders_changed_inside(&mut self, tree: &ScanTree) -> anyhow::Result<()> {
        for folder in std::mem::take(&mut self.changed_inside) {
            if let Some(&id) = self.unchanged.get(&folder) {
                self.change(id, state_of(&tree.nodes()[folder]))?;
            }
        }
        Ok(())
    }

    /// Save one node if it is new or has changed, and return its item.
    ///
    /// Returns `None` if the folder already has an item of this name. Names that are not valid
    /// Unicode can look the same, and then only the first is stored. The other still counts
    /// towards the folder's total, like a small file.
    fn update(
        &mut self,
        parent: ItemId,
        name: &str,
        node: &Node,
        before: Option<&Item>,
    ) -> anyhow::Result<Option<ItemId>> {
        let state = state_of(node);
        if let Some(before) = before {
            if before.state != state {
                self.change(before.id, state)?;
            }
            return Ok(Some(before.id));
        }
        let id = self.next_id;
        let added = self
            .transaction
            .prepare_cached("INSERT OR IGNORE INTO item (parent_id, name, id) VALUES (?1, ?2, ?3)")?
            .execute(params![parent, name, id])
            .with_context(|| format!("save {name}"))?;
        if added == 0 {
            return Ok(None);
        }
        self.next_id += 1;
        self.change(id, state)?;
        Ok(Some(id))
    }

    fn change(&mut self, id: ItemId, state: State) -> anyhow::Result<()> {
        self.transaction
            .prepare_cached("INSERT INTO item_change VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?
            .execute(params![
                id,
                self.scan_id,
                state.kind as i64,
                state.size_bytes,
                state.apparent_size_bytes,
                state.file_count,
                state.child_count,
                state.modified_at,
            ])
            .with_context(|| format!("save the change to item {id}"))?;
        self.written += 1;
        Ok(())
    }

    fn remove(&mut self, item: &Item) -> anyhow::Result<()> {
        self.change(item.id, State::REMOVED)?;
        if item.state.kind == Kind::Folder {
            self.remove_contents(item.id)?;
        }
        Ok(())
    }

    fn remove_contents(&mut self, folder: ItemId) -> anyhow::Result<()> {
        let mut folders = vec![folder];
        while let Some(folder) = folders.pop() {
            for item in items::children(self.transaction, folder, self.scan_id)? {
                if !item.state.exists() {
                    continue;
                }
                self.change(item.id, State::REMOVED)?;
                if item.state.kind == Kind::Folder {
                    folders.push(item.id);
                }
            }
        }
        Ok(())
    }
}

/// The figures that are stored for a node.
pub fn state_of(node: &Node) -> State {
    State {
        kind: match node.kind {
            NodeKind::Directory => Kind::Folder,
            NodeKind::File => Kind::File,
            NodeKind::Symlink => Kind::Symlink,
            NodeKind::Other => Kind::Other,
        },
        size_bytes: node.counted.allocated_bytes,
        apparent_size_bytes: node.counted.apparent_bytes,
        file_count: node.counted.files,
        child_count: node.child_count,
        modified_at: node
            .modified_at
            .map(|time| match time.duration_since(UNIX_EPOCH) {
                Ok(after) => after.as_millis() as i64,
                Err(before) => -(before.duration().as_millis() as i64),
            }),
    }
}
