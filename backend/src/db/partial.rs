//! Rescans of a single folder.
//!
//! A rescan saves its changes under its own scan, so earlier scans still read as they did. It is
//! not a point in the history: it is left out of the scan list and comparisons, and once a full scan
//! has completed after it, its changes are moved there and its record is removed.

use std::path::Path;

use anyhow::Context;
use rusqlite::{Connection, Transaction, params};

use super::items::{self, Item, Kind, NO_PARENT};
use super::save::{self, Save};
use super::{Repository, get_scan, latest_completed_id};
use crate::domain::{Rescan, Scan};
use crate::scanner::tree::ScanTree;

impl Repository {
    /// The deepest folder on the way from the root to `path` that the history has, which is what a
    /// rescan of `path` has to read. `None` if the root has not been scanned.
    pub fn deepest_known_folder(
        &self,
        root_path: &str,
        path: &Path,
    ) -> anyhow::Result<Option<std::path::PathBuf>> {
        self.read(|connection| {
            let Some(scan_id) = latest_completed_id(connection, root_path)? else {
                return Ok(None);
            };
            let chain = chain(connection, scan_id, root_path, path)?;
            let below = path.strip_prefix(root_path)?.components();
            let mut known = std::path::PathBuf::from(root_path);
            known.extend(below.take(chain.len().saturating_sub(1)));
            Ok((!chain.is_empty()).then_some(known))
        })
    }

    /// The newest rescan of a folder of this root that has ended, however it did.
    pub fn last_rescan(&self, root_path: &str) -> anyhow::Result<Option<Scan>> {
        self.read(|connection| {
            let id: Option<i64> = connection
                .prepare_cached(
                    "SELECT max(id) FROM scan
                     WHERE root_path = ?1 AND status <> 'running' AND partial_path IS NOT NULL",
                )?
                .query_row([root_path], |row| row.get(0))?;
            match id {
                Some(id) => get_scan(connection, id),
                None => Ok(None),
            }
        })
    }

    /// Note which folder a rescan reads, when it is not the one that was asked for.
    pub fn set_partial_path(&self, scan_id: i64, path: &str) -> anyhow::Result<()> {
        self.writer()?.execute(
            "UPDATE scan SET partial_path = ?2 WHERE id = ?1",
            params![scan_id, path],
        )?;
        Ok(())
    }
}

/// The folders from the root towards `path`, as far as they exist at a scan.
fn chain(
    connection: &Connection,
    scan_id: i64,
    root_path: &str,
    path: &Path,
) -> anyhow::Result<Vec<Item>> {
    let mut names = vec![root_path.to_string()];
    let below = path.strip_prefix(root_path)?.components();
    names.extend(below.map(|part| part.as_os_str().to_string_lossy().into_owned()));
    let mut chain: Vec<Item> = Vec::new();
    for name in names {
        let parent = chain.last().map_or(NO_PARENT, |item| item.id);
        match items::child(connection, parent, &name, scan_id)? {
            Some(item) if item.state.kind == Kind::Folder => chain.push(item),
            _ => break,
        }
    }
    Ok(chain)
}

/// Save a rescan of `path`, whose contents are in `tree`. An empty tree means the folder is gone.
///
/// The folders above it change by as much as it did, so that their totals still add up.
pub fn save_subtree(
    transaction: &Transaction<'_>,
    scan_id: i64,
    root_path: &str,
    path: &Path,
    tree: &ScanTree,
    small_file_bytes: u64,
    check: impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut chain = chain(transaction, scan_id, root_path, path)?;
    let depth = path.strip_prefix(root_path)?.components().count();
    anyhow::ensure!(
        depth > 0 && chain.len() == depth + 1,
        "{} is not in the history",
        path.display()
    );
    let target = chain.pop().context("the folder has no item")?;
    let before = target.state;
    let mut save = Save::new(transaction, scan_id)?;
    let after = match tree.nodes().first() {
        Some(node) => {
            let after = save::state_of(node);
            if after != before {
                save.change(target.id, after)?;
            }
            save.contents(tree, target.id, true, small_file_bytes, check)?;
            save.repeat_folders_changed_inside(tree)?;
            // The folder itself needs a row if only something inside it changed.
            if after == before && save.written > 0 {
                save.change(target.id, after)?;
            }
            after
        }
        None => {
            save.remove(&target)?;
            crate::db::items::State::REMOVED
        }
    };
    // Comparisons skip a folder with no row, so every folder above a change gets one.
    let changed = save.written > 0;
    let parent = chain.len() - 1;
    for (index, folder) in chain.into_iter().enumerate() {
        let mut state = folder.state;
        let shift = |total: u64, old: u64, new: u64| (total + new).saturating_sub(old);
        state.size_bytes = shift(state.size_bytes, before.size_bytes, after.size_bytes);
        state.apparent_size_bytes = shift(
            state.apparent_size_bytes,
            before.apparent_size_bytes,
            after.apparent_size_bytes,
        );
        state.file_count = shift(state.file_count, before.file_count, after.file_count);
        state.unreadable_count = shift(
            state.unreadable_count,
            before.unreadable_count,
            after.unreadable_count,
        );
        if index == parent && !after.exists() {
            state.child_count = state.child_count.saturating_sub(1);
        }
        if changed {
            save.change(folder.id, state)?;
        }
    }
    Ok(())
}

/// The rescans that came after a full scan, oldest first.
pub fn rescans_since(
    connection: &Connection,
    root_path: &str,
    scan_id: i64,
) -> anyhow::Result<Vec<Rescan>> {
    let rescans = connection
        .prepare_cached(
            "SELECT partial_path, completed_at FROM scan
             WHERE root_path = ?1 AND id > ?2 AND status = 'completed' AND partial_path IS NOT NULL
             ORDER BY id",
        )?
        .query_map(params![root_path, scan_id], |row| {
            Ok(Rescan {
                path: row.get(0)?,
                completed_at: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rescans)
}
