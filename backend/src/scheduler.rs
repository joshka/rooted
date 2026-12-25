//! When scheduled scans are due.
//!
//! Nothing here reads the clock: [`Timetable`] is told the time, so tests can choose it. The loop
//! that does read it lives in [`app`](crate::app).

use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::Context;
use croner::Cron;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

/// A scan missed by less than this while the server was off runs at startup.
const CATCH_UP: SignedDuration = SignedDuration::from_hours(1);

/// A clock that moves back by more than this was wrong before, so the timetable starts again.
///
/// Smaller steps, including the end of daylight saving, keep the next time already chosen, so that
/// nothing runs twice.
const CLOCK_RESET: SignedDuration = SignedDuration::from_hours(25);

/// How often one root is scanned by itself.
#[derive(Clone, Debug)]
pub enum Schedule {
    Off,
    /// A cron expression, read in the configured time zone.
    Cron(Box<Cron>),
    /// The older `ROOTED_SCAN_INTERVAL_SECONDS`, counted from the previous scan.
    Every(SignedDuration),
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
    pub fn next_after(&self, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        match self {
            Self::Off => None,
            Self::Cron(cron) => cron
                .find_next_occurrence(&after.to_zoned_datetime(zone.clone()), false)
                .ok()
                .map(|next| next.timestamp()),
            Self::Every(interval) => after.checked_add(*interval).ok(),
        }
    }

    /// When to run first after starting at `now`, given when the root was last scanned.
    fn first(&self, now: Timestamp, zone: &TimeZone, last: Option<Timestamp>) -> Option<Timestamp> {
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
    zone: TimeZone,
    roots: Vec<Planned>,
    seen: Timestamp,
}

#[derive(Debug)]
struct Planned {
    path: PathBuf,
    schedule: Schedule,
    next: Option<Timestamp>,
}

impl Timetable {
    /// Plan each root, with `last` saying when it was last scanned.
    pub fn new(
        roots: impl IntoIterator<Item = (PathBuf, Schedule)>,
        zone: TimeZone,
        now: Timestamp,
        last: impl Fn(&Path) -> Option<Timestamp>,
    ) -> Self {
        let roots = roots
            .into_iter()
            .map(|(path, schedule)| Planned {
                next: schedule.first(now, &zone, last(&path)),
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
    pub fn due(&mut self, now: Timestamp) -> Vec<PathBuf> {
        let reset = self.seen - now > CLOCK_RESET;
        self.seen = now;
        let mut due = Vec::new();
        for root in &mut self.roots {
            if reset {
                root.next = root.schedule.next_after(now, &self.zone);
            } else if root.next.is_some_and(|next| next <= now) {
                due.push(root.path.clone());
                root.next = root.schedule.next_after(now, &self.zone);
            }
        }
        due
    }

    /// When a root is next due, if it has a schedule.
    pub fn next(&self, path: &Path) -> Option<Timestamp> {
        self.roots.iter().find(|root| root.path == path)?.next
    }
}

/// The time zone schedules are read in: `TZ` if set, else the system's, else UTC.
pub fn time_zone(tz: Option<&str>) -> anyhow::Result<TimeZone> {
    match tz.map(|tz| tz.trim_start_matches(':')) {
        Some(name) => TimeZone::get(name).map_err(|_| {
            anyhow::anyhow!("TZ={name:?} is not a time zone name such as Europe/Oslo")
        }),
        None => Ok(iana_time_zone::get_timezone()
            .ok()
            .and_then(|name| TimeZone::get(&name).ok())
            .unwrap_or(TimeZone::UTC)),
    }
}
