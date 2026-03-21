<script setup lang="ts">
import type { Scan } from '../composables/api';

defineProps<{
  scans: Scan[];
}>();
</script>

<template>
  <table class="data-table">
    <thead>
      <tr>
        <th>ID</th>
        <th>Root</th>
        <th>Status</th>
        <th>Started</th>
        <th>Completed</th>
        <th>Label</th>
      </tr>
    </thead>
    <tbody>
      <tr v-for="scan in scans" :key="scan.id">
        <td>{{ scan.id }}</td>
        <td><code>{{ scan.root_path }}</code></td>
        <td><span class="scan-chip" :data-status="scan.status">{{ scan.status }}</span></td>
        <td>{{ new Date(scan.started_at).toLocaleString() }}</td>
        <td>{{ scan.completed_at ? new Date(scan.completed_at).toLocaleString() : 'In progress' }}</td>
        <td>{{ scan.label || 'Manual' }}</td>
      </tr>
    </tbody>
  </table>
</template>

