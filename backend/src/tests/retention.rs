use std::collections::BTreeMap;

use jiff::Timestamp;
use tempfile::tempdir;

use super::disk::{Disk, listing, scan};
use crate::db::retention::{Retention, remove_scans};
use crate::db::{Repository, StorageRules};
use crate::time::days;

/// Small and repeatable, which is all these tests need.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    /// Add, resize, delete and replace a few files and folders.
    fn change(&mut self, disk: &mut Disk) {
        for _ in 0..self.below(12) {
            let depth = 1 + self.below(4);
            let names: Vec<_> = (0..depth).map(|_| self.below(4).to_string()).collect();
            let path = names.join("/");
            let inside = format!("{path}/");
            // Removing first means a file can take a folder's place and the other way round.
            disk.retain(|other, _| *other != path && !other.starts_with(&inside));
            let files_above = |other: &String| inside.starts_with(&format!("{other}/"));
            match self.below(4) {
                0 => {}
                1 => {
                    disk.retain(|other, _| !files_above(other));
                    disk.insert(inside, 0);
                }
                _ => {
                    disk.retain(|other, _| !files_above(other));
                    disk.insert(path, self.below(200));
                }
            }
        }
    }
}

/// What should be listed: all folders, with totals, and files that are or were large enough.
fn check_totals(disk: &Disk, listing: &BTreeMap<String, (u64, u64, u64)>) {
    let inside = |path: &str| {
        let folder = format!("{path}/");
        let entries = disk.iter();
        let inside =
            entries.filter(move |(other, _)| format!("/scan/{other}").starts_with(&folder));
        inside.map(|(_, size)| size).sum::<u64>()
    };
    assert_eq!(listing["/scan"].0, disk.values().sum::<u64>());
    for (path, size) in disk {
        let full = format!("/scan/{path}");
        match full.strip_suffix('/') {
            Some(folder) => assert_eq!(listing[folder].0, inside(folder)),
            None if *size >= 100 => assert_eq!(listing[&full].0, *size),
            None => {}
        }
    }
    for path in listing.keys().filter(|path| *path != "/scan") {
        let relative = path.strip_prefix("/scan/").unwrap();
        let folder = format!("{relative}/");
        let mut paths = disk.keys();
        assert!(paths.any(|other| other == relative || other.starts_with(&folder)));
    }
}

#[test]
fn removing_scans_does_not_change_the_ones_kept() {
    for seed in 1..=20 {
        let mut random = Random(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        let temp = tempdir().unwrap();
        let path = temp.path().join("rooted.db");
        let rules = StorageRules {
            small_file_bytes: 100,
            ..StorageRules::default()
        };
        let repository = Repository::open_with(&path, rules).unwrap();

        let mut disk = Disk::new();
        let mut expected = BTreeMap::new();
        for _ in 0..25 {
            random.change(&mut disk);
            let id = scan(&repository, &disk);
            let listing = listing(&repository, id);
            check_totals(&disk, &listing);
            expected.insert(id, listing);
        }
        let mut connection = rusqlite::Connection::open(&path).unwrap();
        while expected.len() > 1 {
            let latest = *expected.keys().last().unwrap();
            let ids = expected.keys().copied().filter(|id| *id != latest);
            let mut remove: Vec<_> = ids.filter(|_| random.below(4) == 0).collect();
            if remove.is_empty() {
                remove.push(*expected.keys().next().unwrap());
            }
            let transaction = connection.transaction().unwrap();
            remove_scans(&transaction, "/scan", &remove).unwrap();
            transaction.commit().unwrap();
            expected.retain(|id, _| !remove.contains(id));
            for (id, expected) in &expected {
                assert_eq!(
                    &listing(&repository, *id),
                    expected,
                    "seed {seed} scan {id}"
                );
            }
        }
        // Nothing is left of what only removed scans had.
        let items: usize = connection
            .query_row("SELECT count(*) FROM item", [], |row| row.get(0))
            .unwrap();
        assert_eq!(items, expected.values().next().unwrap().len());
    }
}

#[test]
fn old_scans_thin_out_to_one_a_week_and_then_none() {
    let retention = Retention {
        keep_all_days: 30,
        keep_weekly_days: 365,
    };
    let start = Timestamp::now();
    let mut kept = Vec::new();
    // A scan a day for two years, tidying up after each.
    for day in 0..730 {
        let now = start + days(day);
        kept.push((day, now));
        let expired = retention.expired(&kept, now);
        kept.retain(|(id, _)| !expired.contains(id));
    }
    let ages: Vec<_> = kept.iter().rev().map(|(day, _)| 729 - day).collect();
    assert_eq!(ages[..31], (0..=30).collect::<Vec<_>>());
    let weekly = &ages[31..];
    assert!(weekly.windows(2).all(|pair| pair[1] - pair[0] == 7));
    assert!((358..=365).contains(weekly.last().unwrap()));

    // The latest scan stays, however old it is.
    let much_later = start + days(5_000);
    assert_eq!(retention.expired(&kept, much_later).len(), kept.len() - 1);
}

#[test]
fn completing_a_scan_removes_expired_ones() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    let disk = super::disk::disk(&[("a", 5)]);
    let old = scan(&repository, &disk);
    let failed = repository.start_scan("/scan", None).unwrap().id;
    repository.fail_scan(failed, "stopped").unwrap();
    let long_ago = (Timestamp::now() - days(400)).to_string();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE scan SET started_at = ?1, completed_at = ?1",
            [long_ago],
        )
        .unwrap();

    let new = scan(&repository, &disk);
    let scans = repository.list_scans(None).unwrap();
    assert_eq!(scans.iter().map(|scan| scan.id).collect::<Vec<_>>(), [new]);
    assert_eq!(scans[0].previous_scan_id, None);
    assert!(listing(&repository, old).is_empty());
    assert_eq!(listing(&repository, new)["/scan"], (5, 1, 1));
}

#[test]
fn scans_can_be_kept_for_longer_than_the_calendar_goes_back() {
    let temp = tempdir().unwrap();
    let rules = StorageRules {
        retention: Retention {
            keep_all_days: u32::MAX,
            keep_weekly_days: u32::MAX,
        },
        ..StorageRules::default()
    };
    let repository = Repository::open_with(&temp.path().join("rooted.db"), rules).unwrap();
    let failed = repository.start_scan("/scan", None).unwrap().id;
    repository.fail_scan(failed, "stopped").unwrap();
    repository
        .remove_expired_scans("/scan", Timestamp::now())
        .unwrap();
    assert!(repository.get_scan(failed).unwrap().is_some());
}
