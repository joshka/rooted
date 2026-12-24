<script setup lang="ts">
import { computed } from 'vue';

import { formatBytes } from '../composables/format';
import type { Box } from '../tree/layout';

const props = defineProps<{ box: Box; color: string }>();

const size = computed(() => formatBytes(props.box.size));
// Leave out text that would not fit. Names that are only a little too long end in an ellipsis.
const showName = computed(() => props.box.rect.w > 52 && props.box.rect.h > 28);
const showSize = computed(
  () => showName.value && props.box.rect.h > 46 && props.box.rect.w > 20 + size.value.length * 7,
);
</script>

<template>
  <button class="tile" :style="{ background: color }" :aria-label="`${box.name}, ${size}`">
    <b v-if="showName">{{ box.name }}</b>
    <small v-if="showSize">{{ size }}</small>
  </button>
</template>
