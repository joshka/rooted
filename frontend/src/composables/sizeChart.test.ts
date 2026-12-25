import { expect, test } from 'vitest';

import type { HistoryPoint } from './api';
import { axisTicks, closestPoint, runs } from './sizeChart';

const point = (day: number, size: number | null = 1): HistoryPoint => ({
  scan_id: day,
  completed_at: new Date(Date.UTC(2026, 0, day)).toISOString(),
  size_bytes: size,
  unreadable_count: 0,
});
const days = (points: HistoryPoint[]) => runs(points).map((run) => run.map((p) => p.scan_id));

test('the line breaks where the folder did not exist or scans were missed', () => {
  expect(days([point(1), point(2, null), point(3), point(4)])).toEqual([[1], [3, 4]]);
  expect(days([point(1), point(2), point(9), point(10)])).toEqual([[1, 2], [9, 10]]);
  expect(days([])).toEqual([]);
});

test('weekly scans followed by daily ones are not a gap', () => {
  expect(days([point(1), point(8), point(15), point(16), point(17)])).toEqual([[1, 8, 15, 16, 17]]);
  expect(days([point(1), point(20)])).toEqual([[1, 20]]);
});

test('axis steps are round, cover every size and share one unit', () => {
  const GiB = 1024 ** 3;
  const labels = (low: number, high: number) => axisTicks(low, high).map((tick) => tick.label);
  expect(labels(130 * GiB, 290 * GiB)).toEqual(['100 GiB', '200 GiB', '300 GiB']);
  expect(labels(900 * GiB, 1200 * GiB)).toEqual(['0.8 TiB', '1.0 TiB', '1.2 TiB']);
  expect(labels(5 * GiB, 5 * GiB)).toEqual(['5.0 GiB', '5.1 GiB']);
  expect(labels(0, 0)).toEqual(['0 B', '1 B']);
  expect(axisTicks(130 * GiB, 290 * GiB)[0].size).toBe(100 * GiB);
});

test('finds the closest point', () => {
  const [run] = runs([point(1), point(5)]);
  expect(closestPoint(run, Date.UTC(2026, 0, 2))?.scan_id).toBe(1);
  expect(closestPoint(run, Date.UTC(2026, 0, 4))?.scan_id).toBe(5);
  expect(closestPoint([], 0)).toBeUndefined();
});
