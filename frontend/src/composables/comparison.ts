import type { Scan } from './api';

export interface Choice {
  label: string;
  scan: Scan;
}

const DAY_MS = 86_400_000;

const time = (scan: Scan) => Date.parse(scan.completed_at ?? scan.started_at);

/** Completed scans that `shown` can be compared with, newest first. */
export function comparableScans(scans: Scan[], shown: Scan): Scan[] {
  return scans
    .filter((scan) => scan.status === 'completed' && scan.id !== shown.id)
    .sort((a, b) => time(b) - time(a));
}

function closest(scans: Scan[], shown: Scan, days: number): Scan | undefined {
  const target = time(shown) - days * DAY_MS;
  const distance = (scan: Scan) => Math.abs(time(scan) - target);
  return scans
    .filter((scan) => time(scan) < time(shown))
    .reduce<Scan | undefined>((best, scan) => (best && distance(best) <= distance(scan) ? best : scan), undefined);
}

/** Shortcuts to earlier scans. A period without a scan near it is left out. */
export function shortcuts(scans: Scan[], shown: Scan): Choice[] {
  const last = scans.find((scan) => time(scan) < time(shown));
  const choices: Choice[] = last ? [{ label: 'Last scan', scan: last }] : [];
  for (const days of [7, 30, 90]) {
    const scan = closest(scans, shown, days);
    const age = scan ? (time(shown) - time(scan)) / DAY_MS : 0;
    if (scan && Math.abs(age - days) <= days / 3) choices.push({ label: `About ${days} days ago`, scan });
  }
  return choices;
}

/** The scan from about 30 days ago, or the oldest one if there is less history. */
export function defaultComparison(scans: Scan[], shown: Scan): Scan | undefined {
  return closest(scans, shown, 30) ?? scans[0];
}
