//! The size of one path at every kept scan.

use chrono::{DateTime, Utc};
use rusqlite::Connection;

use super::Repository;
use super::items::{self, NO_PARENT, State};
use super::view::names_below;
use crate::domain::{HistoryPoint, HistoryResponse};

/// The most points returned: enough for a year of daily scans, and more than a chart can show well.
const MOST_POINTS: usize = 400;

impl Repository {
    /// Return the size of a path at each completed scan since `since`, oldest first.
    ///
    /// Returns `None` if no kept scan has the path. Files that were always too small to be listed
    /// count as unknown too.
    pub fn history(
        &self,
        root_path: &str,
        path: &str,
        since: DateTime<Utc>,
    ) -> anyhow::Result<Option<HistoryResponse>> {
        self.read(|connection| {
            let mut points = scans_since(connection, root_path, since)?;
            let is_known = fill_in_sizes(connection, root_path, path, &mut points)?;
            if !is_known && path != root_path {
                return Ok(None);
            }
            Ok(Some(HistoryResponse {
                root_path: root_path.to_string(),
                path: path.to_string(),
                points: thin_out(points, MOST_POINTS),
            }))
        })
    }
}

fn scans_since(
    connection: &Connection,
    root_path: &str,
    since: DateTime<Utc>,
) -> anyhow::Result<Vec<HistoryPoint>> {
    let points = connection
        .prepare_cached(
            "SELECT id, completed_at FROM scan
             WHERE root_path = ?1 AND status = 'completed' ORDER BY id",
        )?
        .query_map([root_path], |row| {
            Ok(HistoryPoint {
                scan_id: row.get(0)?,
                completed_at: row.get(1)?,
                size_bytes: None,
                unreadable_count: 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let recent = points.into_iter();
    Ok(recent.filter(|point| point.completed_at >= since).collect())
}

/// Set the sizes from the path's changes. Returns `false` if there is no such path.
fn fill_in_sizes(
    connection: &Connection,
    root_path: &str,
    path: &str,
    points: &mut [HistoryPoint],
) -> anyhow::Result<bool> {
    let Some(names) = names_below(root_path, path) else {
        return Ok(false);
    };
    // A path is the same item whenever it existed, so it only has to be looked up once.
    let mut item = items::id(connection, NO_PARENT, root_path)?;
    for name in names {
        let Some(parent) = item else { break };
        item = items::id(connection, parent, &name)?;
    }
    let Some(item) = item else {
        return Ok(false);
    };
    let mut changes = items::states(connection, item)?.into_iter().peekable();
    let mut state = State::REMOVED;
    for point in points {
        while let Some((_, changed)) = changes.next_if(|(scan_id, _)| *scan_id <= point.scan_id) {
            state = changed;
        }
        point.size_bytes = state.exists().then_some(state.size_bytes);
        point.unreadable_count = state.unreadable_count;
    }
    Ok(true)
}

/// Reduce the points while keeping the shape: the first and last, and the lowest, the highest and a
/// gap from every stretch in between.
pub fn thin_out(points: Vec<HistoryPoint>, most: usize) -> Vec<HistoryPoint> {
    if points.len() <= most {
        return points;
    }
    let stretches = (most - 2) / 3;
    let stretch = points.len().div_ceil(stretches);
    let mut keep = vec![0, points.len() - 1];
    for start in (0..points.len()).step_by(stretch) {
        let range = start..points.len().min(start + stretch);
        let sizes = || {
            let points = range.clone().zip(&points[range.clone()]);
            points.filter_map(|(index, point)| Some((point.size_bytes?, index)))
        };
        keep.extend(sizes().min().map(|(_, index)| index));
        keep.extend(sizes().max().map(|(_, index)| index));
        keep.extend(
            range
                .clone()
                .find(|&index| points[index].size_bytes.is_none()),
        );
    }
    keep.sort_unstable();
    keep.dedup();
    keep.into_iter()
        .map(|index| points[index].clone())
        .collect()
}
