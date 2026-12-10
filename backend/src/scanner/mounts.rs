//! Decides which nested mounts a scan may enter.
//!
//! The answer comes from the mount table, not from comparing device numbers: Btrfs subvolumes on
//! one disk have different device numbers, and a bind mount has the same one as its original.
//! Virtual filesystems are recognised by type, so `/proc` is skipped at `/scan/proc` as well.
//!
//! The Btrfs and overlapping-view rules are adapted from
//! [disktree](https://github.com/tobi/disktree) (MIT, Copyright Tobi Lütke).

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
#[cfg(any(not(target_os = "macos"), test))]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use anyhow::Context;

/// Filesystem types that hold no disk data of their own.
///
/// This covers kernel interfaces, memory-backed filesystems, and views whose contents are already
/// counted where they are stored: `overlay`, `squashfs`, and the pools that mergerfs and Unraid
/// (`shfs`) build from several disks.
const NOT_ON_DISK: &[&str] = &[
    "autofs",
    "binfmt_misc",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "fuse.gvfsd-fuse",
    "fuse.lxcfs",
    "fuse.mergerfs",
    "fuse.portal",
    "fuse.shfs",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "nsfs",
    "overlay",
    "proc",
    "pstore",
    "ramfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
    "squashfs",
    "sysfs",
    "tmpfs",
    "tracefs",
];

/// One mounted filesystem, or one mounted part of a filesystem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mount {
    /// Where it is mounted.
    pub point: PathBuf,
    /// The folder inside the filesystem that appears at `point`, such as `/@home`.
    pub shows: PathBuf,
    /// Filesystem type, such as `ext4`.
    pub kind: String,
    /// Equal for two mounts of the same filesystem.
    pub filesystem: String,
}

/// Read the mounts visible to this process.
///
/// Failing is deliberate when the table is unavailable: without it a scan could walk into `/proc`.
pub fn read_mounts() -> anyhow::Result<Vec<Mount>> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("/sbin/mount")
            .output()
            .context("run mount to list mounted filesystems")?;
        anyhow::ensure!(
            output.status.success(),
            "mount exited with {}",
            output.status
        );
        Ok(parse_macos_mounts(&String::from_utf8_lossy(&output.stdout)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let table = std::fs::read("/proc/self/mountinfo").context("read the mount table")?;
        Ok(parse_mountinfo(&String::from_utf8_lossy(&table)))
    }
}

/// Parse the Linux `/proc/self/mountinfo` format, ignoring malformed lines.
#[cfg(any(not(target_os = "macos"), test))]
pub fn parse_mountinfo(table: &str) -> Vec<Mount> {
    table.lines().filter_map(parse_mountinfo_line).collect()
}

#[cfg(any(not(target_os = "macos"), test))]
fn parse_mountinfo_line(line: &str) -> Option<Mount> {
    // A variable number of optional fields ends at a lone `-`.
    let (left, right) = line.split_once(" - ")?;
    let mut left = left.split(' ').skip(2);
    let device = left.next()?;
    let shows = PathBuf::from(unescape(left.next()?));
    let point = PathBuf::from(unescape(left.next()?));
    let mut right = right.split(' ');
    let kind = right.next()?.to_string();
    let source = right.next()?;
    // Btrfs gives every subvolume its own device number, so its source identifies it instead.
    let filesystem = if kind == "btrfs" && source.starts_with("/dev/") {
        source
    } else {
        device
    };
    Some(Mount {
        point,
        shows,
        kind,
        filesystem: filesystem.to_string(),
    })
}

/// Decode the octal escapes the kernel uses for spaces, tabs, newlines and backslashes.
#[cfg(any(not(target_os = "macos"), test))]
fn unescape(field: &str) -> OsString {
    let mut rest = field.as_bytes();
    let mut decoded = Vec::with_capacity(rest.len());
    while let Some((&byte, tail)) = rest.split_first() {
        let escaped = (byte == b'\\')
            .then(|| tail.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        decoded.push(escaped.unwrap_or(byte));
        rest = if escaped.is_some() { &tail[3..] } else { tail };
    }
    OsString::from_vec(decoded)
}

/// Parse lines such as `/dev/disk3s5 on /System/Volumes/Data (apfs, local, journaled)`.
#[cfg(any(target_os = "macos", test))]
pub fn parse_macos_mounts(output: &str) -> Vec<Mount> {
    output
        .lines()
        .filter_map(|line| {
            let (source, rest) = line.split_once(" on ")?;
            let (point, options) = rest.rsplit_once(" (")?;
            let kind = options.split([',', ')']).next()?;
            Some(Mount {
                point: PathBuf::from(point),
                shows: PathBuf::from("/"),
                kind: kind.to_string(),
                filesystem: source.to_string(),
            })
        })
        .collect()
}

/// Mount points below the scan root whose contents are left out.
#[derive(Clone, Debug, Default)]
pub struct SkippedMounts {
    points: HashSet<PathBuf>,
    /// Last components of `points`, so most entries are ruled out without building a path.
    names: HashSet<OsString>,
}

impl SkippedMounts {
    /// Choose the mounts to skip for a scan of `root`, which must be canonical.
    ///
    /// By default only other parts of the root's own filesystem are entered. With
    /// `cross_filesystems`, other disks and network shares are too. Either way, virtual
    /// filesystems, snapshots, and second views of data the scan already reaches are skipped.
    pub fn choose(mounts: &[Mount], root: &Path, cross_filesystems: bool) -> Self {
        // The last mount at a point hides any earlier one.
        let visible: HashMap<&Path, &Mount> = mounts
            .iter()
            .map(|mount| (mount.point.as_path(), mount))
            .collect();
        let own = root.ancestors().find_map(|path| visible.get(path).copied());

        let mut nested: Vec<&Mount> = visible
            .into_values()
            .filter(|mount| mount.point != root && mount.point.starts_with(root))
            .collect();
        // Prefer the shallowest view of any data that is mounted twice.
        nested.sort_by_key(|mount| (mount.point.components().count(), &mount.point));

        // Parts of filesystems that the scan covers so far.
        let mut covered: Vec<(&str, PathBuf)> = own
            .map(|own| {
                let below = root
                    .strip_prefix(&own.point)
                    .expect("the root is inside its own mount");
                (own.filesystem.as_str(), own.shows.join(below))
            })
            .into_iter()
            .collect();
        let mut points = HashSet::new();
        for mount in nested {
            if mount.point.ancestors().any(|path| points.contains(path)) {
                continue;
            }
            let same_filesystem = own.is_some_and(|own| own.filesystem == mount.filesystem);
            let repeats = covered.iter().any(|(filesystem, part)| {
                *filesystem == mount.filesystem
                    && (part.starts_with(&mount.shows) || mount.shows.starts_with(part))
            });
            if (same_filesystem || cross_filesystems)
                && !repeats
                && !is_virtual(mount)
                && !is_snapshot(mount)
            {
                covered.push((&mount.filesystem, mount.shows.clone()));
            } else {
                points.insert(mount.point.clone());
            }
        }
        let names = points
            .iter()
            .filter_map(|point| point.file_name().map(OsStr::to_owned))
            .collect();
        Self { points, names }
    }

    /// Whether the entry called `name` inside `parent` is a skipped mount point.
    pub fn contains(&self, parent: &Path, name: &OsStr) -> bool {
        self.names.contains(name) && self.points.contains(&parent.join(name))
    }
}

fn is_virtual(mount: &Mount) -> bool {
    NOT_ON_DISK.contains(&mount.kind.as_str())
        // macOS shows the same data through links such as `/Users`.
        || (cfg!(target_os = "macos") && mount.point.starts_with("/System/Volumes"))
}

fn is_snapshot(mount: &Mount) -> bool {
    mount.point.ends_with(".snapshots")
        || mount.shows.components().any(|part| {
            let part = part.as_os_str();
            part == "@snapshots" || part == ".snapshots"
        })
}
