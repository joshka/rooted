# rooted

rooted is a small self-hosted filesystem visualizer that scans one or more configured filesystem
roots, stores point-in-time snapshots in SQLite, and presents a web UI for disk usage, diffs, and
in-progress rescans.

## Quick start

Save this as `compose.yaml`, change `/home` to the folder you want to look at, and run
`docker compose up -d`:

```yaml
services:
  rooted:
    image: ghcr.io/joshka/rooted:latest
    ports:
      - "127.0.0.1:3000:3000"
    volumes:
      - rooted-data:/data
      - /home:/scan:ro
    read_only: true
    tmpfs:
      - /tmp
    cap_drop:
      - ALL
    security_opt:
      - no-new-privileges:true
    restart: unless-stopped

volumes:
  rooted-data:
```

Then open <http://127.0.0.1:3000> and start a scan.

The image is published with each release, and there has not been one yet. Until then, clone this
repository and run `docker compose up --build`, which uses the same settings.

To open it from other machines, set a password with `environment: { ROOTED_PASSWORD: ... }` and change
the port to `"3000:3000"`. You can also [sign in with OIDC](docs/sign-in.md).

rooted runs as a normal user, so it cannot see inside folders that only root can read.
[Deployment](docs/deployment.md#which-user-it-runs-as) explains how to change that.

## Status

This repository contains the first release-quality MVP. The product is intentionally narrow:
single-container deployment, scan-based updates, optional sign-in, and live visibility into partial
results while a scan is still running.

## Screenshots

Screenshots are generated locally with Playwright and published as external GitHub-hosted assets
instead of being committed into the repository.

Use `cd frontend && npm run capture:screenshots` to refresh the current screenshot set under
`.artifacts/playwright/screenshots` before uploading them externally. That command uses the repo
itself as the source material for a curated scan fixture so the README images reflect the actual
rooted project tree without depending on local build artifacts or generated directories.

If you want a treemap of this repository specifically, run
`cd frontend && npm run capture:screenshots` and use the generated `treemap.png`.
Plain `npm run test:e2e` uses the deterministic `alpha` and `beta` fixture directories instead, so
those names appearing in the UI means the repo-backed screenshot flow was not the one being used.

### Overview

![Rooted overview](https://github.com/joshka/rooted/releases/download/readme-assets/overview.png)

### Treemap

![Rooted treemap](https://github.com/joshka/rooted/releases/download/readme-assets/treemap.png)

### Path Detail

![Rooted path detail](https://github.com/joshka/rooted/releases/download/readme-assets/path-detail.png)

### Scans

![Rooted scan history](https://github.com/joshka/rooted/releases/download/readme-assets/scans.png)

## Core Features

- Manual scans with persisted history in SQLite
- Live scan progress with current path and counters
- Partial results while a scan is still running
- Fresh versus stale subtree merging during rescans
- Overview, treemap, path detail, and scan history pages
- Latest-versus-previous comparison via JSON API and UI
- Single-container Docker deployment with the backend serving built frontend assets

## Architecture Summary

- Backend: Rust + Axum
- Persistence: SQLite
- Frontend: Vue + Vite
- Visualization: Apache ECharts treemap
- Deployment: one Docker container, one writable volume for data, one read-only mounted scan root

The backend walks the disk in parallel and measures allocated space, counting hard links once. While
a rescan is running, each top-level folder it has finished replaces the one from the previous scan.
That is how the UI can show partial results without pretending to be a continuous filesystem
watcher. The database stores only what changed between scans.

## Local Development

The repository exposes common development commands through `just`. Run `just` to list the
available recipes.

1. Start the backend:

```bash
just dev-backend
```

1. Start the frontend dev server in another shell:

```bash
cd frontend && npm install
just dev-frontend
```

1. Open `http://127.0.0.1:5173`.

By default the backend scans the current directory and stores SQLite data in `backend/dev-data`.

## Configuration

Key environment variables:

- `ROOTED_DATABASE_PATH`: SQLite file path
- `ROOTED_SCAN_ROOTS`: comma-separated allowed scan roots
- `ROOTED_CONFIG`: a TOML file with a section per root, in place of the scan settings below. See
  [deployment](docs/deployment.md#config-file)
- `ROOTED_BIND_ADDR`: HTTP bind address
- `ROOTED_STATIC_DIR`: built frontend asset directory
- `ROOTED_SCHEDULE`: `daily` (the default, at 03:00), `hourly`, `weekly`, `off` or a cron expression
- `ROOTED_SCHEDULED_SPEED`, `ROOTED_MANUAL_SPEED`: `gentle` (the scheduled default) or `normal` (the
  manual default)
- `TZ`: time zone for schedules, such as `Europe/Oslo`
- `ROOTED_CROSS_FILESYSTEMS`: set to `true` to also scan other disks and network shares mounted below
  a root
- `ROOTED_SCAN_EXCLUDE`: comma-separated names or patterns to leave out, by default the usual snapshot
  folders
- `ROOTED_SMALL_FILE_BYTES`: files below this size are stored as one figure per folder, by default
  1 MiB
- `ROOTED_KEEP_ALL_DAYS`, `ROOTED_KEEP_WEEKLY_DAYS`: how long every scan is kept, by default 30 days,
  and how long one a week is kept, by default 365

See [`docs/deployment.md`](docs/deployment.md) for deployment details.

## Sign-in

Sign-in is off until you set `ROOTED_PASSWORD` or connect an OpenID Connect provider, such as Authelia
or Keycloak. See [Sign-in](docs/sign-in.md). A reverse proxy that handles login works too.

Do not expose rooted to the internet without one of these. File names are private, and rooted shows
them to anyone who can reach it.

## MVP Caveats

- The scanner runs in-process and does not support cancellation yet.
- Partial results appear one top-level folder at a time, not file by file.
- A scan stays on its root's filesystem unless `ROOTED_CROSS_FILESYSTEMS` is set.
- Non-fatal scan errors are recorded and shown, but there is no separate remediation workflow.
- The UI is desktop-first and intentionally utilitarian.

## Documentation

- [Product](docs/product.md)
- [Architecture](docs/architecture.md)
- [API](docs/api.md)
- [Development](docs/development.md)
- [Deployment](docs/deployment.md)
- [Sign-in](docs/sign-in.md)
- [Reverse proxy examples](docs/reverse-proxy.md)
- [Release](docs/release.md)
- [Engineering Guidelines](docs/engineering-guidelines.md)

## Roadmap

1. **Trustworthy core:** a faster, accurate scanner, compact history, a nested treemap and a published
   container image.
1. **Worth choosing:** growth between scans, size over time, schedules and alerts.
1. **Rounded out:** search, clearer errors, several roots and metrics.

See the [roadmap](https://github.com/joshka/rooted/issues/1) for the full list, with a spec for
each item.
