<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue';

import type { HistoryPoint } from '../composables/api';
import { formatDate, formatSize, formatTime } from '../composables/format';
import type { ExistingPoint } from '../composables/sizeChart';
import { axisTicks, closestPoint, runs, timeOf } from '../composables/sizeChart';

const props = defineProps<{ points: HistoryPoint[]; shownScanId: number | null }>();
const emit = defineEmits<{ open: [scanId: number] }>();

const HEIGHT = 130;
const TOP = 10;
const BOTTOM = 106;
const LEFT = 64;
const RIGHT = 10;

const chart = ref<SVGSVGElement | null>(null);
const width = ref(600);
const observer = new ResizeObserver(([entry]) => (width.value = entry.contentRect.width));
onMounted(() => observer.observe(chart.value!));
onUnmounted(() => observer.disconnect());

const lines = computed(() => runs(props.points));
const existing = computed(() => lines.value.flat());
const ticks = computed(() => {
  const sizes = existing.value.map((point) => point.size_bytes);
  return axisTicks(Math.min(...sizes), Math.max(...sizes));
});
// Times without the folder count too, so that its absence can be seen.
const start = computed(() => timeOf(props.points[0]));
const end = computed(() => timeOf(props.points[props.points.length - 1]));

function x(point: HistoryPoint): number {
  const span = end.value - start.value;
  const share = span > 0 ? (timeOf(point) - start.value) / span : 0.5;
  return LEFT + share * (width.value - LEFT - RIGHT);
}
function y(size: number): number {
  const [low, high] = [ticks.value[0].size, ticks.value[ticks.value.length - 1].size];
  return BOTTOM - ((size - low) / (high - low)) * (BOTTOM - TOP);
}
const path = (run: ExistingPoint[]) =>
  run.map((point, index) => `${index ? 'L' : 'M'}${x(point)} ${y(point.size_bytes)}`).join('');

const pointed = shallowRef<ExistingPoint | null>(null);
const shown = computed(() => existing.value.find((point) => point.scan_id === props.shownScanId));
const described = computed(() => pointed.value ?? shown.value ?? existing.value.at(-1)!);

function pointAt(event: PointerEvent | MouseEvent) {
  const left = chart.value!.getBoundingClientRect().left;
  const share = (event.clientX - left - LEFT) / Math.max(1, width.value - LEFT - RIGHT);
  pointed.value = closestPoint(existing.value, start.value + share * (end.value - start.value)) ?? null;
}
function openPointed(event: MouseEvent) {
  pointAt(event);
  if (pointed.value) emit('open', pointed.value.scan_id);
}
</script>

<template>
  <p class="chart-readout">
    <b>{{ formatSize(described.size_bytes, described.unreadable_count) }}</b> {{ formatTime(described.completed_at) }}
  </p>
  <svg
    ref="chart"
    class="size-chart"
    :height="HEIGHT"
    role="img"
    aria-label="Size over time. The same figures are in the table below."
    @pointermove="pointAt"
    @pointerleave="pointed = null"
    @click="openPointed"
  >
    <g v-for="tick in ticks" :key="tick.size" class="axis">
      <line :x1="LEFT" :x2="width - RIGHT" :y1="y(tick.size)" :y2="y(tick.size)" />
      <text :x="LEFT - 8" :y="y(tick.size)" text-anchor="end" dominant-baseline="middle">{{ tick.label }}</text>
    </g>
    <g class="axis">
      <text :x="LEFT" :y="HEIGHT - 6">{{ formatDate(points[0].completed_at) }}</text>
      <text v-if="end > start" :x="width - RIGHT" :y="HEIGHT - 6" text-anchor="end">
        {{ formatDate(points[points.length - 1].completed_at) }}
      </text>
    </g>
    <template v-for="run in lines" :key="run[0].scan_id">
      <path v-if="run.length > 1" class="line" :d="path(run)" />
      <circle v-else class="dot" :cx="x(run[0])" :cy="y(run[0].size_bytes)" r="4" />
    </template>
    <line v-if="pointed" class="crosshair" :x1="x(pointed)" :x2="x(pointed)" :y1="TOP" :y2="BOTTOM" />
    <circle class="dot" :cx="x(described)" :cy="y(described.size_bytes)" r="5" />
  </svg>
</template>
