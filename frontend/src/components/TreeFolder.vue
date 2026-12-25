<script setup lang="ts">
import { computed } from 'vue';

import { formatBytes } from '../composables/format';
import { folderColor, tileColor } from '../tree/colors';
import type { Box, Target } from '../tree/layout';
import { BAND_HEIGHT } from '../tree/layout';
import { position } from '../tree/position';
import TreeTile from './TreeTile.vue';

const props = defineProps<{ box: Box; tone: number }>();
const emit = defineEmits<{ open: [target: Target]; describe: [box: Box | null] }>();

const size = computed(() => formatBytes(props.box.size));
const showSize = computed(() => props.box.rect.w > 100 + props.box.name.length * 8);
</script>

<template>
  <div class="folder" role="group" :aria-label="box.name" :style="{ background: folderColor(tone, box.isWaiting) }">
    <button
      class="folder-band"
      :data-path="box.path"
      :style="{ height: `${BAND_HEIGHT}px` }"
      :aria-label="`${box.name}, ${size}`"
      @click="box.opens && emit('open', box.opens)"
      @pointerenter="emit('describe', box)"
      @pointerleave="emit('describe', null)"
      @focus="emit('describe', box)"
      @blur="emit('describe', null)"
    >
      <b>{{ box.name }}</b>
      <small v-if="showSize">{{ size }}</small>
    </button>
    <TreeTile
      v-for="child in box.children"
      :key="child.key"
      :box="child"
      :color="tileColor(tone, child.index, child.isWaiting)"
      :data-path="child.kind === 'more' ? undefined : child.path"
      :style="position(child.rect)"
      @click="child.opens ? emit('open', child.opens) : emit('describe', child)"
      @pointerenter="emit('describe', child)"
      @pointerleave="emit('describe', null)"
      @focus="emit('describe', child)"
      @blur="emit('describe', null)"
    />
  </div>
</template>
