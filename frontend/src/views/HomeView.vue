<script setup lang="ts">
import { onMounted, shallowRef } from 'vue';
import { useRoute } from 'vue-router';

import RootList from '../components/RootList.vue';
import { listScans } from '../composables/api';
import type { RootStatus } from '../composables/api';
import MainView from './MainView.vue';

const route = useRoute();
const roots = shallowRef<RootStatus[] | null>(null);

onMounted(async () => {
  // If this fails, the folder screen asks again and shows what is wrong.
  roots.value = await listScans().then((list) => list.roots, () => []);
});
</script>

<template>
  <MainView v-if="route.query.root_path || (roots && roots.length < 2)" />
  <RootList v-else-if="roots" :roots="roots" />
  <p v-else class="loading">Loading…</p>
</template>
