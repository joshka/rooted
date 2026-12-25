<script setup lang="ts">
defineProps<{ roots: string[]; selected: string }>();
const emit = defineEmits<{ change: [value: string] }>();
</script>

<template>
  <select
    aria-label="Scanned folder"
    :value="selected"
    @change="emit('change', ($event.target as HTMLSelectElement).value)"
  >
    <option v-for="root in roots" :key="root" :value="root">{{ root }}</option>
  </select>
</template>
