import { describe, expect, test } from 'vitest';

import { formatAgo, formatBytes, formatChange } from './format';

describe('format helpers', () => {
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
