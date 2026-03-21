# Architecture

## Overview

rooted uses a deliberately boring architecture:

- one Rust backend process
- one SQLite database
- one Vue frontend built to static assets
- one Docker container in production

## Backend Shape

The backend is organized around a few concrete concepts:

- [`backend/src/config.rs`](/Users/joshka/local/rooted/backend/src/config.rs): environment-driven
  runtime configuration
- [`backend/src/db.rs`](/Users/joshka/local/rooted/backend/src/db.rs): schema, persistence, and
  query-time merge logic
- [`backend/src/scanner.rs`](/Users/joshka/local/rooted/backend/src/scanner.rs): recursive
  filesystem walk and incremental subtree persistence
- [`backend/src/api.rs`](/Users/joshka/local/rooted/backend/src/api.rs): Axum handlers and JSON
  request parsing
- [`backend/src/app.rs`](/Users/joshka/local/rooted/backend/src/app.rs): router construction and
  scheduler bootstrap

## Data Model

Primary tables:

- `scan`: scan lifecycle metadata
- `entry`: one row per completed file or subtree within a scan
- `scan_progress`: live counters for a running scan
- `scan_issue`: non-fatal path-level errors captured during scanning

The extra `scan_issue` table is the only schema addition beyond the original PRD. It exists so
unreadable paths and partial failures are visible in the UI and API without turning the entire scan
into a binary success-or-failure outcome.

## Partial Scan Visibility

The scanner writes rows in this order:

1. files immediately
1. directory rows after that subtree completes
1. the root row last

That order is important. It means a running scan exposes fresh rows for any subtree that has
already completed, even while the rest of the filesystem still falls back to the previous scan.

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
- The scanner is synchronous inside a blocking task. That keeps traversal logic easy to follow and
  leaves room for later optimization if real workloads demand it.
- The backend serves static frontend assets in production instead of adding another service, at the
  cost of a slightly larger container image.
