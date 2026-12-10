use std::path::Path;

use crate::scanner::mounts::{
    Mount, SkippedMounts, parse_macos_mounts, parse_mountinfo, read_mounts,
};

/// A container with the host's `/` at `/scan`, as in `docker-compose.yml`.
const HOST_AT_SCAN: &str = "\
1 0 0:50 / / rw - overlay overlay rw
2 1 0:51 / /proc rw - proc proc rw
3 1 8:1 / /scan ro - ext4 /dev/sda1 rw
4 3 0:21 / /scan/proc rw shared:5 - proc proc rw
5 3 0:22 / /scan/sys rw - sysfs sysfs rw
6 3 0:23 / /scan/dev rw - devtmpfs udev rw
7 6 0:24 / /scan/dev/shm rw - tmpfs tmpfs rw
8 3 8:2 / /scan/home rw - ext4 /dev/sda2 rw
9 3 8:1 /srv/data /scan/mnt/same\\040data rw - ext4 /dev/sda1 rw
10 3 0:30 / /scan/mnt/nas rw - nfs4 server:/share rw
11 3 0:31 / /scan/var/lib/docker/overlay2/abc/merged rw - overlay overlay rw
12 3 0:32 / /scan/mnt/pool rw - fuse.mergerfs a:b rw
";

fn skips(mounts: &[Mount], root: &str, cross: bool, path: &str) -> bool {
    let path = Path::new(path);
    SkippedMounts::choose(mounts, Path::new(root), cross)
        .contains(path.parent().unwrap(), path.file_name().unwrap())
}

#[test]
fn only_the_roots_own_filesystem_is_entered_by_default() {
    let mounts = parse_mountinfo(HOST_AT_SCAN);
    for path in [
        "/scan/proc",
        "/scan/sys",
        "/scan/dev",
        "/scan/home",
        "/scan/mnt/same data",
        "/scan/mnt/nas",
        "/scan/var/lib/docker/overlay2/abc/merged",
    ] {
        assert!(skips(&mounts, "/scan", false, path), "{path}");
    }
    assert!(!skips(&mounts, "/scan", false, "/scan/var"));
}

#[test]
fn crossing_filesystems_still_skips_virtual_and_repeated_ones() {
    let mounts = parse_mountinfo(HOST_AT_SCAN);
    for path in [
        "/scan/proc",
        "/scan/sys",
        "/scan/dev",
        "/scan/mnt/same data",
        "/scan/var/lib/docker/overlay2/abc/merged",
    ] {
        assert!(skips(&mounts, "/scan", true, path), "{path}");
    }
    assert!(skips(&mounts, "/scan", true, "/scan/mnt/pool"));
    assert!(!skips(&mounts, "/scan/mnt/pool", true, "/scan/mnt/pool"));
    assert!(!skips(&mounts, "/scan", true, "/scan/home"));
    assert!(!skips(&mounts, "/scan", true, "/scan/mnt/nas"));
}

#[test]
fn btrfs_subvolumes_on_the_same_disk_are_entered_once() {
    let mounts = parse_mountinfo(
        "\
1 0 0:40 /@ / rw - btrfs /dev/sda1 rw
2 1 0:41 /@home /home rw - btrfs /dev/sda1 rw
3 1 0:41 /@home /mnt/home-again rw - btrfs /dev/sda1 rw
4 1 0:42 / /mnt/everything rw - btrfs /dev/sda1 rw
5 1 0:43 /@snapshots /.snapshots rw - btrfs /dev/sda1 rw
6 1 0:44 /@data /mnt/other-disk rw - btrfs /dev/sdb1 rw
",
    );
    assert!(!skips(&mounts, "/", false, "/home"));
    for path in [
        "/mnt/home-again",
        "/mnt/everything",
        "/.snapshots",
        "/mnt/other-disk",
    ] {
        assert!(skips(&mounts, "/", false, path), "{path}");
    }
}

#[test]
fn a_bind_mount_of_data_outside_the_root_is_entered() {
    let mounts = parse_mountinfo(
        "\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 8:1 /srv/photos /home/ann/photos rw - ext4 /dev/sda1 rw
",
    );
    assert!(!skips(&mounts, "/home/ann", false, "/home/ann/photos"));
    assert!(skips(&mounts, "/", false, "/home/ann/photos"));
}

#[test]
fn the_last_mount_at_a_point_is_the_one_that_counts() {
    let mounts = parse_mountinfo(
        "\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 0:30 / /boot rw - autofs systemd-1 rw
3 2 8:2 / /boot rw - vfat /dev/sda2 rw
",
    );
    assert!(skips(&mounts, "/", false, "/boot"));
    assert!(!skips(&mounts, "/", true, "/boot"));
}

#[test]
fn macos_mount_output_is_parsed() {
    let mounts = parse_macos_mounts(
        "\
/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
devfs on /dev (devfs, local, nobrowse)
/dev/disk4s1 on /Volumes/My (old) disk (hfs, local)
",
    );
    assert_eq!(mounts.len(), 3);
    assert_eq!(mounts[2].point, Path::new("/Volumes/My (old) disk"));
    assert_eq!(mounts[2].kind, "hfs");
    assert!(skips(&mounts, "/", true, "/dev"));
    assert!(!skips(&mounts, "/", true, "/Volumes/My (old) disk"));
}

#[test]
fn this_machines_mounts_are_readable() {
    let mounts = read_mounts().unwrap();
    assert!(mounts.iter().any(|mount| mount.point == Path::new("/")));
    // Present on every supported system, and mounted separately from the root.
    assert!(skips(&mounts, "/", false, "/dev"));
}
