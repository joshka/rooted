# Disk Space

rooted measures the disk under each root at startup and every 15 minutes after that. It does not
need a scan. Every measurement is kept for a week, and then one a day for a year.

The figures are those `df` shows for the same path. Inside a container, that is the filesystem of
the mounted folder.

## Why Used Space Differs From the Scanned Size

The two count different things, and rooted does not adjust either one. Used space also includes:

- folders that rooted is not allowed to read
- files outside the root, or left out by an exclusion
- snapshots
- the filesystem's own records
- deleted files that a program still has open

Space reserved for the root user is neither used nor available, so those two can add up to less than
the total.

## The Estimate

"Full in about 26 days" comes from the last 30 days of measurements, and needs at least 7. The trend
is a median over the days, after setting aside the largest rise and the largest fall between two
days, so that one large copy or clean-up does not swing it. Nothing is said while usage is flat or
falling, and anything more than a year away is only called that.

## ZFS, Btrfs and Network Disks

- **ZFS**: datasets share the pool's free space. Each dataset reports its own used space, plus the
  free space of the pool, so its total shrinks when another dataset grows. Datasets appear as
  separate disks with much the same free space, which must not be added together. Quotas and
  reservations change the figures.
- **Btrfs**: free space is an estimate, which depends on how the data and metadata are replicated.
  `btrfs filesystem usage` tells more.
- **APFS** (running from source on macOS): volumes share their container's space, so used is the
  container's total less its free space, which is more than `df` shows as used for one volume.
- **Network and FUSE filesystems**: the figures are whatever the server reports. A filesystem that
  reports no size is not shown.
