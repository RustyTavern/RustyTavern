// SPDX-License-Identifier: AGPL-3.0-or-later

// Split view (#412, ARCHITECTURE.md 13.1): a tab docked beside the front one
// on wide screens, a divider that resizes, Settings pages opening beside, and
// on a phone a settings page over the current view that back returns from.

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

test.describe('desktop', () => {
  test.skip(({ isMobile }) => isMobile, 'two panes need a wide window');

  test('a tab docks beside, keeps its draft through swap and undock', { tag: '@phone' }, async ({ page }) => {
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

  test('dragging a tab to the right edge docks it; the divider resizes and is kept', { tag: '@phone' }, async ({ page }) => {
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

  test('settings pages open beside and reuse the side pane', { tag: '@phone' }, async ({ page }) => {
    await start(page);
    await openChat(page, 0);
    await page.getByRole('button', { name: 'Settings' }).first().click();
    await expect(main(page).getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();

    await main(page).getByRole('button', { name: 'Connections…' }).click();
    await expect(side(page).getByRole('heading', { name: 'Connections', level: 1 })).toBeVisible();
    await expect(main(page).getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
    const count = await tabs(page).count();

    await main(page).getByRole('button', { name: 'Presets…', exact: true }).click();
    await expect(side(page).getByRole('heading', { name: 'Presets', level: 1 })).toBeVisible();
    await expect(tabs(page)).toHaveCount(count);
    await expect(tabs(page).filter({ hasText: 'Connections' })).toHaveCount(0);

    // Ctrl+click opens a normal tab in the main pane instead.
    await main(page).getByRole('button', { name: 'World Info…' }).click({ modifiers: ['Control'] });
    await expect(main(page).getByRole('heading', { name: 'World Info', level: 1 })).toBeVisible();
    await expect(side(page).getByRole('heading', { name: 'Presets', level: 1 })).toBeVisible();
    await expect(tabs(page)).toHaveCount(count + 1);
  });

  test('in browser-tab mode a settings button opens beside, not a browser tab', { tag: '@phone' }, async ({ page, context }) => {
    await start(page);
    await page.getByRole('button', { name: 'Settings' }).first().click();
    await main(page).getByRole('radio').nth(1).check();
    await expect(main(page).getByRole('radio').nth(1)).toBeChecked();
    await main(page).getByRole('button', { name: 'Connections…' }).click();
    await expect(side(page).getByRole('heading', { name: 'Connections', level: 1 })).toBeVisible();
    expect(context.pages()).toHaveLength(1);
    // No tab bar in this mode: the side pane has its own close button.
    await page.getByRole('button', { name: 'Close side pane' }).click();
    await expect(side(page)).toHaveCount(0);
    // Put the setting back for the other tests on this server.
    await main(page).getByRole('radio').nth(0).check();
    await expect(main(page).getByRole('radio').nth(0)).toBeChecked();
  });
});

test.describe('phone', () => {
  test.skip(({ isMobile }) => !isMobile, 'one pane on a phone');

  test('a settings page opens over Settings and back returns', { tag: '@phone' }, async ({ page }) => {
    await start(page);
    await page.getByRole('button', { name: 'Settings', exact: true }).last().click();
    const pane = page.locator('.pane:not(.hidden)');
    await expect(pane.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();

    await pane.getByRole('button', { name: 'Connections…' }).click();
    await expect(pane.getByRole('heading', { name: 'Connections', level: 1 })).toBeVisible();
    await expect(side(page)).toHaveCount(0);

    await page.goBack();
    await expect(pane.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
    await expect(page.locator('.pane').filter({ has: page.getByRole('heading', { name: 'Connections', level: 1 }) })).toHaveCount(0);
  });
});
