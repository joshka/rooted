<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue';

/** Holds the actions that are used least, so that the top bar fits on small screens. */
const menu = ref<HTMLDetailsElement | null>(null);

function close() {
  if (menu.value) menu.value.open = false;
}

function closeWithEscape(event: KeyboardEvent) {
  if (!menu.value?.open) return;
  // Escape also leaves the folder on screen, which should take another press.
  event.stopPropagation();
  close();
  menu.value.querySelector('summary')?.focus();
}

function closeFromOutside(event: Event) {
  if (event.target instanceof Node && !menu.value?.contains(event.target)) close();
}

onMounted(() => {
  document.addEventListener('pointerdown', closeFromOutside);
  document.addEventListener('focusin', closeFromOutside);
});
onUnmounted(() => {
  document.removeEventListener('pointerdown', closeFromOutside);
  document.removeEventListener('focusin', closeFromOutside);
});
</script>

<template>
  <details ref="menu" class="more-menu" @keydown.esc="closeWithEscape">
    <summary>More</summary>
    <div class="more-menu-items" @click="close"><slot /></div>
  </details>
</template>
