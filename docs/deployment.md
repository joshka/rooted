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

[`docker-compose.yml`](../docker-compose.yml) builds the image from this repository. To use the
published image instead, replace `build: .` with `image: ghcr.io/joshka/rooted:latest`, or with a
version such as `:0.2.0` to choose when to upgrade.

It scans `/home` unless you set `ROOTED_SCAN_DIR` or edit the volume. To scan several folders, mount
each one below `/scan`, and list them in `ROOTED_SCAN_ROOTS` if you want to see them separately.

The container can only write to `/data`. Its own filesystem is read-only, it has no Linux
capabilities, and it cannot gain any.

### Which User It Runs As

There are two ways to run it:

- **As a normal user**, which is the default. The container runs as user and group 1000 and sees
  what that user can read. The page lists the folders it cannot read, and marks the sizes that leave
  them out. Set `user: "1001:1001"` to run as someone else.
- **As root, with the scanned folder mounted read-only.** This sees everything. Uncomment `user` and
  `cap_add` in the Compose file. Root in the container normally has a dozen or so capabilities. This
  leaves only `DAC_OVERRIDE`, which skips file permission checks. The `:ro` on the volume still
  stops it from changing anything there.

The `/data` volume has to be writable by whichever user you choose. A new named volume already is
for user 1000 and for root. For any other user, for a folder of your own, or to go back from root to
a normal user, change its owner first:

```sh
docker compose run --rm --user 0:0 --cap-add CHOWN --cap-add DAC_OVERRIDE rooted \
  chown -R 1000:1000 /data
```

### Health Check

`GET /health` answers `{"status":"ok"}` while the server is running. The image uses it as its health
check, through `rooted health`. It shows nothing private, so a proxy or uptime monitor can call it
without signing in.

## Sign-in and Reverse Proxies

Sign-in is off by default. Before letting other machines connect, do one of these:

- set `ROOTED_PASSWORD`, or connect an OpenID Connect provider. See [Sign-in](sign-in.md).
- put rooted behind a reverse proxy that handles login, and do not publish rooted's own port. See
  the [reverse proxy examples](reverse-proxy.md) for Caddy, Traefik and Nginx.

Use HTTPS if people connect from outside your home network, since a password or session sent over
plain HTTP can be read on the way. A reverse proxy such as Caddy can provide it.

A proxy has to pass on the original `Host` header. Caddy and Traefik do by default. Nginx needs
`proxy_set_header Host $http_host;`. rooted compares it with the page's address to refuse changes
requested by other sites, whether or not sign-in is on.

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
- `ROOTED_SMALL_FILE_BYTES`
- `ROOTED_KEEP_ALL_DAYS`
- `ROOTED_KEEP_WEEKLY_DAYS`
- the [sign-in settings](sign-in.md#settings)

## What a Scan Covers

A scan stays on the filesystem that its root is on. If `/home` is a separate disk, scanning `/`
shows it as an empty folder. To include other disks, either:

- add each one to `ROOTED_SCAN_ROOTS`, such as `/scan,/scan/home`, to see them separately, or
- set `ROOTED_CROSS_FILESYSTEMS=true` to count them all under one root. This includes network
  shares.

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

It defaults to the usual snapshot folders, `.snapshot,.snapshots,#snapshot,.zfs`. Setting it
replaces that list, so repeat those names if you still want them left out.

## Scheduled Scans

Each root is scanned daily at 03:00 unless told otherwise, so history builds up without any setup.
`ROOTED_SCHEDULE`, or `schedule` in the config file, takes `hourly`, `daily`, `weekly` (Sundays at
03:00), `off` or a five-field cron expression such as `0 */6 * * *`.

Times are in the zone named by `TZ`, or else the system's, which is UTC in the container. A daily
time that a daylight saving change skips runs just after the gap, and one it repeats runs once.

Only one scan runs at a time, including manual ones; others wait their turn. If the server was off
when a scan was due, it runs at startup when that was less than an hour ago.

`ROOTED_SCAN_INTERVAL_SECONDS` still works for one more release, with a warning.

## How Long Scans Are Kept

Every scan is kept for 30 days, then the first of each week for a year. `ROOTED_KEEP_ALL_DAYS` and
`ROOTED_KEEP_WEEKLY_DAYS` change that. The latest scan is always kept.

Clearing old scans costs detail, not accuracy. In a chart of a folder's size over time, the last 30
days have a point for every scan and anything older has one a week. The points that remain show the
same sizes as before, but a file that came and went between two of them no longer shows.

## Scan Speed

There are two speeds, and both find the same things:

- `normal` reads with several threads and does not pause.
- `gentle` reads with one thread and rests for about as long as it worked, so it slows down by
  itself when the disk is busy. It takes at least twice as long as one thread working flat out. On
  Linux it also runs at low CPU and disk priority, though some I/O schedulers ignore disk priority.

Scheduled scans are `gentle` and manual ones `normal`. Change this with `ROOTED_SCHEDULED_SPEED` and
`ROOTED_MANUAL_SPEED`, or `scheduled_speed` and `manual_speed` for one root in the config file.

On spinning disks, a `normal` scan slows other programs a lot and a `gentle` one much less. We
measured another program reading a large file on a NAS while rooted 0.2.0 scanned the same disks:

| Other program's reads       | No scan  | During `gentle` | During `normal` |
| --------------------------- | -------- | --------------- | --------------- |
| Random 64 KiB, speed        | 3.4 MB/s | 2.6 MB/s        | 1.2 MB/s        |
| Random 64 KiB, mean wait    | 18 ms    | 25 ms           | 52 ms           |
| Random 64 KiB, slowest 5%   | 32 ms    | 48 ms           | 136 ms          |
| Sequential 1 MiB, speed     | 371 MB/s | 352 MB/s        | 108 MB/s        |

The slowest 5% of reads waited at least the time shown. The sequential difference for `gentle` is
within the variation between runs. In exchange, `gentle` scanned about a fifth as many files in the
same time.

These are averages of three runs at each scan speed on one machine, so expect different numbers on
yours. It had three 7200 rpm disks in RAID 5 with btrfs, a two-core CPU and Linux 4.4. Two things
may have made the effect look smaller than it would be elsewhere:

- An SSD cache served part of every scan.
- The `cfq` I/O scheduler obeys the low disk priority that `gentle` asks for. Not all schedulers do.

## Config File

To name roots or give each one its own rules, set `ROOTED_CONFIG` to the path of a TOML file with
one `[[root]]` section per folder:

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

The `id` is what ties a root to its history. Change its `path`, for example after mounting the disk
somewhere else, and the history moves with it at the next start. It is not moved onto a path that
already has history of its own. With `ROOTED_SCAN_ROOTS` the path is the ID, so a changed path
starts a new history.

With either method, a root may not be inside another root that would also count it. A separate disk
mounted inside a root is fine unless the outer root crosses filesystems. A root that is missing at
startup is logged and kept, and the other roots work as usual.

## Notes for Networked Devices

If the machine being inspected is itself the container host, mount the target path read-only. If you
need to inspect a mounted network filesystem, ensure the container can see the same mount path.
