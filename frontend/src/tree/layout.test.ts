import { describe, expect, test } from 'vitest';

import type { TreeNode } from '../composables/api';
import type { Box } from './layout';
import { boxAt, layoutTree, squarify } from './layout';

function node(path: string, size: number, children: TreeNode[] = [], other = 0): TreeNode {
  return {
    path,
    name: path.split('/').pop()!,
    entry_type: path.includes('.') ? 'file' : 'directory',
    size_bytes: size,
    file_count: 1,
    child_count: children.length,
    unreadable_count: 0,
    modified_at: null,
    freshness: 'fresh',
    previous_size_bytes: null,
    children,
    other: other ? { count: other, size_bytes: other, unreadable_count: 0, previous_size_bytes: null } : null,
  };
}

describe('squarify', () => {
  test('fills the area in proportion to size', () => {
    const rects = squarify([60, 30, 10], { x: 0, y: 0, w: 200, h: 100 });
    const areas = rects.map((rect) => Math.round(rect.w * rect.h));
    expect(areas).toEqual([12000, 6000, 2000]);
  });

  test('copes with no items and with nothing to measure', () => {
    expect(squarify([], { x: 0, y: 0, w: 10, h: 10 })).toEqual([]);
    expect(squarify([0, 0], { x: 0, y: 0, w: 10, h: 10 })).toHaveLength(2);
  });
});

describe('layoutTree', () => {
  const sizes = [400, 300, 200, 4, 3, 2, 1];
  const files = sizes.map((size, i) => node(`/r/a/${i}.txt`, size));
  const root = node('/r', 1300, [node('/r/a', 915, files, 5), node('/r/b.bin', 385)]);
  const names = (boxes: Box[]) => boxes.map((box) => box.name);

  test('shows two levels, folding small items into one tile', () => {
    const [folder, file] = layoutTree(root, 0, 800, 600);
    expect(folder.kind).toBe('folder');
    expect(names(folder.children)).toEqual(['0.txt', '1.txt', '2.txt', '9 more']);
    expect(folder.children[3].opens).toEqual({ path: '/r/a', from: 0 });
    expect(folder.children.reduce((sum, box) => sum + box.size, 0)).toBe(915);
    expect(file).toMatchObject({ kind: 'item', opens: null });
  });

  test('folded items can be opened by themselves', () => {
    const more = layoutTree(root.children[0], 0, 800, 600).at(-1)!;
    expect(more).toMatchObject({ kind: 'more', opens: { path: '/r/a', from: 3 } });
    const rest = layoutTree(node('/r/a', 915, files.slice(3), 5), 3, 800, 600);
    expect(names(rest)).toEqual(['3.txt', '5 more', '4.txt', '5.txt', '6.txt']);
    expect(rest[1].opens).toBeNull();
  });

  test('a large remainder does not crowd out readable items', () => {
    const page = Array.from({ length: 40 }, (_, i) => node(`/r/${i}.txt`, 10));
    const boxes = layoutTree(node('/r', 3700, page, 3300), 0, 1200, 700);
    expect(boxes).toHaveLength(41);
    expect(boxes.find((box) => box.kind === 'more')).toMatchObject({ size: 3300, name: '3,300 more' });
  });

  test('folds less where folding would hide most of a folder', () => {
    const sizes = [130, 100, 80, 70, 60, 50, 49];
    const photos = node('/r/p', 539, sizes.map((size, i) => node(`/r/p/${i}`, size)));
    const [folder] = layoutTree(node('/r', 539, [photos]), 0, 160, 182);
    expect(folder.kind).toBe('folder');
    const hidden = folder.children.find((box) => box.kind === 'more')?.size ?? 0;
    expect(hidden).toBeLessThan(539 / 2);
  });

  test('a folder is one plain tile if most of it would still be hidden', () => {
    const page = Array.from({ length: 40 }, (_, i) => node(`/r/a/${i}.txt`, 1));
    const many = node('/r', 600, [node('/r/a', 600, page, 560)]);
    expect(layoutTree(many, 0, 800, 600)).toMatchObject([
      { kind: 'item', name: 'a', opens: { path: '/r/a', from: 0 }, children: [] },
    ]);
    // Opened by itself, it has to show what it can.
    expect(layoutTree(many.children[0], 0, 800, 600).length).toBeGreaterThan(20);
  });

  test('a full page means there may be more to open', () => {
    const page = Array.from({ length: 40 }, (_, i) => node(`/r/${i}.txt`, 10));
    const more = layoutTree(node('/r', 450, page, 5), 40, 2000, 1000).find((box) => box.kind === 'more');
    expect(more).toMatchObject({ name: '5 more', opens: { path: '/r', from: 80 } });
  });

  test('folding small items keeps count of what could not be read', () => {
    const marked = files.map((file, i) => ({ ...file, unreadable_count: i === 0 || i > 4 ? 2 : 0 }));
    const boxes = layoutTree(node('/r', 915, marked, 5), 0, 800, 600);
    expect(boxes.map((box) => [box.name, box.unreadable])).toEqual([
      ['0.txt', 2],
      ['1.txt', 0],
      ['2.txt', 0],
      ['9 more', 4],
    ]);
  });

  test('a folder of empty files still has visible tiles', () => {
    const boxes = layoutTree(node('/r', 0, [node('/r/a.txt', 0), node('/r/b.txt', 0)]), 0, 400, 300);
    expect(boxes.every((box) => box.rect.w > 20 && box.rect.h > 20)).toBe(true);
  });

  test('finds the box a path is in', () => {
    const boxes = layoutTree(root, 0, 800, 600);
    expect(boxAt(boxes, '/r/a/0.txt')!.path).toBe('/r/a/0.txt');
    expect(boxAt(boxes, '/r/a/deep/down')!.path).toBe('/r/a');
    expect(boxAt(boxes, '/elsewhere')).toBeNull();
  });
});
