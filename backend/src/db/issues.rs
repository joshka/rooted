//! What a scan could not read.
//!
//! A scan counts every problem but stores only the first [`MOST_LISTED`] paths, so that a disk full
//! of unreadable folders does not fill the database. Folders keep their own exact count in
//! `item_change`, which is what marks a total as too low.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};

use super::Repository;
use crate::domain::{CauseCount, IssueCause, IssuesResponse, Scan, ScanIssue, ScanStatus};

/// The most paths stored for one scan.
pub const MOST_LISTED: usize = 1_000;

/// The share of [`MOST_LISTED`] for things that disappeared, which are normal and must not crowd
/// out real problems.
const MOST_DISAPPEARED: usize = 100;

/// How many issues a response lists.
const PAGE: usize = 100;

/// Issues found by a running scan that have not been saved yet.
#[derive(Debug, Default)]
pub struct NewIssues {
    counts: BTreeMap<IssueCause, u64>,
    listed: Vec<(String, String, IssueCause, DateTime<Utc>)>,
    /// How many paths the scan has listed so far, saved or not.
    disappeared: usize,
    others: usize,
}

impl NewIssues {
    /// Count a problem, and keep its path if there is room.
    pub fn add(&mut self, path: impl FnOnce() -> String, cause: IssueCause, message: String) {
        *self.counts.entry(cause).or_default() += 1;
        let (listed, most) = match cause {
            IssueCause::Disappeared => (&mut self.disappeared, MOST_DISAPPEARED),
            _ => (&mut self.others, MOST_LISTED - MOST_DISAPPEARED),
        };
        if *listed < most {
            *listed += 1;
            self.listed.push((path(), message, cause, Utc::now()));
        }
    }
}

impl Repository {
    /// Save a running scan's new issues in one transaction, and forget them.
    pub fn save_issues(&self, scan_id: i64, issues: &mut NewIssues) -> anyhow::Result<()> {
        if issues.counts.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer()?;
        let transaction = writer.transaction().context("begin saving scan issues")?;
        for (path, message, cause, found_at) in &issues.listed {
            transaction
                .prepare_cached(
                    "INSERT INTO scan_issue (scan_id, path, message, cause, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![
                    scan_id,
                    path,
                    message,
                    cause.as_str(),
                    found_at.to_rfc3339()
                ])
                .with_context(|| format!("insert scan issue for {path}"))?;
        }
        for (cause, count) in &issues.counts {
            transaction.execute(
                "INSERT INTO scan_issue_count (scan_id, cause, count) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET count = count + excluded.count",
                params![scan_id, cause.as_str(), count],
            )?;
        }
        transaction.commit().context("save scan issues")?;
        issues.listed.clear();
        issues.counts.clear();
        Ok(())
    }

    /// List what could not be read at or below a path, optionally for one cause only. `from` skips
    /// that many.
    ///
    /// Without `scan_id` this describes the present: rescans replace what the last full scan said
    /// about their folders. Returns `None` if there is no such path or scan.
    pub fn issues(
        &self,
        root_path: &str,
        path: &str,
        scan_id: Option<i64>,
        cause: Option<IssueCause>,
        from: usize,
    ) -> anyhow::Result<Option<IssuesResponse>> {
        self.view(root_path, scan_id, |effective_scan, view| {
            if scan_id.is_some() && effective_scan.current_scan.is_none() {
                return Ok(None);
            }
            let node = view.find(path)?;
            if node.is_none() && path != root_path {
                return Ok(None);
            }
            // The scan in progress only stands in for a completed one when there is none.
            let scan = match effective_scan.current_scan {
                Some(scan) if scan.status != ScanStatus::Completed => {
                    effective_scan.previous_scan.or(Some(scan))
                }
                scan => scan,
            };
            let Found { counts, mut issues } = match &scan {
                Some(scan) => found(view.connection, scan, scan_id.is_none())?,
                None => Found::default(),
            };
            let mut causes = counts;
            if path != root_path {
                // Only the whole root's counts are stored, so count what is listed.
                issues.retain(|issue| Path::new(&issue.path).starts_with(path));
                causes = count(&issues);
            }
            issues.retain(|issue| cause.is_none_or(|cause| issue.cause == cause));
            issues.sort_by(|left, right| left.path.cmp(&right.path));
            Ok(Some(IssuesResponse {
                root_path: root_path.to_string(),
                path: path.to_string(),
                scan,
                unreadable_count: node.map_or(0, |node| node.node.unreadable_count),
                causes: causes
                    .into_iter()
                    .filter(|(_, count)| *count > 0)
                    .map(|(cause, count)| CauseCount { cause, count })
                    .collect(),
                listed_count: issues.len(),
                issues: issues.into_iter().skip(from).take(PAGE).collect(),
            }))
        })
    }
}

/// The latest problems of a scan, without things that merely disappeared.
pub fn recent_issues(
    connection: &Connection,
    scan: Option<&Scan>,
) -> anyhow::Result<Vec<ScanIssue>> {
    let Some(scan) = scan else {
        return Ok(Vec::new());
    };
    let mut issues = listed(connection, scan.id)?;
    issues.retain(|issue| issue.cause != IssueCause::Disappeared);
    issues.reverse();
    issues.truncate(20);
    Ok(issues)
}

#[derive(Default)]
struct Found {
    counts: BTreeMap<IssueCause, u64>,
    issues: Vec<ScanIssue>,
}

/// Read a scan's issues, brought up to date with later rescans if `with_rescans`.
///
/// Counts are exact unless the scan found more than it stored and one of the unlisted paths has
/// been rescanned since.
fn found(connection: &Connection, scan: &Scan, with_rescans: bool) -> anyhow::Result<Found> {
    let mut found = Found {
        counts: counts(connection, scan.id)?,
        issues: listed(connection, scan.id)?,
    };
    if !with_rescans {
        return Ok(found);
    }
    let rescans = connection
        .prepare_cached(
            "SELECT id, partial_path FROM scan
             WHERE root_path = ?1 AND id > ?2 AND status = 'completed' AND partial_path IS NOT NULL
             ORDER BY id",
        )?
        .query_map(params![scan.root_path, scan.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<Vec<(i64, String)>, _>>()?;
    for (rescan, folder) in rescans {
        let (replaced, kept): (Vec<_>, Vec<_>) = found
            .issues
            .into_iter()
            .partition(|issue| Path::new(&issue.path).starts_with(&folder));
        found.issues = kept;
        for (cause, replaced) in count(&replaced) {
            let count = found.counts.entry(cause).or_default();
            *count = count.saturating_sub(replaced);
        }
        found.issues.extend(listed(connection, rescan)?);
        for (cause, added) in counts(connection, rescan)? {
            *found.counts.entry(cause).or_default() += added;
        }
    }
    Ok(found)
}

fn count(issues: &[ScanIssue]) -> BTreeMap<IssueCause, u64> {
    let mut counts = BTreeMap::new();
    for issue in issues {
        *counts.entry(issue.cause).or_default() += 1;
    }
    counts
}

fn counts(connection: &Connection, scan_id: i64) -> rusqlite::Result<BTreeMap<IssueCause, u64>> {
    connection
        .prepare_cached("SELECT cause, count FROM scan_issue_count WHERE scan_id = ?1")?
        .query_map([scan_id], |row| {
            Ok((IssueCause::from_db(&row.get::<_, String>(0)?), row.get(1)?))
        })?
        .collect()
}

fn listed(connection: &Connection, scan_id: i64) -> rusqlite::Result<Vec<ScanIssue>> {
    connection
        .prepare_cached(
            "SELECT id, scan_id, path, message, cause, created_at FROM scan_issue
             WHERE scan_id = ?1 ORDER BY id",
        )?
        .query_map([scan_id], |row| {
            Ok(ScanIssue {
                id: row.get(0)?,
                scan_id: row.get(1)?,
                path: row.get(2)?,
                message: row.get(3)?,
                cause: IssueCause::from_db(&row.get::<_, String>(4)?),
                created_at: row.get(5)?,
            })
        })?
        .collect()
}
