<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';

import type { ChangesResponse, TreeQuery } from '../composables/api';
import { getChanges } from '../composables/api';
import { formatChange, formatSize } from '../composables/format';
import { contains } from '../tree/path';

type Change = ChangesResponse['changes'][number];
type Column = 'name' | 'change' | 'size';

const props = defineProps<{ query: TreeQuery; folder: string }>();
const emit = defineEmits<{ open: [path: string] }>();

const response = shallowRef<ChangesResponse | null>(null);
const changes = computed(() => response.value?.changes);
const error = ref<string | null>(null);
watch(
  () => props.query,
  async (query) => {
    try {
      const answer = await getChanges(query);
      if (query !== props.query) return;
      response.value = answer;
      error.value = null;
    } catch (value) {
      if (query === props.query) error.value = value instanceof Error ? value.message : String(value);
    }
  },
  { immediate: true },
);

const sortedBy = ref<Column>('change');
const isReversed = ref(false);
const COLUMNS: Array<{ id: Column; label: string }> = [
  { id: 'name', label: 'Biggest changes' },
  { id: 'change', label: 'Change' },
  { id: 'size', label: 'Size' },
];

const changeOf = (item: Pick<Change, 'size_bytes' | 'previous_size_bytes'>) => item.size_bytes - item.previous_size_bytes;
const ORDERS: Record<Column, (a: Change, b: Change) => number> = {
  name: (a, b) => a.path.localeCompare(b.path),
  change: (a, b) => Math.abs(changeOf(b)) - Math.abs(changeOf(a)),
  size: (a, b) => b.size_bytes - a.size_bytes,
};
/** The list names only the biggest changes, so say what the others add up to. */
const total = computed(() => (response.value ? changeOf(response.value) : 0));
const rest = computed(() => (changes.value ?? []).reduce((left, item) => left - changeOf(item), total.value));

const sorted = computed(() => {
  const rows = [...(changes.value ?? [])].sort(ORDERS[sortedBy.value]);
  return isReversed.value ? rows.reverse() : rows;
});

function sortBy(column: Column) {
  isReversed.value = sortedBy.value === column && !isReversed.value;
  sortedBy.value = column;
}

function ariaSort(column: Column) {
  if (sortedBy.value !== column) return undefined;
  const isAscending = (column === 'name') !== isReversed.value;
  return isAscending ? 'ascending' : 'descending';
}

/** The path from the folder on screen, which is all that differs between rows. */
function shortPath(path: string) {
  if (!contains(props.folder, path)) return path;
  return path.slice(props.folder.endsWith('/') ? props.folder.length : props.folder.length + 1);
}

const isDeleted = (item: Change) => item.size_bytes === 0 && item.previous_size_bytes > 0;
const canOpen = (item: Change) =>
  item.entry_type === 'directory' && !isDeleted(item) && item.path !== props.folder;
</script>

<template>
  <div class="change-list" tabindex="0" role="region" aria-label="Biggest changes">
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <p v-else-if="!changes" class="loading">Loading…</p>
    <p v-else-if="changes.length === 0" class="loading">Nothing here changed.</p>
    <table v-else>
      <thead>
        <tr>
          <th v-for="column in COLUMNS" :key="column.id" :aria-sort="ariaSort(column.id)">
            <button @click="sortBy(column.id)">{{ column.label }}</button>
          </th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="item in sorted" :key="item.path">
          <td>
            <button v-if="canOpen(item)" @click="emit('open', item.path)">{{ shortPath(item.path) }}</button>
            <template v-else>{{ shortPath(item.path) }}</template>
          </td>
          <td>{{ formatChange(changeOf(item)) }}</td>
          <td>{{ isDeleted(item) ? 'deleted' : formatSize(item.size_bytes, item.unreadable_count) }}</td>
        </tr>
      </tbody>
      <tfoot>
        <tr v-if="rest !== 0">
          <td>Everything else</td>
          <td>{{ formatChange(rest) }}</td>
          <td></td>
        </tr>
        <tr>
          <td>Total</td>
          <td>{{ formatChange(total) }}</td>
          <td>{{ formatSize(response!.size_bytes, response!.unreadable_count) }}</td>
        </tr>
      </tfoot>
    </table>
  </div>
</template>
