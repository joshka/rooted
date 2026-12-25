/**
 * Turns a folder into positioned boxes for the treemap.
 *
 * The squarified layout is adapted from disktree (https://github.com/tobi/disktree),
 * Copyright (c) 2026 Tobi Lütke, used under the MIT License. The algorithm is by Bruls, Huizing and
 * van Wijk: keep adding tiles to a row while their shapes get squarer, then start another row.
 */
import type { TreeNode } from '../composables/api';
import { LISTED_AT_ONCE } from '../composables/api';
import { contains } from './path';

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Box {
  /** Identifies the box between layouts, so it can be updated in place. */
  key: string;
  /** `more` stands for everything too small to read. */
  kind: 'folder' | 'item' | 'more';
  name: string;
  /** The item's path, or for `more` the path of the folder its items are in. */
  path: string;
  size: number;
  /** How much it grew, or null when not comparing. */
  change: number | null;
  /** A scan is running and has not reached this yet. */
  isWaiting: boolean;
  /** What a click opens, or null if there is nothing to open. */
  opens: Target | null;
  /** Position inside the parent box. */
  rect: Rect;
  /** Position inside the whole map. */
  mapRect: Rect;
  /** Position among its siblings, used to vary the colour. */
  index: number;
  /** Contents of a folder that is large enough to show them. */
  children: Box[];
}

/** A folder, or the part of it that starts after its first `from` items. */
export interface Target {
  path: string;
  from: number;
}

/** The height of a folder's name band. */
export const BAND_HEIGHT = 28;

/** Items that would be smaller than this are folded into one tile. */
const MIN_READABLE_AREA = 5000;
/** Nothing is drawn smaller than this, so it can still be seen and clicked. */
const MIN_AREA = 600;
/** A folder shorter or narrower than this is drawn as one plain tile. */
const MIN_FOLDER_SIDE = 90;
const FOLDER_GAP = 3;
const TILE_GAP = 1;

export function squarify(sizes: number[], area: Rect): Rect[] {
  let { x, y, w, h } = area;
  const total = sizes.reduce((sum, size) => sum + size, 0);
  if (!(total > 0) || w <= 0 || h <= 0) return sizes.map(() => ({ x, y, w: 0, h: 0 }));
  const areas = sizes.map((size) => (size * w * h) / total);
  const rects: Rect[] = [];
  let start = 0;
  while (start < areas.length) {
    const side = Math.min(w, h);
    const worstShape = (last: number, sum: number) => {
      const depth = sum / side;
      return Math.max(areas[start] / depth ** 2, depth ** 2 / areas[last]);
    };
    let last = start;
    let sum = areas[start];
    while (
      last + 1 < areas.length &&
      worstShape(last + 1, sum + areas[last + 1]) <= worstShape(last, sum)
    ) {
      last += 1;
      sum += areas[last];
    }
    const depth = sum / side;
    let offset = 0;
    for (; start <= last; start += 1) {
      const length = areas[start] / depth;
      rects.push(
        w >= h
          ? { x, y: y + offset, w: depth, h: length }
          : { x: x + offset, y, w: length, h: depth },
      );
      offset += length;
    }
    if (w >= h) {
      x += depth;
      w = Math.max(0, w - depth);
    } else {
      y += depth;
      h = Math.max(0, h - depth);
    }
  }
  return rects;
}

type Item = Omit<Box, 'rect' | 'mapRect' | 'index' | 'children'> & {
  node?: TreeNode;
  /** The size to draw it at. */
  weight: number;
};

/**
 * How much room the "more" tile gets, as a size.
 *
 * It takes at most a quarter of the area, because its real share could crowd out items that would
 * otherwise be readable. Its label still says the real size.
 */
function moreWeight(size: number, shownSize: number): number {
  return shownSize > 0 ? Math.min(size, shownSize / 3) : size;
}

/**
 * The items to draw for a folder, with the ones too small to read folded into one.
 *
 * `from` is how many larger items `node.children` already leaves out.
 */
function itemsToDraw(node: TreeNode, from: number, area: number): Item[] {
  const { children } = node;
  const other = node.other ?? {
    count: 0,
    size_bytes: 0,
    previous_size_bytes: node.previous_size_bytes === null ? null : 0,
  };
  const total = children.reduce((sum, child) => sum + child.size_bytes, other.size_bytes);
  let shown = Math.min(1, children.length);
  let shownSize = 0;
  children.forEach((child, index) => {
    shownSize += child.size_bytes;
    const drawnTotal = shownSize + moreWeight(total - shownSize, shownSize);
    if (child.size_bytes * area >= MIN_READABLE_AREA * drawnTotal) shown = index + 1;
  });
  // Folding a single item would only hide its name.
  if (other.count === 0 && children.length - shown === 1) shown = children.length;

  const items = children.slice(0, shown).map((child): Item => {
    const isFolder = child.entry_type === 'directory' || child.entry_type === 'root';
    return {
      key: child.path,
      kind: 'item',
      name: child.name,
      path: child.path,
      size: child.size_bytes,
      weight: child.size_bytes,
      change: changeOf(child),
      isWaiting: child.freshness === 'stale',
      opens: isFolder ? { path: child.path, from: 0 } : null,
      node: child,
    };
  });
  const folded = children.slice(shown);
  // Files too small to be listed count towards `other`, so there may be nothing more to open.
  const mayHaveMore = folded.length > 0 || children.length >= LISTED_AT_ONCE;
  const count = folded.length + other.count;
  if (count > 0) {
    const size = folded.reduce((sum, child) => sum + child.size_bytes, other.size_bytes);
    items.push({
      key: `${node.path}#more`,
      kind: 'more',
      name: `${count.toLocaleString()} more`,
      path: node.path,
      size,
      weight: moreWeight(size, items.reduce((sum, item) => sum + item.size, 0)),
      change: folded.reduce((sum, child) => addChange(sum, changeOf(child)), changeOf(other)),
      isWaiting: folded.length > 0 && folded.every((child) => child.freshness === 'stale'),
      opens: mayHaveMore ? { path: node.path, from: from + shown } : null,
    });
  }
  // Many small items can add up to a large tile. The layout makes slivers unless sizes descend.
  return items.sort((a, b) => b.weight - a.weight);
}

type Sizes = Pick<TreeNode, 'size_bytes' | 'previous_size_bytes'>;

export function changeOf({ size_bytes, previous_size_bytes }: Sizes): number | null {
  return previous_size_bytes === null ? null : size_bytes - previous_size_bytes;
}

function addChange(a: number | null, b: number | null): number | null {
  return a === null || b === null ? null : a + b;
}

function place(items: Item[], area: Rect, gap: number): Array<{ item: Item; rect: Rect }> {
  const total = items.reduce((sum, item) => sum + item.weight, 0);
  const smallest = total > 0 ? (total * MIN_AREA) / Math.max(1, area.w * area.h) : 1;
  const rects = squarify(items.map((item) => Math.max(item.weight, smallest)), area);
  return items.map((item, index) => {
    const { x, y, w, h } = rects[index];
    return {
      item,
      rect: { x: x + gap, y: y + gap, w: Math.max(0, w - 2 * gap), h: Math.max(0, h - 2 * gap) },
    };
  });
}

/** Lay out a folder's contents, and the contents of those folders that have room for them. */
export function layoutTree(node: TreeNode, from: number, width: number, height: number): Box[] {
  if (width <= 0 || height <= 0) return [];
  // The gaps around the outside would only waste space.
  const area = {
    x: -FOLDER_GAP,
    y: -FOLDER_GAP,
    w: width + 2 * FOLDER_GAP,
    h: height + 2 * FOLDER_GAP,
  };
  const items = itemsToDraw(node, from, width * height);
  return place(items, area, FOLDER_GAP).map(({ item, rect }, index) => {
    const { node: child, weight: _weight, ...rest } = item;
    const box: Box = { ...rest, rect, mapRect: rect, index, children: [] };
    if (!child || rect.w < MIN_FOLDER_SIDE || rect.h < MIN_FOLDER_SIDE) return box;
    const inside = { x: 2, y: BAND_HEIGHT, w: rect.w - 4, h: rect.h - BAND_HEIGHT - 2 };
    box.children = place(itemsToDraw(child, 0, inside.w * inside.h), inside, TILE_GAP).map(
      ({ item: { node: _node, weight: _innerWeight, ...inner }, rect: innerRect }, innerIndex) => ({
        ...inner,
        // From here, folded items open their folder, which has more room to show them.
        opens: inner.kind === 'more' ? { path: child.path, from: 0 } : inner.opens,
        rect: innerRect,
        mapRect: { ...innerRect, x: innerRect.x + rect.x, y: innerRect.y + rect.y },
        index: innerIndex,
        children: [],
      }),
    );
    if (box.children.length > 0) box.kind = 'folder';
    return box;
  });
}

/** The smallest box that is, or contains, the given path. */
export function boxAt(boxes: Box[], path: string): Box | null {
  for (const box of boxes) {
    if (box.kind === 'more') continue;
    if (box.path === path) return box;
    if (contains(box.path, path)) return boxAt(box.children, path) ?? box;
  }
  return null;
}
