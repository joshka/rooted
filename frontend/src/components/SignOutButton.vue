<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { getSession } from '../composables/session';

const signedIn = ref(false);

onMounted(async () => {
  signedIn.value = (await getSession()).signed_in;
});
</script>

<template>
  <form v-if="signedIn" class="sign-out" method="post" action="/auth/sign-out">
    <button type="submit">Sign out</button>
  </form>
</template>

<style scoped>
.sign-out {
  margin-top: 2rem;
}

button {
  padding: 0.5rem 1rem;
  border: 1px solid rgba(255, 255, 255, 0.3);
  border-radius: 14px;
  background: none;
  color: rgba(255, 255, 255, 0.8);
  font: inherit;
  cursor: pointer;
}
</style>
