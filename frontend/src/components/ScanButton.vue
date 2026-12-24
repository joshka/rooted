<script setup lang="ts">
import { ref, watch } from 'vue';

import type { Status } from '../composables/api';
import { cancelScan, runScan } from '../composables/api';

const props = defineProps<{ status: Status | null }>();
const emit = defineEmits<{ error: [message: string | null] }>();

/** Waiting for the status to show the effect of a click. */
const isWaiting = ref(false);
watch(
  () => props.status,
  (after, before) => {
    // A short scan can finish before its start is ever seen.
    const isIdle = !after?.running_scan;
    if (isIdle || after.running_scan?.id !== before?.running_scan?.id) isWaiting.value = false;
  },
);

async function startOrStop() {
  if (!props.status) return;
  const { root_path, running_scan } = props.status;
  isWaiting.value = true;
  emit('error', null);
  try {
    await (running_scan ? cancelScan(running_scan.id) : runScan(root_path));
  } catch (error) {
    isWaiting.value = false;
    emit('error', error instanceof Error ? error.message : String(error));
  }
}
</script>

<template>
  <button :disabled="!status || isWaiting || status.queued" @click="startOrStop">
    <template v-if="status?.running_scan">{{ isWaiting ? 'Stopping…' : 'Stop scan' }}</template>
    <template v-else>{{ isWaiting ? 'Starting…' : 'Scan now' }}</template>
  </button>
</template>
