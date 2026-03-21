import { describe, expect, test } from 'vitest';

import { formatBytes, formatRelativeDelta, freshnessLabel } from './format';

describe('format helpers', () => {
  test('formats bytes with compact units', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1024)).toBe('1.0 KB');
    expect(formatBytes(1024 * 1024 * 5)).toBe('5.0 MB');
  });

  test('formats positive and negative deltas', () => {
    expect(formatRelativeDelta(1024)).toBe('+1.0 KB');
    expect(formatRelativeDelta(-2048)).toBe('-2.0 KB');
  });

  test('exposes user-facing freshness labels', () => {
    expect(freshnessLabel('fresh')).toBe('Fresh');
    expect(freshnessLabel('scanning')).toBe('Scanning');
  });
});

