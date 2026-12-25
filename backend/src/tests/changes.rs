use tempfile::tempdir;

use super::disk::{Disk, LISTED, disk, scan, scan_tree};
use crate::db::Repository;

/// The changes from one disk to another, as paths and growth in units of [`LISTED`].
///
/// Checks that comparing the other way round gives the same list with the signs reversed.
fn changes(before: &Disk, after: &Disk) -> Vec<(String, i64)> {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let first = scan(&repository, before);
    let second = scan(&repository, after);
    let list = |scan_id, compare_scan_id| {
        let response = repository.changes("/scan", "/scan", Some(scan_id), Some(compare_scan_id));
        let mut changes: Vec<_> = response
            .unwrap()
            .unwrap()
            .changes
            .into_iter()
            .map(|change| {
                let growth = change.size_bytes as i64 - change.previous_size_bytes as i64;
                (change.path, growth / LISTED as i64)
            })
            .collect();
        assert!(changes.is_sorted_by_key(|(_, growth)| std::cmp::Reverse(growth.abs())));
        changes.sort();
        changes
    };
    let forwards = list(second, first);
    let backwards = list(first, second).into_iter();
    let backwards: Vec<_> = backwards.map(|(path, growth)| (path, -growth)).collect();
    assert_eq!(forwards, backwards);
    forwards
}

fn expect(changes: &[(String, i64)], expected: &[(&str, i64)]) {
    let changes = changes.iter();
    let changes: Vec<_> = changes.map(|(path, growth)| (&**path, *growth)).collect();
    assert_eq!(changes, expected);
}

#[test]
fn the_folder_responsible_is_named_and_not_its_parents() {
    let before = disk(&[
        ("a/b/logs/keep", LISTED),
        ("a/b/x", LISTED),
        ("c/y", LISTED),
    ]);
    let mut after = before.clone();
    // Spread over several files, so the folder is what to name.
    for day in 0..5 {
        after.insert(format!("a/b/logs/{day}"), 10 * LISTED);
    }
    after.insert("a/b/x".into(), 3 * LISTED);
    expect(
        &changes(&before, &after),
        &[("/scan/a/b/logs", 50), ("/scan/a/b/x", 2)],
    );

    // All in one file, so that is what to name.
    let mut after = before.clone();
    after.insert("a/b/logs/keep".into(), 9 * LISTED);
    expect(&changes(&before, &after), &[("/scan/a/b/logs/keep", 8)]);
}

#[test]
fn new_and_deleted_folders_are_named_as_a_whole() {
    let before = disk(&[("a/old/deep/x", 4 * LISTED), ("a/z", LISTED)]);
    let after = disk(&[("a/new/deep/x", 3 * LISTED), ("a/z", LISTED)]);
    expect(
        &changes(&before, &after),
        &[("/scan/a/new", 3), ("/scan/a/old", -4)],
    );
}

#[test]
fn a_move_that_leaves_totals_unchanged_is_found() {
    let before = disk(&[("a/b/from/x", 4 * LISTED), ("a/b/to/y", LISTED), ("c/z", 1)]);
    let after = disk(&[
        ("a/b/from/w", 1),
        ("a/b/to/x", 4 * LISTED),
        ("a/b/to/y", LISTED),
        ("c/z", 1),
    ]);
    let found = changes(&before, &after);
    let paths: Vec<_> = found.iter().map(|(path, _)| &**path).collect();
    assert_eq!(paths, ["/scan/a/b/from/x", "/scan/a/b/to/x"]);
}

#[test]
fn growth_in_small_files_names_their_folder() {
    let before = disk(&[("a/cache/keep", 1), ("b/x", LISTED)]);
    let mut after = before.clone();
    for file in 0..80 {
        after.insert(format!("a/cache/{file}"), LISTED / 8);
    }
    expect(&changes(&before, &after), &[("/scan/a/cache", 10)]);
}

#[test]
fn unchanged_scans_and_unknown_ones() {
    let same = disk(&[("a/x", LISTED), ("small", 5)]);
    expect(&changes(&same, &same), &[]);

    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let find = |path, scan_id, compare_scan_id| {
        let changes = repository.changes("/scan", path, scan_id, compare_scan_id);
        changes.unwrap()
    };
    assert!(find("/scan", None, None).is_none());
    let first = scan(&repository, &same);
    assert!(
        find("/scan", None, None).is_none(),
        "nothing to compare with"
    );
    let second = scan(&repository, &disk(&[("b/x", LISTED)]));
    assert!(find("/scan", None, Some(99)).is_none());
    assert!(find("/scan/c", None, None).is_none());

    // By default the latest is compared with the one before. A deleted path can still be asked for.
    let deleted = find("/scan/a", None, None).unwrap();
    assert_eq!((deleted.scan.id, deleted.compare_scan.id), (second, first));
    assert_eq!(
        (deleted.size_bytes, deleted.previous_size_bytes),
        (0, LISTED)
    );
    assert_eq!(deleted.changes[0].path, "/scan/a/x");
    assert_eq!(deleted.changes[0].size_bytes, 0);
}

#[test]
fn a_running_scan_can_be_compared() {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    scan(&repository, &disk(&[("a/x", LISTED), ("b/y", LISTED)]));
    let id = repository.start_scan("/scan", None).unwrap().id;
    let running = repository.running_scan(id).unwrap();
    let mut found = running.write().unwrap();
    found.tree = scan_tree(&disk(&[("a/x", 3 * LISTED), ("b/y", 9 * LISTED)]));
    // Of the two, only the finished branch counts.
    let a = found.tree.children(0);
    let a = a
        .filter(|id| *found.tree.nodes()[*id].name == *"a")
        .collect();
    found.finished = a;
    drop(found);
    let response = repository.changes("/scan", "/scan", None, None);
    let changes = response.unwrap().unwrap().changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "/scan/a/x");
}
