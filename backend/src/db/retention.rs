//! Removing old scans without changing what the remaining ones show.

use std::collections::HashSet;

use anyhow::Context;
use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Transaction, params};

/// How long scans are kept. The latest completed scan of a root is always kept.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Retention {
    /// Every scan is kept for this many days.
    pub keep_all_days: u32,
    /// After that, one scan a week is kept until it is this many days old.
    pub keep_weekly_days: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            keep_all_days: 30,
            keep_weekly_days: 365,
        }
    }
}

impl Retention {
    /// Choose which of a root's completed scans to remove, given oldest first.
    ///
    /// The scan kept for a week is its first, which is also the first to reach the age where only
    /// one is kept. So the choice does not depend on how often this runs.
    pub fn expired(&self, scans: &[(i64, DateTime<Utc>)], now: DateTime<Utc>) -> Vec<i64> {
        let mut weeks = HashSet::new();
        let latest = scans.last().map(|(id, _)| *id);
        scans
            .iter()
            .filter(|(id, completed_at)| {
                let first_of_week = weeks.insert(completed_at.timestamp().div_euclid(7 * 86_400));
                let age = now - completed_at;
                let keep = Some(*id) == latest
                    || age <= TimeDelta::days(self.keep_all_days.into())
                    || (first_of_week && age <= TimeDelta::days(self.keep_weekly_days.into()));
                !keep
            })
            .map(|(id, _)| *id)
            .collect()
    }
}

/// Remove completed scans of a root. The latest one must not be among them.
///
/// A removed scan's changes move to the next scan that is kept, unless that scan has its own row
/// for the item.
pub fn remove_scans(
    transaction: &Transaction<'_>,
    root_path: &str,
    remove: &[i64],
) -> anyhow::Result<()> {
    if remove.is_empty() {
        return Ok(());
    }
    let completed: Vec<i64> = transaction
        .prepare(
            "SELECT id FROM scan WHERE root_path = ?1 AND status = 'completed' ORDER BY id DESC",
        )?
        .query_map([root_path], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut next_kept = None;
    // Newest first, so that when several scans move to the same one, the newest change wins.
    for scan_id in completed {
        if !remove.contains(&scan_id) {
            next_kept = Some(scan_id);
            continue;
        }
        let next_kept = next_kept.context("the latest completed scan cannot be removed")?;
        transaction.execute(
            "UPDATE OR IGNORE item_change SET scan_id = ?2 WHERE scan_id = ?1",
            params![scan_id, next_kept],
        )?;
        transaction.execute("DELETE FROM item_change WHERE scan_id = ?1", [scan_id])?;
        transaction.execute("DELETE FROM scan WHERE id = ?1", [scan_id])?;
    }
    // A removal means nothing once every scan that had the item is gone.
    transaction.execute(
        "DELETE FROM item_change WHERE kind = 0 AND NOT EXISTS (
             SELECT 1 FROM item_change AS earlier
             WHERE earlier.item_id = item_change.item_id
                 AND earlier.scan_id < item_change.scan_id AND earlier.kind <> 0
         )",
        [],
    )?;
    transaction.execute(
        "DELETE FROM item WHERE NOT EXISTS (SELECT 1 FROM item_change WHERE item_id = item.id)",
        [],
    )?;
    Ok(())
}

/// Remove records of scans that did not complete, and issues left behind by removed scans.
pub fn remove_leftovers(
    transaction: &Transaction<'_>,
    root_path: &str,
    before: DateTime<Utc>,
) -> anyhow::Result<()> {
    transaction.execute(
        "DELETE FROM scan WHERE root_path = ?1 AND started_at < ?2
             AND status NOT IN ('completed', 'running')",
        params![root_path, before.to_rfc3339()],
    )?;
    transaction.execute(
        "DELETE FROM scan_issue WHERE scan_id NOT IN (SELECT id FROM scan)",
        [],
    )?;
    transaction.execute(
        "DELETE FROM suggestion WHERE scan_id NOT IN (SELECT id FROM scan)",
        [],
    )?;
    transaction.execute(
        "DELETE FROM scan_issue_count WHERE scan_id NOT IN (SELECT id FROM scan)",
        [],
    )?;
    Ok(())
}
