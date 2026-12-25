# Alerts

Set `ROOTED_WEBHOOK_URL`, or `ROOTED_WEBHOOK_URL_FILE`, and rooted posts a message when:

- a disk passes `ROOTED_ALERT_DISK_PERCENT` full, 90 by default
- a folder or file grows by more than `ROOTED_ALERT_GROWTH_BYTES` between scans, 50 GiB by default
- a scan fails

Set `ROOTED_PUBLIC_URL` to include a link to the folder. The webhook address often holds a secret,
so it is only read from the environment or a file, and is never logged or shown.

Each event is sent once. A full disk is reported again only after it has been at least 5 points
below the limit. A message that cannot be delivered is tried four times over a few minutes, then
logged and dropped. Turning alerts on does not report scans that ended before.

To check the settings, send a test message:

```sh
docker compose exec rooted rooted test-alert
```

## JSON Format

This is the default. `version` changes only if a field changes meaning or goes away, and new fields
may be added without changing it.

```json
{
  "version": 1,
  "event": "folder_grew",
  "message": "/scan/media/films grew by 62.0 GiB to 410.3 GiB",
  "root": "/scan",
  "folder": "/scan/media/films",
  "url": "https://rooted.example.com/?root_path=%2Fscan&path=%2Fscan%2Fmedia%2Ffilms",
  "time": "2027-01-05T03:12:44Z"
}
```

`event` is `disk_full`, `folder_grew`, `scan_failed` or `test`. `url` is `null` without
`ROOTED_PUBLIC_URL`. A `test` message has an empty `root` and `folder`. When a disk is full, the
folder is the one that grew most in the last scan, or the root if none did.

## ntfy

For [ntfy](https://ntfy.sh), set the webhook to the topic's address and the format to `ntfy`. The
message is sent as plain text, and tapping the notification opens the link.

```sh
ROOTED_WEBHOOK_URL=https://ntfy.sh/your-hard-to-guess-topic
ROOTED_WEBHOOK_FORMAT=ntfy
```
