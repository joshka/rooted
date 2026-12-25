<script setup lang="ts">
import { computed } from 'vue';

import type { Disk, Status, TreeResponse } from '../composables/api';
import { formatBytes, formatChange, formatDate, formatDisk } from '../composables/format';
import { rescanText, statusDetail, statusText } from '../composables/statusText';
import type { Box } from '../tree/layout';
import { changeOf } from '../tree/layout';

const props = defineProps<{
  tree: TreeResponse;
  status: Status | null;
  from: number;
  box: Box | null;
  isOldScan: boolean;
  disk?: Disk;
}>();

function sizeText(size: number, change: number | null): string {
  return change === null ? formatBytes(size) : `${formatBytes(size)} (${formatChange(change)})`;
}

/** Disk figures are about now and the whole root, so they are only shown with its summary. */
const shownDisk = computed(() => {
  const { box, tree, status, isOldScan, disk } = props;
  if (box || isOldScan || tree.compare_scan || statusDetail(status) || tree.path !== tree.root_path) return undefined;
  return disk;
});

const DISK_NOTE =
  'Disk space also counts what a scan cannot see, such as snapshots, unreadable folders and other files on the disk.';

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
  const state = statusText(status, tree.scan);
  const rescan = status?.running_scan ? null : rescanText(tree.rescans, tree.path);
  return [statusDetail(status) ?? summary, rescan ? `${state}. ${rescan}` : state];
});
</script>

<template>
  <p class="description">
    <span v-if="shownDisk" class="with-disk" :title="DISK_NOTE">
      {{ text[0] }} · {{ formatDisk(shownDisk) }}
    </span>
    <span v-else>{{ text[0] }}</span>
    <span>{{ text[1] }}</span>
  </p>
</template>
