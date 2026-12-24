/** Whether `path` is somewhere inside `folder`. */
export function contains(folder: string, path: string): boolean {
  return path !== folder && path.startsWith(folder.endsWith('/') ? folder : `${folder}/`);
}

/** The name of the item directly inside `root` that is, or contains, `path`. */
export function topLevelName(root: string, path: string): string | null {
  if (!contains(root, path)) return null;
  return path.slice(root.endsWith('/') ? root.length : root.length + 1).split('/')[0];
}
