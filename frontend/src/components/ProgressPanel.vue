<script setup lang="ts">
import type { EffectiveScan, ScanIssue } from '../composables/api';
import { formatBytes } from '../composables/format';

defineProps<{
  effectiveScan: EffectiveScan;
  issues: ScanIssue[];
}>();
</script>

<template>
  <section class="panel">
    <div class="panel-header">
      <h3>Scan Progress</h3>
      <span v-if="effectiveScan.current_scan" class="scan-chip" :data-status="effectiveScan.current_scan.status">
        {{ effectiveScan.current_scan.status }}
      </span>
    </div>
    <div v-if="effectiveScan.progress" class="progress-grid">
      <div>
        <span class="label">Current path</span>
        <strong>{{ effectiveScan.progress.current_path || 'Waiting for work' }}</strong>
      </div>
      <div>
        <span class="label">Files processed</span>
        <strong>{{ effectiveScan.progress.files_processed }}</strong>
      </div>
      <div>
        <span class="label">Directories processed</span>
        <strong>{{ effectiveScan.progress.dirs_processed }}</strong>
      </div>
      <div>
        <span class="label">Bytes observed</span>
        <strong>{{ formatBytes(effectiveScan.progress.bytes_observed) }}</strong>
      </div>
    </div>
    <p v-else class="subtle">No active scan. The latest completed snapshot is being shown.</p>
    <ul v-if="issues.length" class="issue-list">
      <li v-for="issue in issues.slice(0, 5)" :key="issue.id">
        <code>{{ issue.path }}</code>
        <span>{{ issue.message }}</span>
      </li>
    </ul>
  </section>
</template>

