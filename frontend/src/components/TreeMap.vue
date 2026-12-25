<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';

import type { TreeNode } from '../composables/api';
import { formatBytes } from '../composables/format';
import type { Box, Rect, Target } from '../tree/layout';
import { boxAt, layoutTree } from '../tree/layout';
import type { Paint } from '../tree/paint';
import { contains } from '../tree/path';
import TreeLayer from './TreeLayer.vue';

const props = defineProps<{
  node: TreeNode;
  /** Leave out this many of the largest items, to show the ones folded away. */
  from: number;
  paint: Paint;
  /** Whether sizes are changing, in which case tiles glide to their new places. */
  isLive: boolean;
}>();
const emit = defineEmits<{ open: [target: Target]; describe: [box: Box | null] }>();

const map = ref<HTMLElement | null>(null);
const width = ref(0);
const height = ref(0);

// New sizes wait while the pointer is down, so that a click opens what was under it.
const pressed = shallowRef<TreeNode | null>(null);
const shownNode = computed(() => pressed.value ?? props.node);

const boxes = computed(() => layoutTree(shownNode.value, props.from, width.value, height.value));
const layerKey = computed(() => `${props.node.path}#${props.from}`);

function release() {
  // The click event comes after pointerup.
  setTimeout(() => (pressed.value = null));
}

const observer = new ResizeObserver(([entry]) => {
  width.value = entry.contentRect.width;
  height.value = entry.contentRect.height;
});
onMounted(() => {
  observer.observe(map.value!);
  window.addEventListener('pointerup', release);
  window.addEventListener('pointercancel', release);
});
onUnmounted(() => {
  observer.disconnect();
  window.removeEventListener('pointerup', release);
  window.removeEventListener('pointercancel', release);
});

/** How the next change of folder should look: into a box, or back out to one. */
let zoom: { rect: Rect; inwards: boolean } | null = null;
let previous = { path: props.node.path, from: props.from, boxes: [] as Box[] };

watch(layerKey, async () => {
  pressed.value = null;
  emit('describe', null);
  const { path } = props.node;
  const wentUp = contains(path, previous.path) || (path === previous.path && props.from < previous.from);
  zoom = zoomFrom(previous, { path, from: props.from, boxes: boxes.value });
  const cameFrom = previous.path;
  await nextTick();
  // The button that was used is gone, so give the keyboard somewhere sensible to continue from.
  const origin = wentUp ? boxAt(boxes.value, cameFrom) : null;
  const button = origin && currentLayer()?.querySelector<HTMLElement>(`[data-path="${CSS.escape(origin.path)}"]`);
  (button ?? map.value)?.focus({ preventScroll: true });
});
watch(
  [boxes, layerKey],
  () => {
    previous = { path: props.node.path, from: props.from, boxes: boxes.value };
  },
  { flush: 'post', immediate: true },
);

// A tile can disappear while it has the focus, for example because it now counts as small.
watch(
  boxes,
  () => {
    const hadFocus = map.value?.contains(document.activeElement);
    nextTick(() => {
      if (hadFocus && !map.value?.contains(document.activeElement)) map.value?.focus({ preventScroll: true });
    });
  },
  { flush: 'pre' },
);

function currentLayer() {
  return map.value?.querySelector('.tree-layer:not([inert])');
}

type View = typeof previous;

function zoomFrom(before: View, after: View): typeof zoom {
  if (before.path === after.path) {
    const inwards = after.from > before.from;
    const more = (inwards ? before : after).boxes.find((box) => box.kind === 'more');
    return more ? { rect: more.mapRect, inwards } : null;
  }
  const inwards = contains(before.path, after.path);
  const box = inwards ? boxAt(before.boxes, after.path) : boxAt(after.boxes, before.path);
  return box && (inwards || contains(after.path, before.path)) ? { rect: box.mapRect, inwards } : null;
}

const small = ({ x, y, w, h }: Rect) =>
  `translate(${x}px, ${y}px) scale(${w / width.value}, ${h / height.value})`;
const large = ({ x, y, w, h }: Rect) =>
  `scale(${width.value / w}, ${height.value / h}) translate(${-x}px, ${-y}px)`;

function animate(layer: Element, isEntering: boolean, done: () => void) {
  if (!zoom || matchMedia('(prefers-reduced-motion: reduce)').matches) return done();
  const { rect, inwards } = zoom;
  const away = { transform: inwards === isEntering ? small(rect) : large(rect), opacity: 0 };
  const shown = { transform: 'none', opacity: 1 };
  layer.animate(isEntering ? [away, shown] : [shown, away], {
    duration: 260,
    easing: 'cubic-bezier(.2, .7, .2, 1)',
    fill: isEntering ? 'none' : 'forwards',
  }).onfinish = done;
}

function leave(layer: Element, done: () => void) {
  layer.toggleAttribute('inert', true);
  animate(layer, false, done);
}
</script>

<template>
  <div
    ref="map"
    class="tree-map"
    :class="{ live: isLive }"
    role="region"
    tabindex="-1"
    :aria-label="`${node.name}, ${formatBytes(node.size_bytes)}`"
    @pointerdown="pressed = node"
  >
    <Transition :css="false" @enter="(layer, done) => animate(layer, true, done)" @leave="leave">
      <TreeLayer
        :key="layerKey"
        :boxes="boxes"
        :paint="paint"
        @open="emit('open', $event)"
        @describe="emit('describe', $event)"
      />
    </Transition>
    <p v-if="boxes.length === 0 && width > 0" class="tree-empty"><slot name="empty">This folder is empty.</slot></p>
  </div>
</template>
