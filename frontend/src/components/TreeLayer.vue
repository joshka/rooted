<script setup lang="ts">
import { tileColor } from '../tree/colors';
import type { Box, Target } from '../tree/layout';
import { position } from '../tree/position';
import TreeFolder from './TreeFolder.vue';
import TreeTile from './TreeTile.vue';

defineProps<{ boxes: Box[]; toneOf: (path: string) => number }>();
const emit = defineEmits<{ open: [target: Target]; describe: [box: Box | null] }>();
</script>

<template>
  <div class="tree-layer">
    <template v-for="box in boxes" :key="box.key">
      <TreeFolder
        v-if="box.kind === 'folder'"
        :box="box"
        :tone="toneOf(box.path)"
        :style="position(box.rect)"
        @open="emit('open', $event)"
        @describe="emit('describe', $event)"
      />
      <TreeTile
        v-else
        :box="box"
        :color="tileColor(toneOf(box.path), box.index, box.isWaiting)"
        :data-path="box.kind === 'more' ? undefined : box.path"
        :style="position(box.rect)"
        @click="box.opens ? emit('open', box.opens) : emit('describe', box)"
        @pointerenter="emit('describe', box)"
        @pointerleave="emit('describe', null)"
        @focus="emit('describe', box)"
        @blur="emit('describe', null)"
      />
    </template>
  </div>
</template>
