<script setup lang="ts">
import { computed } from 'vue';

import type { Box } from '../tree/layout';
import { hasRoomForName } from '../tree/layout';
import { figureOf, labelOf } from '../tree/paint';

const props = defineProps<{ box: Box; color: string }>();

const figure = computed(() => figureOf(props.box));
// Leave out text that would not fit. Names that are only a little too long end in an ellipsis.
const showName = computed(() => hasRoomForName(props.box.rect));
const showFigure = computed(
  () => showName.value && props.box.change !== 0 && props.box.rect.h > 46 && props.box.rect.w > 20 + figure.value.length * 7,
);
const showMark = computed(() => props.box.unreadable > 0 && props.box.rect.w >= 24 && props.box.rect.h >= 24);
</script>

<template>
  <button class="tile" :class="{ incomplete: box.unreadable > 0 }" :style="{ background: color }" :aria-label="labelOf(box)">
    <i v-if="showMark" class="incomplete-mark"></i>
    <b v-if="showName">{{ box.name }}</b>
    <small v-if="showFigure">{{ figure }}</small>
  </button>
</template>
