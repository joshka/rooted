//! How full each root's disk is, and when it will run out of room.
//!
//! Capacity comes from the filesystem itself, so it does not wait for a scan. It is sampled every
//! [`SAMPLE_EVERY`], and the estimate is worked out from that history.

pub mod estimate;

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use tracing::warn;

pub use self::estimate::Estimate;
use crate::config::Root;
use crate::db::Repository;
use crate::scanner::mounts::{Mount, read_mounts};

/// How often each disk is measured.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(15 * 60);

/// A disk that has not been measured for this long is not shown.
const OUT_OF_DATE: TimeDelta = TimeDelta::hours(1);

/// The space on one filesystem, counted the way `df` counts it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Capacity {
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// What an ordinary user can still write, which is less than total minus used on filesystems
    /// that reserve space for root.
    pub available_bytes: u64,
}

/// A filesystem and the roots on it.
#[derive(Debug, Serialize)]
pub struct Disk {
    /// The configured paths of the roots that share this space.
    pub roots: Vec<PathBuf>,
    #[serde(flatten)]
    pub capacity: Capacity,
    pub sampled_at: DateTime<Utc>,
    /// `None` when usage is not growing, or there is not yet enough history to say.
    pub estimate: Option<Estimate>,
}

/// Measure the filesystem holding `path`, or `None` if it reports no size.
// The types of these fields differ between platforms.
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
pub fn measure(path: &Path) -> io::Result<Option<Capacity>> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `statfs` and `statvfs` are plain data, for which all zeros is a valid value.
    #[cfg(target_os = "macos")]
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    #[cfg(not(target_os = "macos"))]
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is a C string and `stats` is writable, both for the length of the call.
    // macOS has 32-bit block counts in `statvfs`, so `statfs` is used there.
    #[cfg(target_os = "macos")]
    let (result, block) = {
        let result = unsafe { libc::statfs(path.as_ptr(), &mut stats) };
        (result, stats.f_bsize as u64)
    };
    #[cfg(not(target_os = "macos"))]
    let (result, block) = {
        let result = unsafe { libc::statvfs(path.as_ptr(), &mut stats) };
        (result, stats.f_frsize as u64)
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let (blocks, free, available) = (
        stats.f_blocks as u64,
        stats.f_bfree as u64,
        stats.f_bavail as u64,
    );
    Ok((blocks > 0 && block > 0).then(|| Capacity {
        total_bytes: blocks.saturating_mul(block),
        used_bytes: blocks.saturating_sub(free).saturating_mul(block),
        available_bytes: available.saturating_mul(block),
    }))
}

/// Measure every root and remember the results.
pub fn sample(repository: &Repository, roots: &[Root], now: DateTime<Utc>) {
    for root in roots {
        let path = root.path.to_string_lossy();
        let saved = match measure(&root.path) {
            Ok(Some(capacity)) => repository.add_disk_sample(&path, now, capacity),
            Ok(None) => continue,
            Err(error) => Err(error.into()),
        };
        if let Err(error) = saved {
            warn!("unable to measure the disk of {path}: {error:#}");
        }
    }
}

/// The latest figures for every disk that has a root on it.
pub fn disks(
    repository: &Repository,
    roots: &[Root],
    now: DateTime<Utc>,
) -> anyhow::Result<Vec<Disk>> {
    let mounts = read_mounts()?;
    let mut disks: Vec<(String, Disk)> = Vec::new();
    for root in roots {
        let path = root.path.to_string_lossy();
        let Some(latest) = repository.latest_disk_sample(&path)? else {
            continue;
        };
        if now - latest.taken_at > OUT_OF_DATE {
            continue;
        }
        let id = filesystem_of(&mounts, &root.path);
        if let Some((_, disk)) = disks.iter_mut().find(|(other, _)| *other == id) {
            disk.roots.push(root.path.clone());
            continue;
        }
        let history = repository.disk_samples(&path, now - estimate::WINDOW)?;
        disks.push((
            id,
            Disk {
                roots: vec![root.path.clone()],
                capacity: latest.capacity,
                sampled_at: latest.taken_at,
                estimate: estimate::estimate(&history, latest.capacity),
            },
        ));
    }
    Ok(disks.into_iter().map(|(_, disk)| disk).collect())
}

/// Which filesystem holds `path`: the one mounted closest above it.
fn filesystem_of(mounts: &[Mount], path: &Path) -> String {
    mounts
        .iter()
        .filter(|mount| path.starts_with(&mount.point))
        // Of two mounts on one folder, the later one hides the earlier.
        .max_by_key(|mount| mount.point.components().count())
        .map_or_else(
            || path.display().to_string(),
            |mount| mount.filesystem.clone(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_folder_has_capacity_and_a_missing_one_is_an_error() {
        let temp = tempfile::tempdir().unwrap();
        let capacity = measure(temp.path()).unwrap().unwrap();
        assert!(capacity.used_bytes <= capacity.total_bytes);
        assert!(capacity.available_bytes <= capacity.total_bytes);
        assert!(measure(&temp.path().join("missing")).is_err());
    }

    #[test]
    fn roots_belong_to_the_closest_mount() {
        let mount = |point: &str, filesystem: &str| Mount {
            point: point.into(),
            shows: "/".into(),
            kind: "ext4".into(),
            filesystem: filesystem.into(),
        };
        let mounts = [mount("/", "a"), mount("/media", "b"), mount("/media", "c")];
        assert_eq!(filesystem_of(&mounts, Path::new("/home/me")), "a");
        assert_eq!(filesystem_of(&mounts, Path::new("/media/films")), "c");
        assert_eq!(filesystem_of(&mounts, Path::new("/mediaeval")), "a");
    }
}
