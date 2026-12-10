# Roadmap

rooted should be the obvious thing to run when you want to know what is filling a server's disk: one
container, correct numbers, a treemap that is pleasant to use, and a clear answer to "what grew, and
since when?".

Each item links to an issue with its full spec. Items are listed in the order they should be built.
The [milestones](https://github.com/joshka/rooted/milestones) track progress.

## 1. Trustworthy core

Get the numbers right and make it easy to try.

1. [New scanner](https://github.com/joshka/rooted/issues/38): parallel, with correct disk usage, and
   stays on one filesystem.
1. [Compact storage](https://github.com/joshka/rooted/issues/39): batched writes, small history, and
   automatic removal of old scans.
1. [Scan cancellation](https://github.com/joshka/rooted/issues/4).
1. [Nested treemap](https://github.com/joshka/rooted/issues/40): one simple main screen. This also
   removes the [large chart bundle](https://github.com/joshka/rooted/issues/9).
1. [Live progress](https://github.com/joshka/rooted/issues/7): the page updates itself during a scan.
1. [Published container image](https://github.com/joshka/rooted/issues/1) and automated releases.

## 2. Worth choosing

Do what an always-on server tool can do and a desktop one cannot.

1. [Growth view](https://github.com/joshka/rooted/issues/3): what changed between any two scans.
1. [Size over time](https://github.com/joshka/rooted/issues/6) for any folder.
1. [Schedules](https://github.com/joshka/rooted/issues/11) for each root.
1. [Gentle scanning](https://github.com/joshka/rooted/issues/41) for NAS and busy disks.
1. [Disk capacity](https://github.com/joshka/rooted/issues/42), with an estimate of when it fills up.
1. [Alerts](https://github.com/joshka/rooted/issues/43) for full disks and sudden growth.

One decision is open: whether to add an
[optional password](https://github.com/joshka/rooted/issues/44). Built-in login is currently out of
scope in [Product](product.md).

## 3. Rounded out

1. [Search and largest files](https://github.com/joshka/rooted/issues/45).
1. [Clearer scan errors](https://github.com/joshka/rooted/issues/10).
1. [Several scan roots](https://github.com/joshka/rooted/issues/8), with a config file.
1. [Rescan one folder](https://github.com/joshka/rooted/issues/46).
1. [Hints about reclaimable space](https://github.com/joshka/rooted/issues/47).
1. [Reverse proxy examples](https://github.com/joshka/rooted/issues/2).
1. [Prometheus metrics](https://github.com/joshka/rooted/issues/48).

## Not planned

- **Deleting or moving files.** Being read-only makes rooted safe to point at a whole server.
- **Finding duplicates.** It means reading file contents, which is slow and much more intrusive.
- **Watching for changes continuously.** Scheduled scans answer the same questions at far lower cost.
- **Automated clean-up**, including by AI.
- **User accounts and roles.** Use a reverse proxy for that.
- **Managing many servers from one place.**
