# Product

rooted is a personal-use-first, self-hosted filesystem visualizer that avoids the need to SSH into
a machine just to understand disk usage.

## Product Intent

- Show filesystem usage from a browser instead of a shell prompt.
- Preserve point-in-time scan results so operators can compare snapshots.
- Work well when the target machine is reachable over the network but interactive login is
  inconvenient or undesirable.

## MVP Scope

Included:

- one or more configured scan roots
- manual scans
- optional fixed-interval scheduled scans
- persisted snapshots in SQLite
- one main screen with a two-level treemap, and a scan history page
- latest-versus-previous comparison
- optional sign-in with OpenID Connect or one shared password, where everyone sees the same thing
- live scan progress and partial results

Explicitly excluded:

- user accounts, roles and per-person views
- continuous filesystem watching
- file operations
- Btrfs-specific behavior
- multi-user state
- distributed agents

## UX Model for Running Scans

The UI uses four freshness states:

- `fresh`: the subtree has already been scanned in the current run
- `stale`: the subtree is still coming from the previous completed scan
- `scanning`: the current traversal is inside this subtree
- `unknown`: no current or previous data exists yet

This matters most during rescans. rooted keeps the previous completed scan intact, persists
completed rows for the new scan incrementally, and merges the two views at query time.
