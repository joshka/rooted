<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from 'vue';

import type { IssueCause, IssuesResponse } from '../composables/api';

const props = defineProps<{
  cause: IssueCause;
  /** How many there are, which can be more than the server lists. */
  count: number;
  load: (cause: IssueCause, from: number) => Promise<IssuesResponse>;
}>();

const TITLES: Record<IssueCause, string> = {
  permission_denied: 'Permission denied',
  read_error: 'Read error',
  other: 'Other problems',
  disappeared: 'Disappeared during the scan',
};
const PERMISSIONS_DOCS =
  'https://github.com/joshka/rooted/blob/main/docs/deployment.md#which-user-it-runs-as';

const issues = shallowRef<IssuesResponse['issues']>([]);
const listedCount = ref(0);
const isLoading = ref(false);
const error = ref<string | null>(null);
/** Every permission problem has the same message, which the title already gives. */
const hasMessages = computed(() => props.cause === 'read_error' || props.cause === 'other');

async function loadMore() {
  isLoading.value = true;
  error.value = null;
  try {
    const page = await props.load(props.cause, issues.value.length);
    issues.value = [...issues.value, ...page.issues];
    listedCount.value = page.listed_count;
  } catch (value) {
    error.value = value instanceof Error ? value.message : String(value);
  }
  isLoading.value = false;
}
onMounted(loadMore);
</script>

<template>
  <section class="unreadable-group">
    <h3>{{ TITLES[cause] }} ({{ count.toLocaleString('en') }})</h3>
    <p v-if="cause === 'permission_denied'">
      The user that rooted runs as may not read these. In a container, change
      <a :href="PERMISSIONS_DOCS" target="_blank" rel="noreferrer">the user and how the folder is mounted</a>.
    </p>
    <p v-else-if="cause === 'read_error'">The disk or network failed. The disk may need checking.</p>
    <p v-else-if="cause === 'disappeared'">
      Deleted or moved before they could be read. This is normal, and nothing is missing from the sizes.
    </p>
    <ul>
      <li v-for="issue in issues" :key="issue.id">
        {{ issue.path }}
        <small v-if="hasMessages">{{ issue.message }}</small>
      </li>
    </ul>
    <p v-if="error" class="error-banner" role="alert">{{ error }}</p>
    <button v-if="error || issues.length < listedCount" :disabled="isLoading" @click="loadMore">Show more</button>
    <p v-else-if="!isLoading && listedCount < count">
      Only the first {{ listedCount.toLocaleString('en') }} found are listed.
    </p>
  </section>
</template>
