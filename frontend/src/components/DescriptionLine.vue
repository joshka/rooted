<script setup lang="ts">
import { computed } from 'vue';

import type { Status, TreeResponse } from '../composables/api';
import { formatBytes, formatChange, formatDate } from '../composables/format';
import { statusDetail, statusText } from '../composables/statusText';
import type { Box } from '../tree/layout';
import { changeOf } from '../tree/layout';

const props = defineProps<{
  tree: TreeResponse;
  status: Status | null;
  from: number;
  box: Box | null;
  isOldScan: boolean;
}>();

function sizeText(size: number, change: number | null): string {
  return change === null ? formatBytes(size) : `${formatBytes(size)} (${formatChange(change)})`;
}

const text = computed(() => {
  const { box, tree, from, status, isOldScan } = props;
  if (box) {
    return [box.kind === 'more' ? `${box.path}, ${box.name}` : box.path, sizeText(box.size, box.change)];
  }
  const size = sizeText(tree.node.size_bytes, changeOf(tree.node));
  let summary = tree.path === tree.root_path ? `Using ${size}` : `${tree.path}, ${size}`;
  if (from > 0) summary = `${tree.path}, without its ${from === 1 ? 'largest item' : `${from} largest items`}`;
  if (tree.compare_scan) {
    const [then, now] = [tree.compare_scan, tree.scan].map((scan) =>
      scan ? formatDate(scan.completed_at ?? scan.started_at) : 'now',
    );
    return [summary, `From ${then} to ${now}`];
  }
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
