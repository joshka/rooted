<script setup lang="ts">
import { computed } from 'vue';

import type { TreeResponse } from '../composables/api';
import { formatAgo, formatBytes } from '../composables/format';
import type { Box } from '../tree/layout';

const props = defineProps<{ tree: TreeResponse; box: Box | null; isOldScan: boolean }>();

const status = computed(() => {
  const { scan, running_scan: running } = props.tree;
  if (props.isOldScan && scan) return `As it was on ${new Date(scan.completed_at ?? scan.started_at).toLocaleString()}`;
  if (running) return 'Scanning…';
  return scan?.completed_at ? `Updated ${formatAgo(scan.completed_at)}` : 'Not scanned yet';
});

const text = computed(() => {
  const { box, tree } = props;
  if (box) {
    return [box.kind === 'more' ? `${box.path}, ${box.name}` : box.path, formatBytes(box.size)];
  }
  const size = formatBytes(tree.node.size_bytes);
  return [tree.path === tree.root_path ? `${size} used` : `${tree.path}, ${size}`, status.value];
});
</script>

<template>
  <p class="description">
    <span>{{ text[0] }}</span>
    <span>{{ text[1] }}</span>
  </p>
</template>
