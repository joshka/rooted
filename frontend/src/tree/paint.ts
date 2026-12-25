import { formatChange, formatSize, formatUnreadable } from '../composables/format';
import { CHANGE_FOLDER_COLOR, changeColor, folderColor, tileColor } from './colors';
import type { Box } from './layout';

export type Paint = (box: Box) => string;

/** Colours that tell top-level folders apart. */
export function paintByFolder(toneOf: (path: string) => number): Paint {
  return (box) =>
    box.kind === 'folder'
      ? folderColor(toneOf(box.path), box.isWaiting)
      : tileColor(toneOf(box.path), box.index, box.isWaiting);
}

/** Colours that show what changed, relative to the size of the folder on screen. */
export function paintByChange(folderSize: number): Paint {
  return (box) => (box.kind === 'folder' ? CHANGE_FOLDER_COLOR : changeColor(box.change ?? 0, folderSize));
}

/** The figure a box shows: its size, or how much it changed when comparing. */
export function figureOf(box: Box): string {
  return box.change === null ? formatSize(box.size, box.unreadable) : formatChange(box.change);
}

/** What a screen reader says about a box, whose mark for unreadable contents it cannot see. */
export function labelOf(box: Box): string {
  const label = `${box.name}, ${figureOf(box)}`;
  return box.unreadable > 0 ? `${label}, ${formatUnreadable(box.unreadable)}` : label;
}
