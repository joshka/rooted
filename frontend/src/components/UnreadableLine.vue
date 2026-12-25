<script setup lang="ts">
import { ref, shallowRef } from 'vue';

import type { IssueCause, IssuesQuery, IssuesResponse, TreeResponse } from '../composables/api';
import { getIssues } from '../composables/api';
import { formatUnreadable } from '../composables/format';
import UnreadableGroup from './UnreadableGroup.vue';

const props = defineProps<{ tree: TreeResponse; scanId?: string }>();

const dialog = ref<HTMLDialogElement | null>(null);
/** What the dialog shows. It stays as it was opened, even if a scan finishes meanwhile. */
const details = shallowRef<IssuesResponse | null>(null);
const error = ref<string | null>(null);
let query: IssuesQuery = {};

const load = (cause: IssueCause, from: number) => getIssues({ ...query, cause, from });

async function open() {
  query = { rootPath: props.tree.root_path, path: props.tree.path, scanId: props.scanId };
  details.value = null;
  error.value = null;
  dialog.value?.showModal();
  try {
    details.value = await getIssues(query);
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
}
</script>

<template>
  <div class="unreadable">
    <button v-if="tree.node.unreadable_count > 0" class="unreadable-line" @click="open">
      <i class="incomplete-mark" aria-hidden="true"></i>
      <span>{{ formatUnreadable(tree.node.unreadable_count) }}</span>
    </button>
    <dialog ref="dialog" aria-labelledby="unreadable-title" @click.self="dialog?.close()">
      <div class="dialog-content">
        <header>
          <h2 id="unreadable-title">
            {{ details ? formatUnreadable(details.unreadable_count) : 'What could not be read' }}
          </h2>
          <button @click="dialog?.close()">Close</button>
        </header>
        <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
        <p v-else-if="!details" class="loading">Loading…</p>
        <template v-else>
          <p>Sizes marked with ≥ do not include them, so the real size is larger.</p>
          <UnreadableGroup
            v-for="{ cause, count } in details.causes"
            :key="cause"
            :cause="cause"
            :count="count"
            :load="load"
          />
        </template>
      </div>
    </dialog>
  </div>
</template>
