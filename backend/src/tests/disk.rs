//! A pretend disk, so storage can be tested without scanning a real one.

use std::collections::{BTreeMap, HashMap};

use crate::db::Repository;
use crate::scanner::tree::ScanTree;
use crate::scanner::walk::{FoundEntry, FoundKind, ROOT};

/// The size from which files are listed by default.
pub const LISTED: u64 = 1024 * 1024;

/// Paths below `/scan` with their sizes, where a path ending in `/` is a folder.
pub type Disk = BTreeMap<String, u64>;

pub fn disk(entries: &[(&str, u64)]) -> Disk {
    let entries = entries.iter();
    entries
        .map(|(path, size)| (path.to_string(), *size))
        .collect()
}

/// What a scan of `disk` finds. Folders are added when something in them needs it.
pub fn scan_tree(disk: &Disk) -> ScanTree {
    let mut tree = ScanTree::default();
    let entry = |name: &str, parent, kind, bytes| FoundEntry {
        name: name.into(),
        parent,
        kind,
        allocated_bytes: bytes,
        apparent_bytes: bytes / 2,
        modified_at: None,
    };
    let folder = FoundKind::Directory;
    tree.add(entry("scan", None, folder(ROOT), 0)).unwrap();
    let mut folders = HashMap::from([(String::new(), ROOT)]);
    for (path, &size) in disk {
        let mut parent = ROOT;
        for (end, _) in path.match_indices('/') {
            let next = folders.len();
            let known = folders.entry(path[..end].to_string());
            let name = path[..end].rsplit('/').next().unwrap();
            let is_new = matches!(known, std::collections::hash_map::Entry::Vacant(_));
            let id = *known.or_insert(next);
            if is_new {
                tree.add(entry(name, Some(parent), folder(id), 0)).unwrap();
            }
            parent = id;
        }
        let name = path.rsplit('/').next().unwrap();
        if !name.is_empty() {
            let kind = FoundKind::File { hard_link: None };
            tree.add(entry(name, Some(parent), kind, size)).unwrap();
        }
    }
    tree
}

/// Scan and save `disk` as `/scan`, returning the scan's id.
pub fn scan(repository: &Repository, disk: &Disk) -> i64 {
    let id = repository.start_scan("/scan", None).unwrap().id;
    repository.running_scan(id).unwrap().write().unwrap().tree = scan_tree(disk);
    repository.complete_scan(id, &Default::default()).unwrap();
    id
}

/// Everything listed at a scan, by path, as size, file count and child count.
///
/// Checks on the way that every folder's contents add up to its total.
pub fn listing(repository: &Repository, scan_id: i64) -> BTreeMap<String, (u64, u64, u64)> {
    repository
        .view("/scan", Some(scan_id), |_, view| {
            let mut listing = BTreeMap::new();
            let mut queue: Vec<_> = view.root()?.into_iter().collect();
            while let Some(next) = queue.pop() {
                let contents = view.contents(&next)?;
                let node = &next.node;
                if node.child_count > 0 {
                    let listed = contents.listed.iter().map(|child| &child.node);
                    let small = contents.small_files;
                    let size: u64 = listed.clone().map(|child| child.size_bytes).sum();
                    let files: u64 = listed.map(|child| child.file_count).sum();
                    assert_eq!(size + small.size_bytes, node.size_bytes, "{}", node.path);
                    assert_eq!(files + small.file_count, node.file_count, "{}", node.path);
                }
                let figures = (node.size_bytes, node.file_count, node.child_count);
                listing.insert(node.path.clone(), figures);
                queue.extend(contents.listed);
            }
            Ok(listing)
        })
        .unwrap()
}
