<script setup lang="ts">
import { ref, shallowRef } from 'vue';

import type { Suggestion, SuggestionResponse } from '../composables/api';
import { getSuggestions } from '../composables/api';
import { formatBytes } from '../composables/format';
import PanelDialog from './PanelDialog.vue';

const props = defineProps<{ rootPath: string }>();
const emit = defineEmits<{ close: []; open: [path: string] }>();

const LEVELS = [
  { level: 'usually_safe', title: 'Usually safe', total: 'usually_safe_bytes' },
  { level: 'check_first', title: 'Check first', total: 'check_first_bytes' },
] as const;

const found = shallowRef<SuggestionResponse | null>(null);
const error = ref<string | null>(null);
const copied = ref<string | null>(null);
getSuggestions(props.rootPath).then(
  (response) => (found.value = response),
  (value) => (error.value = value instanceof Error ? value.message : String(value)),
);

const at = (level: Suggestion['level']) => found.value!.suggestions.filter((item) => item.level === level);
const shown = (path: string) => path.slice(props.rootPath.length).replace(/^\//, '');

/** Browsers only allow this over HTTPS or on this computer. Elsewhere the text can be selected. */
async function copy(item: Suggestion) {
  try {
    await navigator.clipboard.writeText(item.command!);
    copied.value = item.path;
  } catch {
    copied.value = null;
  }
}
</script>

<template>
  <PanelDialog title="Clean up" @close="emit('close')">
    <p class="panel-note">rooted never deletes anything. Look at each one before you clear it.</p>
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <template v-else-if="found">
      <p v-if="!found.scan" class="panel-note">Nothing has been scanned yet.</p>
      <p v-else-if="!found.suggestions.length" class="panel-note">The last scan found nothing to suggest.</p>
      <template v-for="group in LEVELS" :key="group.level">
        <section v-if="at(group.level).length" :aria-label="group.title">
          <h3>{{ group.title }} · {{ formatBytes(found[group.total]) }}</h3>
          <ul class="panel-list">
            <li v-for="item in at(group.level)" :key="item.path">
              <button :title="item.path" @click="emit('open', item.path)">
                <span class="panel-name">
                  <b>{{ shown(item.path) }}</b>
                  <small>{{ item.reason }}</small>
                </span>
                <span>{{ formatBytes(item.size_bytes) }}</span>
              </button>
              <div v-if="item.command" class="panel-command">
                <code>{{ item.command }}</code>
                <button class="panel-action" :aria-label="`Copy ${item.command}`" @click="copy(item)">
                  {{ copied === item.path ? 'Copied' : 'Copy' }}
                </button>
                <small>{{ item.command_note }}</small>
              </div>
            </li>
          </ul>
        </section>
      </template>
    </template>
  </PanelDialog>
</template>
