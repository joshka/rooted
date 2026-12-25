//! The history of how full each root's disk has been.
//!
//! Every sample is kept for a week, and then the last one of each day.

use anyhow::Context;
use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{OptionalExtension, Row, params};

use super::Repository;
use crate::capacity::Capacity;

/// How long every sample is kept.
const KEEP_ALL: TimeDelta = TimeDelta::days(7);

/// How long one sample a day is kept.
const KEEP_DAILY: TimeDelta = TimeDelta::days(365);

/// One measurement of a disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskSample {
    pub taken_at: DateTime<Utc>,
    pub capacity: Capacity,
}

const COLUMNS: &str = "taken_at, total_bytes, used_bytes, available_bytes";

impl Repository {
    /// Remember a measurement, and thin out the older ones.
    pub fn add_disk_sample(
        &self,
        root_path: &str,
        taken_at: DateTime<Utc>,
        capacity: Capacity,
    ) -> anyhow::Result<()> {
        let mut writer = self.writer()?;
        let transaction = writer.transaction().context("begin saving a disk sample")?;
        transaction.execute(
            "INSERT OR REPLACE INTO disk_sample
                 (root_path, taken_at, total_bytes, used_bytes, available_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                root_path,
                taken_at.timestamp(),
                capacity.total_bytes,
                capacity.used_bytes,
                capacity.available_bytes,
            ],
        )?;
        transaction.execute(
            "DELETE FROM disk_sample
             WHERE root_path = ?1 AND taken_at < ?2 AND taken_at NOT IN (
                 SELECT max(taken_at) FROM disk_sample
                 WHERE root_path = ?1 AND taken_at >= ?3
                 GROUP BY taken_at / 86400
             )",
            params![
                root_path,
                (taken_at - KEEP_ALL).timestamp(),
                (taken_at - KEEP_DAILY).timestamp(),
            ],
        )?;
        transaction.commit().context("save a disk sample")
    }

    /// The most recent measurement of a root's disk.
    pub fn latest_disk_sample(&self, root_path: &str) -> anyhow::Result<Option<DiskSample>> {
        self.read(|connection| {
            let sql = format!(
                "SELECT {COLUMNS} FROM disk_sample WHERE root_path = ?1
                 ORDER BY taken_at DESC LIMIT 1"
            );
            Ok(connection
                .query_row(&sql, [root_path], read_sample)
                .optional()?)
        })
    }

    /// The measurements of a root's disk since `since`, oldest first.
    pub fn disk_samples(
        &self,
        root_path: &str,
        since: DateTime<Utc>,
    ) -> anyhow::Result<Vec<DiskSample>> {
        self.read(|connection| {
            let sql = format!(
                "SELECT {COLUMNS} FROM disk_sample WHERE root_path = ?1 AND taken_at >= ?2
                 ORDER BY taken_at"
            );
            let mut statement = connection.prepare(&sql)?;
            let samples = statement
                .query_map(params![root_path, since.timestamp()], read_sample)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(samples)
        })
    }
}

fn read_sample(row: &Row<'_>) -> rusqlite::Result<DiskSample> {
    let seconds = row.get(0)?;
    Ok(DiskSample {
        taken_at: DateTime::from_timestamp(seconds, 0)
            .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, seconds))?,
        capacity: Capacity {
            total_bytes: row.get(1)?,
            used_bytes: row.get(2)?,
            available_bytes: row.get(3)?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_samples_are_thinned_to_one_a_day() {
        let temp = tempfile::tempdir().unwrap();
        let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
        let start = DateTime::from_timestamp(86_400 * 20_000, 0).unwrap();
        let sample = |time, used| {
            let capacity = Capacity {
                total_bytes: 100,
                used_bytes: used,
                available_bytes: 100 - used,
            };
            repository.add_disk_sample("/a", time, capacity).unwrap();
        };
        for hour in 0..24 {
            sample(start + TimeDelta::hours(hour), hour as u64);
        }
        let week_later = start + TimeDelta::days(9);
        sample(week_later, 50);

        let kept = repository.disk_samples("/a", start).unwrap();
        let used: Vec<u64> = kept.iter().map(|s| s.capacity.used_bytes).collect();
        assert_eq!(used, [23, 50]);
        assert_eq!(
            repository
                .latest_disk_sample("/a")
                .unwrap()
                .unwrap()
                .taken_at,
            week_later
        );
        assert_eq!(repository.latest_disk_sample("/b").unwrap(), None);
    }
}
