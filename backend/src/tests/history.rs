use std::time::Instant;

use jiff::Timestamp;
use tempfile::tempdir;

use super::disk::{LISTED, disk, listing, scan};
use crate::db::Repository;
use crate::db::history::thin_out;
use crate::domain::HistoryPoint;
use crate::time::days;

fn sizes(repository: &Repository, path: &str) -> Option<Vec<Option<u64>>> {
    let history = repository.history("/scan", path, Timestamp::UNIX_EPOCH);
    let points = history.unwrap()?.points.into_iter();
    Some(points.map(|point| point.size_bytes).collect())
}

#[test]
fn points_match_each_scan_and_leave_gaps() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    assert_eq!(sizes(&repository, "/scan"), Some(vec![]));
    let mut ids = Vec::new();
    for size in [1, 1, 0, 3, 2] {
        let mut disk = disk(&[("b/y", LISTED), ("small", 5)]);
        if size > 0 {
            disk.insert("a/x".into(), size * LISTED);
        }
        ids.push(scan(&repository, &disk));
        // Scans that did not complete are not points.
        let failed = repository.start_scan("/scan", None).unwrap().id;
        repository.fail_scan(failed, "stopped").unwrap();
    }

    let expected = [Some(1), Some(1), None, Some(3), Some(2)];
    let expected = expected.map(|size| size.map(|size| size * LISTED));
    assert_eq!(sizes(&repository, "/scan/a").unwrap(), expected);
    assert_eq!(sizes(&repository, "/scan/a/x").unwrap(), expected);
    let root = sizes(&repository, "/scan").unwrap();
    for (id, size) in ids.iter().zip(root) {
        assert_eq!(size, Some(listing(&repository, *id)["/scan"].0));
    }
    assert_eq!(sizes(&repository, "/scan/small"), None);
    assert_eq!(sizes(&repository, "/scan/c"), None);
    assert_eq!(sizes(&repository, "/other"), None);

    // Points before the range are left out, but still decide the size at its start.
    let long_ago = (Timestamp::now() - days(60)).to_string();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE scan SET completed_at = ?1 WHERE id = 1", [long_ago])
        .unwrap();
    let since = Timestamp::now() - days(30);
    let history = repository.history("/scan", "/scan/a", since).unwrap();
    let points = history.unwrap().points;
    assert_eq!(points.len(), 4);
    assert_eq!(points[0].size_bytes, Some(LISTED));
}

#[test]
fn thinning_out_keeps_ends_spikes_and_gaps() {
    let points = |sizes: Vec<Option<u64>>| {
        let sizes = sizes.into_iter().enumerate();
        let points = sizes.map(|(index, size_bytes)| HistoryPoint {
            scan_id: index as i64,
            completed_at: Timestamp::now(),
            size_bytes,
            unreadable_count: 0,
        });
        points.collect::<Vec<_>>()
    };
    let mut sizes = vec![Some(100); 5_000];
    sizes[1_234] = Some(900);
    sizes[2_345] = Some(1);
    sizes[3_456] = None;
    let thinned = thin_out(points(sizes), 300);
    assert!(thinned.len() <= 300);
    let ids: Vec<_> = thinned.iter().map(|point| point.scan_id).collect();
    assert!(ids.is_sorted());
    for expected in [0, 1_234, 2_345, 3_456, 4_999] {
        assert!(ids.contains(&expected), "{expected} is missing");
    }
    assert_eq!(thin_out(points(vec![None; 300]), 300).len(), 300);
}

/// Time a year of daily scans, in which the folder changes every day.
#[test]
#[ignore = "only meaningful in a release build"]
fn benchmark_history() {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let mut disk = super::disk::Disk::new();
    for file in 0..2_000 {
        disk.insert(format!("a/{}/{file}", file % 400), LISTED);
    }
    for day in 0..365 {
        disk.insert(format!("a/{day}/{day}"), (day + 2) * LISTED);
        scan(&repository, &disk);
    }
    for path in ["/scan", "/scan/a", "/scan/a/7"] {
        let started = Instant::now();
        let points = sizes(&repository, path).unwrap().len();
        println!("{points} points for {path} in {:.2?}", started.elapsed());
    }
}
