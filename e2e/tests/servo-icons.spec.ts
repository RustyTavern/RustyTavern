// SPDX-License-Identifier: AGPL-3.0-or-later

// Icons in the Servo desktop window (#1102). Servo draws an icon without
// knowing its text color, so the window runs
// crates/rt-servo-host/src/icons.js in every page, which writes the color into
// the icon. This runs it the way the window does, on the real app. What Servo
// then draws is covered by crates/rt-servo-host/tests/icons.rs.

import { readFileSync } from 'node:fs';
import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';

const ICONS = readFileSync(new URL('../../crates/rt-servo-host/src/icons.js', import.meta.url), 'utf8');

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('servo-icons', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** Opens the app as the Servo window does, with its script. */
async function open(page: Page) {
  await page.addInitScript(ICONS);
  await page.goto(env.server.url);
  await expect(page.locator('svg[data-icon]:visible').first()).toBeVisible();
}

/** Visible icons whose markup does not have the color of their text. */
const wrong = (page: Page) =>
  page.locator('svg[data-icon]:visible').evaluateAll((all) =>
    all
      .filter((svg) => svg.getAttribute('stroke') !== getComputedStyle(svg).color)
      .map((svg) => `${svg.getAttribute('data-icon')}: ${svg.getAttribute('stroke')}`));

scenario('every icon in the app carries its text color', async ({ page }) => {
  await Given('the app in the Servo window', () => open(page));
  await When('a chat is opened', () => page.locator('.list .row').first().click());
  await Then('no visible icon is left without its color', async () => {
    await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
    await expect.poll(() => wrong(page)).toEqual([]);
  });
});

scenario('icons follow a change of theme', async ({ page }) => {
  const first = page.locator('svg[data-icon]:visible').first();
  const before = await Given('the app in the Servo window, in the dark theme', async () => {
    await open(page);
    await expect.poll(() => wrong(page)).toEqual([]);
    return (await first.getAttribute('stroke'))!;
  });
  await When('the theme becomes light', () => page.evaluate(() => { document.documentElement.dataset.theme = 'light'; }));
  await Then('the icons no longer carry the old color', () => expect(first).not.toHaveAttribute('stroke', before));
  await And('each has its new text color', () => expect.poll(() => wrong(page)).toEqual([]));
});
