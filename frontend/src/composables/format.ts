import type { Disk } from './api';

export const UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'];

export function formatBytes(value: number): string {
  let scaled = value;
  let unit = 0;
  // Compare the rounded value, so that 1023.9 KiB is written as 1.0 MiB.
  while (Math.round(scaled) >= 1024 && unit < UNITS.length - 1) {
    scaled /= 1024;
    unit += 1;
  }
  return `${scaled.toFixed(unit > 0 && scaled < 9.95 ? 1 : 0)} ${UNITS[unit]}`;
}

/** A size that is marked as too low if something in it could not be read. */
export function formatSize(value: number, unreadableCount: number): string {
  return unreadableCount > 0 ? `≥ ${formatBytes(value)}` : formatBytes(value);
}

export function formatUnreadable(count: number): string {
  return `${count.toLocaleString('en')} ${count === 1 ? 'item' : 'items'} could not be read`;
}

/** A change in size. The sign is always there, so colour is never the only clue. */
export function formatChange(value: number): string {
  if (value === 0) return 'no change';
  return `${value > 0 ? '+' : '−'}${formatBytes(Math.abs(value))}`;
}

export function formatTime(time: string): string {
  return new Date(time).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

export function formatDate(time: string): string {
  return new Date(time).toLocaleDateString(undefined, { dateStyle: 'medium' });
}

const RELATIVE = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });

export function formatAgo(time: string, now = Date.now()): string {
  const minutes = Math.max(0, Math.round((now - Date.parse(time)) / 60_000));
  if (minutes < 1) return 'just now';
  if (minutes < 60) return RELATIVE.format(-minutes, 'minute');
  const hours = Math.round(minutes / 60);
  if (hours < 24) return RELATIVE.format(-hours, 'hour');
  return RELATIVE.format(-Math.round(hours / 24), 'day');
}

export function formatDisk({ available_bytes, total_bytes, estimate }: Disk): string {
  const space = `Disk: ${formatBytes(available_bytes)} free of ${formatBytes(total_bytes)}`;
  if (!estimate) return space;
  if (estimate.kind === 'over_a_year') return `${space}, full in more than a year`;
  if (estimate.days < 1) return `${space}, full within a day`;
  return `${space}, full in about ${estimate.days} ${estimate.days === 1 ? 'day' : 'days'}`;
}
