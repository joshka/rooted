<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { useRouter } from 'vue-router';

import FreshnessBadge from '../components/FreshnessBadge.vue';
import ProgressPanel from '../components/ProgressPanel.vue';
import RootSelector from '../components/RootSelector.vue';
import type { OverviewResponse, ScanListResponse } from '../composables/api';
import { getOverview, listScans, runScan } from '../composables/api';
import { formatBytes, formatRelativeDelta } from '../composables/format';

const router = useRouter();
const loading = ref(true);
const scanList = ref<ScanListResponse | null>(null);
const overview = ref<OverviewResponse | null>(null);
const selectedRoot = ref('');
const error = ref<string | null>(null);

const previousScanId = computed(() => overview.value?.effective_scan.previous_scan?.id ?? null);
const currentScanId = computed(() => overview.value?.effective_scan.current_scan?.id ?? null);

async function loadAll() {
  loading.value = true;
  error.value = null;
  try {
    scanList.value = await listScans(selectedRoot.value || undefined);
    if (!selectedRoot.value) {
      selectedRoot.value = scanList.value.configured_roots[0] ?? '';
    }
    overview.value = await getOverview(selectedRoot.value);
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  } finally {
    loading.value = false;
  }
  refreshWhileScanning();
}

const refreshIntervalMs = 1000;
let refreshTimer: ReturnType<typeof setTimeout> | undefined;
let unmounted = false;

/** Keep the figures up to date until the scan on screen ends. */
function refreshWhileScanning() {
  clearTimeout(refreshTimer);
  if (unmounted || overview.value?.effective_scan.current_scan?.status !== 'running') {
    return;
  }
  refreshTimer = setTimeout(async () => {
    const root = selectedRoot.value;
    try {
      const latest = await getOverview(root);
      if (root === selectedRoot.value) {
        overview.value = latest;
      }
    } catch {
      // Keep showing the last figures. The next refresh may succeed.
    }
    refreshWhileScanning();
  }, refreshIntervalMs);
}

async function triggerScan() {
  await runScan(selectedRoot.value || undefined);
  await loadAll();
}

onMounted(loadAll);
onUnmounted(() => {
  unmounted = true;
  clearTimeout(refreshTimer);
});
</script>

<template>
  <section class="view">
    <header class="view-header">
      <div>
        <p class="eyebrow">Overview</p>
        <h1>Current disk usage</h1>
      </div>
      <div class="toolbar">
        <RootSelector
          v-if="scanList"
          :roots="scanList.configured_roots"
          :selected="selectedRoot"
          @change="
            async (value) => {
              selectedRoot = value;
              await loadAll();
            }
          "
        />
        <button class="primary-button" @click="triggerScan">Run scan</button>
      </div>
    </header>

    <p v-if="error" class="error-banner">{{ error }}</p>
    <p v-else-if="loading" class="subtle">Loading overview…</p>

    <template v-else-if="overview">
      <div class="summary-grid">
        <article class="panel metric-card">
          <span class="label">Visible size</span>
          <strong>{{ formatBytes(overview.summary.size_bytes) }}</strong>
          <FreshnessBadge :freshness="overview.summary.freshness" />
        </article>
        <article class="panel metric-card">
          <span class="label">Files</span>
          <strong>{{ overview.summary.file_count }}</strong>
          <span class="subtle">Aggregated from the current merged view</span>
        </article>
        <article class="panel metric-card" v-if="overview.comparison">
          <span class="label">Change since previous scan</span>
          <strong>{{ formatRelativeDelta(overview.comparison.size_delta_bytes) }}</strong>
          <span class="subtle">
            Comparing scan {{ previousScanId }} to {{ currentScanId }}
          </span>
        </article>
      </div>

      <ProgressPanel :effective-scan="overview.effective_scan" :issues="overview.issues" />

      <section class="panel">
        <div class="panel-header">
          <h3>Largest direct children</h3>
        </div>
        <table class="data-table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Type</th>
              <th>Size</th>
              <th>Files</th>
              <th>Freshness</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="child in overview.children"
              :key="child.path"
              class="clickable-row"
              @click="router.push({ path: '/path', query: { root_path: selectedRoot, path: child.path } })"
            >
              <td>{{ child.name }}</td>
              <td>{{ child.entry_type }}</td>
              <td>{{ formatBytes(child.size_bytes) }}</td>
              <td>{{ child.file_count }}</td>
              <td><FreshnessBadge :freshness="child.freshness" /></td>
            </tr>
          </tbody>
        </table>
      </section>
    </template>
  </section>
</template>

