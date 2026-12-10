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
- [`backend/src/db.rs`](../backend/src/db.rs): schema, persistence, and
  query-time merge logic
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

## Data Model

Primary tables:

- `scan`: scan lifecycle metadata
- `entry`: one row per file or folder within a scan. `size_bytes` is allocated disk space and
  `apparent_size_bytes` is the length of the contents
- `scan_progress`: live counters for a running scan
- `scan_issue`: non-fatal path-level errors captured during scanning

The extra `scan_issue` table is the only schema addition beyond the original PRD. It exists so
unreadable paths and partial failures are visible in the UI and API without turning the entire scan
into a binary success-or-failure outcome.

## Partial Scan Visibility

The scanner adds up the whole tree in memory and saves it in this order:

1. while the walk is running, each direct child of the root once everything inside it is found
1. when the walk ends, everything not saved yet
1. the root row last

That order is important. It means a running scan exposes fresh rows for any of those branches that
has finished, even while the rest of the filesystem still falls back to the previous scan. Deeper
folders appear with their branch, not one by one. Rows are saved in batches, so the UI can read in
between.

A saved row can be corrected later in the same scan, when a hard link in another branch turns out to
be the name its file is counted under.

## Fresh/Stale Merge Strategy

At query time, rooted:

1. resolves the effective current scan
1. loads the previous completed scan referenced by `previous_scan_id`
1. prefers current rows when they exist
1. falls back to previous rows when the current scan has not reached that path yet
1. marks nodes as `scanning` when the current progress path is inside that subtree

This approach keeps the scanner simple and avoids trying to maintain a separate live materialized
view while still producing useful partial results.

## Tradeoffs

- SQLite is enough for the MVP and keeps deployment simple, but it is not optimized for many
  concurrent writers or a distributed future.
- The scanner runs in-process and keeps the whole tree in memory until the scan ends. That makes
  totals simple to get right, at the cost of memory on very large trees.
- The backend serves static frontend assets in production instead of adding another service, at the
  cost of a slightly larger container image.
