// SPDX-License-Identifier: AGPL-3.0-or-later

// Settings, Reply settings: empty fields show the value that will be used, and
// every field has an info popover that opens by click or keyboard and closes
// with Esc. Runs on the desktop and the phone projects.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openFold, openSettings } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('generation-help', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openPage(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Reply settings');
  await openFold(page, 'More samplers');
  await openFold(page, 'Limits');
}

const FIELDS = [
  'Reply length', 'Context size', 'Temperature', 'Min P', 'Top P', 'Top K', 'Typical P',
  'Tail free sampling', 'Top A', 'Repetition penalty', 'Repetition penalty range', 'Presence penalty',
  'Frequency penalty', 'DRY multiplier', 'DRY base', 'DRY allowed length', 'DRY range', 'XTC threshold', 'XTC probability',
  'Mirostat mode', 'Mirostat tau', 'Mirostat eta', 'Seed', 'World Info scan depth', 'World Info budget',
  'Finish cut-off sentences', 'Finishing budget',
];

test('placeholders show real values, never the bare word default', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  await expect(page.getByRole('spinbutton', { name: 'Reply length' })).toHaveAttribute('placeholder', '300');
  await expect(page.getByRole('spinbutton', { name: 'World Info scan depth' })).toHaveAttribute('placeholder', '2');
  for (const name of FIELDS.slice(2, 23)) {
    const ph = await page.getByRole('spinbutton', { name, exact: true }).getAttribute('placeholder');
    expect(ph, name).toBe('Server default');
  }
});

test('every field has an info control', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  for (const name of FIELDS) {
    await expect(page.getByRole('button', { name: `About ${name}`, exact: true }), name).toBeVisible();
  }
});

test('popover opens by click and keyboard, closes with Esc and outside tap', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const btn = page.getByRole('button', { name: 'About Temperature', exact: true });
  await btn.click();
  const pop = page.getByRole('note');
  await expect(pop).toContainText('0.7 to 1.2');
  await expect(btn).toHaveAttribute('aria-expanded', 'true');
  const box = await pop.boundingBox();
  const vw = page.viewportSize()!.width;
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(vw);

  await page.keyboard.press('Escape');
  await expect(pop).toHaveCount(0);
  await expect(btn).toBeFocused();

  await page.keyboard.press('Enter');
  await expect(pop).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(pop).toHaveCount(0);

  await btn.click();
  await expect(pop).toBeVisible();
  await page.getByRole('heading', { name: 'Style' }).click();
  await expect(pop).toHaveCount(0);
});
