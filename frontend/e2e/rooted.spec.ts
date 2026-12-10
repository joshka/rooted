import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { expect, test } from '@playwright/test';

const currentDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(currentDir, '..', '..');
const screenshotDir = path.join(repoRoot, '.artifacts', 'playwright', 'screenshots');
const useRepoAsScanRoot = process.env.ROOTED_E2E_SCAN_ROOT === '..';

test('overview scan flow works end-to-end @screenshots', async ({ page }) => {
  await fs.mkdir(screenshotDir, { recursive: true });

  await page.goto('/overview');
  await expect(page.getByRole('heading', { name: 'Current disk usage' })).toBeVisible();
  await page.getByRole('button', { name: 'Run scan' }).click();

  await expect(page.getByRole('heading', { name: 'Current disk usage' })).toBeVisible();
  await expect(page.locator('text=Visible size')).toBeVisible();
  await expect(page.locator('text=Largest direct children')).toBeVisible();
  await expect(page.locator('tbody tr')).not.toHaveCount(0);
  await expect(page.getByRole('cell', { name: useRepoAsScanRoot ? 'frontend' : 'alpha', exact: true })).toBeVisible();

  await page.screenshot({
    path: path.join(screenshotDir, 'overview.png'),
    fullPage: true,
  });
});

test('overview fills in by itself when a running scan finishes', async ({ page }) => {
  // Show the page a scan that has not saved anything yet, then let it see the real results.
  let requests = 0;
  await page.route('**/api/overview*', async (route) => {
    const response = await route.fetch();
    const overview = await response.json();
    requests += 1;
    if (requests === 1) {
      overview.effective_scan.current_scan.status = 'running';
      overview.children = [];
    }
    await route.fulfill({ response, json: overview });
  });

  await page.goto('/overview');

  await expect(page.locator('tbody tr')).not.toHaveCount(0);
  expect(requests).toBeGreaterThan(1);
});

test('treemap, path detail, and scans pages render after a scan @screenshots', async ({ page }) => {
  await fs.mkdir(screenshotDir, { recursive: true });

  await page.goto('/overview');
  const runScanButton = page.getByRole('button', { name: 'Run scan' });
  await expect(runScanButton).toBeVisible();

  if (await runScanButton.isVisible()) {
    await runScanButton.click();
  }
  await expect(page.locator('.scan-chip').first()).toBeVisible();
  await expect(page.locator('text=Visible size')).toBeVisible();
  await expect(page.getByRole('cell', { name: useRepoAsScanRoot ? 'frontend' : 'alpha', exact: true })).toBeVisible();
  const rootPath = await page.locator('select').inputValue();
  const rootName = path.basename(rootPath);

  await page.goto(`/treemap?root_path=${encodeURIComponent(rootPath)}&path=${encodeURIComponent(rootPath)}`);
  await expect(page.getByRole('heading', { name: new RegExp(rootName, 'i') })).toBeVisible();
  await expect(page.getByText('Click a block to drill into that subpath.')).toBeVisible();
  await expect(page.locator('.treemap-panel canvas')).toHaveCount(1);
  await page.waitForTimeout(500);
  await page.screenshot({
    path: path.join(screenshotDir, 'treemap.png'),
    fullPage: true,
  });

  await page.goto(`/path?root_path=${encodeURIComponent(rootPath)}&path=${encodeURIComponent(rootPath)}`);
  await expect(page.getByRole('heading', { name: 'Children' })).toBeVisible();
  await expect(page.locator('tbody tr')).not.toHaveCount(0);
  await expect(page.getByRole('cell', { name: useRepoAsScanRoot ? 'backend' : 'alpha', exact: true })).toBeVisible();
  await expect(page.getByRole('cell', { name: useRepoAsScanRoot ? 'frontend' : 'beta', exact: true })).toBeVisible();
  await page.screenshot({
    path: path.join(screenshotDir, 'path-detail.png'),
    fullPage: true,
  });

  await page.goto('/scans');
  await expect(page.getByRole('heading', { name: 'Scan history' })).toBeVisible();
  await expect(page.locator('tbody tr')).not.toHaveCount(0);
  await page.screenshot({
    path: path.join(screenshotDir, 'scans.png'),
    fullPage: true,
  });
});
