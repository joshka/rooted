# Changelog

All notable changes to this project will be documented in this file.

## Unreleased

- Run scheduled scans gently by default: one low-priority thread that rests as long as it works.
- Scan each root daily at 03:00 by default, configurable with `ROOTED_SCHEDULE` or per root in the
  config file, and run only one scan at a time. `ROOTED_SCAN_INTERVAL_SECONDS` is deprecated, and no
  longer scans again on every restart.
- Cancel a running scan with `POST /api/scans/{id}/cancel`. Stopping the server cancels scans too.
- Name roots and give each its own rules in a TOML file set by `ROOTED_CONFIG`.
- Refuse roots that would count each other's files. A root that is missing at startup no longer
  stops the others.
- Run the container as user 1000 with a read-only filesystem and no capabilities, scan `/home`
  instead of all of `/`, and accept connections only from the same machine. A data volume from an
  earlier version belongs to root: see "Which User It Runs As" in `docs/deployment.md`.
- Add `GET /health` and a container health check.
- Scan in parallel, which is many times faster.
- Report allocated disk space instead of file length, and count hard links once. Sparse files no
  longer inflate totals. The length is still available from the API as `apparent_size_bytes`.
- Stay on the scan root's filesystem by default, and never enter `/proc` and other virtual
  filesystems. Other disks below a root used to be included: set `ROOTED_CROSS_FILESYSTEMS=true` or
  add them to `ROOTED_SCAN_ROOTS` to keep them.
- Update the overview page by itself while a scan is running.
- Leave out snapshot folders by default, configurable with `ROOTED_SCAN_EXCLUDE`.
- Keep scans made by earlier versions. They measured file length, so comparing one with a new scan
  shows differences that are not real changes.

## [0.1.0] - 2026-03-21

- Add the initial rooted MVP with Axum, SQLite, Vue, and ECharts.
- Add live scan progress with partial subtree persistence and stale-versus-fresh merge logic.
- Add Docker packaging, CI, tests, and OSS release documentation.
