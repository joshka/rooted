import { onUnmounted, shallowRef, watch } from 'vue';

import type { Status } from './api';
import { getStatus } from './api';

/** The server sends something at least every 10 seconds, so a longer silence means trouble. */
const SILENCE_MS = 15_000;
const FIRST_MESSAGE_MS = 3_000;
const POLL_INTERVAL_MS = 2_000;
const RECONNECT_INTERVAL_MS = 10_000;

/** Follows what is happening to a root, using events, or polling whenever they stop arriving. */
export function useStatus(rootPath: () => string | undefined) {
  const status = shallowRef<Status | null>(null);
  let events: EventSource | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let connectedAt = 0;
  /** Counts roots, so that an answer about an earlier one can be ignored. */
  let generation = 0;

  function connect(root: string) {
    events?.close();
    connectedAt = Date.now();
    events = new EventSource(`/api/events?${new URLSearchParams({ root_path: root })}`);
    events.onmessage = (event) => {
      status.value = JSON.parse(event.data);
      pollAfter(root, SILENCE_MS);
    };
    // The browser may connect again by itself, or give up. Poll in the meantime either way.
    events.onerror = () => pollAfter(root, 0);
  }

  function pollAfter(root: string, delay: number) {
    clearTimeout(timer);
    const current = generation;
    timer = setTimeout(async () => {
      const answer = await getStatus(root).catch(() => null);
      if (current !== generation) return;
      if (answer) status.value = answer;
      if (Date.now() - connectedAt > RECONNECT_INTERVAL_MS) connect(root);
      pollAfter(root, POLL_INTERVAL_MS);
    }, delay);
  }

  function stop() {
    generation += 1;
    events?.close();
    clearTimeout(timer);
  }

  watch(
    rootPath,
    (root) => {
      stop();
      status.value = null;
      if (!root) return;
      connect(root);
      pollAfter(root, FIRST_MESSAGE_MS);
    },
    { immediate: true },
  );
  onUnmounted(stop);

  return status;
}
