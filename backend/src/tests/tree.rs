use std::time::{Duration, Instant};

use tempfile::tempdir;

use super::disk::{Disk, LISTED, disk, scan, scan_tree};
use crate::db::Repository;
use crate::domain::{Freshness, TreeNode, TreeResponse};

fn repository() -> (tempfile::TempDir, Repository) {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    (temp, repository)
}

fn tree(repository: &Repository, path: &str, compare: Option<i64>) -> TreeResponse {
    let tree = repository.tree("/scan", path, None, compare, 0).unwrap();
    let tree = tree.unwrap();
    check_sums(&tree.node, compare.is_some());
    tree
}

/// Children and the rest add up to the folder, both now and before.
fn check_sums(node: &TreeNode, comparing: bool) {
    assert_eq!(node.previous_size_bytes.is_some(), comparing);
    if node.children.is_empty() && node.other.is_none() {
        return;
    }
    let other = node.other.unwrap_or_default();
    let children = node.children.iter();
    let size: u64 = children.clone().map(|child| child.size_bytes).sum();
    assert_eq!(size + other.size_bytes, node.size_bytes);
    if comparing {
        let previous = children.filter_map(|child| child.previous_size_bytes);
        let previous = previous.sum::<u64>() + other.previous_size_bytes.unwrap_or(0);
        assert_eq!(Some(previous), node.previous_size_bytes);
    }
    for child in &node.children {
        check_sums(child, comparing);
    }
}

fn names(nodes: &[TreeNode]) -> Vec<&str> {
    nodes.iter().map(|node| node.name.as_str()).collect()
}

#[test]
fn two_levels_are_listed_largest_first_with_the_rest_folded() {
    let (_temp, repository) = repository();
    let mut disk = disk(&[("a/b/c/deep", 90 * LISTED), ("a/small", 7), ("tiny", 5)]);
    for file in 1..=45 {
        disk.insert(format!("many/{file}"), file * LISTED);
        disk.insert(format!("file{file}"), LISTED);
    }
    scan(&repository, &disk);

    let root = tree(&repository, "/scan", None);
    assert_eq!(root.scan.unwrap().id, 1);
    assert_eq!(root.node.children.len(), 40);
    // 47 listed entries and one small file, less the 40 shown.
    assert_eq!(root.node.other.unwrap().count, 8);
    let [many, a] = &root.node.children[..2] else {
        panic!()
    };
    assert_eq!([&*many.name, &*a.name], ["many", "a"]);
    assert_eq!(many.children.len(), 20);
    assert_eq!(many.children[0].path, "/scan/many/45");
    assert_eq!(many.other.unwrap().count, 25);
    assert_eq!(names(&a.children), ["b"]);
    assert_eq!(a.other.unwrap().size_bytes, 7);
    assert!(a.children[0].children.is_empty());
    assert_eq!(a.children[0].child_count, 1);

    let b = tree(&repository, "/scan/a/b", None);
    let crumbs: Vec<_> = b.breadcrumbs.iter().map(|crumb| &*crumb.path).collect();
    assert_eq!(crumbs, ["/scan", "/scan/a", "/scan/a/b"]);
    assert_eq!(names(&b.node.children), ["c"]);
}

#[test]
fn unknown_paths_and_scans_are_not_found_but_a_new_root_is_empty() {
    let (_temp, repository) = repository();
    let empty = tree(&repository, "/scan", None);
    assert!(empty.scan.is_none() && empty.running_scan.is_none());
    assert_eq!(empty.node.size_bytes, 0);
    let find = |path, scan, compare| repository.tree("/scan", path, scan, compare, 0).unwrap();
    assert!(find("/scan/a", None, None).is_none());

    let id = scan(&repository, &disk(&[("a/x", LISTED)]));
    assert!(find("/scan/a", Some(id), Some(id)).is_some());
    assert!(find("/scan/b", None, None).is_none());
    assert!(find("/other", None, None).is_none());
    assert!(find("/scan", Some(99), None).is_none());
    assert!(find("/scan", None, Some(99)).is_none());
    let other_root = repository.start_scan("/other", None).unwrap().id;
    assert!(find("/scan", Some(other_root), None).is_none());
}

#[test]
fn a_running_scan_is_reported_next_to_the_completed_one() {
    let (_temp, repository) = repository();
    let first = scan(&repository, &disk(&[("a/x", LISTED)]));
    let second = repository.start_scan("/scan", None).unwrap().id;
    let running = repository.running_scan(second).unwrap();
    running.write().unwrap().tree = scan_tree(&disk(&[("a/x", 2 * LISTED)]));

    let root = tree(&repository, "/scan", None);
    assert_eq!(root.scan.unwrap().id, first);
    assert_eq!(root.running_scan.unwrap().id, second);
    assert_eq!(root.node.children[0].freshness, Freshness::Stale);
    assert_eq!(root.node.children[0].size_bytes, LISTED);
}

#[test]
fn comparing_shows_previous_sizes_in_either_order() {
    let (_temp, repository) = repository();
    let mut before = disk(&[
        ("grown", LISTED),
        ("deleted/x", 9 * LISTED),
        ("shrunk/x", 500 * LISTED),
        ("small", 3),
    ]);
    let mut after = disk(&[("grown", 4 * LISTED), ("new/x", LISTED), ("shrunk/y", 1)]);
    for file in 0..50 {
        before.insert(format!("file{file}"), 2 * LISTED);
        after.insert(format!("file{file}"), 2 * LISTED);
    }
    let first = scan(&repository, &before);
    let second = scan(&repository, &after);

    let root = tree(&repository, "/scan", Some(first));
    assert_eq!(root.compare_scan.unwrap().id, first);
    let previous = |name: &str| {
        let mut children = root.node.children.iter();
        children
            .find(|child| child.name == name)
            .unwrap()
            .previous_size_bytes
    };
    assert_eq!(previous("grown"), Some(LISTED));
    // It is tiny now, and listed because it was not.
    assert_eq!(previous("shrunk"), Some(500 * LISTED));

    let new = tree(&repository, "/scan/new", Some(first));
    assert_eq!(new.node.previous_size_bytes, Some(0));

    let back = repository.tree("/scan", "/scan", Some(first), Some(second), 0);
    let back = back.unwrap().unwrap();
    check_sums(&back.node, true);
    assert_eq!(back.node.previous_size_bytes, Some(root.node.size_bytes));
}

#[test]
fn every_child_of_a_large_folder_can_be_reached() {
    let (_temp, repository) = repository();
    let sized = |extra: u64| {
        let mut disk = disk(&[("small", 5)]);
        for folder in 0..100 {
            disk.insert(format!("{folder}/x"), (folder % 7 + 1 + extra) * LISTED);
        }
        disk
    };
    let mut before = sized(0);
    before.insert("deleted".into(), LISTED);
    let first = scan(&repository, &before);
    scan(&repository, &sized(2));

    for compare in [None, Some(first)] {
        let page = |from| {
            let page = repository.tree("/scan", "/scan", None, compare, from);
            page.unwrap().unwrap().node
        };
        let (mut seen, mut skipped, mut skipped_before) = (Vec::new(), 0, 0);
        for (from, count) in [(0, 40), (40, 40), (80, 20), (100, 0), (500, 0)] {
            let node = page(from);
            assert_eq!(node.children.len(), count);
            for child in &node.children {
                assert_eq!(child.children.len(), 1);
                seen.push(child.name.clone());
                skipped += child.size_bytes;
                skipped_before += child.previous_size_bytes.unwrap_or(0);
            }
            // The rest is only what comes after this page.
            let other = node.other.unwrap();
            assert_eq!(other.count, 101 - seen.len() as u64);
            assert_eq!(skipped + other.size_bytes, node.size_bytes);
            let rest_before = other.previous_size_bytes.map(|rest| rest + skipped_before);
            assert_eq!(rest_before, node.previous_size_bytes);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 100);
    }
}

/// Time opening folders in a scan of a million entries. See `docs/development.md`.
#[test]
#[ignore = "slow, and only meaningful in a release build"]
fn benchmark_tree() {
    let (_temp, repository) = repository();
    let mut disk = Disk::new();
    // One folder with 10,000 folders in it, and 90,000 spread out. A third of files are listed.
    for folder in 0..100_000_u64 {
        let parent = match folder {
            0..10_000 => "crowded".into(),
            _ => format!("{}/{}", folder % 50, folder % 1000),
        };
        for file in 0..9 {
            let size = (folder * 7919 + file) % 3 * LISTED + 4096;
            disk.insert(format!("{parent}/{folder}/{file}"), size);
        }
    }
    let started = Instant::now();
    let first = scan(&repository, &disk);
    println!("saved the first scan in {:.2?}", started.elapsed());
    for (index, size) in disk.values_mut().enumerate() {
        *size += u64::from(index % 10 == 0) * LISTED;
    }
    let started = Instant::now();
    scan(&repository, &disk);
    println!("saved a second with changes in {:.2?}", started.elapsed());

    let time = |what: &str| {
        for path in ["/scan", "/scan/crowded", "/scan/7/57", "/scan/7/57/10057"] {
            for compare in [None, Some(first)] {
                let mut times: Vec<Duration> = (0..20)
                    .map(|_| {
                        let started = Instant::now();
                        tree(&repository, path, compare);
                        started.elapsed()
                    })
                    .collect();
                times.sort();
                let comparing = if compare.is_some() { ", comparing" } else { "" };
                println!(
                    "{what} {path}{comparing}: fastest {:.2?}, median {:.2?}, slowest {:.2?}",
                    times[0], times[10], times[19]
                );
            }
        }
    };
    time("saved");
    let started = Instant::now();
    let changes = repository.changes("/scan", "/scan", None, Some(first));
    let changes = changes.unwrap().unwrap().changes.len();
    println!("listed {changes} changes in {:.2?}", started.elapsed());
    let id = repository.start_scan("/scan", None).unwrap().id;
    let running = repository.running_scan(id).unwrap();
    let mut found = running.write().unwrap();
    found.tree = scan_tree(&disk);
    found.finished = found.tree.children(0).collect();
    drop(found);
    time("running");
}
