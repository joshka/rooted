use tempfile::{TempDir, tempdir};

use super::disk::{Disk, LISTED, disk, scan, scan_tree};
use crate::db::Repository;
use crate::domain::Freshness::{Fresh, Scanning, Stale};
use crate::domain::{Freshness, OverviewResponse};

struct Fixture {
    repository: Repository,
    _temp: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        Self {
            repository: Repository::open(&temp.path().join("rooted.db")).unwrap(),
            _temp: temp,
        }
    }

    /// Start a scan that has found `disk` so far and finished these branches.
    fn running(&self, disk: &Disk, finished: &[&str], current_path: &str) -> i64 {
        let id = self.repository.start_scan("/scan", None).unwrap().id;
        let running = self.repository.running_scan(id).unwrap();
        let mut found = running.write().unwrap();
        found.tree = scan_tree(disk);
        let branches: Vec<_> = found.tree.children(0).collect();
        let name = |id: &usize| &*found.tree.nodes()[*id].name;
        found.finished = branches
            .into_iter()
            .filter(|id| finished.contains(&name(id)))
            .collect();
        running.progress().unwrap().current_path = Some(current_path.into());
        id
    }

    /// The names and freshness of what is directly in a folder now, with the folder's size.
    fn now(&self, path: &str) -> (u64, Vec<(String, u64, Freshness)>) {
        let detail = self.repository.path_detail("/scan", path, None).unwrap();
        let sizes = detail.children.iter().map(|child| child.size_bytes);
        let total = sizes.sum::<u64>() + detail.small_files.size_bytes;
        assert_eq!(total, detail.summary.size_bytes);
        let children = detail.children.into_iter();
        let children = children.map(|child| (child.name, child.size_bytes, child.freshness));
        (detail.summary.size_bytes, children.collect())
    }
}

#[test]
fn a_running_scan_replaces_the_previous_one_branch_by_branch() {
    let fixture = Fixture::new();
    let before = disk(&[
        ("a/deleted", 2 * LISTED),
        ("a/kept", 3 * LISTED),
        ("b/old", 20 * LISTED),
        ("c/old", 10 * LISTED),
        ("file", 4 * LISTED),
        ("small", 7),
    ]);
    scan(&fixture.repository, &before);
    let found = disk(&[
        ("a/kept", 6 * LISTED),
        ("b/new", LISTED),
        ("d/new", 2 * LISTED),
        ("file", 5 * LISTED),
    ]);
    let id = fixture.running(&found, &["a"], "/scan/b/inside");

    let expected = vec![
        ("b".into(), 20 * LISTED, Scanning),
        ("c".into(), 10 * LISTED, Stale),
        ("a".into(), 6 * LISTED, Fresh),
        ("file".into(), 4 * LISTED, Stale),
        ("d".into(), 2 * LISTED, Scanning),
    ];
    assert_eq!(fixture.now("/scan"), (42 * LISTED + 7, expected));
    let kept = vec![("kept".into(), 6 * LISTED, Fresh)];
    assert_eq!(fixture.now("/scan/a"), (6 * LISTED, kept));
    let old = vec![("old".into(), 20 * LISTED, Stale)];
    assert_eq!(fixture.now("/scan/b"), (20 * LISTED, old));

    // Once it completes, only what it found is listed.
    fixture
        .repository
        .complete_scan(id, &Default::default())
        .unwrap();
    let expected = vec![
        ("a".into(), 6 * LISTED, Fresh),
        ("file".into(), 5 * LISTED, Fresh),
        ("d".into(), 2 * LISTED, Fresh),
        ("b".into(), LISTED, Fresh),
    ];
    assert_eq!(fixture.now("/scan"), (14 * LISTED, expected));
}

#[test]
fn a_first_scan_fills_in_as_it_goes() {
    let fixture = Fixture::new();
    let id = fixture.repository.start_scan("/scan", None).unwrap().id;
    let empty: OverviewResponse = fixture.repository.overview("/scan", None).unwrap();
    assert_eq!(empty.summary.freshness, Freshness::Unknown);
    fixture.repository.fail_scan(id, "stopped").unwrap();

    let found = disk(&[("a/x", LISTED), ("b/y", 2 * LISTED), ("z", 5)]);
    fixture.running(&found, &["a"], "/scan/b");
    let expected = vec![
        ("b".into(), 2 * LISTED, Scanning),
        ("a".into(), LISTED, Fresh),
    ];
    assert_eq!(fixture.now("/scan"), (3 * LISTED + 5, expected));
}

#[test]
fn a_failed_scan_shows_the_previous_one() {
    let fixture = Fixture::new();
    scan(&fixture.repository, &disk(&[("a/x", LISTED)]));
    let id = fixture.running(&disk(&[("b/y", LISTED)]), &["b"], "/scan/b");
    fixture.repository.fail_scan(id, "stopped").unwrap();

    let shown = |scan_id| {
        let overview = fixture.repository.overview("/scan", scan_id).unwrap();
        let children = overview.children.into_iter();
        let children = children.map(|child| (child.name, child.freshness));
        children.collect::<Vec<_>>()
    };
    assert_eq!(shown(None), [("a".into(), Fresh)]);
    assert_eq!(shown(Some(id)), [("a".into(), Stale)]);
}
