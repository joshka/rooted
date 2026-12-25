<script setup lang="ts">
import { computed } from 'vue';

import type { Box, Target } from '../tree/layout';
import { BAND_HEIGHT } from '../tree/layout';
import type { Paint } from '../tree/paint';
import { figureOf, labelOf } from '../tree/paint';
import { position } from '../tree/position';
import TreeTile from './TreeTile.vue';

const props = defineProps<{ box: Box; paint: Paint }>();
const emit = defineEmits<{ open: [target: Target]; describe: [box: Box | null] }>();

const figure = computed(() => figureOf(props.box));
const showFigure = computed(() => props.box.change !== 0 && props.box.rect.w > 100 + props.box.name.length * 8);
</script>

<template>
  <div class="folder" role="group" :aria-label="box.name" :style="{ background: paint(box) }">
    <button
      class="folder-band"
      :data-path="box.path"
      :style="{ height: `${BAND_HEIGHT}px` }"
      :aria-label="labelOf(box)"
      @click="box.opens && emit('open', box.opens)"
      @pointerenter="emit('describe', box)"
      @pointerleave="emit('describe', null)"
      @focus="emit('describe', box)"
      @blur="emit('describe', null)"
    >
      <b>{{ box.name }}</b>
      <small v-if="showFigure">{{ figure }}</small>
      <i v-if="box.unreadable > 0" class="incomplete-mark"></i>
    </button>
    <TreeTile
      v-for="child in box.children"
      :key="child.key"
      :box="child"
      :color="paint(child)"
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
