//! Naming what is responsible for the difference between two scans.
//!
//! Every folder above a change has changed too, so listing them all says little. Starting from the
//! top, a folder is replaced by its contents while
//!
//! - one thing inside accounts for more than half of what changed there, or
//! - growth and shrinkage inside largely cancel out, which the folder's own figure would hide.
//!
//! It stops where the change is spread over several children, or over small files, and at anything
//! that is new or deleted as a whole. The results never overlap.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use super::view::{Contents, View, ViewNode};
use super::{Repository, get_scan};
use crate::domain::{Change, ChangesResponse, EntryType, PathNode, ScanStatus};

/// How many changes a response lists.
const LISTED: usize = 50;

/// Folders to look inside before giving up on smaller changes, so that comparing two very
/// different scans stays quick.
const LOOKED_INTO: usize = 5_000;

impl Repository {
    /// List the largest changes below a path from one scan of a root to another, in either order.
    ///
    /// Without `scan_id` this describes the present, and without `compare_scan_id` it compares with
    /// the completed scan before. Returns `None` if there is no such scan, or if the path is in
    /// neither.
    pub fn changes(
        &self,
        root_path: &str,
        path: &str,
        scan_id: Option<i64>,
        compare_scan_id: Option<i64>,
    ) -> anyhow::Result<Option<ChangesResponse>> {
        self.view(root_path, scan_id, |effective_scan, view| {
            let Some(scan) = effective_scan.current_scan else {
                return Ok(None);
            };
            let compare_scan = match compare_scan_id {
                Some(id) => get_scan(view.connection, id)?.filter(|scan| {
                    scan.root_path == root_path
                        && scan.status == ScanStatus::Completed
                        && scan.partial_path.is_none()
                }),
                None => effective_scan.previous_scan,
            };
            let Some(compare_scan) = compare_scan else {
                return Ok(None);
            };
            let view_before = self.saved_view(view.connection, root_path, compare_scan.id);
            let pair = Pair {
                now: view.find(path)?,
                before: view_before.find(path)?,
            };
            if pair.now.is_none() && pair.before.is_none() {
                return Ok(None);
            }
            let size =
                |node: &Option<ViewNode>| node.as_ref().map_or(0, |node| node.node.size_bytes);
            let unreadable = |node: &Option<ViewNode>| {
                node.as_ref().map_or(0, |node| node.node.unreadable_count)
            };
            Ok(Some(ChangesResponse {
                root_path: root_path.to_string(),
                path: path.to_string(),
                scan,
                compare_scan,
                size_bytes: size(&pair.now),
                previous_size_bytes: size(&pair.before),
                unreadable_count: unreadable(&pair.now),
                previous_unreadable_count: unreadable(&pair.before),
                changes: largest_changes(view, &view_before, &pair)?,
            }))
        })
    }
}

/// The same path at both scans. At least one is present.
struct Pair {
    now: Option<ViewNode>,
    before: Option<ViewNode>,
}

impl Pair {
    fn growth(&self) -> i64 {
        let size =
            |node: &Option<ViewNode>| node.as_ref().map_or(0, |node| node.node.size_bytes as i64);
        size(&self.now) - size(&self.before)
    }

    /// Whether anything can differ, here or anywhere inside.
    fn may_differ(&self) -> bool {
        match (&self.now, &self.before) {
            (Some(now), Some(before)) => match (now.changed_in, before.changed_in) {
                (Some(now), Some(before)) => now != before,
                // The running scan keeps no record of changes, so go by the total.
                _ => self.growth() != 0,
            },
            _ => true,
        }
    }

    /// Whether this was a folder at both scans, rather than being new, deleted or replaced.
    fn is_lasting_folder(&self) -> bool {
        let is_folder = |node: &Option<ViewNode>| {
            let entry_type = node.as_ref().map(|node| node.node.entry_type);
            matches!(entry_type, Some(EntryType::Root | EntryType::Directory))
        };
        is_folder(&self.now) && is_folder(&self.before)
    }

    fn into_change(self) -> Option<Change> {
        let size = |node: &Option<PathNode>| node.as_ref().map_or(0, |node| node.size_bytes);
        let (now, before) = (
            self.now.map(|node| node.node),
            self.before.map(|node| node.node),
        );
        let (size_bytes, previous_size_bytes) = (size(&now), size(&before));
        let unreadable =
            |node: &Option<PathNode>| node.as_ref().map_or(0, |node| node.unreadable_count);
        let (unreadable_count, previous_unreadable_count) = (unreadable(&now), unreadable(&before));
        let shown = now.or(before)?;
        Some(Change {
            path: shown.path,
            name: shown.name,
            entry_type: shown.entry_type,
            size_bytes,
            previous_size_bytes,
            unreadable_count,
            previous_unreadable_count,
        })
    }
}

/// Find the largest changes below `top`, which is never listed itself.
fn largest_changes(
    view: &View<'_>,
    view_before: &View<'_>,
    top: &Pair,
) -> rusqlite::Result<Vec<Change>> {
    let mut found = Vec::new();
    // Pairs still to look at, largest change first. The heap orders indexes into `pairs`.
    let mut pairs: Vec<Option<Pair>> = Vec::new();
    let mut queue = BinaryHeap::new();
    let enqueue = |children: Vec<Pair>, queue: &mut BinaryHeap<_>, pairs: &mut Vec<_>| {
        for child in children {
            queue.push((child.growth().unsigned_abs(), Reverse(pairs.len())));
            pairs.push(Some(child));
        }
    };
    enqueue(
        changed_children(view, view_before, top)?,
        &mut queue,
        &mut pairs,
    );

    let mut looked_into = 0;
    while let Some((_, Reverse(index))) = queue.pop() {
        let Some(pair) = pairs[index].take() else {
            continue;
        };
        if pair.is_lasting_folder() && looked_into < LOOKED_INTO {
            looked_into += 1;
            let children = changed_children(view, view_before, &pair)?;
            if is_explained_by(&pair, &children) {
                enqueue(children, &mut queue, &mut pairs);
                continue;
            }
        }
        if pair.growth() != 0 {
            found.push(pair);
        }
    }
    found.sort_by_key(|pair| Reverse(pair.growth().unsigned_abs()));
    found.truncate(LISTED);
    Ok(found.into_iter().filter_map(Pair::into_change).collect())
}

/// Whether a folder's change is better described by its children, as set out in the module docs.
fn is_explained_by(folder: &Pair, children: &[Pair]) -> bool {
    let growths = children.iter().map(Pair::growth);
    let small_files = folder.growth() - growths.clone().sum::<i64>();
    let amounts = growths.map(i64::unsigned_abs);
    let largest = amounts.clone().max().unwrap_or(0);
    let all = amounts.sum::<u64>() + small_files.unsigned_abs();
    // When nothing changed at this level, something further down may still have moved.
    all == 0 || largest * 2 > all || folder.growth().unsigned_abs() * 2 < all
}

fn changed_children(
    view: &View<'_>,
    view_before: &View<'_>,
    folder: &Pair,
) -> rusqlite::Result<Vec<Pair>> {
    let contents = |view: &View<'_>, node: &Option<ViewNode>| match node {
        Some(node) => view.contents(node),
        None => Ok(Contents::default()),
    };
    let before = contents(view_before, &folder.before)?.listed.into_iter();
    let mut before: HashMap<_, _> = before.map(|node| (node.node.name.clone(), node)).collect();
    let mut children = Vec::new();
    for now in contents(view, &folder.now)?.listed {
        children.push(Pair {
            before: before.remove(&now.node.name),
            now: Some(now),
        });
    }
    children.extend(before.into_values().map(|before| Pair {
        now: None,
        before: Some(before),
    }));
    children.retain(Pair::may_differ);
    Ok(children)
}
