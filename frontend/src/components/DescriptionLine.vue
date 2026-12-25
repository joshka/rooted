<script setup lang="ts">
import { computed } from 'vue';

import type { Status, TreeResponse } from '../composables/api';
import { formatBytes } from '../composables/format';
import { statusDetail, statusText } from '../composables/statusText';
import type { Box } from '../tree/layout';

const props = defineProps<{
  tree: TreeResponse;
  status: Status | null;
  box: Box | null;
  isOldScan: boolean;
}>();

const text = computed(() => {
  const { box, tree, status, isOldScan } = props;
  if (box) {
    return [box.kind === 'more' ? `${box.path}, ${box.name}` : box.path, formatBytes(box.size)];
  }
  const size = formatBytes(tree.node.size_bytes);
  const summary = tree.path === tree.root_path ? `${size} used` : `${tree.path}, ${size}`;
  if (isOldScan && tree.scan) {
    const time = tree.scan.completed_at ?? tree.scan.started_at;
    return [summary, `As it was on ${new Date(time).toLocaleString()}`];
  }
  return [statusDetail(status) ?? summary, statusText(status, tree.scan)];
});
</script>

<template>
  <p class="description">
    <span>{{ text[0] }}</span>
    <span>{{ text[1] }}</span>
  </p>
</template>
