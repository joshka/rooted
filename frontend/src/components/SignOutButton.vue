<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { getSession } from '../composables/session';

const signedIn = ref(false);

onMounted(async () => {
  signedIn.value = (await getSession()).signed_in;
});
</script>

<template>
  <form v-if="signedIn" method="post" action="/auth/sign-out">
    <button type="submit">Sign out</button>
  </form>
</template>
