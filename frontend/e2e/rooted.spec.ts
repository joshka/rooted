import path from 'node:path';
import { fileURLToPath } from 'node:url';

import type { Page } from '@playwright/test';
import { expect, test } from '@playwright/test';

const currentDir = path.dirname(fileURLToPath(import.meta.url));
const screenshotDir = path.resolve(currentDir, '..', '..', '.artifacts', 'playwright', 'screenshots');
const useRepoAsScanRoot = process.env.ROOTED_E2E_SCAN_ROOT === '..';
const rootName = useRepoAsScanRoot ? 'rooted' : 'scan-root';
const folderName = useRepoAsScanRoot ? 'backend' : 'alpha';

function screenshot(page: Page, name: string) {
  return page.screenshot({ path: path.join(screenshotDir, `${name}.png`) });
}

const currentFolder = (page: Page) => page.getByRole('navigation', { name: 'Folder' }).locator('[aria-current]');
/** The treemap, without the folder that is still zooming away. */
const treemap = (page: Page) => page.locator('.tree-layer:not([inert])');
/** The name band of a top-level folder. */
const folder = (page: Page, name: string) =>
  treemap(page).getByRole('group', { name, exact: true }).getByRole('button', { name: new RegExp(`^${name}, `) });
const tile = (page: Page, name: string) =>
  treemap(page).getByRole('button', { name: new RegExp(`^${name}, `) });

test('a first scan fills the treemap @screenshots', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'Scan now' }).click();
  await expect(folder(page, folderName)).toBeVisible();
  await expect(page.getByText(/^Updated /)).toBeVisible();
  await screenshot(page, 'treemap');

  await page.getByRole('link', { name: 'Scans' }).click();
  await expect(page.getByRole('heading', { name: 'Scan history' })).toBeVisible();
  await screenshot(page, 'scans');
  await page.locator('tbody a').first().click();
  await expect(page.getByText(/^As it was on /)).toBeVisible();
  await expect(folder(page, folderName)).toBeVisible();
});

test('a folder opens with a click, and every way back works', async ({ page }) => {
  await page.goto('/');

  const waysBack = [
    () => page.goBack(),
    () => page.keyboard.press('Backspace'),
    () => page.keyboard.press('Escape'),
    () => page.getByRole('navigation', { name: 'Folder' }).getByText('scan-root').click(),
  ];
  for (const goBack of waysBack) {
    await folder(page, 'alpha').click();
    await expect(currentFolder(page)).toHaveText('alpha');
    await expect(page).toHaveURL(/path=[^&]*alpha/);
    await expect(folder(page, 'alpha')).toHaveCount(0);
    await expect(tile(page, 'report.txt')).toBeVisible();

    await goBack();
    await expect(currentFolder(page)).toHaveText('scan-root');
    await expect(folder(page, 'alpha')).toBeVisible();
  }
});

test('the keyboard can open a folder and return to where it was', async ({ page }) => {
  await page.goto('/');
  await folder(page, 'beta').focus();
  await expect(page.locator('.description')).toContainText('/beta');
  await page.keyboard.press('Enter');
  await expect(currentFolder(page)).toHaveText('beta');
  await page.keyboard.press('Tab');
  await expect(tile(page, 'log.txt')).toBeFocused();
  await page.keyboard.press('Backspace');
  await expect(folder(page, 'beta')).toBeFocused();
});

test('a link opens its folder directly', async ({ page }) => {
  await page.goto('/');
  await folder(page, 'alpha').click();
  await expect(currentFolder(page)).toHaveText('alpha');
  const link = page.url();

  await page.goto('/scans');
  await page.goto(link);
  await expect(currentFolder(page)).toHaveText('alpha');
  await expect(tile(page, 'report.txt')).toBeVisible();

  await page.goto(link.replace('alpha', 'missing'));
  await expect(page.getByRole('alert')).toBeVisible();
  await page.getByRole('link', { name: 'Go to the top' }).click();
  await expect(currentFolder(page)).toHaveText('scan-root');
});

test('fits a phone, with reduced motion', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'dark' });
  await page.goto('/');
  await tile(page, 'alpha').click();
  await expect(currentFolder(page)).toHaveText('alpha');
  await expect(page.locator('.tree-layer')).toHaveCount(1);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});

test('fills in by itself when a running scan finishes', async ({ page }) => {
  // Show the page a scan that has not saved anything yet, then let it see the real results.
  let requests = 0;
  await page.route('**/api/tree*', async (route) => {
    const response = await route.fetch();
    const tree = await response.json();
    requests += 1;
    if (requests === 1) {
      tree.running_scan = { ...tree.scan, status: 'running', completed_at: null };
      tree.scan = null;
      tree.node.children = [];
      tree.node.other = null;
    }
    await route.fulfill({ response, json: tree });
  });

  await page.goto('/');
  await expect(page.getByText('Folders appear here as they finish.')).toBeVisible();
  await expect(folder(page, 'alpha')).toBeVisible();
});
