import type { Scan, Status } from './api';
import { formatAgo, formatBytes, formatDuration, formatWhen } from './format';

/** What the treemap is showing, in a few words. */
export function statusText(
  status: Status | null,
  scan: Scan | null,
  now = Date.now(),
  nextScanAt: string | null = null,
): string {
  if (status?.running_scan) {
    return status.estimated_percent === null ? 'Scanning' : `Scanning, ${status.estimated_percent}%`;
  }
  if (status?.queued) return 'Waiting for another scan to finish';
  const next = nextScanAt ? `. Next scan ${formatWhen(nextScanAt, now)}` : '';
  if (!scan?.completed_at) return `Not scanned yet${next}`;
  const took = formatDuration(scan.started_at, scan.completed_at);
  return `Updated ${formatAgo(scan.completed_at, now)}, took ${took}${next}`;
}

/** More about a scan that is running or went wrong, or null if there is nothing to say. */
export function statusDetail(status: Status | null): string | null {
  if (status?.running_scan) {
    const { progress } = status;
    if (!progress) return null;
    const items = (progress.files_processed + progress.dirs_processed).toLocaleString('en');
    const reading = progress.current_path ? `, reading ${progress.current_path}` : '';
    return `${items} items, ${formatBytes(progress.bytes_observed)} so far${reading}`;
  }
  const failed = status?.failed_scan;
  if (!failed) return null;
  if (failed.status === 'abandoned') return 'The last scan was interrupted';
  return failed.error_message ? `The last scan failed: ${failed.error_message}` : 'The last scan failed';
}

/** What a screen reader should say about a change, or null for the many that do not matter. */
export function announcement(before: Status | null, after: Status | null): string | null {
  if (!before || !after || before.root_path !== after.root_path) return null;
  const [was, is] = [before.running_scan?.id, after.running_scan?.id];
  if (is !== undefined) return was === is ? null : 'Scan started';
  // Compare results as well, because a short scan can end before it is seen running.
  if (after.completed_scan?.id !== before.completed_scan?.id) return 'Scan finished';
  const rescan = after.last_rescan;
  if (rescan?.status === 'completed' && rescan.id !== before.last_rescan?.id) return 'Scan finished';
  if (after.failed_scan && after.failed_scan.id !== before.failed_scan?.id) return 'Scan failed';
  return was === undefined ? null : 'Scan stopped';
}

/** Say that what is on screen includes something read since the last full scan, or null. */
export function rescanText(
  rescans: Array<{ path: string; completed_at: string }>,
  folder: string,
  now = Date.now(),
): string | null {
  const isInside = (path: string, parent: string) =>
    path === parent || path.startsWith(parent.endsWith('/') ? parent : `${parent}/`);
  const newest = rescans.filter((rescan) => isInside(folder, rescan.path)).at(-1);
  if (newest) return `This folder is newer than the rest, rescanned ${formatAgo(newest.completed_at, now)}`;
  const within = rescans.filter((rescan) => isInside(rescan.path, folder)).at(-1);
  return within ? `Part of this was rescanned ${formatAgo(within.completed_at, now)}` : null;
}
