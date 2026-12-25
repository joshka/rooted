import fs from 'node:fs';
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

  await page.getByText('More', { exact: true }).click();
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

test('search works from the keyboard', async ({ page }) => {
  await page.goto('/');
  await expect(folder(page, 'alpha')).toBeVisible();
  await page.keyboard.press('/');
  const panel = page.getByRole('dialog', { name: 'Search' });
  await expect(panel.getByText(/^Largest files here/)).toBeVisible();
  await page.keyboard.type('REPORT');
  await expect(panel.getByRole('button', { name: /^report\.txt/ })).toBeVisible();
  await expect(panel.getByRole('listitem')).toHaveCount(1);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(currentFolder(page)).toHaveText('alpha');
  await expect(tile(page, 'report.txt')).toBeFocused();
});

test('clean-up suggestions open in the treemap', async ({ page }) => {
  await page.route('**/api/suggestions*', async (route) => {
    const response = await route.fetch();
    const found = await response.json();
    // The fixture is too small to suggest anything by itself.
    found.suggestions = [
      {
        path: `${found.scan.root_path}/alpha/report.txt`,
        size_bytes: 2048,
        level: 'check_first',
        reason: 'Old rotated log',
        command: 'echo clean',
        command_note: 'Removes nothing.',
      },
    ];
    await route.fulfill({ response, json: found });
  });
  await page.goto('/');
  await page.getByText('More', { exact: true }).click();
  await page.getByRole('button', { name: 'Clean up' }).click();
  const panel = page.getByRole('dialog', { name: 'Clean up' });
  await expect(panel.getByRole('button', { name: 'Copy echo clean' })).toBeVisible();
  await panel.getByRole('button', { name: /^alpha\/report\.txt/ }).click();
  await expect(currentFolder(page)).toHaveText('alpha');
  await expect(tile(page, 'report.txt')).toBeFocused();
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

/** Pretend a scan is running, without events, so the page has to ask for each status itself. */
async function pretendToScan(page: Page, percents: number[]) {
  await page.route('**/api/events*', (route) => route.fulfill({ status: 503 }));
  await page.route('**/api/status*', async (route) => {
    const response = await route.fetch();
    const status = await response.json();
    status.running_scan = { ...status.completed_scan, id: 999, status: 'running', completed_at: null };
    status.estimated_percent = percents.length > 1 ? percents.shift() : percents[0];
    status.progress = {
      scan_id: 999,
      current_path: '/somewhere/deep',
      files_processed: 1200,
      dirs_processed: 34,
      bytes_observed: 2048,
      updated_at: new Date().toISOString(),
    };
    await route.fulfill({ response, json: status });
  });
}

test('progress moves by itself, even without events', async ({ page }) => {
  await pretendToScan(page, [40, 41]);
  await page.goto('/');
  await expect(page.getByText('Scanning, 40%')).toBeVisible();
  await expect(page.getByText('1,234 items, 2.0 KiB so far, reading /somewhere/deep')).toBeVisible();
  await expect(page.getByText('Scanning, 41%')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Stop scan' })).toBeEnabled();
});

test('a click opens what was pressed, even if the layout changes under the pointer', async ({ page }) => {
  await pretendToScan(page, [40]);
  let betaIsHuge = false;
  let changedResponses = 0;
  await page.route('**/api/tree*', async (route) => {
    const response = await route.fetch();
    const tree = await response.json();
    if (betaIsHuge && tree.path === tree.root_path) {
      tree.node.children.find((child: { name: string }) => child.name === 'beta').size_bytes *= 1000;
      changedResponses += 1;
    }
    await route.fulfill({ response, json: tree });
  });
  await page.goto('/');
  const alpha = await folder(page, 'alpha').boundingBox();
  await page.mouse.move(alpha!.x + alpha!.width / 2, alpha!.y + alpha!.height / 2);
  await page.mouse.down();
  betaIsHuge = true;
  await expect.poll(() => changedResponses).toBeGreaterThan(1);
  await page.mouse.up();
  await expect(currentFolder(page)).toHaveText('alpha');
});

test('growth shows what changed since another scan', async ({ page }) => {
  const scanRoot = path.resolve(screenshotDir, '..', 'scan-root');
  fs.writeFileSync(path.join(scanRoot, 'alpha', 'new.bin'), Buffer.alloc(200_000, 1));
  fs.rmSync(path.join(scanRoot, 'beta', 'log.txt'));

  await page.goto('/');
  await expect(folder(page, 'alpha')).toBeVisible();
  await page.getByRole('button', { name: 'Scan now' }).click();
  await expect(page.getByRole('status')).toHaveText('Scan finished');
  await page.getByRole('button', { name: 'Growth' }).click();

  await expect(page).toHaveURL(/compare_scan_id=\d+/);
  await expect(folder(page, 'alpha')).toHaveAccessibleName(/^alpha, \+/);
  await expect(page.getByText(/^From .* to /)).toBeVisible();
  const list = page.getByRole('region', { name: 'Biggest changes' });
  await expect(list.getByRole('row', { name: /^alpha\/new.bin \+/ })).toBeVisible();
  await expect(list.getByRole('row', { name: /^beta\/log.txt −.* deleted$/ })).toBeVisible();
  await expect(list.getByRole('row', { name: /^Total \+/ })).toBeVisible();

  // The address holds the comparison, and the other direction works too.
  await page.reload();
  await expect(folder(page, 'alpha')).toHaveAccessibleName(/^alpha, \+/);
  const url = new URL(page.url());
  const [older, newer] = await page.evaluate(async (older) => {
    const { scans } = await (await fetch('/api/scans')).json();
    return [older, String(scans[0].id)];
  }, url.searchParams.get('compare_scan_id')!);
  await page.goto(`/?scan_id=${older}&compare_scan_id=${newer}`);
  await expect(folder(page, 'alpha')).toHaveAccessibleName(/^alpha, −/);

  await page.getByRole('group', { name: 'Show' }).getByRole('button', { name: 'Size' }).click();
  await expect(folder(page, 'alpha')).toHaveAccessibleName(/iB$/);
  await expect(list).toHaveCount(0);
});

test('what could not be read is marked and explained', async ({ page }) => {
  test.skip(process.getuid?.() === 0, 'permissions do not stop root');
  const locked = path.resolve(screenshotDir, '..', 'scan-root', 'alpha', 'locked');
  fs.mkdirSync(locked);
  fs.chmodSync(locked, 0);
  try {
    await page.goto('/');
    await expect(folder(page, 'alpha')).toBeVisible();
    await page.getByRole('button', { name: 'Scan now' }).click();
    await page.getByRole('button', { name: '1 item could not be read', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: '1 item could not be read' });
    await expect(dialog.getByRole('heading', { name: 'Permission denied (1)' })).toBeVisible();
    await expect(dialog.getByRole('listitem')).toContainText('/alpha/locked');
    await expect(dialog.getByRole('link')).toHaveAttribute('href', /which-user-it-runs-as$/);

    // Escape closes the dialog without also leaving the folder.
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(folder(page, 'alpha')).toHaveAccessibleName(/^alpha, ≥ .* 1 item could not be read$/);
    await expect(tile(page, 'beta')).toHaveAccessibleName(/^beta, \d+ B$/);
    await expect(page.locator('.description')).toContainText('Using ≥');
  } finally {
    // Later runs have to be able to delete it.
    fs.chmodSync(locked, 0o700);
    fs.rmdirSync(locked);
  }
});

test('every item in a large folder can be reached', async ({ page }) => {
  const large = path.resolve(screenshotDir, '..', 'scan-root', 'large');
  fs.mkdirSync(large);
  for (let i = 10; i < 60; i += 1) fs.writeFileSync(path.join(large, `${i}.bin`), Buffer.alloc((100 - i) * 8192, 1));

  await page.goto('/');
  await expect(folder(page, 'alpha')).toBeVisible();
  await page.getByRole('button', { name: 'Scan now' }).click();
  // Most of it would be folded, so it is one plain tile.
  await tile(page, 'large').click();
  await expect(tile(page, '10.bin')).toBeVisible();
  await expect(tile(page, '59.bin')).toHaveCount(0);

  // The server lists 40 at once, and there is room for all of them.
  await tile(page, '10 more').click();
  await expect(tile(page, '59.bin')).toBeVisible();
  await page.mouse.move(0, 0);
  await expect(page.locator('.description')).toContainText('largest items');
  await page.keyboard.press('Backspace');
  await expect(tile(page, '10.bin')).toBeVisible();
});

test('size over time matches the scan each point opens', async ({ page }) => {
  const alpha = path.resolve(screenshotDir, '..', 'scan-root', 'alpha');
  await page.goto(`/?${new URLSearchParams({ path: alpha })}`);
  await expect(currentFolder(page)).toHaveText('alpha');
  await page.getByRole('button', { name: 'Over time' }).click();
  await expect(page).toHaveURL(/history=30d/);
  const history = page.getByRole('region', { name: 'Size over time' });
  await expect(history.getByRole('img', { name: /^Size over time/ })).toBeVisible();

  // Every listed size is the one shown when that scan is opened.
  await history.getByText('Show as a table').click();
  const rows = history.getByRole('row').filter({ has: page.getByRole('button') });
  const count = await rows.count();
  expect(count).toBeGreaterThan(1);
  const sizes = new Set<string>();
  // The latest is open already, so it comes last.
  for (let step = 1; step <= count; step += 1) {
    const index = step % count;
    const size = await rows.nth(index).getByRole('cell').nth(1).innerText();
    sizes.add(size);
    const opened = page.waitForResponse((response) => response.url().includes('/api/tree'));
    await rows.nth(index).getByRole('button').press('Enter');
    await opened;
    await expect(page.locator('.description')).toContainText(size);
  }
  expect(sizes.size).toBeGreaterThan(1);
  await expect(page).not.toHaveURL(/scan_id=/);

  // A click on the chart opens the closest scan, here the oldest.
  const chart = (await history.locator('svg').boundingBox())!;
  await page.mouse.click(chart.x + 70, chart.y + chart.height / 2);
  await expect(page).toHaveURL(/scan_id=\d+/);
  await expect(page.getByText(/^As it was on /)).toBeVisible();

  await history.getByRole('button', { name: '1 year' }).click();
  await expect(page).toHaveURL(/history=1y/);
  await page.getByRole('button', { name: 'Over time' }).click();
  await expect(history).toHaveCount(0);
});
