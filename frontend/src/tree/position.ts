import type { Rect } from './layout';

export function position({ x, y, w, h }: Rect) {
  return { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` };
}
