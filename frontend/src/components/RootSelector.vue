<script setup lang="ts">
defineProps<{
  roots: string[];
  selected: string;
}>();

const emit = defineEmits<{
  change: [value: string];
}>();
</script>

<template>
  <label class="root-selector">
    <span class="label">Scan root</span>
    <select :value="selected" @change="emit('change', ($event.target as HTMLSelectElement).value)">
      <option v-for="root in roots" :key="root" :value="root">{{ root }}</option>
    </select>
  </label>
</template>

