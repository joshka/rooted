<script setup lang="ts">
import * as echarts from 'echarts';
import { nextTick, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';

import FreshnessBadge from '../components/FreshnessBadge.vue';
import type { Freshness, TreemapResponse } from '../composables/api';
import { getTreemap } from '../composables/api';
import { formatBytes, freshnessLabel } from '../composables/format';
import { buildTreemapDatum } from './treemapStyle';

const route = useRoute();
const router = useRouter();
const chartElement = ref<HTMLElement | null>(null);
const payload = ref<TreemapResponse | null>(null);
const error = ref<string | null>(null);

let chart: echarts.ECharts | null = null;

async function loadTreemap() {
  const rootPath = route.query.root_path?.toString();
  const path = route.query.path?.toString() || rootPath || '';
  if (!path) return;

  try {
    payload.value = await getTreemap(rootPath, path);
    error.value = null;
    await nextTick();
    renderChart();
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
}

function renderChart() {
  if (!chartElement.value || !payload.value) return;
  if (!chart) {
    chart = echarts.init(chartElement.value);
    chart.on('click', (params) => {
      const data = params.data as { path?: string } | null | undefined;
      const nextPath = typeof data?.path === 'string' ? data.path : null;
      if (nextPath) {
        void router.push({ path: '/treemap', query: { root_path: route.query.root_path, path: nextPath } });
      }
    });
  }

  chart.setOption({
    tooltip: {
      formatter: (params: { data: { path: string; value: number; freshness: Freshness } }) =>
        `${params.data.path}<br/>${formatBytes(params.data.value)}<br/>${freshnessLabel(params.data.freshness)}`,
    },
    series: [
      {
        type: 'treemap',
        roam: false,
        nodeClick: false,
        breadcrumb: { show: false },
        data: payload.value.children.map((child, index) => buildTreemapDatum(child, index)),
        itemStyle: {
          gapWidth: 3,
        },
        label: {
          show: true,
          formatter: '{b}',
          color: '#182026',
        },
      },
    ],
  });
}

onMounted(loadTreemap);
watch(() => route.fullPath, loadTreemap);
</script>

<template>
  <section class="view">
    <header class="view-header">
      <div>
        <p class="eyebrow">Treemap</p>
        <h1>{{ payload?.summary.name || 'Treemap' }}</h1>
      </div>
      <FreshnessBadge v-if="payload" :freshness="payload.summary.freshness" />
    </header>
    <p v-if="error" class="error-banner">{{ error }}</p>
    <p v-else-if="!payload" class="subtle">Loading treemap…</p>
    <div v-else>
      <p class="subtle">Click a block to drill into that subpath.</p>
      <div class="treemap-legend subtle" aria-label="Treemap freshness legend">
        <span class="treemap-legend-item">
          <span class="treemap-legend-swatch" data-freshness="fresh"></span>
          Fresh
        </span>
        <span class="treemap-legend-item">
          <span class="treemap-legend-swatch" data-freshness="scanning"></span>
          Scanning
        </span>
        <span class="treemap-legend-item">
          <span class="treemap-legend-swatch" data-freshness="stale"></span>
          Stale
        </span>
        <span class="treemap-legend-item">
          <span class="treemap-legend-swatch" data-freshness="unknown"></span>
          Unknown
        </span>
      </div>
      <div ref="chartElement" class="treemap-panel"></div>
    </div>
  </section>
</template>
