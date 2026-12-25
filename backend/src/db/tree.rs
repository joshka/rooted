//! The nested response behind the treemap: a folder, its largest children, and theirs.

use std::cmp::Reverse;
use std::collections::HashMap;

use rusqlite::Connection;

use super::partial::rescans_since;
use super::view::{View, ViewNode, name_of};
use super::{Repository, build_breadcrumbs, get_scan};
use crate::domain::{
    EntryType, Freshness, OtherNodes, PathNode, Scan, ScanStatus, TreeNode, TreeResponse,
};

/// How many children are listed at each level.
const LIMITS: &[usize] = &[40, 20];

impl Repository {
    /// Build the treemap for a path, optionally with sizes from another scan of the same root.
    ///
    /// `from` skips that many of the path's largest children, and leaves them out of `other` too.
    ///
    /// Returns `None` if there is no such path or scan. A root that has not been scanned yet is
    /// shown as empty.
    pub fn tree(
        &self,
        root_path: &str,
        path: &str,
        scan_id: Option<i64>,
        compare_scan_id: Option<i64>,
        from: usize,
    ) -> anyhow::Result<Option<TreeResponse>> {
        self.view(root_path, scan_id, |effective_scan, view| {
            let (scan, running_scan) = match effective_scan.current_scan {
                Some(scan) if scan.status == ScanStatus::Completed => (Some(scan), None),
                Some(scan) if scan.status == ScanStatus::Running => {
                    (effective_scan.previous_scan, Some(scan))
                }
                Some(_) => (effective_scan.previous_scan, None),
                None if scan_id.is_some() => return Ok(None),
                None => (None, None),
            };
            // A rescan of one folder runs beside the full scan being shown.
            let running_scan = match running_scan {
                None if scan_id.is_none() => running_rescan(view.connection, root_path)?,
                running => running,
            };
            let rescans = match (&scan, scan_id) {
                (Some(scan), None) => rescans_since(view.connection, root_path, scan.id)?,
                _ => Vec::new(),
            };
            let compare_scan = match compare_scan_id {
                Some(id) => {
                    let scan = get_scan(view.connection, id)?.filter(|scan| {
                        scan.root_path == root_path
                            && scan.status == ScanStatus::Completed
                            && scan.partial_path.is_none()
                    });
                    if scan.is_none() {
                        return Ok(None);
                    }
                    scan
                }
                None => None,
            };
            let compare_view = compare_scan
                .as_ref()
                .map(|scan| self.saved_view(view.connection, root_path, scan.id));
            let node = match (view.find(path)?, &compare_view) {
                (Some(node), Some(compare_view)) => {
                    let before = Before {
                        view: compare_view,
                        node: compare_view.find(path)?,
                    };
                    tree_node(view, node, Some(before), from, LIMITS)?
                }
                (Some(node), None) => tree_node(view, node, None, from, LIMITS)?,
                (None, _) if path == root_path => empty_root(root_path),
                (None, _) => return Ok(None),
            };
            Ok(Some(TreeResponse {
                root_path: root_path.to_string(),
                path: path.to_string(),
                rescans,
                scan,
                running_scan,
                compare_scan,
                breadcrumbs: build_breadcrumbs(root_path, path),
                node,
            }))
        })
    }
}

fn running_rescan(connection: &Connection, root_path: &str) -> anyhow::Result<Option<Scan>> {
    let id: Option<i64> = connection
        .prepare_cached(
            "SELECT max(id) FROM scan
             WHERE root_path = ?1 AND status = 'running' AND partial_path IS NOT NULL",
        )?
        .query_row([root_path], |row| row.get(0))?;
    match id {
        Some(id) => get_scan(connection, id),
        None => Ok(None),
    }
}

/// The same path in the scan being compared with, if it existed then.
struct Before<'a> {
    view: &'a View<'a>,
    node: Option<ViewNode>,
}

/// Describe a node and, for each limit given, one more level of children.
///
/// `from` skips the node's largest children, but none of theirs.
fn tree_node(
    view: &View<'_>,
    node: ViewNode,
    before: Option<Before<'_>>,
    from: usize,
    limits: &[usize],
) -> anyhow::Result<TreeNode> {
    let previous_size = |before: &Before<'_>| before.node.as_ref().map_or(0, size);
    let mut tree = TreeNode {
        previous_size_bytes: before.as_ref().map(previous_size),
        ..without_children(node.node.clone())
    };
    let is_folder = matches!(node.node.entry_type, EntryType::Root | EntryType::Directory);
    let (Some((limit, limits)), true) = (limits.split_first(), is_folder) else {
        return Ok(tree);
    };

    let contents = view.contents(&node)?;
    let mut nodes_before: HashMap<String, ViewNode> = match &before {
        Some(Before {
            view,
            node: Some(node),
        }) => {
            let listed = view.contents(node)?.listed.into_iter();
            listed.map(|node| (node.node.name.clone(), node)).collect()
        }
        _ => HashMap::new(),
    };
    // When comparing, something that used to be large matters as much as something that is.
    let mut listed = contents.listed;
    listed.sort_by_cached_key(|child| {
        let previous = nodes_before.get(&child.node.name).map_or(0, size);
        (Reverse(size(child).max(previous)), child.node.name.clone())
    });
    let mut skipped = listed;
    let mut listed = skipped.split_off(skipped.len().min(from));
    let folded = listed.split_off(listed.len().min(*limit));

    let mut other = OtherNodes {
        count: contents.small_files.count + folded.len() as u64,
        size_bytes: contents.small_files.size_bytes + folded.iter().map(size).sum::<u64>(),
        unreadable_count: folded.iter().map(|node| node.node.unreadable_count).sum(),
        previous_size_bytes: tree.previous_size_bytes,
    };
    if let Some(rest) = &mut other.previous_size_bytes {
        let before = skipped.iter();
        let before = before.filter_map(|child| nodes_before.get(&child.node.name));
        *rest -= before.map(size).sum::<u64>();
    }
    for child in listed {
        let before = before.as_ref().map(|before| Before {
            view: before.view,
            node: nodes_before.remove(&child.node.name),
        });
        let child = tree_node(view, child, before, 0, limits)?;
        // Whatever the listed children did not have was in the rest, or has been deleted.
        if let (Some(rest), Some(child)) =
            (&mut other.previous_size_bytes, child.previous_size_bytes)
        {
            *rest -= child;
        }
        tree.children.push(child);
    }
    tree.children.sort_by_key(|child| Reverse(child.size_bytes));
    let is_empty = other.count == 0 && other.previous_size_bytes.unwrap_or(0) == 0;
    tree.other = (!is_empty).then_some(other);
    Ok(tree)
}

fn size(node: &ViewNode) -> u64 {
    node.node.size_bytes
}

fn without_children(node: PathNode) -> TreeNode {
    TreeNode {
        path: node.path,
        name: node.name,
        entry_type: node.entry_type,
        size_bytes: node.size_bytes,
        file_count: node.file_count,
        child_count: node.child_count,
        unreadable_count: node.unreadable_count,
        modified_at: node.modified_at,
        freshness: node.freshness,
        previous_size_bytes: None,
        children: Vec::new(),
        other: None,
    }
}

fn empty_root(root_path: &str) -> TreeNode {
    TreeNode {
        path: root_path.to_string(),
        name: name_of(root_path),
        entry_type: EntryType::Root,
        size_bytes: 0,
        file_count: 0,
        child_count: 0,
        unreadable_count: 0,
        modified_at: None,
        freshness: Freshness::Unknown,
        previous_size_bytes: None,
        children: Vec::new(),
        other: None,
    }
}
