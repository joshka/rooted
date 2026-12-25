# Changelog

All notable changes to this project will be documented in this file.

## Unreleased

## [0.2.1] - 2026-12-25

- Use the system's own certificate checks for sign-in and alerts. Nothing changes in the container,
  where `SSL_CERT_FILE` still adds a private certificate authority. When running rooted directly on
  macOS or Windows, trust the authority in the system instead.
- Add measurements of how much a scan slows other programs on spinning disks. See "Scan Speed" in
  `docs/deployment.md`.

## [0.2.0] - 2026-12-25

- Move clean-up, scans and signing out into a "More" menu, so that the top bar fits on tablets and
  phones, and show which roots share a disk.
- Say what a scan could not read, grouped by cause, and mark every size that leaves something out.
  Add `GET /api/issues`. A scan now fails if the root itself cannot be read, instead of showing an
  empty disk.
- Send alerts to a webhook when a disk is nearly full, a folder jumps in size or a scan fails. See
  `docs/alerts.md`.
- Show the free space of the disk, and when it will be full, under the treemap.
- Show how long the last scan took and when the next one is due.
- List the roots with their size, free space and last scan when there are several. API calls without
  `root_path` are then refused instead of using the first root.
- Keep a root's history when its path changes in the config file.
- Show the size of any folder over time. Choosing a point opens the treemap as it was at that scan.
- Add Prometheus metrics at `GET /metrics`, off unless `ROOTED_METRICS=true`. See `docs/metrics.md`.
- Add `GET /api/disks`, with the used and free space of each root's disk and an estimate of when it
  will be full. See `docs/disk-space.md`.
- Rescan a single folder with the new "Rescan folder" button, or by passing `path` to
  `POST /api/scans/run`.
- Run scheduled scans gently by default: one low-priority thread that rests as long as it works.
- Scan each root daily at 03:00 by default, configurable with `ROOTED_SCHEDULE` or per root in the
  config file, and run only one scan at a time. `ROOTED_SCAN_INTERVAL_SECONDS` is deprecated, and no
  longer scans again on every restart.
- Cancel a running scan with `POST /api/scans/{id}/cancel`. Stopping the server cancels scans too.
- Name roots and give each its own rules in a TOML file set by `ROOTED_CONFIG`.
- Refuse roots that would count each other's files. A root that is missing at startup no longer
  stops the others.
- Add optional sign-in with a shared password or an OpenID Connect provider. See `docs/sign-in.md`.
- Refuse requests from other sites that would change something. A proxy must pass on the `Host`
  header.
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
- Replace the overview, treemap and path detail pages with one screen: a treemap that shows two
  levels of folders at once. Old links still work.
- Add a Growth view that shows what changed between any two scans, with a list of the biggest
  changes.
- Show live progress while a scan runs, with an estimated percentage after the first scan and a
  button to stop it.
- Leave out snapshot folders by default, configurable with `ROOTED_SCAN_EXCLUDE`.
- **Start a new database.** Scans made by 0.1.0 are not converted. On first start the old file is
  renamed, from `rooted.db` to `rooted.old.db`, and can be deleted when you no longer need it.
- Add `GET /api/tree`, which returns two levels of a folder at once and can compare two scans.
- Add `GET /api/changes`, which names the files and folders responsible for growth between two
  scans.
- Add `GET /api/history`, which returns the size of any folder over time.
- Store only what changed since the last scan, which makes the database many times smaller. Files
  below 1 MiB are stored as one figure per folder, configurable with `ROOTED_SMALL_FILE_BYTES`.
- Remove old scans: all are kept for 30 days, then one a week for a year. Change this with
  `ROOTED_KEEP_ALL_DAYS` and `ROOTED_KEEP_WEEKLY_DAYS`.
- Stop listing deleted files and folders once a new scan completes.
- Show a first scan's folders while they are still being read.

## [0.1.0] - 2026-03-21

- Add the initial rooted MVP with Axum, SQLite, Vue, and ECharts.
- Add live scan progress with partial subtree persistence and stale-versus-fresh merge logic.
- Add Docker packaging, CI, tests, and OSS release documentation.
