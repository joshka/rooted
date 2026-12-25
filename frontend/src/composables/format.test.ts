import { describe, expect, test } from 'vitest';

import { formatAgo, formatBytes, formatChange, formatDisk, formatSize, formatUnreadable } from './format';

describe('format helpers', () => {
  test('never shows a size as exact when something is missing', () => {
    expect(formatSize(1024, 0)).toBe('1.0 KiB');
    expect(formatSize(1024, 3)).toBe('≥ 1.0 KiB');
    expect(formatUnreadable(1)).toBe('1 item could not be read');
    expect(formatUnreadable(12_000)).toBe('12,000 items could not be read');
  });

  test('formats bytes with compact units', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1024)).toBe('1.0 KiB');
    expect(formatBytes(1024 * 1024 * 5)).toBe('5.0 MiB');
    expect(formatBytes(1024 * 1024 - 1)).toBe('1.0 MiB');
    expect(formatBytes(1024 * 9.99)).toBe('10 KiB');
  });

  test('formats changes with their sign', () => {
    expect(formatChange(2048)).toBe('+2.0 KiB');
    expect(formatChange(-2048)).toBe('−2.0 KiB');
    expect(formatChange(0)).toBe('no change');
  });

  test('formats how long ago something happened', () => {
    const now = Date.parse('2026-01-10T12:00:00Z');
    expect(formatAgo('2026-01-10T11:59:50Z', now)).toBe('just now');
    expect(formatAgo('2026-01-10T09:00:00Z', now)).toBe('3 hours ago');
    expect(formatAgo('2026-01-07T12:00:00Z', now)).toBe('3 days ago');
  });
});

describe('formatDisk', () => {
  const GiB = 1024 ** 3;
  const disk = {
    roots: ['/scan'],
    total_bytes: 1000 * GiB,
    used_bytes: 900 * GiB,
    available_bytes: 100 * GiB,
    sampled_at: '2027-01-01T00:00:00Z',
  };

  test('says only what is known', () => {
    const space = 'Disk: 100 GiB free of 1000 GiB';
    expect(formatDisk({ ...disk, estimate: null })).toBe(space);
    expect(formatDisk({ ...disk, estimate: { kind: 'days', days: 26 } })).toBe(`${space}, full in about 26 days`);
    expect(formatDisk({ ...disk, estimate: { kind: 'over_a_year' } })).toBe(`${space}, full in more than a year`);
  });
});
