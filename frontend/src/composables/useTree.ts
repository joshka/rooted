import { onUnmounted, ref, shallowRef, watch } from 'vue';

import { NEUTRAL_TONE, TONE_COUNT } from '../tree/colors';
import { topLevelName } from '../tree/path';
import type { TreeQuery, TreeResponse } from './api';
import { getTree } from './api';

const REFRESH_INTERVAL_MS = 1000;

/** Loads the folder described by `query`, and keeps it up to date while a scan runs. */
export function useTree(query: () => TreeQuery) {
  const tree = shallowRef<TreeResponse | null>(null);
  const error = ref<string | null>(null);
  const tones = useTones();

  let latestRequest = 0;
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;

  async function load(isRefresh = false) {
    clearTimeout(refreshTimer);
    latestRequest += 1;
    const request = latestRequest;
    const wanted = query();
    try {
      const response = await getTree(wanted);
      if (!tones.knows(response.root_path)) {
        const isRoot = response.path === response.root_path;
        tones.learn(isRoot ? response : await getTree({ ...wanted, path: undefined }));
      } else if (response.path === response.root_path) {
        tones.learn(response);
      }
      if (request !== latestRequest) return;
      tree.value = response;
      error.value = null;
    } catch (value) {
      if (request !== latestRequest) return;
      // A failed refresh leaves the last figures in place, and the next one may succeed.
      if (!isRefresh) error.value = value instanceof Error ? value.message : String(value);
    }
    if (tree.value?.running_scan && !wanted.scanId) {
      refreshTimer = setTimeout(() => load(true), REFRESH_INTERVAL_MS);
    }
  }

  watch(query, () => load(), { immediate: true, deep: true });
  onUnmounted(() => {
    latestRequest += 1;
    clearTimeout(refreshTimer);
  });

  return { tree, error, reload: () => load(), toneOf: tones.toneOf };
}

/** Gives each top-level folder a colour, which it keeps as sizes change and folders are opened. */
function useTones() {
  const tones = new Map<string, Map<string, number>>();

  function learn({ root_path, node }: TreeResponse) {
    const known = tones.get(root_path) ?? new Map<string, number>();
    for (const child of node.children) {
      if (!known.has(child.name)) known.set(child.name, known.size % TONE_COUNT);
    }
    tones.set(root_path, known);
  }

  function toneOf(rootPath: string, path: string): number {
    const name = topLevelName(rootPath, path);
    return (name === null ? undefined : tones.get(rootPath)?.get(name)) ?? NEUTRAL_TONE;
  }

  return { knows: (rootPath: string) => tones.has(rootPath), learn, toneOf };
}
