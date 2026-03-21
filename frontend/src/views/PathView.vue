<script setup lang="ts">
import { onMounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';

import FreshnessBadge from '../components/FreshnessBadge.vue';
import ProgressPanel from '../components/ProgressPanel.vue';
import type { PathResponse } from '../composables/api';
import { getPath } from '../composables/api';
import { formatBytes } from '../composables/format';

const route = useRoute();
const payload = ref<PathResponse | null>(null);
const error = ref<string | null>(null);

async function loadPath() {
  const rootPath = route.query.root_path?.toString();
  const path = route.query.path?.toString() || rootPath || '';
  if (!path) return;

  try {
    error.value = null;
    payload.value = await getPath(rootPath, path);
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
}

onMounted(loadPath);
watch(() => route.fullPath, loadPath);
</script>

<template>
  <section class="view">
    <header class="view-header">
      <div>
        <p class="eyebrow">Path Detail</p>
        <h1>{{ payload?.summary.name || 'Path detail' }}</h1>
      </div>
    </header>

    <p v-if="error" class="error-banner">{{ error }}</p>
    <p v-else-if="!payload" class="subtle">Loading path data…</p>

    <template v-else>
      <nav class="breadcrumbs">
        <span v-for="crumb in payload.breadcrumbs" :key="crumb.path">
          <RouterLink :to="{ path: '/path', query: { root_path: payload.effective_scan.current_scan?.root_path, path: crumb.path } }">
            {{ crumb.name }}
          </RouterLink>
        </span>
      </nav>

      <div class="summary-grid">
        <article class="panel metric-card">
          <span class="label">Size</span>
          <strong>{{ formatBytes(payload.summary.size_bytes) }}</strong>
          <FreshnessBadge :freshness="payload.summary.freshness" />
        </article>
        <article class="panel metric-card">
          <span class="label">Files</span>
          <strong>{{ payload.summary.file_count }}</strong>
        </article>
        <article class="panel metric-card">
          <span class="label">Children</span>
          <strong>{{ payload.summary.child_count }}</strong>
        </article>
      </div>

      <ProgressPanel :effective-scan="payload.effective_scan" :issues="payload.issues" />

      <section class="panel">
        <div class="panel-header">
          <h3>Children</h3>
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
            <tr v-for="child in payload.children" :key="child.path">
              <td>
                <RouterLink :to="{ path: '/path', query: { root_path: payload.effective_scan.current_scan?.root_path, path: child.path } }">
                  {{ child.name }}
                </RouterLink>
              </td>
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

