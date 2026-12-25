import { defineConfig } from 'vitest/config';
import vue from '@vitejs/plugin-vue';

const backend = process.env.ROOTED_API_URL ?? 'http://127.0.0.1:3000';

export default defineConfig({
  plugins: [vue()],
  server: {
    port: 5173,
    proxy: {
      '/api': backend,
      '/auth': backend,
    },
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
    exclude: ['e2e/**'],
  },
});
