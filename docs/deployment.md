# Deployment

## Container Model

Production uses one container:

- backend binary
- built frontend assets
- SQLite database on a writable mounted volume

Recommended mounts:

- `/data` read-write for SQLite
- `/scan` read-only for the target filesystem root

## Docker Compose Example

See [`docker-compose.yml`](../docker-compose.yml).

## Reverse Proxy and External Auth

rooted intentionally omits in-app auth. Put it behind a reverse proxy plus an external auth layer.

Common patterns:

- Nginx or Caddy in front of rooted, with Authelia protecting the route
- Traefik forward auth to oauth2-proxy
- reverse-proxy-native OIDC integration

Do not expose the app directly to the internet without protection.

## Environment Variables

- `ROOTED_DATABASE_PATH`
- `ROOTED_SCAN_ROOTS`
- `ROOTED_BIND_ADDR`
- `ROOTED_STATIC_DIR`
- `ROOTED_SCHEDULE`
- `ROOTED_SCHEDULED_SPEED`
- `ROOTED_MANUAL_SPEED`
- `TZ`
- `ROOTED_CROSS_FILESYSTEMS`
- `ROOTED_SCAN_EXCLUDE`
- `ROOTED_CONFIG`

## What a Scan Covers

A scan stays on the filesystem that its root is on. If `/home` is a separate disk, scanning `/` shows
it as an empty folder. To include other disks, either:

- add each one to `ROOTED_SCAN_ROOTS`, such as `/scan,/scan/home`, to see them separately, or
- set `ROOTED_CROSS_FILESYSTEMS=true` to count them all under one root. This includes network shares.

Btrfs subvolumes on the same disk are always included. ZFS datasets are separate filesystems.

These are never entered, with either setting:

- virtual filesystems such as `/proc`, `/sys`, `/dev` and `tmpfs`, wherever they are mounted
- `overlay` and `squashfs` mounts, whose contents are already counted where they are stored
- mergerfs and Unraid `shfs` pools, whose disks are mounted separately
- mounted Btrfs snapshots, and second mounts of data the scan already covers

Nothing below one of these is reached either. A USB disk at `/run/media/ann/disk` is inside the
`tmpfs` at `/run`, for example. To scan such a disk or a pool, add it to `ROOTED_SCAN_ROOTS`.

`ROOTED_SCAN_EXCLUDE` is a comma-separated list of patterns to leave out:

- A pattern without a slash matches a name anywhere, such as `node_modules` or `*.iso`.
- A pattern with a slash matches the path from the scan root, such as `/var/cache` or
  `home/*/.cache`. Use `**` to match any number of folders.

It defaults to the usual snapshot folders, `.snapshot,.snapshots,#snapshot,.zfs`. Setting it replaces
that list, so repeat those names if you still want them left out.

## Scheduled Scans

Each root is scanned daily at 03:00 unless told otherwise, so history builds up without any setup.
`ROOTED_SCHEDULE`, or `schedule` in the config file, takes `hourly`, `daily`, `weekly` (Sundays at
03:00), `off` or a five-field cron expression such as `0 */6 * * *`.

Times are in the zone named by `TZ`, or else the system's, which is UTC in the container. A daily
time that a daylight saving change skips runs just after the gap, and one it repeats runs once.

Only one scan runs at a time, including manual ones; others wait their turn. If the server was off
when a scan was due, it runs at startup when that was less than an hour ago.

`ROOTED_SCAN_INTERVAL_SECONDS` still works for one more release, with a warning.

## Scan Speed

There are two speeds, and both find the same things:

- `normal` reads with several threads and does not pause.
- `gentle` reads with one thread and rests for about as long as it worked, so it slows down by itself
  when the disk is busy. It takes at least twice as long as one thread working flat out. On Linux it
  also runs at low CPU and disk priority, though some I/O schedulers ignore disk priority.

Scheduled scans are `gentle` and manual ones `normal`. Change this with `ROOTED_SCHEDULED_SPEED` and
`ROOTED_MANUAL_SPEED`, or `scheduled_speed` and `manual_speed` for one root in the config file.

The effect of either speed on another program reading the same spinning disk has not been measured.

## Config File

To name roots or give each one its own rules, set `ROOTED_CONFIG` to the path of a TOML file with one
`[[root]]` section per folder:

```toml
[[root]]
# Required. Letters, digits, `-` and `_`. Keep it when you rename or move the root.
id = "media"
# Shown to people. Defaults to the path.
name = "Media"
# Required. An absolute path, as seen inside the container.
path = "/scan/media"
# Optional. Replaces the default list of snapshot folders.
exclude = [".snapshot", ".snapshots", "#snapshot", ".zfs", "*.part"]
# Optional, false by default.
cross_filesystems = false
# Optional, "daily" by default. See Scheduled Scans.
schedule = "30 4 * * 1-5"
# Optional, "gentle" and "normal" by default. See Scan Speed.
scheduled_speed = "gentle"
manual_speed = "normal"

[[root]]
id = "home"
path = "/scan/home"
```

In a container, mount the file and name it, for example `./rooted.toml:/etc/rooted.toml:ro` with
`ROOTED_CONFIG=/etc/rooted.toml`.

The file replaces `ROOTED_SCAN_ROOTS`, `ROOTED_SCAN_EXCLUDE`, `ROOTED_CROSS_FILESYSTEMS` and
`ROOTED_SCHEDULE`, `ROOTED_SCHEDULED_SPEED` and `ROOTED_MANUAL_SPEED`, so setting one of those (or
`ROOTED_SCAN_INTERVAL_SECONDS`) as well stops startup. A mistake in the file also stops startup,
with a message naming the line.

With either method, a root may not be inside another root that would also count it. A separate disk
mounted inside a root is fine unless the outer root crosses filesystems. A root that is missing at
startup is logged and kept, and the other roots work as usual.

## Notes for Networked Devices

If the machine being inspected is itself the container host, mount the target path read-only. If
you need to inspect a mounted network filesystem, ensure the container can see the same mount path.
