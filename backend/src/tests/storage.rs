use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use tempfile::tempdir;

use super::disk::{Disk, LISTED, disk, listing, scan, scan_tree};
use crate::db::Repository;
use crate::domain::ScanStatus;
use crate::scanner::cancel::{CancelFlag, Cancelled};

/// `folders` folders of ten files, of which the first `listed` are large enough to be listed.
fn large_disk(folders: u64, listed: u64) -> Disk {
    let mut disk = Disk::new();
    for folder in 0..folders {
        for file in 0..10 {
            let size = if file < listed { LISTED } else { 4096 };
            disk.insert(format!("{}/{folder}/{file}", folder % 100), size);
        }
    }
    disk
}

#[test]
fn a_database_from_0_1_0_is_kept_under_another_name() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let old = |label: &str| {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(&format!(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE scan (id INTEGER PRIMARY KEY, label TEXT);
                 INSERT INTO scan VALUES (1, '{label}');"
            ))
            .unwrap();
    };
    for (label, kept) in [("one", "rooted.old.db"), ("two", "rooted.old-2.db")] {
        old(label);
        let repository = Repository::open(&path).unwrap();
        assert!(repository.list_scans(None).unwrap().is_empty());
        scan(&repository, &disk(&[("a", 1)]));
        drop(repository);

        // Opening the new one again changes nothing.
        let repository = Repository::open(&path).unwrap();
        assert_eq!(repository.list_scans(None).unwrap().len(), 1);
        drop(repository);

        let found: String = Connection::open(temp.path().join(kept))
            .unwrap()
            .query_row("SELECT label FROM scan", [], |row| row.get(0))
            .unwrap();
        assert_eq!(found, label);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn a_newer_database_is_refused() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    drop(Repository::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 999).unwrap();
    drop(connection);
    let error = Repository::open(&path).err().unwrap();
    assert!(format!("{error:#}").contains("newer version"));
}

#[test]
fn an_unchanged_scan_adds_almost_nothing() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    let disk = large_disk(2_000, 1);
    let size = || {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        fs::metadata(&path).unwrap().len()
    };
    let first = scan(&repository, &disk);
    let after_first = size();
    let second = scan(&repository, &disk);
    assert!(size() - after_first <= 8192);
    assert_eq!(listing(&repository, first), listing(&repository, second));
}

#[test]
fn a_file_stays_listed_after_shrinking() {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    scan(&repository, &disk(&[("log", 2 * LISTED), ("small", 3)]));
    let id = scan(&repository, &disk(&[("log", 5), ("small", 3)]));
    let listing = listing(&repository, id);
    assert_eq!(listing.keys().collect::<Vec<_>>(), ["/scan", "/scan/log"]);
    assert_eq!(listing["/scan/log"].0, 5);
}

#[test]
fn a_cancelled_save_changes_nothing() {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let first = scan(&repository, &disk(&[("a/x", LISTED)]));
    let before = listing(&repository, first);

    let id = repository.start_scan("/scan", None).unwrap().id;
    repository.running_scan(id).unwrap().write().unwrap().tree =
        scan_tree(&disk(&[("b/y", LISTED)]));
    let cancel = CancelFlag::default();
    cancel.cancel();
    let error = repository.complete_scan(id, &cancel).unwrap_err();
    assert!(error.is::<Cancelled>());
    repository.cancel_scan(id).unwrap();

    assert_eq!(listing(&repository, first), before);
    let next = scan(&repository, &disk(&[("c/z", LISTED)]));
    assert_eq!(listing(&repository, first), before);
    let next = listing(&repository, next).into_keys();
    assert_eq!(next.collect::<Vec<_>>(), ["/scan", "/scan/c", "/scan/c/z"]);
}

/// Runs in its own process, so that [`killing_the_process_mid_save_keeps_the_previous_scan`] can
/// kill it.
#[test]
#[ignore = "started by another test"]
fn save_until_killed() {
    let path = std::env::var("ROOTED_TEST_DATABASE").unwrap();
    let repository = Repository::open(path.as_ref()).unwrap();
    let id = repository.start_scan("/scan", None).unwrap().id;
    repository.running_scan(id).unwrap().write().unwrap().tree = scan_tree(&large_disk(10_000, 10));
    repository
        .complete_scan(id, &CancelFlag::default())
        .unwrap();
}

#[test]
fn killing_the_process_mid_save_keeps_the_previous_scan() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    let first = scan(&repository, &large_disk(10_000, 1));
    let before = listing(&repository, first);
    drop(repository);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "tests::storage::save_until_killed"])
        .env("ROOTED_TEST_DATABASE", &path)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    // Changes reach the log once they no longer fit in memory.
    let log = temp.path().join("rooted.db-wal");
    let started = Instant::now();
    while fs::metadata(&log).map_or(0, |log| log.len()) < 200_000 {
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(1));
    }
    child.kill().unwrap();
    child.wait().unwrap();

    let repository = Repository::open(&path).unwrap();
    repository.mark_running_scans_abandoned().unwrap();
    let scans = repository.list_scans(None).unwrap();
    assert_eq!(scans[0].status, ScanStatus::Abandoned);
    assert_eq!(listing(&repository, first), before);
    let next = scan(&repository, &large_disk(10, 1));
    assert_eq!(listing(&repository, next).len(), 1 + 10 + 10 + 10);
}

#[test]
fn queries_are_not_blocked_by_a_save() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    scan(&repository, &disk(&[("a/x", LISTED)]));
    let id = repository.start_scan("/scan", None).unwrap().id;
    repository.running_scan(id).unwrap().write().unwrap().tree =
        scan_tree(&disk(&[("b/y", LISTED)]));

    // Holding the database's write lock stops the save part way.
    let blocker = Connection::open(&path).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::thread::scope(|scope| {
        let save = scope.spawn(|| repository.complete_scan(id, &CancelFlag::default()));
        std::thread::sleep(Duration::from_millis(100));
        let children = || repository.overview("/scan", None).unwrap().children;
        assert_eq!(children().len(), 2);
        assert!(!save.is_finished());
        blocker.execute_batch("COMMIT").unwrap();
        save.join().unwrap().unwrap();
        assert_eq!(children().len(), 1);
    });
}
