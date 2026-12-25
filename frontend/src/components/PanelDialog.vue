<script setup lang="ts">
import { onMounted, ref } from 'vue';

defineProps<{ title: string }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
onMounted(() => dialog.value!.showModal());
</script>

<template>
  <!-- The browser keeps focus inside, closes on Escape and gives focus back afterwards. -->
  <dialog ref="dialog" class="panel" :aria-label="title" @close="emit('close')">
    <header class="panel-header">
      <h2>{{ title }}</h2>
      <button @click="dialog!.close()">Close</button>
    </header>
    <slot />
  </dialog>
</template>
