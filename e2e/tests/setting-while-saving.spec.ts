// SPDX-License-Identifier: AGPL-3.0-or-later

// Changes made while an earlier one is still being saved (#1217): a press on a
// row that is about to move, and a number typed again after a refused save.

import { expect, type Locator, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('setting-while-saving', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test.beforeEach(async () => {
  for (const key of ['prompt_parts_order', 'sampler.min_p', 'history_keep_newest']) await env.api.setUserSetting(key, null);
});

const entries = async () => (await env.api.get<any>('/api/settings?scope=user')).entries;
const storedParts = async () => ((await entries()).prompt_parts_order?.value ?? []).map((r: any) => r.part) as string[];
const order = (page: Page) => page.getByTestId('prompt-order');
const parts = (page: Page) => order(page).getByRole('listitem').evaluateAll((rows) => rows.map((r) => (r as HTMLElement).dataset.part));
const up = (page: Page) => order(page).getByRole('button', { name: 'Move Summary up' });
const toast = (page: Page) => page.locator('.toast').filter({ hasText: /changed somewhere else|another tab/ }).first();

async function open(page: Page, name: string) {
  await page.goto(env.server.url);
  await openSettings(page, name);
}

/**
 * Keeps requests to the settings from going out until `release`. The route
 * stays on: taking it off can hide the page's next request from Playwright.
 */
async function hold(page: Page, method: 'GET' | 'POST') {
  let release = () => {};
  let waiting = 0;
  const held = new Promise<void>((done) => (release = done));
  await page.route(/\/api\/settings(\?scope=user)?$/, async (route) => {
    if (route.request().method() !== method) return route.fallback();
    waiting++;
    await held;
    await route.continue();
  });
  return { release, waiting: () => waiting };
}

/** Presses the mouse on `button` where it is now, without letting go. */
async function pressDown(page: Page, button: Locator) {
  const at = (await button.boundingBox())!;
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
}

async function openOrder(page: Page) {
  await open(page, 'Prompt');
  await expect(up(page)).toBeVisible();
  await up(page).scrollIntoViewIfNeeded();
  expect((await parts(page)).indexOf('summary')).toBe(10);
}

scenario('a press that is under way when an earlier move is saved counts too', { tag: '@phone' }, async ({ page }) => {
  const saves = await Given('a move that is still being saved', async () => {
    await openOrder(page);
    const saves = await hold(page, 'POST');
    await pressDown(page, up(page));
    await page.mouse.up();
    await expect.poll(saves.waiting).toBe(1);
    return saves;
  });

  await When('the button is pressed again, and the save ends during that press', async () => {
    await pressDown(page, up(page));
    saves.release();
    await expect.poll(async () => (await storedParts()).indexOf('summary')).toBe(9);
    await expect.poll(async () => (await parts(page)).indexOf('summary')).toBe(9);
    await page.mouse.up();
  });

  await Then('both moves are stored', () => expect.poll(async () => (await storedParts()).indexOf('summary')).toBe(8));
});

scenario('a part moves at once, and its button keeps the focus', { tag: '@phone' }, async ({ page }) => {
  const saves = await Given('saves that take long', async () => {
    await openOrder(page);
    return hold(page, 'POST');
  });

  await When('a part is moved up three times with the keyboard', async () => {
    await up(page).focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('Enter');
  });

  await Then('it is at its new place before anything is saved', async () => {
    await expect.poll(async () => (await parts(page)).indexOf('summary')).toBe(7);
    await expect(up(page)).toBeFocused();
    expect(await storedParts()).toEqual([]);
  });
  await And('all three moves are stored', async () => {
    saves.release();
    await expect.poll(async () => (await storedParts()).indexOf('summary')).toBe(7);
    expect((await parts(page)).indexOf('summary')).toBe(7);
  });
});

scenario('an order changed elsewhere takes the place of a move that was not saved yet', { tag: '@phone' }, async ({ page }) => {
  const saves = await Given('a move that is shown and still being saved', async () => {
    await openOrder(page);
    const saves = await hold(page, 'POST');
    await up(page).click();
    await expect.poll(async () => (await parts(page)).indexOf('summary')).toBe(9);
    return saves;
  });

  await When('the order was changed elsewhere before the save arrives', async () => {
    await env.api.setUserSetting('prompt_parts_order', [{ part: 'summary', on: true }, { part: 'world_info_before', on: true }]);
    saves.release();
  });

  await Then('the page says so and shows the order from elsewhere', async () => {
    await expect(toast(page)).toBeVisible();
    await expect.poll(async () => (await parts(page)).slice(0, 2)).toEqual(['summary', 'world_info_before']);
    expect((await storedParts())[0]).toBe('summary');
  });
});

scenario('a move that cannot be saved is taken back', { tag: '@phone' }, async ({ page }) => {
  let refuse = () => {};
  await Given('a move that is shown and still being saved', async () => {
    await openOrder(page);
    const held = new Promise<void>((done) => (refuse = done));
    await page.route('**/api/settings', async (route) => {
      if (route.request().method() !== 'POST') return route.fallback();
      await held;
      await route.fulfill({ status: 500, json: { error: 'internal', message: 'The disk is full.', outcome: 'not_applied' } });
    });
    await up(page).click();
    await expect.poll(async () => (await parts(page)).indexOf('summary')).toBe(9);
  });

  await When('the server cannot save it', () => refuse());

  await Then('the stored order is shown again', async () => {
    await expect(page.locator('.toast').first()).toBeVisible();
    await expect.poll(async () => (await parts(page)).indexOf('summary')).toBe(10);
  });
});

for (const { on, key, box, mine, theirs } of [
  { on: 'Reply settings', key: 'sampler.min_p', box: (page: Page) => page.getByTestId('reply-sampler.min_p'), mine: 0.2, theirs: 0.05 },
  { on: 'Long chats', key: 'history_keep_newest', box: (page: Page) => page.locator('[data-setting="history_keep_newest"] input').filter({ visible: true }), mine: 7, theirs: 5 },
]) {
  scenario(`the same number typed again after a refused save is kept (${on})`, { tag: '@phone' }, async ({ page }) => {
    const reads = await Given('a number that was refused, because it was changed elsewhere', async () => {
      await open(page, on);
      await expect(box(page)).toBeVisible();
      const reads = await hold(page, 'GET');
      let first = true;
      await page.route('**/api/settings', async (route) => {
        if (!first || route.request().method() !== 'POST') return route.fallback();
        first = false;
        await env.api.setUserSetting(key, theirs);
        await route.continue();
      });
      await box(page).fill(String(mine));
      await box(page).press('Tab');
      await expect(toast(page)).toBeVisible();
      await expect(box(page)).toHaveValue(String(theirs));
      await expect.poll(reads.waiting).toBeGreaterThan(0);
      return reads;
    });

    await When('it is typed again before the page has read the settings again', async () => {
      const read = page.waitForResponse((r) => r.url().endsWith('/api/settings?scope=user'));
      await box(page).fill(String(mine));
      reads.release();
      await (await read).finished();
      // The page puts the answer in place after this.
      await page.evaluate(() => new Promise((done) => setTimeout(done, 50)));
    });

    await Then('it stays in the box', () => expect(box(page)).toHaveValue(String(mine)));
    await And('it is saved', async () => {
      await box(page).press('Tab');
      await expect.poll(async () => (await entries())[key]?.value).toBe(mine);
    });
  });
}
