<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';

import RootSelector from '../components/RootSelector.vue';
import ScanTable from '../components/ScanTable.vue';
import SignOutButton from '../components/SignOutButton.vue';
import type { ScanListResponse } from '../composables/api';
import { listScans } from '../composables/api';

const route = useRoute();
const router = useRouter();
const payload = ref<ScanListResponse | null>(null);
const error = ref<string | null>(null);
/** The root in the address, or none for the scans of all of them. */
const selectedRoot = computed(() =>
  typeof route.query.root_path === 'string' ? route.query.root_path : '',
);

async function loadScans() {
  const root = selectedRoot.value;
  error.value = null;
  try {
    const response = await listScans(root || undefined);
    if (root === selectedRoot.value) payload.value = response;
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
}

watch(selectedRoot, loadScans, { immediate: true });
</script>

<template>
  <main class="page">
    <header class="top-bar">
      <h1>Scan history</h1>
      <div class="top-bar-actions">
        <RootSelector
          v-if="payload && payload.roots.length > 1"
          :roots="payload.roots"
          :selected="selectedRoot"
          @change="(value) => router.push({ query: { root_path: value || undefined } })"
        />
        <RouterLink :to="{ path: '/', query: { root_path: selectedRoot || undefined } }">Treemap</RouterLink>
        <SignOutButton />
      </div>
    </header>
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <p v-else-if="!payload" class="loading">Loading…</p>
    <ScanTable v-else :scans="payload.scans" />
  </main>
</template>
