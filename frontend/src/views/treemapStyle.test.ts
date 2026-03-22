import { describe, expect, test } from 'vitest';

import { baseSectionColor, buildTreemapDatum } from './treemapStyle';

describe('treemap style helpers', () => {
  test('assigns distinct base colors to adjacent sibling slots', () => {
    expect(baseSectionColor(0)).not.toBe(baseSectionColor(1));
    expect(baseSectionColor(1)).not.toBe(baseSectionColor(2));
  });

  test('keeps freshness as a secondary visual treatment', () => {
    const fresh = buildTreemapDatum(
      { name: 'alpha', path: '/alpha', freshness: 'fresh', size_bytes: 10 },
      0,
    );
    const stale = buildTreemapDatum(
      { name: 'beta', path: '/beta', freshness: 'stale', size_bytes: 10 },
      0,
    );
    const scanning = buildTreemapDatum(
      { name: 'gamma', path: '/gamma', freshness: 'scanning', size_bytes: 10 },
      0,
    );

    expect(fresh.itemStyle.color).toBe(stale.itemStyle.color);
    expect(stale.itemStyle.opacity).toBeLessThan(fresh.itemStyle.opacity ?? 1);
    expect(scanning.itemStyle.borderWidth).toBeGreaterThan(fresh.itemStyle.borderWidth ?? 0);
    expect(scanning.itemStyle).toMatchObject({ borderType: 'dashed' });
  });
});
