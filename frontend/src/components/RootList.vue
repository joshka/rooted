<script setup lang="ts">
import { onMounted, ref, shallowRef } from 'vue';

import { getDisks, getTree } from '../composables/api';
import type { Disk, RootStatus } from '../composables/api';
import { formatAgo, formatBytes } from '../composables/format';
import SignOutButton from './SignOutButton.vue';

const props = defineProps<{ roots: RootStatus[] }>();

const disks = shallowRef<Disk[]>([]);
const sizes = ref<Record<string, number>>({});

/** Roots on one disk share its free space, so they show the same figure. */
function free(path: string): string {
  const disk = disks.value.find((each) => each.roots.includes(path));
  return disk ? `${formatBytes(disk.available_bytes)} of ${formatBytes(disk.total_bytes)}` : '–';
}

onMounted(() => {
  // Each figure appears when it is ready, and one root that fails leaves the others alone.
  getDisks().then((response) => (disks.value = response.disks), () => {});
  for (const root of props.roots) {
    if (!root.last_scan) continue;
    getTree({ rootPath: root.path }).then((tree) => (sizes.value[root.path] = tree.node.size_bytes), () => {});
  }
});
</script>

<template>
  <main class="page">
    <header class="top-bar">
      <h1>Folders</h1>
      <div class="top-bar-actions">
        <RouterLink to="/scans">Scans</RouterLink>
        <SignOutButton />
      </div>
    </header>
    <div class="table-scroll">
      <table class="root-list">
        <thead>
          <tr>
            <th>Name</th>
            <th>Size</th>
            <th>Free on disk</th>
            <th>Last scan</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="root in roots" :key="root.path">
            <td>
              <RouterLink :to="{ path: '/', query: { root_path: root.path } }">{{ root.name }}</RouterLink>
              <div v-if="root.name !== root.path" class="quiet">{{ root.path }}</div>
            </td>
            <td>{{ root.path in sizes ? formatBytes(sizes[root.path]) : '–' }}</td>
            <td>{{ free(root.path) }}</td>
            <td>{{ root.last_scan?.completed_at ? formatAgo(root.last_scan.completed_at) : 'Not yet' }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </main>
</template>
