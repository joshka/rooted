<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';

const props = defineProps<{
  breadcrumbs: Array<{ path: string; name: string }>;
  /** Whether there is a list of roots above this one. */
  hasList?: boolean;
}>();
const emit = defineEmits<{ open: [path: string] }>();

const nav = ref<HTMLElement | null>(null);

// When the path is too long to show, the folder being viewed matters more than the top.
watch(
  () => props.breadcrumbs,
  async () => {
    await nextTick();
    if (nav.value) nav.value.scrollLeft = nav.value.scrollWidth;
  },
  { immediate: true },
);
</script>

<template>
  <nav ref="nav" class="folder-path" aria-label="Folder">
    <template v-if="hasList">
      <RouterLink to="/" aria-current-value="false">Folders</RouterLink>
      <span aria-hidden="true">/</span>
    </template>
    <template v-for="(crumb, index) in breadcrumbs" :key="crumb.path">
      <span v-if="index > 0" aria-hidden="true">/</span>
      <button
        :aria-current="index === breadcrumbs.length - 1 ? 'page' : undefined"
        @click="emit('open', crumb.path)"
      >
        {{ crumb.name }}
      </button>
    </template>
  </nav>
</template>
