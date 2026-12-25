<script setup lang="ts">
import { onUnmounted, ref, shallowRef, watch } from 'vue';

import type { SearchHit, SearchResponse } from '../composables/api';
import { search } from '../composables/api';
import { formatBytes } from '../composables/format';
import PanelDialog from './PanelDialog.vue';

const props = defineProps<{ rootPath: string; path: string; scanId?: string }>();
const emit = defineEmits<{ close: []; open: [hit: SearchHit] }>();

const SIZES = [
  { bytes: 0, label: 'Any size' },
  { bytes: 100 * 1024 ** 2, label: 'Over 100 MiB' },
  { bytes: 1024 ** 3, label: 'Over 1 GiB' },
  { bytes: 10 * 1024 ** 3, label: 'Over 10 GiB' },
];

const text = ref('');
const extension = ref('');
const minSize = ref(0);
const found = shallowRef<SearchResponse | null>(null);
const error = ref<string | null>(null);

let latestRequest = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

async function load() {
  const request = (latestRequest += 1);
  try {
    const response = await search({
      rootPath: props.rootPath,
      // A name is looked for everywhere, and the largest files in the folder on screen.
      path: text.value ? props.rootPath : props.path,
      scanId: props.scanId,
      text: text.value,
      extension: extension.value,
      minSize: minSize.value,
    });
    if (request !== latestRequest) return;
    found.value = response;
    error.value = null;
  } catch (value) {
    if (request !== latestRequest) return;
    error.value = value instanceof Error ? value.message : String(value);
  }
}

watch([text, extension, minSize], () => {
  clearTimeout(timer);
  timer = setTimeout(load, 150);
});
load();
onUnmounted(() => {
  latestRequest += 1;
  clearTimeout(timer);
});

/** Up and down move between the box and the results. */
function move(event: KeyboardEvent) {
  const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
  if (!step) return;
  const stops = [...(event.currentTarget as Element).querySelectorAll<HTMLElement>('input[type=search], li button')];
  const at = stops.indexOf(event.target as HTMLElement);
  if (at < 0) return;
  event.preventDefault();
  stops[Math.min(Math.max(at + step, 0), stops.length - 1)].focus();
}

function openFirst() {
  const first = found.value?.results[0];
  if (first) emit('open', first);
}
</script>

<template>
  <PanelDialog title="Search" @close="emit('close')">
    <div @keydown="move">
      <form class="panel-filters" @submit.prevent="openFirst">
        <input v-model="text" type="search" aria-label="Name" placeholder="Part of a name" autofocus />
        <input v-model="extension" class="short" aria-label="File extension" placeholder="Extension" />
        <select v-model="minSize" aria-label="Minimum size">
          <option v-for="size in SIZES" :key="size.bytes" :value="size.bytes">{{ size.label }}</option>
        </select>
        <button type="submit" class="visually-hidden" tabindex="-1">Open first result</button>
      </form>
      <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
      <template v-else-if="found">
        <p class="panel-note" role="status">
          <template v-if="!found.scan">Nothing has been scanned yet.</template>
          <template v-else-if="found.total === 0">
            Nothing found. Files under {{ formatBytes(found.small_file_bytes) }} are not stored one by one, so
            they cannot be searched for.
          </template>
          <template v-else>
            {{ text ? 'Matches' : 'Largest files here' }}: {{ found.total.toLocaleString() }}
            <template v-if="found.total > found.results.length">, showing {{ found.results.length }}</template>
          </template>
        </p>
        <ul class="panel-list">
          <li v-for="hit in found.results" :key="hit.path">
            <button @click="emit('open', hit)">
              <span class="panel-name">
                <b>{{ hit.name }}{{ hit.entry_type === 'directory' ? '/' : '' }}</b>
                <small>{{ hit.path.slice(rootPath.length).replace(/^\//, '') }}</small>
              </span>
              <span>{{ formatBytes(hit.size_bytes) }}</span>
            </button>
          </li>
        </ul>
      </template>
    </div>
  </PanelDialog>
</template>
