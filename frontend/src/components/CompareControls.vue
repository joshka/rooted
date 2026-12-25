<script setup lang="ts">
import { computed, ref, watch } from 'vue';

import type { Scan } from '../composables/api';
import { listScans } from '../composables/api';
import { comparableScans, defaultComparison, shortcuts } from '../composables/comparison';
import { formatDate } from '../composables/format';

const props = defineProps<{ shown: Scan; comparedWith: Scan | null }>();
/** The scan to compare with, or null to show sizes. */
const emit = defineEmits<{ change: [scanId: number | null] }>();

const scans = ref<Scan[]>([]);
watch(
  () => props.shown.id,
  async () => {
    const { shown } = props;
    const list = await listScans(shown.root_path).catch(() => null);
    if (list && shown.id === props.shown.id) scans.value = comparableScans(list.scans, shown);
  },
  { immediate: true },
);

const quick = computed(() => shortcuts(scans.value, props.shown));
const usual = computed(() => defaultComparison(scans.value, props.shown));

const exactTime = (scan: Scan) => new Date(scan.completed_at ?? scan.started_at).toLocaleString();
</script>

<template>
  <select
    v-if="comparedWith"
    class="compare-with"
    aria-label="Compare with"
    :value="comparedWith.id"
    @change="emit('change', Number(($event.target as HTMLSelectElement).value))"
  >
    <optgroup v-if="quick.length > 0" label="Compare with">
      <option v-for="choice in quick" :key="choice.label" :value="choice.scan.id">
        {{ choice.label }}, {{ formatDate(choice.scan.completed_at ?? choice.scan.started_at) }}
      </option>
    </optgroup>
    <optgroup label="All scans">
      <option v-for="scan in scans" :key="scan.id" :value="scan.id">{{ exactTime(scan) }}</option>
    </optgroup>
  </select>
  <div class="switch" role="group" aria-label="Show">
    <button :aria-pressed="!comparedWith" @click="emit('change', null)">Size</button>
    <button
      :aria-pressed="!!comparedWith"
      :disabled="!usual && !comparedWith"
      :title="usual ? undefined : 'Needs at least two scans'"
      @click="!comparedWith && usual && emit('change', usual.id)"
    >
      Growth
    </button>
  </div>
</template>
