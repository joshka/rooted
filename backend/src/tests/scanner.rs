use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::{TempDir, tempdir};

use crate::config::parse_scan_rules;
use crate::db::{Repository, StorageRules};
use crate::domain::{EntryType, OverviewResponse, ScanStatus};
use crate::scanner::cancel::{CancelFlag, Cancelled};
use crate::scanner::run_scan;
use crate::scanner::speed::{Pacer, Speed};
use crate::scanner::walk::{WalkEvent, WalkRules, walk};

fn repository(temp: &TempDir) -> Arc<Repository> {
    let rules = StorageRules {
        small_file_bytes: 0,
        ..StorageRules::default()
    };
    Arc::new(Repository::open_with(&temp.path().join("rooted.db"), rules).unwrap())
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
    let id = repository
        .start_scan(root.to_str().unwrap(), None)
        .unwrap()
        .id;
    let running = repository.running_scan(id).unwrap();
    let rules = parse_scan_rules(None, None).unwrap();
    run_scan(
        Arc::clone(&repository),
        id,
        root.clone(),
        rules,
        Default::default(),
    )
    .unwrap();
    let overview = repository.overview(root.to_str().unwrap(), None).unwrap();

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

    let progress = running.progress().unwrap();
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

/// Time a scan including saving. See `docs/development.md`.
#[test]
#[ignore = "needs ROOTED_BENCH_ROOT"]
fn benchmark_with_saving() {
    let root = std::env::var("ROOTED_BENCH_ROOT").expect("set ROOTED_BENCH_ROOT to a folder");
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Arc::new(Repository::open(&path).unwrap());
    for attempt in ["first", "second"] {
        let started = std::time::Instant::now();
        let overview = scan(&repository, &Path::new(&root).canonicalize().unwrap());
        let elapsed = started.elapsed();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        println!(
            "{attempt} scan: {} files, {} bytes in {:.2?}, database {} bytes",
            overview.summary.file_count,
            overview.summary.size_bytes,
            elapsed,
            fs::metadata(&path).unwrap().len()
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
    let cancel = CancelFlag::default();
    assert!(cancel.cancel());
    assert!(cancel.cancel(), "asking twice is harmless");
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
        speed: Default::default(),
    };
    let mut events = walk(temp.path(), rules).unwrap().cancel_with(cancel);
    assert!(events.next().unwrap().unwrap_err().is::<Cancelled>());
    assert!(events.next().is_none());
}

/// Make `folder/*/file*`, a tree large enough that a walk of it cannot be over at once.
fn wide_tree(root: &Path) {
    for folder in 0..100 {
        let folder = root.join(format!("top/{folder}"));
        fs::create_dir_all(&folder).unwrap();
        for file in 0..30 {
            fs::write(folder.join(format!("{file}")), b"data").unwrap();
        }
    }
}

fn found(speed: Speed, root: &Path) -> (u64, u64) {
    let rules = WalkRules {
        mounts: Default::default(),
        exclusions: parse_scan_rules(None, None).unwrap().exclusions,
        speed,
    };
    let (mut entries, mut bytes) = (0, 0);
    for event in walk(root, rules).unwrap() {
        if let WalkEvent::Found(entry) = event.unwrap() {
            entries += 1;
            bytes += entry.apparent_bytes;
        }
    }
    (entries, bytes)
}

#[test]
fn both_speeds_find_the_same_things() {
    let temp = tempdir().unwrap();
    wide_tree(temp.path());
    let normal = found(Speed::Normal, temp.path());
    assert_eq!(normal, (3_102, 12_000));
    assert_eq!(found(Speed::Gentle, temp.path()), normal);
}

#[test]
fn a_gentle_walk_that_is_not_being_read_stops_reading_the_disk() {
    let temp = tempdir().unwrap();
    wide_tree(temp.path());
    let rules = WalkRules {
        mounts: Default::default(),
        exclusions: parse_scan_rules(None, None).unwrap().exclusions,
        speed: Speed::Gentle,
    };
    let mut events = walk(temp.path(), rules).unwrap();
    events.next().unwrap().unwrap();
    // Long enough to read the whole tree, were nothing holding the reader back.
    thread::sleep(Duration::from_millis(500));
    fs::remove_dir_all(temp.path().join("top")).unwrap();
    let seen = events
        .filter(|event| matches!(event, Ok(WalkEvent::Found(_))))
        .count();
    assert!(seen < 1_000, "{seen} entries had been read ahead");
}

#[test]
fn a_resting_scan_wakes_when_cancelled() {
    let cancel = CancelFlag::default();
    let mut pacer = Pacer::new();
    thread::sleep(Duration::from_secs(1));
    let canceller = thread::spawn({
        let cancel = cancel.clone();
        move || {
            thread::sleep(Duration::from_millis(50));
            cancel.cancel();
        }
    });
    let resting = Instant::now();
    pacer.rest_if_due(&cancel);
    assert!(resting.elapsed() < Duration::from_millis(500));
    canceller.join().unwrap();
}
