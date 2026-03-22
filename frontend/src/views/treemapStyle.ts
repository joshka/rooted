import type { PathNode } from '../composables/api';

const SECTION_PALETTE = [
  '#9bbf9a',
  '#d7b08f',
  '#9fb8d4',
  '#c2abd6',
  '#d5a1a1',
  '#9cc8c6',
  '#d7c68f',
  '#a8bb91',
] as const;

type TreemapChild = Pick<PathNode, 'freshness' | 'name' | 'path' | 'size_bytes'>;

export function baseSectionColor(index: number): string {
  return SECTION_PALETTE[index % SECTION_PALETTE.length];
}

export function buildTreemapDatum(child: TreemapChild, siblingIndex: number) {
  const itemStyle = {
    color: baseSectionColor(siblingIndex),
    borderColor: 'rgba(18, 71, 59, 0.35)',
    borderWidth: 1,
    opacity: 0.92,
  };

  switch (child.freshness) {
    case 'stale':
      itemStyle.borderColor = 'rgba(54, 64, 73, 0.4)';
      itemStyle.opacity = 0.66;
      break;
    case 'scanning':
      itemStyle.borderColor = 'rgba(127, 87, 0, 0.9)';
      itemStyle.borderWidth = 3;
      Object.assign(itemStyle, { borderType: 'dashed' });
      break;
    case 'unknown':
      itemStyle.borderColor = 'rgba(141, 55, 53, 0.75)';
      itemStyle.borderWidth = 2;
      itemStyle.opacity = 0.72;
      Object.assign(itemStyle, { borderType: 'dotted' });
      break;
    case 'fresh':
      break;
  }

  return {
    name: child.name,
    path: child.path,
    freshness: child.freshness,
    value: child.size_bytes,
    itemStyle,
  };
}
