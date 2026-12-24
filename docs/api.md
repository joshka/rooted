# API

The rooted API is JSON-only and intentionally small.

## `GET /api/scans`

Query parameters:

- `root_path` optional configured root

Returns:

- configured roots, as paths in `configured_roots` and with `id`, `name` and `path` in `roots`
- scan list ordered by newest first

## `POST /api/scans/run`

Body:

```json
{
  "root_path": "/scan",
  "label": "manual scan"
}
```

Starts a new scan if no scan is already running for that root.

## `GET /api/scans/:id/progress`

Returns the effective scan context, including:

- the current running scan
- the previous completed scan
- the live `scan_progress` row
- recent `scan_issue` rows

## Sizes

Every file and folder has two sizes:

- `size_bytes`: allocated disk space, which is what a full disk is made of
- `apparent_size_bytes`: the length of the contents, as `ls -l` shows

A file with several hard links is counted once, under the name that sorts first. Its other names have
a size and `file_count` of 0.

`entry_type` is `root`, `directory`, `file`, `symlink` or `other` (a socket, pipe or device).

## `GET /api/overview`

Query parameters:

- `root_path` optional configured root
- `scan_id` optional specific scan

Returns the merged summary for the root path and its direct children.

## `GET /api/path`

Query parameters:

- `root_path` optional configured root
- `scan_id` optional specific scan
- `path` optional target path, defaulting to the root

Returns breadcrumbs, merged summary data, and merged direct children.

## `GET /api/treemap`

Same query parameters as `/api/path`.

Returns the merged summary plus direct children sized for the treemap page. The frontend drills
down by issuing another request for the chosen child path instead of fetching the entire tree.

## `GET /api/diff`

Query parameters:

- `from_scan` required
- `to_scan` required
- `path` required

Returns:

- aggregate diff summary for the selected path
- direct child diffs

## Freshness Semantics

- `fresh`: row exists in the current scan
- `stale`: current scan does not have the row yet, so the previous completed scan is used
- `scanning`: the active progress path is inside this subtree
- `unknown`: neither the current nor previous scan has data for the path
