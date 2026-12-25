//! Runtime configuration.
//!
//! Simple installs use `ROOTED_*` environment variables. Installs that need names or per-root rules
//! point `ROOTED_CONFIG` at a TOML file instead, read by [mod@file]. Either way the result is a list
//! of [`Root`]s.

mod file;

use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, anyhow, bail};
use jiff::SignedDuration;
use jiff::tz::TimeZone;
use serde::Serialize;
use tracing::warn;

use crate::db::StorageRules;
use crate::db::retention::Retention;
use crate::scanner::ScanRules;
use crate::scanner::exclusions::{DEFAULT_EXCLUSIONS, Exclusions};
use crate::scanner::mounts::{SkippedMounts, read_mounts};
use crate::scanner::speed::Speed;
use crate::scheduler::{Schedule, time_zone};

/// Settings that the config file replaces, so setting one alongside it is a mistake.
const REPLACED_BY_FILE: &[&str] = &[
    "ROOTED_SCAN_ROOTS",
    "ROOTED_SCAN_EXCLUDE",
    "ROOTED_CROSS_FILESYSTEMS",
    "ROOTED_SCAN_INTERVAL_SECONDS",
    "ROOTED_SCHEDULE",
    "ROOTED_SCHEDULED_SPEED",
    "ROOTED_MANUAL_SPEED",
];

/// One folder that can be scanned.
#[derive(Clone, Debug, Serialize)]
pub struct Root {
    /// Stays the same when the root is renamed or mounted somewhere else.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// Canonical path, or the path as configured while the folder is missing.
    pub path: PathBuf,
    /// What every scan of this root leaves out.
    #[serde(skip)]
    pub rules: ScanRules,
    #[serde(skip)]
    pub schedule: Schedule,
    #[serde(skip)]
    pub scheduled_speed: Speed,
    #[serde(skip)]
    pub manual_speed: Speed,
}

impl Root {
    /// The rules for one scan of this root at `speed`.
    pub fn rules_at(&self, speed: Speed) -> ScanRules {
        ScanRules {
            speed,
            ..self.rules.clone()
        }
    }
}

/// Immutable runtime configuration shared by the HTTP server and background jobs.
#[derive(Clone, Debug)]
pub struct Config {
    /// SQLite file path used for scan persistence.
    pub database_path: PathBuf,
    /// Folders that scans may target. Never empty.
    pub roots: Vec<Root>,
    /// Address the Axum server binds to.
    pub bind_addr: String,
    /// Optional directory that contains Vite build output served in production.
    pub static_dir: Option<PathBuf>,
    /// The time zone schedules are read in.
    pub time_zone: TimeZone,
    /// Which files and scans are kept in the database.
    pub storage_rules: StorageRules,
}

impl Config {
    /// Load configuration from the environment and, if named there, the config file.
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_vars(|name| env::var(name).ok())
    }

    /// Load configuration with `var` standing in for the environment.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let set = |name: &str| var(name).filter(|value| !value.trim().is_empty());
        let database_path =
            var("ROOTED_DATABASE_PATH").unwrap_or_else(|| "dev-data/rooted.db".into());
        let bind_addr = bind_addr(&var);
        let static_dir = var("ROOTED_STATIC_DIR").map(PathBuf::from);
        let time_zone = time_zone(set("TZ").as_deref())?;

        let roots = match set("ROOTED_CONFIG") {
            Some(config_file) => {
                if let Some(name) = REPLACED_BY_FILE.iter().find(|name| set(name).is_some()) {
                    bail!("set either ROOTED_CONFIG or {name}, not both");
                }
                load_file(Path::new(&config_file))
                    .with_context(|| format!("read ROOTED_CONFIG file {config_file}"))?
            }
            None => {
                let rules = parse_scan_rules(
                    var("ROOTED_SCAN_EXCLUDE").as_deref(),
                    var("ROOTED_CROSS_FILESYSTEMS").as_deref(),
                )?;
                // The container image names its default here, so that it does not clash with a
                // config file.
                let scan_roots = var("ROOTED_SCAN_ROOTS")
                    .or_else(|| set("ROOTED_DEFAULT_SCAN_ROOTS"))
                    .unwrap_or_else(|| ".".into());
                let schedule =
                    env_schedule(set("ROOTED_SCHEDULE"), set("ROOTED_SCAN_INTERVAL_SECONDS"))?;
                let speed = |name: &str, default| {
                    set(name).map_or(Ok(default), |value| {
                        Speed::parse(&value).with_context(|| format!("read {name}"))
                    })
                };
                let speeds = (
                    speed("ROOTED_SCHEDULED_SPEED", Speed::Gentle)?,
                    speed("ROOTED_MANUAL_SPEED", Speed::Normal)?,
                );
                env_roots(&scan_roots, rules, &schedule, speeds)?
            }
        };

        Ok(Self {
            database_path: PathBuf::from(database_path),
            roots,
            bind_addr,
            static_dir,
            time_zone,
            storage_rules: storage_rules(set)?,
        })
    }

    /// Return the first configured root, which acts as the default root in API calls and UI state.
    pub fn default_root(&self) -> &Root {
        self.roots
            .first()
            .expect("configuration guarantees at least one scan root")
    }

    /// The configured root at exactly this path.
    pub fn root(&self, path: &Path) -> Option<&Root> {
        self.roots.iter().find(|root| root.path == path)
    }

    /// Validate that an API request only targets a root configured for this deployment.
    pub fn resolve_requested_root(&self, root: Option<&str>) -> anyhow::Result<PathBuf> {
        let Some(requested) = root.map(Path::new) else {
            if self.roots.len() > 1 {
                bail!("several roots are configured, so say which one with root_path");
            }
            return Ok(self.default_root().path.clone());
        };
        // A missing root can still be asked for by its configured path, to see its history.
        self.root(requested)
            .or_else(|| self.root(&requested.canonicalize().ok()?))
            .map(|root| root.path.clone())
            .ok_or_else(|| anyhow!("{} is not a configured root", requested.display()))
    }
}

/// The address to serve on. The health check reads only this, not the rest of the configuration.
pub fn bind_addr(var: impl Fn(&str) -> Option<String>) -> String {
    var("ROOTED_BIND_ADDR").unwrap_or_else(|| "127.0.0.1:3000".into())
}

/// The schedule every root gets without a config file.
fn env_schedule(schedule: Option<String>, interval: Option<String>) -> anyhow::Result<Schedule> {
    let Some(interval) = interval else {
        let value = schedule.unwrap_or_else(|| "daily".into());
        return Schedule::parse(&value).context("read ROOTED_SCHEDULE");
    };
    if schedule.is_some() {
        bail!("set either ROOTED_SCHEDULE or ROOTED_SCAN_INTERVAL_SECONDS, not both");
    }
    let seconds = interval
        .trim()
        .parse()
        .ok()
        .filter(|seconds| *seconds > 0)
        .map(SignedDuration::from_secs)
        .with_context(|| {
            format!("ROOTED_SCAN_INTERVAL_SECONDS={interval} is not a number of seconds above 0")
        })?;
    warn!("ROOTED_SCAN_INTERVAL_SECONDS will be removed in the next release; use ROOTED_SCHEDULE");
    Ok(Schedule::Every(seconds))
}

/// Build roots from the comma-separated `ROOTED_SCAN_ROOTS`, using each path as its ID and name.
fn env_roots(
    scan_roots: &str,
    rules: ScanRules,
    schedule: &Schedule,
    (scheduled_speed, manual_speed): (Speed, Speed),
) -> anyhow::Result<Vec<Root>> {
    let roots: Vec<Root> = scan_roots
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            let path = resolve_path(Path::new(value))?;
            let name = path.display().to_string();
            Ok(Root {
                id: name.clone(),
                name,
                path,
                rules: rules.clone(),
                schedule: schedule.clone(),
                scheduled_speed,
                manual_speed,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    if roots.is_empty() {
        bail!("ROOTED_SCAN_ROOTS must contain at least one path");
    }
    if let Some((outer, inner)) = overlap(&roots)? {
        bail!(
            "ROOTED_SCAN_ROOTS: {} is inside {}, so it would be counted twice",
            roots[inner].path.display(),
            roots[outer].path.display()
        );
    }
    Ok(roots)
}

fn load_file(path: &Path) -> anyhow::Result<Vec<Root>> {
    let contents = fs::read_to_string(path).context("read the file")?;
    let parsed = file::parse(&contents)?;
    let lines: Vec<usize> = parsed.iter().map(|parsed| parsed.line).collect();
    let mut roots = Vec::new();
    for parsed in parsed {
        let mut root = parsed.root;
        root.path = resolve_path(&root.path)?;
        roots.push(root);
    }
    if let Some((outer, inner)) = overlap(&roots)? {
        bail!(
            "line {}: root {:?} is inside root {:?} (line {}), so it would be counted twice",
            lines[inner],
            roots[inner].id,
            roots[outer].id,
            lines[outer]
        );
    }
    Ok(roots)
}

/// Canonicalize a root, keeping a missing one so that it does not stop the others.
fn resolve_path(path: &Path) -> anyhow::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(error) => {
            warn!("scan root {} is unavailable: {error}", path.display());
            std::path::absolute(path)
                .with_context(|| format!("resolve scan root {}", path.display()))
        }
    }
}

/// Find two roots where scanning the first would also count the second, as their indexes.
///
/// A root may sit inside another if the outer scan leaves it out, as it does for another disk
/// mounted there unless it crosses filesystems.
fn overlap(roots: &[Root]) -> anyhow::Result<Option<(usize, usize)>> {
    let mut mounts = None;
    for (outer, a) in roots.iter().enumerate() {
        for (inner, b) in roots.iter().enumerate() {
            if outer == inner || !b.path.starts_with(&a.path) {
                continue;
            }
            if a.path == b.path {
                return Ok(Some((outer.min(inner), outer.max(inner))));
            }
            if mounts.is_none() {
                mounts = Some(read_mounts()?);
            }
            let skipped = SkippedMounts::choose(
                mounts.as_deref().unwrap_or_default(),
                &a.path,
                a.rules.cross_filesystems,
            );
            let left_out = b
                .path
                .ancestors()
                .take_while(|path| *path != a.path)
                .filter_map(|path| Some((path.parent()?, path.file_name()?)))
                .any(|(parent, name): (&Path, &OsStr)| {
                    skipped.contains(parent, name)
                        || a.rules.exclusions.matches(&a.path, parent, name)
                });
            if !left_out {
                return Ok(Some((outer, inner)));
            }
        }
    }
    Ok(None)
}

/// Interpret `ROOTED_SCAN_EXCLUDE` and `ROOTED_CROSS_FILESYSTEMS`, where `None` means unset.
///
/// Setting exclusions replaces the default ones, so they can be turned off with an empty value.
pub fn parse_scan_rules(
    exclude: Option<&str>,
    cross_filesystems: Option<&str>,
) -> anyhow::Result<ScanRules> {
    let exclusions = match exclude {
        None => Exclusions::new(DEFAULT_EXCLUSIONS),
        Some(patterns) => Exclusions::new(
            patterns
                .split(',')
                .map(str::trim)
                .filter(|pattern| !pattern.is_empty()),
        ),
    }
    .context("read ROOTED_SCAN_EXCLUDE")?;
    let cross_filesystems = match cross_filesystems.map(str::trim) {
        None | Some("" | "false" | "0") => false,
        Some("true" | "1") => true,
        Some(value) => bail!("ROOTED_CROSS_FILESYSTEMS must be true or false, not {value:?}"),
    };
    Ok(ScanRules {
        exclusions,
        cross_filesystems,
        speed: Speed::Normal,
    })
}

/// Interpret the storage settings, using the default for each one that `set` does not have.
fn storage_rules(set: impl Fn(&str) -> Option<String>) -> anyhow::Result<StorageRules> {
    fn number<T>(name: &str, value: Option<String>, default: T) -> anyhow::Result<T>
    where
        T: FromStr,
        T::Err: Error + Send + Sync + 'static,
    {
        let Some(value) = value else {
            return Ok(default);
        };
        value
            .trim()
            .parse()
            .with_context(|| format!("parse {name}={value}"))
    }
    let defaults = StorageRules::default();
    let [small, all, weekly] = [
        "ROOTED_SMALL_FILE_BYTES",
        "ROOTED_KEEP_ALL_DAYS",
        "ROOTED_KEEP_WEEKLY_DAYS",
    ];
    Ok(StorageRules {
        small_file_bytes: number(small, set(small), defaults.small_file_bytes)?,
        retention: Retention {
            keep_all_days: number(all, set(all), defaults.retention.keep_all_days)?,
            keep_weekly_days: number(weekly, set(weekly), defaults.retention.keep_weekly_days)?,
        },
    })
}
