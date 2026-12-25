<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';

import type { HistoryPoint, HistoryRange } from '../composables/api';
import { getHistory } from '../composables/api';
import { formatChange, formatSize, formatTime } from '../composables/format';
import SizeChart from './SizeChart.vue';

const props = defineProps<{
  rootPath: string;
  path: string;
  range: HistoryRange;
  shownScanId: number | null;
}>();
const emit = defineEmits<{ range: [range: HistoryRange]; open: [scanId: number] }>();

const RANGES: Array<{ id: HistoryRange; label: string }> = [
  { id: '30d', label: '30 days' },
  { id: '90d', label: '90 days' },
  { id: '1y', label: '1 year' },
];

const points = shallowRef<HistoryPoint[] | null>(null);
const error = ref<string | null>(null);
let latestRequest = 0;
watch(
  () => [props.rootPath, props.path, props.range],
  async () => {
    latestRequest += 1;
    const request = latestRequest;
    try {
      const response = await getHistory(props.rootPath, props.path, props.range);
      if (request !== latestRequest) return;
      points.value = response.points;
      error.value = null;
    } catch (value) {
      if (request === latestRequest) error.value = value instanceof Error ? value.message : String(value);
    }
  },
  { immediate: true },
);

const hasSizes = computed(() => points.value?.some((point) => point.size_bytes !== null));
const newestFirst = computed(() =>
  (points.value ?? [])
    .map((point, index, all) => {
      const [before, now] = [all[index - 1]?.size_bytes ?? null, point.size_bytes];
      return { ...point, change: before === null || now === null ? null : now - before };
    })
    .reverse(),
);
</script>

<template>
  <section class="size-history" aria-label="Size over time">
    <div class="switch" role="group" aria-label="Range">
      <button v-for="{ id, label } in RANGES" :key="id" :aria-pressed="id === range" @click="emit('range', id)">
        {{ label }}
      </button>
    </div>
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <p v-else-if="!points" class="loading">Loading…</p>
    <p v-else-if="!hasSizes" class="loading">There are no scans of this folder in this time.</p>
    <template v-else>
      <SizeChart :points="points" :shown-scan-id="shownScanId" @open="emit('open', $event)" />
      <details>
        <summary>Show as a table</summary>
        <table>
          <thead>
            <tr>
              <th>Scan</th>
              <th>Size</th>
              <th>Change</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="point in newestFirst" :key="point.scan_id">
              <td>
                <button @click="emit('open', point.scan_id)">
                  {{ formatTime(point.completed_at) }}
                </button>
              </td>
              <td>{{ point.size_bytes === null ? 'did not exist' : formatSize(point.size_bytes, point.unreadable_count) }}</td>
              <td>{{ point.change === null ? '' : formatChange(point.change) }}</td>
            </tr>
          </tbody>
        </table>
      </details>
    </template>
  </section>
</template>
