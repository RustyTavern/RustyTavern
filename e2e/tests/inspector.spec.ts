// SPDX-License-Identifier: AGPL-3.0-or-later

// The request inspector (PRM-15, #184): the request a reply actually sent,
// what changed since the one before, and no API key on the page. Runs at
// phone width.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { chooseIndex } from '../lib/select.ts';

test.describe.configure({ mode: 'serial' });
test.use({ viewport: { width: 390, height: 844 } });

const KEY = 'sk-e2e-inspector-secret-0042';

let env: Env;
let openai: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('inspector', { cards: 1, chats: 1, quickReplies: false });
  openai = await startFakeModel({ kind: 'openai', reply: 'The bridge is closed tonight.', delayMs: 5 });
  const conn = await env.api.addConnection(`${openai.url}/v1`, { kind: 'openai_chat', api_key: KEY });
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await openai?.close();
  cleanScratch();
});

test('a sent request is shown with its parts, changes since the last one, and no key', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  for (const [i, text] of ['May I cross?', 'What is the toll?'].entries()) {
    await box.fill(text);
    await box.press('Enter');
    await expect(page.getByText('The bridge is closed tonight.', { exact: true })).toHaveCount(i + 1);
  }
  await expect.poll(() => openai.requests.length).toBe(2);

  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const dialog = page.getByRole('dialog');
  const picker = dialog.getByRole('combobox', { name: 'Which request' });
  await expect(picker).toBeVisible();
  // The preview, then the newest sent request.
  await picker.click();
  await expect(page.locator(`[id="${await picker.getAttribute('aria-controls')}"]`).getByRole('option')).toHaveCount(3);
  await page.keyboard.press('Escape');
  await chooseIndex(picker, 1);
  await expect(dialog.getByText(/as stored with the reply/)).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Send' })).toHaveCount(0);

  // The parts add up to the total shown.
  const parts = dialog.locator('details:not(.lore) summary .small');
  const counts = (await parts.allInnerTexts()).map((s) => Number(s.replace(/\D/g, '')));
  const total = Number((await dialog.locator('.partsbar strong').innerText()).replace(/\D/g, ''));
  expect(counts.reduce((a, b) => a + b, 0)).toBe(total);

  // The second request added the first reply and the second question.
  await expect(dialog.getByText(/Since the request before: 2 added, 0 removed, 0 changed/)).toBeVisible();
  await dialog.getByLabel('Only changes').check();
  await expect(dialog.locator('.badge')).toHaveText(['Added', 'Added']);

  // No key anywhere on the page, in any tab.
  for (const tab of ['Parts', 'Messages', 'Request']) {
    await dialog.getByRole('tab', { name: tab }).click();
    expect(await page.content()).not.toContain(KEY);
  }

  // Nothing is wider than the phone screen.
  const wide = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(wide).toBeLessThanOrEqual(390);
});
