//! When scheduled scans are due.
//!
//! Nothing here reads the clock: [`Timetable`] is told the time, so tests can choose it. The loop
//! that does read it lives in [`app`](crate::app).

use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::Context;
use chrono::{DateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use croner::Cron;

/// A scan missed by less than this while the server was off runs at startup.
const CATCH_UP: TimeDelta = TimeDelta::hours(1);

/// A clock that moves back by more than this was wrong before, so the timetable starts again.
///
/// Smaller steps, including the end of daylight saving, keep the next time already chosen, so that
/// nothing runs twice.
const CLOCK_RESET: TimeDelta = TimeDelta::hours(25);

/// How often one root is scanned by itself.
#[derive(Clone, Debug)]
pub enum Schedule {
    Off,
    /// A cron expression, read in the configured time zone.
    Cron(Box<Cron>),
    /// The older `ROOTED_SCAN_INTERVAL_SECONDS`, counted from the previous scan.
    Every(TimeDelta),
}

impl Schedule {
    /// Parse `hourly`, `daily`, `weekly`, `off` or a cron expression.
    pub fn parse(value: &str) -> anyhow::Result<Self> {
        let expression = match value.trim() {
            "off" => return Ok(Self::Off),
            "hourly" => "0 * * * *",
            "daily" => "0 3 * * *",
            "weekly" => "0 3 * * 0",
            expression => expression,
        };
        let cron = Cron::from_str(expression).with_context(|| {
            format!(
                "schedule {value:?} is not hourly, daily, weekly, off or a valid cron expression"
            )
        })?;
        Ok(Self::Cron(Box::new(cron)))
    }

    /// The first time the schedule is due after `after`.
    pub fn next_after(&self, after: DateTime<Utc>, zone: Tz) -> Option<DateTime<Utc>> {
        match self {
            Self::Off => None,
            Self::Cron(cron) => cron
                .find_next_occurrence(&after.with_timezone(&zone), false)
                .ok()
                .map(|next| next.with_timezone(&Utc)),
            Self::Every(interval) => after.checked_add_signed(*interval),
        }
    }

    /// When to run first after starting at `now`, given when the root was last scanned.
    fn first(
        &self,
        now: DateTime<Utc>,
        zone: Tz,
        last: Option<DateTime<Utc>>,
    ) -> Option<DateTime<Utc>> {
        if let Self::Every(_) = self {
            return match last {
                Some(last) => self.next_after(last, zone).map(|next| next.max(now)),
                None => Some(now),
            };
        }
        // The latest time that was due within the catch-up window, if any.
        let mut missed = None;
        let mut time = now - CATCH_UP;
        while let Some(next) = self.next_after(time, zone).filter(|next| *next <= now) {
            missed = Some(next);
            time = next;
        }
        match missed {
            Some(missed) if last.is_none_or(|last| last < missed) => Some(now),
            _ => self.next_after(now, zone),
        }
    }
}

/// The next scheduled time of every root.
#[derive(Debug)]
pub struct Timetable {
    zone: Tz,
    roots: Vec<Planned>,
    seen: DateTime<Utc>,
}

#[derive(Debug)]
struct Planned {
    path: PathBuf,
    schedule: Schedule,
    next: Option<DateTime<Utc>>,
}

impl Timetable {
    /// Plan each root, with `last` saying when it was last scanned.
    pub fn new(
        roots: impl IntoIterator<Item = (PathBuf, Schedule)>,
        zone: Tz,
        now: DateTime<Utc>,
        last: impl Fn(&Path) -> Option<DateTime<Utc>>,
    ) -> Self {
        let roots = roots
            .into_iter()
            .map(|(path, schedule)| Planned {
                next: schedule.first(now, zone, last(&path)),
                path,
                schedule,
            })
            .collect();
        Self {
            zone,
            roots,
            seen: now,
        }
    }

    /// The roots that are due at `now`. Each is planned again from `now`, however late it is.
    pub fn due(&mut self, now: DateTime<Utc>) -> Vec<PathBuf> {
        let reset = self.seen - now > CLOCK_RESET;
        self.seen = now;
        let mut due = Vec::new();
        for root in &mut self.roots {
            if reset {
                root.next = root.schedule.next_after(now, self.zone);
            } else if root.next.is_some_and(|next| next <= now) {
                due.push(root.path.clone());
                root.next = root.schedule.next_after(now, self.zone);
            }
        }
        due
    }

    /// When a root is next due, if it has a schedule.
    pub fn next(&self, path: &Path) -> Option<DateTime<Utc>> {
        self.roots.iter().find(|root| root.path == path)?.next
    }
}

/// The time zone schedules are read in: `TZ` if set, else the system's, else UTC.
pub fn time_zone(tz: Option<&str>) -> anyhow::Result<Tz> {
    match tz.map(|tz| tz.trim_start_matches(':')) {
        Some(name) => name.parse().map_err(|_| {
            anyhow::anyhow!("TZ={name:?} is not a time zone name such as Europe/Oslo")
        }),
        None => Ok(iana_time_zone::get_timezone()
            .ok()
            .and_then(|name| name.parse().ok())
            .unwrap_or(Tz::UTC)),
    }
}
