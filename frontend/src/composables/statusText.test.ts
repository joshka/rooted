import { expect, test } from 'vitest';

import type { Scan, Status } from './api';
import { announcement, statusDetail, statusText, rescanText } from './statusText';

const scan = (id: number, status: Scan['status'], error: string | null = null): Scan => ({
  id,
  root_path: '/r',
  started_at: '2026-01-10T08:00:00Z',
  completed_at: status === 'running' ? null : '2026-01-10T09:00:00Z',
  status,
  label: null,
  previous_scan_id: null,
  partial_path: null,
  error_message: error,
});
const idle: Status = {
  root_path: '/r',
  running_scan: null,
  progress: null,
  estimated_percent: null,
  queued: false,
  completed_scan: scan(1, 'completed'),
  failed_scan: null,
  last_rescan: null,
};
const running: Status = {
  ...idle,
  running_scan: scan(2, 'running'),
  estimated_percent: 40,
  progress: {
    scan_id: 2,
    current_path: '/r/a',
    files_processed: 1200,
    dirs_processed: 34,
    bytes_observed: 2048,
    updated_at: '2026-01-10T12:00:00Z',
  },
};
const failed: Status = { ...idle, failed_scan: scan(2, 'failed', 'disk went away') };
const now = Date.parse('2026-01-10T12:00:00Z');

test('says what is on screen', () => {
  expect(statusText(idle, idle.completed_scan, now)).toBe('Updated 3 hours ago, took 1 h');
  expect(statusText(running, idle.completed_scan, now)).toBe('Scanning, 40%');
  expect(statusText({ ...running, estimated_percent: null }, null, now)).toBe('Scanning');
  expect(statusText({ ...idle, queued: true }, null, now)).toBe('Waiting for another scan to finish');
  expect(statusText(null, null, now)).toBe('Not scanned yet');
});

test('explains progress and failures', () => {
  expect(statusDetail(idle)).toBeNull();
  expect(statusDetail(running)).toBe('1,234 items, 2.0 KiB so far, reading /r/a');
  expect(statusDetail(failed)).toBe('The last scan failed: disk went away');
});

test('announces only the start and end of a scan', () => {
  const later = { ...running, estimated_percent: 41 };
  expect(announcement(null, running)).toBeNull();
  expect(announcement(running, later)).toBeNull();
  expect(announcement(idle, running)).toBe('Scan started');
  expect(announcement(running, { ...idle, completed_scan: scan(2, 'completed') })).toBe('Scan finished');
  expect(announcement(idle, { ...idle, completed_scan: scan(2, 'completed') })).toBe('Scan finished');
  expect(announcement(idle, idle)).toBeNull();
  expect(announcement(running, failed)).toBe('Scan failed');
  expect(announcement(running, idle)).toBe('Scan stopped');
});

test('a rescan is described for the folder itself, for part of it, or not at all', () => {
  const rescans = [{ path: '/scan/films', completed_at: '2027-01-01T00:00:00Z' }];
  const now = Date.parse('2027-01-01T02:00:00Z');
  expect(rescanText(rescans, '/scan/films/old', now)).toMatch(/^This folder is newer/);
  expect(rescanText(rescans, '/scan', now)).toMatch(/^Part of this/);
  expect(rescanText(rescans, '/scan/films-2', now)).toBeNull();
});

test('an idle root says how long the last scan took and when the next is due', () => {
  const now = new Date(2027, 0, 1, 12).getTime();
  const next = new Date(2027, 0, 2, 3).toISOString();
  expect(statusText(idle, scan(1, 'completed'), now, next)).toMatch(
    /, took 1 h\. Next scan tomorrow at 03:00$/,
  );
});
