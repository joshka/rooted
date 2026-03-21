<script setup lang="ts">
defineProps<{
  freshness: 'fresh' | 'stale' | 'scanning' | 'unknown';
}>();
</script>

<template>
  <span class="freshness-badge" :data-freshness="freshness">
    {{ freshness }}
  </span>
</template>

