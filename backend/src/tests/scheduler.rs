use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use tempfile::tempdir;

use crate::config::{Config, parse_scan_rules};
use crate::db::Repository;
use crate::scanner::queue::{Job, Requested, ScanQueue};
use crate::scheduler::{Schedule, Timetable};

fn at(time: &str) -> Timestamp {
    time.parse().unwrap()
}

fn timetable(schedule: &str, zone: TimeZone, now: &str, last: Option<&str>) -> Timetable {
    let schedule = Schedule::parse(schedule).unwrap();
    let roots = [(PathBuf::from("/scan"), schedule)];
    Timetable::new(roots, zone, at(now), |_| last.map(at))
}

/// Run a fake clock from `from` to `to`, returning the times at which a scan fell due.
fn run(timetable: &mut Timetable, from: &str, to: &str) -> Vec<Timestamp> {
    let mut now = at(from);
    let mut runs = Vec::new();
    while now <= at(to) {
        if !timetable.due(now).is_empty() {
            runs.push(now);
        }
        now += SignedDuration::from_mins(1);
    }
    runs
}

fn next(timetable: &Timetable) -> Timestamp {
    timetable.next(Path::new("/scan")).unwrap()
}

#[test]
fn a_daily_scan_runs_once_a_day_through_both_clock_changes() {
    // 02:30 in Oslo does not exist on 28 March 2027 and happens twice on 31 October 2027.
    for (from, to) in [
        ("2027-03-26T12:00:00Z", "2027-03-30T12:00:00Z"),
        ("2027-10-29T12:00:00Z", "2027-11-02T12:00:00Z"),
    ] {
        let mut table = timetable(
            "30 2 * * *",
            TimeZone::get("Europe/Oslo").unwrap(),
            from,
            None,
        );
        assert_eq!(run(&mut table, from, to).len(), 4);
    }
}

#[test]
fn a_small_step_back_does_not_repeat_a_scan() {
    let mut table = timetable("daily", TimeZone::UTC, "2027-01-01T02:00:00Z", None);
    assert_eq!(table.due(at("2027-01-01T03:00:00Z")).len(), 1);
    assert!(table.due(at("2027-01-01T02:00:00Z")).is_empty());
    assert!(table.due(at("2027-01-01T03:00:00Z")).is_empty());
}

#[test]
fn a_clock_that_was_far_ahead_is_planned_again() {
    let mut table = timetable("daily", TimeZone::UTC, "2030-01-01T00:00:00Z", None);
    assert!(table.due(at("2027-01-01T00:00:00Z")).is_empty());
    assert_eq!(next(&table), at("2027-01-01T03:00:00Z"));
}

#[test]
fn a_restart_runs_only_a_scan_missed_within_the_hour() {
    let next_after =
        |now: &str, last: Option<&str>| next(&timetable("daily", TimeZone::UTC, now, last));
    let tomorrow = at("2027-01-02T03:00:00Z");
    let now = "2027-01-01T03:30:00Z";
    // Missed half an hour ago.
    assert_eq!(next_after(now, None), at(now));
    assert_eq!(next_after(now, Some("2026-12-31T03:00:00Z")), at(now));
    // Already scanned since it was due.
    assert_eq!(next_after(now, Some("2027-01-01T03:00:00Z")), tomorrow);
    // Missed too long ago.
    assert_eq!(next_after("2027-01-01T04:30:00Z", None), tomorrow);
}

#[test]
fn an_interval_counts_from_the_last_scan() {
    let every = Schedule::Every(SignedDuration::from_hours(6));
    let roots = [(PathBuf::from("/scan"), every)];
    let now = at("2027-01-01T01:00:00Z");
    let table = Timetable::new(roots, TimeZone::UTC, now, |_| {
        Some(at("2027-01-01T00:00:00Z"))
    });
    assert_eq!(next(&table), at("2027-01-01T06:00:00Z"));
}

#[test]
fn schedules_come_from_the_settings_and_mistakes_name_them() {
    let load = |vars: &[(&str, &str)]| {
        Config::from_vars(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    };
    let error = |name, value| format!("{:#}", load(&[(name, value)]).unwrap_err());
    assert!(error("ROOTED_SCHEDULE", "nightly").contains("ROOTED_SCHEDULE"));
    assert!(error("ROOTED_SCAN_INTERVAL_SECONDS", "0").contains("ROOTED_SCAN_INTERVAL_SECONDS"));
    assert!(error("TZ", "Mars/Base").contains("TZ"));
    assert!(matches!(
        load(&[]).unwrap().roots[0].schedule,
        Schedule::Cron(_)
    ));
    let off = load(&[("ROOTED_SCHEDULE", "off")]).unwrap();
    assert!(matches!(off.roots[0].schedule, Schedule::Off));
}

#[tokio::test]
async fn scans_wait_their_turn() {
    let temp = tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let repository = Arc::new(Repository::open(&dir.join("rooted.db")).unwrap());
    let queue = Arc::new(ScanQueue::new(Arc::clone(&repository)));
    let job = |name: &str| {
        let root = dir.join(name);
        fs::create_dir_all(&root).unwrap();
        Job {
            root,
            folder: None,
            rules: parse_scan_rules(None, None).unwrap(),
            label: None,
        }
    };

    // The queue cannot move on until this task yields, so the order here is certain.
    assert!(matches!(
        queue.request(job("a")).unwrap(),
        Requested::Started(_)
    ));
    assert!(matches!(
        queue.request(job("b")).unwrap(),
        Requested::Queued
    ));
    assert!(matches!(
        queue.request(job("a")).unwrap(),
        Requested::Duplicate
    ));
    assert!(matches!(
        queue.request(job("b")).unwrap(),
        Requested::Duplicate
    ));

    for _ in 0..500 {
        if repository
            .latest_completed_scan(job("b").root.to_str().unwrap())
            .unwrap()
            .is_some()
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the queued scan did not run");
}
