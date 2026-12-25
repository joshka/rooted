<script setup lang="ts">
defineProps<{ roots: Array<{ path: string; name: string }>; selected: string }>();
const emit = defineEmits<{ change: [value: string] }>();
</script>

<template>
  <select
    aria-label="Scanned folder"
    :value="selected"
    @change="emit('change', ($event.target as HTMLSelectElement).value)"
  >
    <option value="">All folders</option>
    <option v-for="root in roots" :key="root.path" :value="root.path">{{ root.name }}</option>
  </select>
</template>
