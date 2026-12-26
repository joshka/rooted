import { defineConfig } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const frontendDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(frontendDir, '..');
const port = process.env.ROOTED_E2E_PORT ?? '3000';
const artifactsDir = path.join(repoRoot, '.artifacts', 'playwright');

export default defineConfig({
  testDir: './e2e',
  timeout: 60_000,
  expect: {
    timeout: 10_000,
  },
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 2 : 0,
  reporter: [['list']],
  outputDir: path.join(artifactsDir, 'test-results'),
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  webServer: {
    command: 'node ./e2e/start-rooted.mjs',
    url: `http://127.0.0.1:${port}/api/scans`,
    // The tests start scans, so never run them against a server that is already there.
    reuseExistingServer: false,
    timeout: 120_000,
    cwd: frontendDir,
  },
});
