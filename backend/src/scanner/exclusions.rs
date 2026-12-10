//! Patterns for files and folders that a scan leaves out.

use std::ffi::OsStr;
use std::path::Path;

use anyhow::Context;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

/// Snapshot folders, which would otherwise count the same data once per snapshot.
pub const DEFAULT_EXCLUSIONS: &[&str] = &[".snapshot", ".snapshots", "#snapshot", ".zfs"];

/// Compiled exclusion patterns.
///
/// A pattern without a slash matches a name at any depth. A pattern with one matches the path from
/// the scan root, where `*` stays within one folder and `**` spans several.
#[derive(Clone, Debug)]
pub struct Exclusions {
    names: GlobSet,
    paths: GlobSet,
}

impl Exclusions {
    /// Compile patterns, reporting the first invalid one.
    pub fn new<S: AsRef<str>>(patterns: impl IntoIterator<Item = S>) -> anyhow::Result<Self> {
        let mut names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        for pattern in patterns {
            let pattern = pattern.as_ref();
            let trimmed = pattern.trim_end_matches('/');
            let glob = GlobBuilder::new(trimmed.trim_start_matches('/'))
                .literal_separator(true)
                .build()
                .with_context(|| format!("parse exclusion pattern {pattern:?}"))?;
            if trimmed.contains('/') {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }
        Ok(Self {
            names: names.build().context("compile exclusion names")?,
            paths: paths.build().context("compile exclusion paths")?,
        })
    }

    /// Whether the entry called `name` inside `parent` is left out of a scan of `root`.
    pub fn matches(&self, root: &Path, parent: &Path, name: &OsStr) -> bool {
        self.names.is_match(name)
            || (!self.paths.is_empty()
                && parent
                    .strip_prefix(root)
                    .is_ok_and(|parent| self.paths.is_match(parent.join(name))))
    }
}
