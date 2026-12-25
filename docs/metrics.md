# Metrics

Set `ROOTED_METRICS=true` to serve [Prometheus](https://prometheus.io) metrics at `GET /metrics`.
They are off by default, because the names of your roots can say something about the server.

Set `ROOTED_METRICS_TOKEN`, or `ROOTED_METRICS_TOKEN_FILE`, to require
`Authorization: Bearer <token>`. It is separate from sign-in, and required when sign-in is on.

```yaml
scrape_configs:
  - job_name: rooted
    authorization:
      credentials_file: /etc/prometheus/rooted-token
    static_configs:
      - targets: ["rooted:3000"]
```

## What Is Reported

All are gauges with one label, `root`, which is the root's ID: its path, unless the config file
gives it another. Figures are what rooted has stored, so asking never starts a scan. These names are
stable, and will not change without a note in the changelog.

| Name                                 | Meaning                                                |
| ------------------------------------ | ------------------------------------------------------ |
| `rooted_disk_size_bytes`             | Size of the disk holding the root                      |
| `rooted_disk_used_bytes`             | Space used on that disk                                |
| `rooted_disk_available_bytes`        | Space an ordinary user can still write                 |
| `rooted_scanned_size_bytes`          | Allocated size found by the last completed scan        |
| `rooted_scanned_files`               | Files found by the last completed scan                 |
| `rooted_unreadable_paths`            | Problems reading paths in the last completed full scan |
| `rooted_last_scan_timestamp_seconds` | When the last scan ended                               |
| `rooted_last_scan_duration_seconds`  | How long the last scan took                            |
| `rooted_last_scan_success`           | 1 if the last scan to end completed, otherwise 0       |

The last scan figures are about full scans, not rescans of one folder. Roots on one disk each report
that disk, so do not add the disk figures together. A figure that is not known yet is left out. The
disk figures are measured every 15 minutes.

## Example Alerts

```yaml
groups:
  - name: rooted
    rules:
      - alert: RootedDiskNearlyFull
        expr: |
          rooted_disk_available_bytes
            / (rooted_disk_used_bytes + rooted_disk_available_bytes) < 0.1
        for: 30m
        annotations:
          summary: "Less than 10% free on the disk of {{ $labels.root }}"
      - alert: RootedScanOverdue
        expr: time() - rooted_last_scan_timestamp_seconds > 2 * 86400
        for: 1h
        annotations:
          summary: "{{ $labels.root }} has not been scanned for two days"
```
