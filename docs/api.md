# API

The rooted API is JSON-only and intentionally small.

When [sign-in](sign-in.md) is on, every request below except `GET /health` needs a session cookie,
and otherwise gets `401`. Requests other than `GET` that a browser sends from another site get
`403`.

## `GET /health`

Returns `{"status":"ok"}` while the server is running.

## `GET /api/scans`

Query parameters:

- `root_path` configured root, optional only when there is one

Returns:

- configured roots, as paths in `configured_roots` and in more detail in `roots`: `id`, `name`,
  `path`, `last_scan` (the last completed one), `next_scan_at` and `queued`
- scan list ordered by newest first

## `POST /api/scans/run`

Body:

```json
{
  "root_path": "/scan",
  "label": "manual scan"
}
```

Starts a scan and returns `{"scan": ..., "queued": false}`. Only one scan runs at a time, so while
another root is being scanned it returns `{"scan": null, "queued": true}` and starts later. Returns
`409` if the root is already being scanned or waiting.

### Rescanning one folder

Add `"path": "/scan/media/films"` to read only that folder. It must be inside the root, with no `..`
or symlinks on the way, and the root must have been scanned before (`409` if not). It waits its turn
and can be cancelled like any scan. A path equal to the root is an ordinary scan.

When it finishes, the current view shows the folder as it is now, and the folders above it change by
as much as it did. A deleted folder is shown as removed. `/api/tree` lists the folders that are
newer than its `scan` in `rescans`.

A rescan is not a point in the history. It is left out of the scan list except while it runs, it
cannot be compared, and earlier scans read as before. The next full scan replaces it.

A file with hard links both inside and outside the folder may be counted in both places until the
next full scan.

## `POST /api/scans/:id/cancel`

Asks a running scan to stop. Returns `202` with the scan, `404` if there is no such scan, or `409`
if it is no longer running. Asking again while it is stopping is harmless.

The scan's status becomes `cancelled` once it has stopped, usually within two seconds on a local
disk. A system call that is stuck on a network mount has to return first, which may take much
longer. What the scan found is thrown away, so the last completed scan stays on screen and
comparisons never include a cancelled one. Scanning again starts from the beginning.

Stopping the server with `SIGTERM` or Ctrl-C cancels running scans the same way. A scan cut off by a
crash is marked `abandoned` at the next start.

## `GET /api/scans/:id/progress`

Returns the effective scan context, including:

- the current running scan
- the previous completed scan
- live counters while the scan is running
- the latest 20 paths that could not be read, in `issues`

## `GET /api/status`

Query parameters:

- `root_path` configured root, optional only when there is one

Returns what is happening to the root right now:

- `running_scan` and its live counters in `progress`, or null
- `estimated_percent`: how much of the running scan is done, from 0 to 99, judging by the number of
  files in the previous one. It is null on a first scan.
- `queued`: whether a scan of this root is waiting for another root's scan to finish
- `completed_scan`: the newest scan that completed
- `failed_scan`: the newest scan that ended, if it failed or was interrupted

## `GET /api/events`

Takes the same parameter and sends the same status as
[server-sent events](https://developer.mozilla.org/en-US/docs/Web/API/Server-sent_events): once when
connected, then when it changes, at most twice a second. An unchanged status is sent again every 10
seconds, so a proxy needs an idle timeout longer than that, and must not buffer the response.

## Sizes

Every file and folder has two sizes:

- `size_bytes`: allocated disk space, which is what a full disk is made of
- `apparent_size_bytes`: the length of the contents, as `ls -l` shows

A file with several hard links is counted once, under the name that sorts first. Its other names
have a size and `file_count` of 0.

`entry_type` is `root`, `directory`, `file`, `symlink` or `other` (a socket, pipe or device).

Files below 1 MiB are not listed one by one. Wherever `children` are returned, `small_files` covers
the rest of the folder with a `count`, `size_bytes`, `apparent_size_bytes` and `file_count`, so the
two add up to the folder's total. Asking for such a file by its path returns an empty result.

`unreadable_count` is how many files and folders at or below a path could not be read. If it is not
0, the sizes are too low. See [`GET /api/issues`](#get-apiissues).

## `GET /api/overview`

Query parameters:

- `root_path` configured root, optional only when there is one
- `scan_id` optional specific scan

Returns the merged summary for the root path and its direct children.

## `GET /api/path`

Query parameters:

- `root_path` configured root, optional only when there is one
- `scan_id` optional specific scan
- `path` optional target path, defaulting to the root

Returns breadcrumbs, merged summary data, and merged direct children.

## `GET /api/tree`

Query parameters:

- `root_path` configured root, optional only when there is one
- `path` optional target path, defaulting to the root
- `scan_id` optional specific scan, defaulting to the present
- `compare_scan_id` optional completed scan of the same root, before or after the one shown
- `from` optional number of the largest children to skip, to list the ones after them

Returns a folder with two levels of children in `node`:

- `children` holds the largest, up to 40 and then 20 for each of those.
- `other` covers the rest as one `count` and size, including files too small to be listed. It is
  null if there is nothing else. `children` and `other` add up to the folder, unless `from` skipped
  some. Skipped children are in neither.
- `previous_size_bytes` is the size in the compared scan, or 0 for something that did not exist
  then. It is null when not comparing. Deleted items count towards the previous size of `other`.

`scan` is the completed scan being shown, and `running_scan` the one in progress, if any. Both are
null for a root that has never been scanned, and `node` is then empty. An unknown path or scan is a
404.

## `GET /api/changes`

Takes the same query parameters as `/api/tree`. Without `compare_scan_id` it compares with the
completed scan before.

Returns `scan`, `compare_scan`, the path's `size_bytes` and `previous_size_bytes`, and up to 50
`changes`, largest first, each with its own two sizes. A size of 0 means it did not exist in that
scan.

Each change names the folder responsible rather than every folder above it. Starting from the path,
a folder is replaced by its contents while one thing inside accounts for more than half of what
changed there, or while growth and shrinkage inside largely cancel out. A new or deleted folder is
named as a whole. Changes never overlap, and a moved folder is one deletion and one addition. They
need not add up to the total: changes to small files next to a larger change are left out.

It is a 404 if there is no scan to compare with or the path is in neither.

## `GET /api/issues`

Query parameters:

- `root_path` optional configured root
- `path` optional folder, defaulting to the root
- `scan_id` optional specific scan, defaulting to the present
- `cause` optional cause to list
- `from` optional number of issues to skip

Returns what could not be read at or below a path:

- `unreadable_count`: how many files and folders are missing from the path's size
- `causes`: a `count` for each `cause`
- `issues`: up to 100, sorted by path, each with a `path`, `cause` and `message`
- `listed_count`: how many issues there are to page through with `from`

The causes are `permission_denied`, `read_error` (the disk or network failed), `other` and
`disappeared`. The last is for things deleted during the scan. That is normal, and
`unreadable_count` leaves it out.

Everything is counted, but only the first 1,000 paths of a scan are stored. Below the root, `causes`
covers only those. A folder that cannot be entered is listed once, without what is inside it.

## `GET /api/history`

Query parameters:

- `root_path` configured root, optional only when there is one
- `path` optional target path, defaulting to the root
- `range` `30d` (the default), `90d` or `1y`

Returns `points`, oldest first, each with a `scan_id`, `completed_at` and `size_bytes`. The size is
the one shown when that scan is opened, and null if the path did not exist then. Only completed
scans are points, so a missed scan is a longer time between two of them.

There are at most 400 points. When there are more scans, the lowest, the highest and any gap are
kept from each stretch of time. Scans older than 30 days are thinned out to one a week by default,
so older parts of the range have less detail, and a spike between two weekly scans is lost. See
`ROOTED_KEEP_ALL_DAYS` and `ROOTED_KEEP_WEEKLY_DAYS` to keep more.

It is a 404 if no kept scan has the path, which includes files that were always too small to be
listed.

## `GET /api/suggestions`

Query parameters:

- `root_path` optional configured root

Returns what the latest scan suggests clearing: up to 200 `suggestions`, largest first, each with a
`path`, `size_bytes`, `level`, `reason` and sometimes a `command` with a `command_note`. No two
overlap, so `usually_safe_bytes` and `check_first_bytes` are real totals. `level` is `usually_safe`
or `check_first`. rooted never deletes anything.

A folder is only suggested by name together with what shows its purpose, such as `target` beside
`Cargo.toml`. Anything under 1 MiB is left out. A folder that would be usually safe is marked to
check first if it holds databases, archives or media. Docker's `overlay2` is never suggested.
Suggestions are worked out when a scan is saved, so there are none for scans from before this
version. Rescanning a folder that was not suggested before does not suggest the folder itself until
the next full scan.

Several rules are adapted from [disktree](https://github.com/tobi/disktree) (MIT).

## `GET /api/search`

Query parameters:

- `root_path` optional configured root
- `path` optional folder to search below, defaulting to the root
- `scan_id` optional completed scan, defaulting to the latest
- `q` optional part of a name, ignoring case. `%`, `_` and quotes are ordinary characters
- `min_size` optional smallest size in bytes
- `extension` optional file name ending, such as `iso`

Returns at most 100 `results`, largest first, and the `total` number of matches. Without `q`, or
with `extension`, only files are listed. `scan` is the scan searched, or null before the first one.

Files smaller than `small_file_bytes` are not stored by name, so they are not found. Bytes in a name
that are not valid UTF-8 are stored as `\u{FFFD}`.

The names of each root's latest scan are kept in memory, roughly 70 MB for a million entries. They
are read at startup and when a scan completes. An unknown path or scan is a 404.

## `GET /api/treemap`

Same query parameters as `/api/path`.

Returns the merged summary plus direct children sized for the treemap page. The frontend drills down
by issuing another request for the chosen child path instead of fetching the entire tree.

## `GET /api/diff`

Query parameters:

- `from_scan` required
- `to_scan` required
- `path` required

Returns:

- aggregate diff summary for the selected path
- direct child diffs, without files too small to be listed

Both scans must be of the same root. They can be in either order.

## `GET /api/disks`

Returns `disks`, one for each filesystem that holds a root. Roots that share a filesystem are listed
together, so that its space is not counted twice.

- `roots`: the configured paths on it
- `total_bytes`, `used_bytes`, `available_bytes`: counted as `df` counts them
- `sampled_at`: when it was measured, which happens every 15 minutes
- `estimate`: `{"kind": "days", "days": 26}`, `{"kind": "over_a_year"}`, or `null` when usage is not
  growing or less than 7 days of history exist

A filesystem that reports no size, or has not been measured in the last hour, is left out.

## Freshness Semantics

- `fresh`: from the scan being shown
- `stale`: from the previous completed scan, because the scan being shown has not finished that
  branch or did not complete
- `scanning`: being read right now, so the figures are old or still growing
- `unknown`: nothing is known about the path
