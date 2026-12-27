// SPDX-License-Identifier: AGPL-3.0-or-later

// Split view (#412, ARCHITECTURE.md 13.1): a tab docked beside the front one
// on wide screens, and a divider that resizes. Settings beside a chat is in
// settings-index.spec.ts.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('split-view', { cards: 3, chats: 3, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const main = (page: Page) => page.locator('.pane[data-pane="main"]');
const side = (page: Page) => page.locator('.pane[data-pane="side"]');
const tabs = (page: Page) => page.locator('.bar [role="tab"]');

async function start(page: Page): Promise<void> {
  await page.goto(env.server.url);
  await page.evaluate(() => {
    localStorage.removeItem('rt.tabs');
    localStorage.removeItem('rt.split.side_width');
  });
  await page.reload();
  await expect(page.locator('.list .row').first()).toBeVisible();
}

async function openChat(page: Page, n: number): Promise<void> {
  await page.locator('.list .row').nth(n).click();
}

test('a tab docks beside, keeps its draft through swap and undock', async ({ page }) => {
  await start(page);
  await openChat(page, 0);
  await openChat(page, 1);
  await expect(tabs(page)).toHaveCount(2);

  await tabs(page).nth(0).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Open beside' }).click();
  await expect(side(page)).toBeVisible();
  await expect(main(page)).toBeVisible();
  await expect(page.locator('[role="separator"]')).toBeVisible();

  const draft = 'Typed in the side pane.';
  await side(page).locator('textarea[aria-label="Message"]').fill(draft);

  await tabs(page).nth(0).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Swap panes' }).click();
  await expect(main(page).locator('textarea[aria-label="Message"]')).toHaveValue(draft);

  // Tab shortcuts act on the focused pane: Ctrl+W closes the side tab only.
  await side(page).locator('textarea[aria-label="Message"]').click();
  await page.keyboard.press('Control+w');
  await expect(side(page)).toHaveCount(0);
  await expect(tabs(page)).toHaveCount(1);
  await expect(main(page).locator('textarea[aria-label="Message"]')).toHaveValue(draft);

  // Undock: the side tab goes back to being a normal tab, its draft kept.
  await openChat(page, 2);
  await tabs(page).nth(0).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Open beside' }).click();
  await expect(side(page).locator('textarea[aria-label="Message"]')).toHaveValue(draft);
  await tabs(page).nth(0).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Show as a normal tab' }).click();
  await expect(side(page)).toHaveCount(0);
  await expect(tabs(page)).toHaveCount(2);
  await tabs(page).nth(0).click();
  await expect(main(page).locator('textarea[aria-label="Message"]')).toHaveValue(draft);
});

test('dragging a tab to the right edge docks it; the divider resizes and is kept', async ({ page }) => {
  await start(page);
  await openChat(page, 0);
  await openChat(page, 1);

  const tab = (await tabs(page).nth(1).boundingBox())!;
  await page.mouse.move(tab.x + tab.width / 2, tab.y + tab.height / 2);
  await page.mouse.down();
  await page.mouse.move(tab.x + 40, tab.y + 60, { steps: 5 });
  const zone = page.getByRole('region', { name: 'Drop here to open beside' });
  await expect(zone).toBeVisible();
  const z = (await zone.boundingBox())!;
  await page.mouse.move(z.x + z.width / 2, z.y + z.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(side(page)).toBeVisible();

  const before = (await side(page).boundingBox())!.width;
  const d = (await page.locator('[role="separator"]').boundingBox())!;
  await page.mouse.move(d.x + d.width / 2, d.y + 100);
  await page.mouse.down();
  await page.mouse.move(d.x - 120, d.y + 100, { steps: 6 });
  await page.mouse.up();
  const after = (await side(page).boundingBox())!.width;
  expect(after).toBeGreaterThan(before + 100);

  await page.reload();
  await expect(side(page)).toBeVisible();
  expect(Math.abs((await side(page).boundingBox())!.width - after)).toBeLessThan(4);
});

// #584: a file dropped on a tab must not move the tab dragged earlier.
test('a file dropped on a tab does not reorder tabs', async ({ page }) => {
  await start(page);
  await openChat(page, 0);
  await openChat(page, 1);
  await openChat(page, 2);
  await expect(tabs(page)).toHaveCount(3);
  const titles = () => tabs(page).locator('.t').allTextContents();
  const before = await titles();

  // An earlier tab drag, ended without a drop on the bar.
  const first = tabs(page).nth(0);
  await first.dispatchEvent('dragstart');
  await first.dispatchEvent('dragend');

  // Drop a file on the third tab.
  const dt = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.items.add(new File(['x'], 'pic.png', { type: 'image/png' }));
    return d;
  });
  await tabs(page).nth(2).dispatchEvent('dragover', { dataTransfer: dt });
  await tabs(page).nth(2).dispatchEvent('drop', { dataTransfer: dt });
  expect(await titles()).toEqual(before);
});
