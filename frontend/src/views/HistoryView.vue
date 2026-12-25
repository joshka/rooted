<script setup lang="ts">
import { onMounted, ref } from 'vue';

import RootSelector from '../components/RootSelector.vue';
import ScanTable from '../components/ScanTable.vue';
import SignOutButton from '../components/SignOutButton.vue';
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
  <main class="page">
    <header class="top-bar">
      <h1>Scan history</h1>
      <div class="top-bar-actions">
        <RootSelector
          v-if="payload && payload.configured_roots.length > 1"
          :roots="payload.configured_roots"
          :selected="selectedRoot"
          @change="
            async (value) => {
              selectedRoot = value;
              await loadScans();
            }
          "
        />
        <RouterLink to="/">Treemap</RouterLink>
        <SignOutButton />
      </div>
    </header>
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <p v-else-if="!payload" class="loading">Loading…</p>
    <ScanTable v-else :scans="payload.scans" />
  </main>
</template>
