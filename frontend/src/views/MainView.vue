<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, watchEffect } from 'vue';
import { useRoute, useRouter } from 'vue-router';

import DescriptionLine from '../components/DescriptionLine.vue';
import FolderPath from '../components/FolderPath.vue';
import RootSelector from '../components/RootSelector.vue';
import SignOutButton from '../components/SignOutButton.vue';
import TreeMap from '../components/TreeMap.vue';
import { listScans, runScan } from '../composables/api';
import { useTree } from '../composables/useTree';
import type { Box, Target } from '../tree/layout';

const route = useRoute();
const router = useRouter();

/** A value from the address, which is where this screen keeps its state. */
function inAddress(name: string): string | undefined {
  const value = route.query[name];
  return typeof value === 'string' && value ? value : undefined;
}

const scanId = computed(() => inAddress('scan_id'));
const { tree, error, reload, toneOf } = useTree(() => ({
  rootPath: inAddress('root_path'),
  path: inAddress('path'),
  scanId: scanId.value,
}));

const roots = ref<string[]>([]);
const scanError = ref<string | null>(null);
const described = shallowRef<Box | null>(null);

/** The folder on screen. The address changes first, so these follow the loaded folder. */
const isRoot = computed(() => !tree.value || tree.value.path === tree.value.root_path);
const from = computed(() => {
  const wanted = Number(inAddress('from'));
  const isLoaded = tree.value?.path === (inAddress('path') ?? tree.value?.root_path);
  return isLoaded && wanted > 0 && wanted < tree.value!.node.children.length ? Math.floor(wanted) : 0;
});

function open(target: Target) {
  if (!tree.value) return;
  const { root_path, path } = tree.value;
  if (target.path === path && target.from === from.value) return;
  router.push({
    query: {
      root_path,
      path: target.path === root_path ? undefined : target.path,
      scan_id: scanId.value,
      from: target.from || undefined,
    },
  });
}

function openRoot(rootPath: string) {
  router.push({ query: { root_path: rootPath } });
}

function goUp(event: KeyboardEvent) {
  if (event.key !== 'Backspace' && event.key !== 'Escape') return;
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.target instanceof Element && event.target.closest('input, select, textarea, dialog')) return;
  if (!tree.value) return;
  const parent = tree.value.breadcrumbs.at(-2);
  if (from.value > 0) open({ path: tree.value.path, from: 0 });
  else if (parent) open({ path: parent.path, from: 0 });
  else return;
  event.preventDefault();
}

async function startScan() {
  scanError.value = null;
  try {
    await runScan(tree.value?.root_path);
  } catch (value) {
    scanError.value = value instanceof Error ? value.message : String(value);
  }
  await reload();
}

onMounted(async () => {
  window.addEventListener('keydown', goUp);
  // The list only matters when there are several roots, so the screen works without it.
  roots.value = await listScans().then((list) => list.configured_roots, () => []);
});
onUnmounted(() => window.removeEventListener('keydown', goUp));

watchEffect(() => {
  document.title = tree.value && !isRoot.value ? `${tree.value.node.name} · rooted` : 'rooted';
});
</script>

<template>
  <main class="main-screen">
    <header class="top-bar">
      <FolderPath
        v-if="tree"
        :breadcrumbs="tree.breadcrumbs"
        @open="open({ path: $event, from: 0 })"
      />
      <div class="top-bar-actions">
        <RootSelector
          v-if="tree && roots.length > 1"
          :roots="roots"
          :selected="tree.root_path"
          @change="openRoot"
        />
        <RouterLink v-if="scanId" :to="{ query: { ...route.query, scan_id: undefined } }">Latest</RouterLink>
        <RouterLink to="/scans">Scans</RouterLink>
        <button :disabled="!tree || !!tree.running_scan" @click="startScan">Scan now</button>
        <SignOutButton />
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
        :tone-of="(path) => toneOf(tree!.root_path, path)"
        @open="open"
        @describe="described = $event"
      >
        <template v-if="!tree.scan" #empty>
          {{ tree.running_scan ? 'Scanning. Folders appear here as they finish.' : 'Nothing has been scanned yet.' }}
        </template>
      </TreeMap>
      <DescriptionLine :tree="tree" :box="described" :is-old-scan="!!scanId" />
    </template>
    <p v-else class="loading">Loading…</p>
  </main>
</template>
