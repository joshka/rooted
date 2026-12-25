# Architecture

## Overview

rooted uses a deliberately boring architecture:

- one Rust backend process
- one SQLite database
- one Vue frontend built to static assets
- one Docker container in production

## Backend Shape

The backend is organized around a few concrete concepts:

- [`backend/src/config.rs`](../backend/src/config.rs): environment-driven
  runtime configuration
- [`backend/src/db.rs`](../backend/src/db.rs): scan records and API responses, using the parts
  described under [Storage](#storage)
- [`backend/src/scanner.rs`](../backend/src/scanner.rs): runs a scan and saves its results, using
  the parts described under [Scanner](#scanner)
- [`backend/src/api.rs`](../backend/src/api.rs): Axum handlers and JSON
  request parsing
- [`backend/src/app.rs`](../backend/src/app.rs): router construction and
  scheduler bootstrap

## Scanner

The parts live in [`backend/src/scanner/`](../backend/src/scanner/):

- `walk.rs` reads the disk with [`dua-core`](https://crates.io/crates/dua-core) and turns it into
  plain events. Nothing else uses `dua-core`, so it can be replaced there. Its version is pinned
  because its API is still changing.
- `tree.rs` adds those events up in memory. Every folder total is correct after every event.
- `mounts.rs` reads the mount table to decide which nested mounts to enter.
- `exclusions.rs` matches the patterns for entries to leave out.

What it counts:

- Allocated disk space, with apparent size (the length of the contents) as a second figure.
- A file with several hard links once, under whichever of its names sorts first. The walk's order
  varies, so counting the first one met would make sizes move between folders from scan to scan.
- Nothing for a folder's own blocks. Totals are lower than `du` by that amount.

By default it stays on the root's filesystem. Btrfs subvolumes on the same disk are part of it, and
so is a bind mount of data the scan would not otherwise reach. Virtual filesystems such as `/proc`
are never entered, wherever they are mounted, and neither are `overlay` and `squashfs` mounts, whose
contents are already counted where they are stored.

## Storage

The parts live in [`backend/src/db/`](../backend/src/db/):

- `schema.rs` creates and upgrades the database.
- `running.rs` holds scans in progress, in memory.
- `save.rs` stores a finished scan.
- `items.rs` reads files and folders back as they were at any scan.
- `view.rs` works out what a root looks like, now or at a past scan.
- `retention.rs` removes old scans.

### Data model

- `scan`: when each scan ran and how it ended.
- `item`: every path once, as a parent and a name. A root has parent 0 and its full path as its name.
- `item_change`: what an item became in a scan: its kind, sizes, counts and modification time. A
  removed item gets a row saying so, and so does everything that was inside it.
- `scan_issue`: paths that could not be read and why, at most 1,000 for a scan.
- `scan_issue_count`: how many there were for each cause, including those past the limit.

An item has a row only for the scans in which it changed. Its state at any scan is its latest row at
or before that scan, so one folder can be read at any time in history without loading the rest, and
scanning an unchanged disk again adds almost nothing.

A folder also gets a row when anything inside it changed, even if its own figures came out the same.
Comparing two scans can therefore skip every folder without a row between them.

Every folder is stored. Files, symlinks and other entries are stored from 1 MiB up. Smaller ones
only count towards their folder's total, and the API reports them together as whatever the folder's
listed children do not account for. Once a file has been stored it is followed until it is deleted,
whatever size it becomes. A file that grows past the threshold therefore looks new in that scan, and
the small files figure drops by its old size.

### What could not be read

A scan carries on when it cannot read something. Every folder stores how many files and folders at
or below it are missing from its size, added up like the size itself, so any total can be marked
as too low at any scan. If a folder's permissions hide everything in it, that is one problem and
not one for each entry. Things deleted while the scan runs are counted by cause, but nothing is
missing because of them, so they do not mark a folder.

If the root itself cannot be read or entered, the scan fails and the last completed one stays.

### Saving

A finished scan is saved in one transaction, by walking it folder by folder and comparing each with
what is stored. If the process dies part way through, the database is as it was before. Only one scan
of a root can run at a time, because each is saved as the difference from the last.

One connection writes. Every query uses its own connection and a read transaction, so queries see one
consistent state and do not wait for a scan being saved.

### Retention

After each scan, scans of that root older than 30 days are thinned out to the first of each week, and
removed after a year. The latest is always kept. A removed scan's changes move to the next scan that
is kept, unless that scan has its own row for the item, so the scans that remain show the same figures
as before. Records of failed scans are removed after 30 days.

### Changing the schema

`PRAGMA user_version` counts the changes that have been applied. To add one, append a batch of
statements to `MIGRATIONS` in `schema.rs`. Databases from before versions were counted (0.1.0) are
renamed and a new one is started.

## Partial Scan Visibility

A running scan exists only in memory, where queries read it while it grows. Until it completes, a root
is shown as a mix of that and the previous scan, one branch at a time. A branch is a direct child
folder of the root:

- a branch the scan has finished comes from the scan alone, so anything deleted from it is gone
- a branch it has not finished comes from the previous scan, marked `stale`, or `scanning` if it is
  being read right now
- a branch the previous scan did not have shows what has been found so far, marked `scanning`
- files directly in the root come from the previous scan until the end

The root's total is the sum of what is shown. Once the scan completes, only what it found is listed.
A scan that fails leaves nothing behind but its record and issues.

## Tradeoffs

- SQLite keeps deployment simple, but only one scan can be saved at a time.
- The scanner runs in-process and keeps the whole tree in memory until the scan ends. That makes
  totals simple to get right, at the cost of memory on very large trees.
- The backend serves static frontend assets in production instead of adding another service, at the
  cost of a slightly larger container image.
