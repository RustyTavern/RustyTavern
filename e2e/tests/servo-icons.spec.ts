// SPDX-License-Identifier: AGPL-3.0-or-later

// Icons in the Servo desktop window (#1102). Servo draws an icon without
// knowing its text color, so the window runs
// crates/rt-servo-host/src/icons.js and icons.css in every page, which write
// the color into the icon. This runs them the way the window does, on the real
// app. What Servo then draws is covered by crates/rt-servo-host/tests/icons.rs.

import { readFileSync } from 'node:fs';
import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';

const file = (name: string) => readFileSync(new URL(`../../crates/rt-servo-host/src/${name}`, import.meta.url), 'utf8');

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('servo-icons', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** Opens the app as the Servo window does, with its script and style sheet. */
async function open(page: Page) {
  await page.addInitScript(file('icons.js'));
  await page.goto(env.server.url);
  await page.addStyleTag({ content: file('icons.css') });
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
  await Given('the app in the Servo window, with a dark theme', () => open(page));
  const before = await page.locator('svg[data-icon]:visible').first().getAttribute('stroke');
  await When('the text color changes', () =>
    page.evaluate(() => {
      const root = document.documentElement.style;
      for (const name of ['--text', '--muted']) root.setProperty(name, 'rgb(1, 2, 3)');
    }));
  await Then('the icons carry the new color', () => expect.poll(() => wrong(page)).toEqual([]));
  await And('it is not the old one', async () => {
    expect(await page.locator('svg[data-icon]:visible').first().getAttribute('stroke')).not.toBe(before);
  });
});
