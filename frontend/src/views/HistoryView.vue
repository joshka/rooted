<script setup lang="ts">
import { onMounted, ref } from 'vue';

import RootSelector from '../components/RootSelector.vue';
import ScanTable from '../components/ScanTable.vue';
import type { ScanListResponse } from '../composables/api';
import { listScans } from '../composables/api';

const payload = ref<ScanListResponse | null>(null);
const selectedRoot = ref('');
const error = ref<string | null>(null);

async function loadScans() {
  try {
    payload.value = await listScans(selectedRoot.value || undefined);
    if (!selectedRoot.value) {
      selectedRoot.value = payload.value.configured_roots[0] ?? '';
    }
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
}

onMounted(loadScans);
</script>

<template>
  <section class="view">
    <header class="view-header">
      <div>
        <p class="eyebrow">Scans</p>
        <h1>Scan history</h1>
      </div>
      <RootSelector
        v-if="payload"
        :roots="payload.configured_roots"
        :selected="selectedRoot"
        @change="
          async (value) => {
            selectedRoot = value;
            await loadScans();
          }
        "
      />
    </header>
    <p v-if="error" class="error-banner">{{ error }}</p>
    <p v-else-if="!payload" class="subtle">Loading scans…</p>
    <ScanTable v-else :scans="payload.scans" />
  </section>
</template>

