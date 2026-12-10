//! Runtime configuration loaded from environment variables.
//!
//! The application keeps configuration intentionally small so operators can understand deployment
//! behavior from a single file. Values here correspond directly to Docker and reverse-proxy docs.

use std::env;
use std::path::PathBuf;

use anyhow::{Context, anyhow, bail};

use crate::scanner::ScanRules;
use crate::scanner::exclusions::{DEFAULT_EXCLUSIONS, Exclusions};

/// Immutable runtime configuration shared by the HTTP server and background jobs.
#[derive(Clone, Debug)]
pub struct Config {
    /// SQLite file path used for scan persistence.
    pub database_path: PathBuf,
    /// Filesystem roots that scans may target.
    pub scan_roots: Vec<PathBuf>,
    /// Address the Axum server binds to.
    pub bind_addr: String,
    /// Optional directory that contains Vite build output served in production.
    pub static_dir: Option<PathBuf>,
    /// Optional scan interval. When present, a scheduler launches scans at this cadence.
    pub scan_interval_seconds: Option<u64>,
    /// What every scan leaves out.
    pub scan_rules: ScanRules,
}

impl Config {
    /// Load configuration from `ROOTED_*` variables with small, predictable defaults.
    pub fn from_env() -> anyhow::Result<Self> {
        let database_path =
            env::var("ROOTED_DATABASE_PATH").unwrap_or_else(|_| "dev-data/rooted.db".into());
        let scan_roots = env::var("ROOTED_SCAN_ROOTS").unwrap_or_else(|_| ".".into());
        let bind_addr = env::var("ROOTED_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into());
        let static_dir = env::var("ROOTED_STATIC_DIR").ok().map(PathBuf::from);
        let scan_interval_seconds = match env::var("ROOTED_SCAN_INTERVAL_SECONDS") {
            Ok(value) if !value.trim().is_empty() => Some(
                value
                    .parse::<u64>()
                    .with_context(|| format!("parse ROOTED_SCAN_INTERVAL_SECONDS={value}"))?,
            ),
            _ => None,
        };

        let scan_rules = parse_scan_rules(
            env::var("ROOTED_SCAN_EXCLUDE").ok().as_deref(),
            env::var("ROOTED_CROSS_FILESYSTEMS").ok().as_deref(),
        )?;

        let roots = scan_roots
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>();

        if roots.is_empty() {
            bail!("ROOTED_SCAN_ROOTS must contain at least one path");
        }

        let normalized_roots = roots
            .into_iter()
            .map(|path| {
                path.canonicalize().with_context(|| {
                    format!("canonicalize configured scan root {}", path.display())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            database_path: PathBuf::from(database_path),
            scan_roots: normalized_roots,
            bind_addr,
            static_dir,
            scan_interval_seconds,
            scan_rules,
        })
    }

    /// Return the first configured root, which acts as the default root in API calls and UI state.
    pub fn default_root(&self) -> PathBuf {
        self.scan_roots
            .first()
            .cloned()
            .expect("configuration guarantees at least one scan root")
    }

    /// Validate that an API request only targets a root configured for this deployment.
    pub fn resolve_requested_root(&self, root: Option<&str>) -> anyhow::Result<PathBuf> {
        let requested = root
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_root());
        let normalized = requested
            .canonicalize()
            .with_context(|| format!("canonicalize requested root {}", requested.display()))?;

        if self
            .scan_roots
            .iter()
            .any(|candidate| candidate == &normalized)
        {
            Ok(normalized)
        } else {
            Err(anyhow!(
                "requested root {} is not in ROOTED_SCAN_ROOTS",
                normalized.display()
            ))
        }
    }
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
    })
}
