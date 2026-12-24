use std::fs;
use std::path::Path;
use std::sync::Arc;

use tempfile::{TempDir, tempdir};

use crate::config::parse_scan_rules;
use crate::db::Repository;
use crate::domain::{EntryType, Freshness, OverviewResponse, ScanStatus};
use crate::scanner::cancel::{CancelFlag, Cancelled, RunningScans};
use crate::scanner::tree::ScanTree;
use crate::scanner::walk::{DirectoryId, FileId, FoundEntry, FoundKind, ROOT, WalkRules, walk};
use crate::scanner::{Results, run_scan};

fn repository(temp: &TempDir) -> Arc<Repository> {
    Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap())
}

fn scan(repository: &Arc<Repository>, root: &Path) -> OverviewResponse {
    let name = root.to_str().unwrap();
    let scan = repository.start_scan(name, None).unwrap();
    let rules = parse_scan_rules(None, None).unwrap();
    run_scan(
        Arc::clone(repository),
        scan.id,
        root.into(),
        rules,
        Default::default(),
    )
    .unwrap();
    repository.overview(name, Some(scan.id)).unwrap()
}

#[test]
fn scanner_persists_files_and_directories() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("scan");
    fs::create_dir_all(root.join("nested")).unwrap();
    fs::write(root.join("top.txt"), vec![1; 10_000]).unwrap();
    fs::write(root.join("nested/child.txt"), vec![1; 100_000]).unwrap();
    fs::hard_link(root.join("nested/child.txt"), root.join("nested/link")).unwrap();

    let repository = repository(&temp);
    let overview = scan(&repository, &root);

    assert_eq!(overview.summary.entry_type, EntryType::Root);
    assert_eq!(overview.summary.apparent_size_bytes, 110_000);
    assert!(overview.summary.size_bytes >= 110_000);
    assert_eq!(overview.summary.file_count, 2);
    let names: Vec<_> = overview.children.iter().map(|child| &child.name).collect();
    assert_eq!(names, ["nested", "top.txt"]);

    let nested = root.join("nested");
    let detail = repository
        .path_detail(root.to_str().unwrap(), nested.to_str().unwrap(), None)
        .unwrap();
    assert_eq!(detail.summary.child_count, 2);
    assert_eq!(detail.children[0].name, "child.txt");
    assert_eq!(detail.children[1].name, "link");
    assert_eq!(detail.children[1].size_bytes, 0);

    let progress = repository
        .get_progress(overview.effective_scan.current_scan.unwrap().id)
        .unwrap()
        .unwrap();
    assert_eq!(progress.files_processed, 3);
    assert_eq!(progress.dirs_processed, 2);
    assert_eq!(progress.bytes_observed, overview.summary.size_bytes);
}

#[test]
fn a_missing_root_fails_the_scan_with_a_reason() {
    let temp = tempdir().unwrap();
    let repository = repository(&temp);
    let root = temp.path().join("missing");
    let id = repository
        .start_scan(root.to_str().unwrap(), None)
        .unwrap()
        .id;
    let rules = parse_scan_rules(None, None).unwrap();

    assert!(run_scan(Arc::clone(&repository), id, root, rules, Default::default()).is_err());

    let scan = repository.get_scan(id).unwrap().unwrap();
    assert_eq!(scan.status, ScanStatus::Failed);
    assert!(scan.error_message.unwrap().contains("missing"));
}

/// A later branch can hold another link to a file whose branch is already saved.
#[test]
fn finished_branches_are_saved_early_and_corrected_later() {
    let temp = tempdir().unwrap();
    let repository = repository(&temp);
    let id = repository.start_scan("/scan", None).unwrap().id;
    let found = |name: &str, parent: Option<DirectoryId>, kind, bytes| FoundEntry {
        name: name.into(),
        parent,
        kind,
        allocated_bytes: bytes,
        apparent_bytes: bytes,
        modified_at: None,
    };
    let link = FoundKind::File {
        hard_link: Some(FileId {
            device: 1,
            inode: 2,
        }),
    };
    let sizes = || {
        let overview = repository.overview("/scan", Some(id)).unwrap();
        let children = overview.children.into_iter();
        let children = children.map(|child| (child.name, child.size_bytes, child.freshness));
        (overview.summary.size_bytes, children.collect::<Vec<_>>())
    };
    let mut tree = ScanTree::default();
    let mut results = Results::new(&repository, id, Path::new("/scan"));

    tree.add(found("scan", None, FoundKind::Directory(ROOT), 0))
        .unwrap();
    tree.add(found("a", Some(ROOT), FoundKind::Directory(1), 0))
        .unwrap();
    let b = found("b", Some(ROOT), FoundKind::Directory(2), 0);
    let b = tree.add(b).unwrap();
    tree.add(found("link", Some(2), link, 100)).unwrap();
    results.finished.insert(b);
    results.save_finished(&tree).unwrap();
    assert_eq!(sizes(), (100, vec![("b".into(), 100, Freshness::Fresh)]));

    tree.add(found("link", Some(1), link, 100)).unwrap();
    results.save_all(&tree).unwrap();
    assert_eq!(
        sizes(),
        (
            100,
            vec![
                ("a".into(), 100, Freshness::Fresh),
                ("b".into(), 0, Freshness::Fresh)
            ]
        )
    );
}

#[test]
fn a_database_from_0_1_0_is_upgraded() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE entry (
                 scan_id INTEGER NOT NULL, path TEXT NOT NULL, parent_path TEXT,
                 name TEXT NOT NULL, entry_type TEXT NOT NULL, size_bytes INTEGER NOT NULL,
                 file_count INTEGER NOT NULL, child_count INTEGER NOT NULL, modified_at TEXT,
                 PRIMARY KEY (scan_id, path)
             );
             INSERT INTO entry VALUES (1, '/scan', '/', 'scan', 'root', 12, 1, 1, NULL);",
        )
        .unwrap();

    // Opening twice checks that the upgrade is only applied once.
    drop(Repository::open(&path).unwrap());
    let repository = Repository::open(&path).unwrap();

    assert_eq!(repository.start_scan("/scan", None).unwrap().id, 1);
    let summary = repository.overview("/scan", Some(1)).unwrap().summary;
    assert_eq!(summary.size_bytes, 12);
    assert_eq!(summary.apparent_size_bytes, 12);
}

/// Time a scan including saving. See `docs/development.md`.
#[test]
#[ignore = "needs ROOTED_BENCH_ROOT"]
fn benchmark_with_saving() {
    let root = std::env::var("ROOTED_BENCH_ROOT").expect("set ROOTED_BENCH_ROOT to a folder");
    let temp = tempdir().unwrap();
    let repository = repository(&temp);
    for attempt in ["first", "second"] {
        let started = std::time::Instant::now();
        let overview = scan(&repository, &Path::new(&root).canonicalize().unwrap());
        println!(
            "{attempt} scan: {} files, {} bytes in {:.2?}",
            overview.summary.file_count,
            overview.summary.size_bytes,
            started.elapsed()
        );
    }
}

#[test]
fn a_cancelled_scan_is_thrown_away_and_the_last_one_stays() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("scan");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a"), b"data").unwrap();
    let repository = repository(&temp);
    let completed = scan(&repository, &root)
        .effective_scan
        .current_scan
        .unwrap();

    let name = root.to_str().unwrap();
    let second = repository.start_scan(name, None).unwrap();
    let running = RunningScans::default();
    let cancel = running.add(second.id);
    assert!(running.cancel(second.id));
    assert!(running.cancel(second.id), "asking twice is harmless");
    let rules = parse_scan_rules(None, None).unwrap();
    run_scan(
        Arc::clone(&repository),
        second.id,
        root.clone(),
        rules,
        cancel,
    )
    .unwrap();

    let stored = repository.get_scan(second.id).unwrap().unwrap();
    assert_eq!(stored.status, ScanStatus::Cancelled);
    let current = repository.overview(name, None).unwrap();
    assert_eq!(
        current.effective_scan.current_scan.unwrap().id,
        completed.id
    );
    assert_eq!(current.children.len(), 1);
}

#[test]
fn a_finished_scan_cannot_be_cancelled() {
    let cancel = CancelFlag::default();
    cancel.finish(|| Ok(())).unwrap();
    assert!(!cancel.cancel());
    assert!(!cancel.is_cancelled());
}

#[test]
fn a_cancelled_walk_ends_with_an_error() {
    let temp = tempdir().unwrap();
    fs::write(temp.path().join("a"), b"data").unwrap();
    let cancel = CancelFlag::default();
    cancel.cancel();
    let rules = WalkRules {
        mounts: Default::default(),
        exclusions: parse_scan_rules(None, None).unwrap().exclusions,
    };
    let mut events = walk(temp.path(), rules).unwrap().cancel_with(cancel);
    assert!(events.next().unwrap().unwrap_err().is::<Cancelled>());
    assert!(events.next().is_none());
}
