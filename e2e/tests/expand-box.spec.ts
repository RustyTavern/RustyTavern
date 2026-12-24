// SPDX-License-Identifier: AGPL-3.0-or-later

// Full screen text boxes: any large box opens full screen from its button,
// keeps its text and caret, and closes with the button or Esc. Runs on the
// desktop and the phone projects.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('expand-box', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const text = Array.from({ length: 30 }, (_, i) => `Line ${i + 1} of a long draft.`).join('\n');

async function openChat(page: Page): Promise<void> {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
}

test('the message box opens full screen with its text and closes again', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  const pane = page.locator('.pane:not(.hidden)');
  const box = pane.locator('textarea[aria-label="Message"]');
  await box.fill(text);

  await pane.getByRole('button', { name: 'Open Message full screen' }).click();
  const full = page.getByRole('dialog', { name: 'Message' });
  await expect(full).toBeVisible();
  await expect(box).toHaveValue(text);

  const view = page.viewportSize()!;
  const area = (await box.boundingBox())!;
  expect(area.width).toBeGreaterThan(view.width - 40);
  expect(area.height).toBeGreaterThan(view.height * 0.6);
  await expect(box).toBeFocused();

  // Typing in the full screen box goes into the same draft.
  await page.keyboard.press('Control+End');
  await page.keyboard.type(' End.');
  await full.getByRole('button', { name: 'Close full screen' }).click();
  await expect(full).toBeHidden();
  await expect(box).toHaveValue(`${text} End.`);

  // Esc closes it too.
  await pane.getByRole('button', { name: 'Open Message full screen' }).click();
  await expect(full).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(full).toBeHidden();
  await expect(box).toHaveValue(`${text} End.`);
});

test('the corner button clears the scrollbar of a card text box', { tag: '@phone' }, async ({ page }) => {
  await env.api.post('/api/characters', { fields: { name: 'Longtext', description: text, first_mes: 'Halt.' } });
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Open Longtext' }).click();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  const box = page.getByRole('textbox', { name: 'Description' });
  await expect(box).toBeVisible();
  const button = page.getByRole('button', { name: 'Open Description full screen' });
  // The box scrolls, so a classic scrollbar (if the browser draws one) sits at its right edge.
  const bar = await box.evaluate((el) => (el as HTMLElement).offsetWidth - el.clientWidth);
  const b = (await box.boundingBox())!;
  const r = (await button.boundingBox())!;
  expect(r.x + r.width).toBeLessThanOrEqual(b.x + b.width - bar + 0.5);
});
