import { expect, test } from 'vitest';

import type { Scan } from './api';
import { comparableScans, defaultComparison, shortcuts } from './comparison';

function scan(id: number, completed: string, status: Scan['status'] = 'completed'): Scan {
  return {
    id,
    root_path: '/r',
    started_at: completed,
    completed_at: completed,
    status,
    label: null,
    previous_scan_id: null,
    partial_path: null,
    error_message: null,
  };
}

const shown = scan(9, '2026-06-30T00:00:00Z');
const history = [
  shown,
  scan(8, '2026-06-29T00:00:00Z'),
  scan(7, '2026-06-25T00:00:00Z', 'failed'),
  scan(6, '2026-06-22T00:00:00Z'),
  scan(5, '2026-05-30T00:00:00Z'),
];

test('offers completed scans, with shortcuts only where there is one near', () => {
  const scans = comparableScans(history, shown);
  expect(scans.map(({ id }) => id)).toEqual([8, 6, 5]);
  expect(shortcuts(scans, shown).map((choice) => [choice.label, choice.scan.id])).toEqual([
    ['Last scan', 8],
    ['About 7 days ago', 6],
    ['About 30 days ago', 5],
  ]);
});

test('compares with 30 days ago, or the oldest scan', () => {
  expect(defaultComparison(comparableScans(history, shown), shown)?.id).toBe(5);
  expect(defaultComparison(comparableScans(history.slice(0, 4), shown), shown)?.id).toBe(6);
  expect(defaultComparison(comparableScans([shown], shown), shown)).toBeUndefined();
});

test('the oldest scan can still be compared with a later one', () => {
  const oldest = history[4];
  expect(defaultComparison(comparableScans(history, oldest), oldest)?.id).toBe(9);
});
