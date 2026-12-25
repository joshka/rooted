<script setup lang="ts">
import type { Scan } from '../composables/api';

defineProps<{ scans: Scan[] }>();
</script>

<template>
  <div class="table-scroll">
    <table>
      <thead>
        <tr>
          <th>Started</th>
          <th>Folder</th>
          <th>Status</th>
          <th>Finished</th>
          <th>Label</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="scan in scans" :key="scan.id">
          <td>
            <RouterLink
              v-if="scan.status === 'completed'"
              :to="{ path: '/', query: { root_path: scan.root_path, scan_id: scan.id } }"
            >
              {{ new Date(scan.started_at).toLocaleString() }}
            </RouterLink>
            <template v-else>{{ new Date(scan.started_at).toLocaleString() }}</template>
          </td>
          <td>{{ scan.root_path }}</td>
          <td>{{ scan.error_message ? `${scan.status}: ${scan.error_message}` : scan.status }}</td>
          <td>{{ scan.completed_at ? new Date(scan.completed_at).toLocaleString() : '' }}</td>
          <td>{{ scan.label ?? '' }}</td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
