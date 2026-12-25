# rooted

[![CI](https://github.com/joshka/rooted/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/joshka/rooted/actions/workflows/ci.yml)

rooted shows what is using the space on your server or NAS, and what has grown since last week. It
scans the folders you choose on a schedule, keeps the history in SQLite, and runs as one small
container that can only read your files.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://github.com/joshka/rooted/releases/download/readme-assets/treemap-dark.png">
  <img alt="A treemap of a server: media, backups, docker, photos, home and downloads, with the folders inside each" src="https://github.com/joshka/rooted/releases/download/readme-assets/treemap-light.png">
</picture>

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

Images are published for amd64 and arm64. To build it yourself instead, clone this repository and
run `docker compose up --build`.

To open it from other machines, set a password with `environment: { ROOTED_PASSWORD: ... }` and
change the port to `"3000:3000"`. You can also [sign in with OIDC](docs/sign-in.md).

rooted runs as a normal user, so it cannot see inside folders that only root can read.
[Deployment](docs/deployment.md#which-user-it-runs-as) explains how to change that.

## What Has Grown

Growth compares any two scans. Orange folders grew and green ones shrank.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://github.com/joshka/rooted/releases/download/readme-assets/growth-dark.png">
  <img alt="The same server in the Growth view, with the backups of postgres up 19 GiB and a list of the biggest changes" src="https://github.com/joshka/rooted/releases/download/readme-assets/growth-light.png">
</picture>

## Core Features

- A treemap that shows two levels of folders at once, and works on a phone
- Growth between any two scans, and the size of any folder over time
- Search, a list of the largest files, and hints about space that is probably safe to clear
- Scheduled scans that go easy on the disk, with live progress and a button to stop
- Real disk usage: allocated space, with hard links counted once
- Free space, with an estimate of when the disk will be full
- [Alerts](docs/alerts.md) by webhook, and [Prometheus metrics](docs/metrics.md)
- Several folders or disks, each with its own rules
- Optional [sign-in](docs/sign-in.md) with a password or an OpenID Connect provider

rooted never changes or deletes your files.

## Architecture Summary

- Backend: Rust + Axum
- Persistence: SQLite
- Frontend: Vue + Vite
- Visualization: a small treemap layout drawn with ordinary HTML buttons
- Deployment: one Docker container, one writable volume for data, one read-only mounted scan root

The backend walks the disk in parallel and measures allocated space, counting hard links once. While
a rescan is running, each top-level folder it has finished replaces the one from the previous scan.
That is how the UI can show partial results without pretending to be a continuous filesystem
watcher. The database stores only what changed between scans.

## Local Development

With [mise](https://mise.jdx.dev) installed, `mise trust && mise install` gets the tools and
`mise tasks` lists the tasks. See [Development](docs/development.md).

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
- `ROOTED_CROSS_FILESYSTEMS`: set to `true` to also scan other disks and network shares mounted
  below a root
- `ROOTED_SCAN_EXCLUDE`: comma-separated names or patterns to leave out, by default the usual
  snapshot folders
- `ROOTED_SMALL_FILE_BYTES`: files below this size are stored as one figure per folder, by default 1
  MiB
- `ROOTED_KEEP_ALL_DAYS`, `ROOTED_KEEP_WEEKLY_DAYS`: how long every scan is kept, by default 30
  days, and how long one a week is kept, by default 365

See [`docs/deployment.md`](docs/deployment.md) for deployment details.

## Sign-in

Sign-in is off until you set `ROOTED_PASSWORD` or connect an OpenID Connect provider, such as
Authelia or Keycloak. See [Sign-in](docs/sign-in.md). A reverse proxy that handles login works too.

Do not expose rooted to the internet without one of these. File names are private, and rooted shows
them to anyone who can reach it.

## Limits

- While a scan runs, results appear one top-level folder at a time, not file by file.
- A scan stays on its root's filesystem unless `ROOTED_CROSS_FILESYSTEMS` is set.
- Changes between scans are not seen until the next one.
- rooted is young. Its database format may still change between versions.

## Documentation

- [Product](docs/product.md)
- [Architecture](docs/architecture.md)
- [API](docs/api.md)
- [Development](docs/development.md)
- [Deployment](docs/deployment.md)
- [Sign-in](docs/sign-in.md)
- [Reverse proxy examples](docs/reverse-proxy.md)
- [Alerts](docs/alerts.md)
- [Metrics](docs/metrics.md)
- [Release](docs/release.md)

## Roadmap

See the [roadmap](https://github.com/joshka/rooted/issues/1) for what is planned.
