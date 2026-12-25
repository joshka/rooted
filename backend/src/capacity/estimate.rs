//! When a disk will be full, judged by how it has been filling.

use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use super::Capacity;
use crate::db::disk_samples::DiskSample;
use crate::time::days;

/// How far back the trend looks.
pub const WINDOW: SignedDuration = days(30);

/// The least history that says anything.
const MINIMUM: SignedDuration = days(7);

/// Anything further off than this is only "more than a year".
const YEAR_DAYS: f64 = 365.0;

/// Growing by less than this part of the disk over [`WINDOW`] counts as flat.
const FLAT: f64 = 0.001;

/// When the disk will be full.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Estimate {
    Days { days: u64 },
    OverAYear,
}

/// Estimate from `history`, oldest first, or `None` if usage is not growing or too little is known.
///
/// The trend is the Theil-Sen slope, the median of the slopes between every two days. Before that,
/// the largest rise and the largest fall between two days are replaced with a typical day, so that
/// one large copy or clean-up does not swing it.
pub fn estimate(history: &[DiskSample], latest: Capacity) -> Option<Estimate> {
    let days = daily(history, latest.total_bytes);
    let (first, last) = (days.first()?, days.last()?);
    if last.0 - first.0 < MINIMUM {
        return None;
    }

    // Bytes a day between each day and the next one known, which may be more than a day later.
    let mut steps: Vec<(f64, f64)> = days
        .windows(2)
        .map(|pair| {
            let length = in_days(pair[1].0 - pair[0].0);
            (length, (pair[1].1 - pair[0].1) / length)
        })
        .collect();
    let typical = median(steps.iter().map(|step| step.1).collect())?;
    let by_rate = |a: &(usize, f64), b: &(usize, f64)| a.1.total_cmp(&b.1);
    let rates = || steps.iter().map(|step| step.1).enumerate();
    let largest_rise = rates().max_by(by_rate).filter(|step| step.1 > typical);
    let largest_fall = rates().min_by(by_rate).filter(|step| step.1 < typical);
    for (index, _) in [largest_rise, largest_fall].into_iter().flatten() {
        steps[index].1 = typical;
    }

    // The series again, without those two changes.
    let mut points = vec![(0.0, 0.0)];
    for (length, rate) in steps {
        let (day, used) = points[points.len() - 1];
        points.push((day + length, used + rate * length));
    }
    let slopes = points
        .iter()
        .enumerate()
        .flat_map(|(index, a)| {
            points[index + 1..]
                .iter()
                .map(move |b| (b.1 - a.1) / (b.0 - a.0))
        })
        .collect();
    let per_day = median(slopes)?;

    if per_day * in_days(WINDOW) <= latest.total_bytes as f64 * FLAT {
        return None;
    }
    let remaining = latest.available_bytes as f64 / per_day;
    Some(if remaining > YEAR_DAYS {
        Estimate::OverAYear
    } else {
        Estimate::Days {
            days: remaining.round() as u64,
        }
    })
}

/// The last sample of each day, leaving out those from before the disk changed size.
///
/// Sizes within 5% count as the same disk, because the total of a ZFS dataset or a Btrfs volume
/// moves a little by itself.
fn daily(history: &[DiskSample], total_bytes: u64) -> Vec<(Timestamp, f64)> {
    let same_size = |sample: &&DiskSample| {
        sample.capacity.total_bytes.abs_diff(total_bytes) <= total_bytes / 20
    };
    let mut days: Vec<(Timestamp, f64)> = Vec::new();
    for sample in history.iter().filter(same_size) {
        let point = (sample.taken_at, sample.capacity.used_bytes as f64);
        match days.last_mut() {
            Some(last) if utc_day(last.0) == utc_day(point.0) => *last = point,
            _ => days.push(point),
        }
    }
    days
}

/// The number of the day that `time` falls in, in UTC.
fn utc_day(time: Timestamp) -> i64 {
    time.as_second().div_euclid(86_400)
}

fn in_days(time: SignedDuration) -> f64 {
    time.as_secs() as f64 / 86_400.0
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    let upper = *values.get(middle)?;
    Some(if values.len().is_multiple_of(2) {
        (values[middle - 1] + upper) / 2.0
    } else {
        upper
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    /// One sample a day, with the given gigabytes used of 1000.
    fn history(used: impl IntoIterator<Item = u64>) -> Vec<DiskSample> {
        let start = Timestamp::from_second(1_800_000_000).unwrap();
        used.into_iter()
            .zip(0..)
            .map(|(used, day)| DiskSample {
                taken_at: start + days(day),
                capacity: capacity(used),
            })
            .collect()
    }

    fn capacity(used: u64) -> Capacity {
        Capacity {
            total_bytes: 1000 * GB,
            used_bytes: used * GB,
            available_bytes: (1000 - used) * GB,
        }
    }

    fn for_history(used: impl IntoIterator<Item = u64>) -> Option<Estimate> {
        let history = history(used);
        estimate(&history, history.last().unwrap().capacity)
    }

    #[test]
    fn steady_growth() {
        // 10 GB a day, ending with 310 GB free.
        let used = (0..30).map(|day| 400 + day * 10);
        assert_eq!(for_history(used), Some(Estimate::Days { days: 31 }));
    }

    #[test]
    fn one_jump_on_a_flat_disk_says_nothing() {
        for jump_at in [1, 15, 29] {
            let used = (0..30).map(|day| if day < jump_at { 100 } else { 600 });
            assert_eq!(for_history(used), None, "jump on day {jump_at}");
        }
    }

    #[test]
    fn a_clean_up_does_not_hide_the_growth() {
        let used = (0..30).map(|day| 400 + day * 10 - if day < 15 { 0 } else { 150 });
        assert_eq!(for_history(used), Some(Estimate::Days { days: 46 }));
    }

    #[test]
    fn growth_in_bursts_is_still_seen() {
        let used = (0..30).map(|day| 400 + (day / 7) * 50);
        assert!(matches!(for_history(used), Some(Estimate::Days { .. })));
    }

    #[test]
    fn too_little_data_says_nothing() {
        assert_eq!(for_history((0..7).map(|day| 400 + day * 10)), None);
        assert!(for_history((0..8).map(|day| 400 + day * 10)).is_some());
        assert_eq!(estimate(&[], capacity(400)), None);
    }

    #[test]
    fn flat_or_falling_usage_says_nothing() {
        assert_eq!(for_history((0..30).map(|_| 400)), None);
        assert_eq!(for_history((0..30).map(|day| 400 - day)), None);
    }

    #[test]
    fn slow_growth_is_more_than_a_year() {
        let used = (0..30).map(|day| 100 + day);
        assert_eq!(for_history(used), Some(Estimate::OverAYear));
    }

    #[test]
    fn a_replaced_disk_starts_again() {
        let mut history = history((0..30).map(|day| 400 + day * 10));
        for sample in &mut history[..25] {
            sample.capacity.total_bytes = 500 * GB;
        }
        assert_eq!(estimate(&history, history[29].capacity), None);
    }
}
