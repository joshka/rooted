<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, watch, watchEffect } from 'vue';
import { useRoute, useRouter } from 'vue-router';

import ChangeList from '../components/ChangeList.vue';
import CompareControls from '../components/CompareControls.vue';
import CleanupPanel from '../components/CleanupPanel.vue';
import DescriptionLine from '../components/DescriptionLine.vue';
import FolderPath from '../components/FolderPath.vue';
import MoreMenu from '../components/MoreMenu.vue';
import ScanButton from '../components/ScanButton.vue';
import SizeHistory from '../components/SizeHistory.vue';
import SearchPanel from '../components/SearchPanel.vue';
import SignOutButton from '../components/SignOutButton.vue';
import TreeMap from '../components/TreeMap.vue';
import UnreadableLine from '../components/UnreadableLine.vue';
import type { Disk, HistoryRange, RootStatus } from '../composables/api';
import { getDisks, HISTORY_RANGES, listScans } from '../composables/api';
import type { SearchHit } from '../composables/api';
import { announcement } from '../composables/statusText';
import { useStatus } from '../composables/useStatus';
import { useTree } from '../composables/useTree';
import type { Box, Target } from '../tree/layout';
import { paintByChange, paintByFolder } from '../tree/paint';

const route = useRoute();
const router = useRouter();

/** A value from the address, which is where this screen keeps its state. */
function inAddress(name: string): string | undefined {
  const value = route.query[name];
  return typeof value === 'string' && value ? value : undefined;
}

const scanId = computed(() => inAddress('scan_id'));
const query = computed(() => ({
  rootPath: inAddress('root_path'),
  path: inAddress('path'),
  scanId: scanId.value,
  compareScanId: inAddress('compare_scan_id'),
  from: Math.floor(Number(inAddress('from'))) || undefined,
}));
const { tree, from, error, refresh, toneOf } = useTree(() => query.value);
const paint = computed(() => {
  const shown = tree.value;
  if (shown?.compare_scan) return paintByChange(shown.node.size_bytes);
  return paintByFolder((path) => toneOf(shown?.root_path ?? '', path));
});

const status = useStatus(() => tree.value?.root_path);
const announced = ref('');
watch(status, (after, before) => {
  announced.value = announcement(before, after) ?? announced.value;
  // Old scans do not change, so there is nothing to refresh.
  if (!after || !tree.value || scanId.value) return;
  const isOutdated =
    tree.value.running_scan ||
    tree.value.scan?.id !== after.completed_scan?.id ||
    before?.last_rescan?.id !== after.last_rescan?.id;
  if (after.running_scan || isOutdated) refresh();
});

const roots = shallowRef<RootStatus[]>([]);
/** The list names the roots and says when each is next scanned, so the screen works without it. */
async function loadRoots() {
  roots.value = await listScans().then((list) => list.roots, () => roots.value);
}
watch(() => status.value?.completed_scan?.id, loadRoots);
const root = computed(() => roots.value.find((each) => each.path === tree.value?.root_path));
const nextScanAt = computed(() => root.value?.next_scan_at ?? null);
const hasSeveralRoots = computed(() => roots.value.length > 1);
/** The root goes by its configured name. Without one the server gives its path, which is too long. */
const breadcrumbs = computed(() =>
  (tree.value?.breadcrumbs ?? []).map((crumb, index) =>
    index === 0 && root.value && root.value.name !== root.value.path ? { ...crumb, name: root.value.name } : crumb,
  ),
);
const scanError = ref<string | null>(null);
const described = shallowRef<Box | null>(null);
const disks = shallowRef<Disk[]>([]);
const disk = computed(() => disks.value.find((disk) => disk.roots.includes(tree.value?.root_path ?? '')));

// Read again with each new scan. The screen works without it.
watch(
  () => tree.value?.scan?.id,
  async () => {
    disks.value = await getDisks().then((response) => response.disks, () => []);
  },
  { immediate: true },
);
const searching = ref(false);
const cleaning = ref(false);
/** What to focus once its folder is on screen. */
let wanted: string | null = null;

const isRoot = computed(() => !tree.value || tree.value.path === tree.value.root_path);

function open(target: Target) {
  if (!tree.value) return;
  const { root_path, path } = tree.value;
  if (target.path === path && target.from === from.value) return;
  router.push({
    query: {
      root_path,
      path: target.path === root_path ? undefined : target.path,
      scan_id: scanId.value,
      compare_scan_id: inAddress('compare_scan_id'),
      history: historyRange.value,
      from: target.from || undefined,
    },
  });
}

function compareWith(id: number | null) {
  router.push({ query: { ...route.query, compare_scan_id: id ?? undefined } });
}

/** The range of the size chart, or undefined while it is closed. */
const historyRange = computed(() => HISTORY_RANGES.find((range) => range === inAddress('history')));

function showHistory(range: HistoryRange | undefined) {
  router.push({ query: { ...route.query, history: range } });
}

function openScan(id: number) {
  const isLatest = id === status.value?.completed_scan?.id;
  const query = { ...route.query, from: undefined, compare_scan_id: undefined };
  router.push({ query: { ...query, scan_id: isLatest ? undefined : id } });
}

function goUp(event: KeyboardEvent) {
  if (event.key !== 'Backspace' && event.key !== 'Escape') return;
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.target instanceof Element && event.target.closest('input, select, textarea, dialog')) return;
  if (!tree.value) return;
  const parent = tree.value.breadcrumbs.at(-2);
  if (from.value > 0) open({ path: tree.value.path, from: 0 });
  else if (parent) open({ path: parent.path, from: 0 });
  else if (hasSeveralRoots.value) router.push('/');
  else return;
  event.preventDefault();
}

/** Shows a search result or suggestion where it is: a folder is opened, and a file is shown in its folder. */
function show(hit: Pick<SearchHit, 'path' | 'entry_type'>) {
  searching.value = false;
  cleaning.value = false;
  if (!tree.value) return;
  const folder = hit.entry_type === 'directory' ? hit.path : hit.path.slice(0, hit.path.lastIndexOf('/')) || '/';
  wanted = hit.path;
  if (folder === tree.value.path && !from.value) focusWanted();
  else open({ path: folder, from: 0 });
}

function focusWanted() {
  // After the dialog has given focus back, and the treemap has been drawn.
  setTimeout(() => {
    const tile = wanted && document.querySelector<HTMLElement>(`.tree-layer:not([inert]) [data-path="${CSS.escape(wanted)}"]`);
    if (tile) tile.focus();
    wanted = null;
  }, 50);
}

watch(() => tree.value?.path, focusWanted);

function openSearch(event: KeyboardEvent) {
  if (event.key !== '/' || event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.target instanceof Element && event.target.closest('input, select, textarea, dialog')) return;
  event.preventDefault();
  searching.value = true;
}

onMounted(async () => {
  window.addEventListener('keydown', goUp);
  window.addEventListener('keydown', openSearch);
  await loadRoots();
});
onUnmounted(() => {
  window.removeEventListener('keydown', goUp);
  window.removeEventListener('keydown', openSearch);
});

watchEffect(() => {
  document.title = tree.value && !isRoot.value ? `${tree.value.node.name} · rooted` : 'rooted';
});
</script>

<template>
  <main class="main-screen">
    <header class="top-bar">
      <FolderPath
        v-if="tree"
        :breadcrumbs="breadcrumbs"
        :has-list="hasSeveralRoots"
        @open="open({ path: $event, from: 0 })"
      />
      <div class="top-bar-actions">
        <CompareControls
          v-if="tree?.scan"
          :shown="tree.scan"
          :compared-with="tree.compare_scan"
          @change="compareWith"
        />
        <RouterLink v-if="scanId" :to="{ query: { ...route.query, scan_id: undefined } }">Latest</RouterLink>
        <button
          v-if="tree?.scan"
          :aria-pressed="!!historyRange"
          @click="showHistory(historyRange ? undefined : '30d')"
        >
          Over time
        </button>
        <button :disabled="!tree" aria-keyshortcuts="/" @click="searching = true">Search</button>
        <ScanButton
          :status="status"
          :folder="tree && !isRoot && !scanId ? tree.path : undefined"
          @error="scanError = $event"
        />
        <MoreMenu>
          <button :disabled="!tree" @click="cleaning = true">Clean up</button>
          <RouterLink :to="{ path: '/scans', query: { root_path: tree?.root_path } }">Scans</RouterLink>
          <SignOutButton />
        </MoreMenu>
      </div>
    </header>

    <p v-if="scanError" class="error-banner" role="alert">{{ scanError }}</p>
    <p v-if="error" class="error-banner" role="alert">
      {{ error }} <RouterLink to="/">Go to the top</RouterLink>
    </p>
    <template v-else-if="tree">
      <h1 class="visually-hidden">{{ tree.node.name }}</h1>
      <TreeMap
        :node="tree.node"
        :from="from"
        :paint="paint"
        :is-live="!!status?.running_scan && !scanId"
        @open="open"
        @describe="described = $event"
      >
        <template v-if="!tree.scan" #empty>
          {{ tree.running_scan || status?.running_scan ? 'Scanning. Folders appear here as they finish.' : 'Nothing has been scanned yet.' }}
        </template>
      </TreeMap>
      <DescriptionLine
        :tree="tree"
        :status="status"
        :from="from"
        :box="described"
        :is-old-scan="!!scanId"
        :next-scan-at="nextScanAt"
        :disk="disk"
      />
      <UnreadableLine :tree="tree" :scan-id="scanId" />
      <SizeHistory
        v-if="historyRange && tree.scan"
        :key="status?.completed_scan?.id"
        :root-path="tree.root_path"
        :path="tree.path"
        :range="historyRange"
        :shown-scan-id="tree.scan.id"
        @range="showHistory"
        @open="openScan"
      />
      <ChangeList
        v-if="tree.compare_scan"
        :key="tree.scan?.id"
        :query="query"
        :folder="tree.path"
        @open="open({ path: $event, from: 0 })"
      />
      <CleanupPanel
        v-if="cleaning"
        :root-path="tree.root_path"
        @close="cleaning = false"
        @open="show({ path: $event, entry_type: 'file' })"
      />
      <SearchPanel
        v-if="searching"
        :root-path="tree.root_path"
        :path="tree.path"
        :scan-id="scanId"
        @close="searching = false"
        @open="show"
      />
    </template>
    <p v-else class="loading">Loading…</p>
    <p class="visually-hidden" role="status">{{ announced }}</p>
  </main>
</template>
