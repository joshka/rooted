<script setup lang="ts">
</script>

<template>
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <span class="brand-mark">rooted</span>
        <p>Filesystem usage over time</p>
      </div>
      <nav class="nav">
        <RouterLink to="/overview">Overview</RouterLink>
        <RouterLink to="/treemap">Treemap</RouterLink>
        <RouterLink to="/path">Path Detail</RouterLink>
        <RouterLink to="/scans">Scans</RouterLink>
      </nav>
    </aside>
    <main class="content">
      <RouterView />
    </main>
  </div>
</template>

