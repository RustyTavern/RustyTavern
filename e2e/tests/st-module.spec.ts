// SPDX-License-Identifier: AGPL-3.0-or-later

// SillyTavern support as a switchable module (OPS-13): on by default, the
// Settings switch hides every SillyTavern control and the server refuses
// its routes, PNG cards still import, and switching it back on restores
// the controls.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { cardPng } from '../lib/seed.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('st-module', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const settingsButton = (page: Page) => page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first();

async function openSettings(page: Page) {
  await settingsButton(page).click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
}

/** Every SillyTavern control the test can see, as booleans in a fixed order. */
async function stControls(page: Page): Promise<Record<string, boolean>> {
  const seen: Record<string, boolean> = {};
  await openSettings(page);
  await expect(page.getByRole('heading', { name: 'SillyTavern', exact: true })).toBeVisible();
  seen.jsonl = await page.getByText('Also save my chats as SillyTavern .jsonl files').isVisible();

  await page.getByRole('button', { name: 'Presets…', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Presets', exact: true })).toBeVisible();
  seen.presetImport = await page.getByRole('button', { name: 'Import a preset file…' }).isVisible();

  await openSettings(page);
  await page.getByRole('button', { name: 'World Info…', exact: true }).click();
  await expect(page.getByRole('button', { name: 'New lorebook' })).toBeVisible();
  seen.worldImport = await page.getByText('Import JSON…').isVisible();

  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).first().click();
  await page.getByRole('button', { name: 'Chat menu' }).filter({ visible: true }).first().click();
  await expect(page.getByRole('menuitem', { name: 'Export as RustyTavern JSON' }).filter({ visible: true })).toBeVisible();
  seen.chatExport = await page.getByRole('menuitem', { name: 'Export for SillyTavern (.jsonl)' }).filter({ visible: true }).isVisible();
  await page.keyboard.press('Escape');
  return seen;
}

test('turning SillyTavern support off hides its controls, keeps PNG import, and on brings them back', async ({ page }) => {
  await page.goto(env.server.url);
  const all = { jsonl: true, presetImport: true, worldImport: true, chatExport: true };
  const none = { jsonl: false, presetImport: false, worldImport: false, chatExport: false };

  // On by default.
  await openSettings(page);
  await expect(page.getByTestId('st-switch')).toBeChecked();
  expect(await stControls(page)).toEqual(all);

  // Off.
  await openSettings(page);
  await page.getByTestId('st-switch').uncheck();
  await expect(page.getByText('Also save my chats as SillyTavern .jsonl files')).toBeHidden();
  expect(await stControls(page)).toEqual(none);

  // The server refuses SillyTavern routes and says where to turn it on.
  const chats = await env.api.get('/api/chats');
  const chatId = (chats.chats ?? chats)[0].id;
  const res = await env.api.raw('GET', `/api/chats/${chatId}/export?format=st-jsonl`);
  expect(res.status).toBe(403);
  const err = await res.json();
  expect(err.error).toBe('module_off');
  expect(err.message).toContain('Settings');

  // PNG cards stay core.
  await page.getByRole('button', { name: 'Characters' }).first().click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await (await chooser).setFiles({ name: 'Wren.png', mimeType: 'image/png', buffer: cardPng({ name: 'Wren Module', imageSeed: 7 }) });
  await expect(page.getByText('Wren Module').first()).toBeVisible();

  // On again: everything is back, after a reload too.
  await openSettings(page);
  await page.getByTestId('st-switch').check();
  await expect(page.getByText('Also save my chats as SillyTavern .jsonl files')).toBeVisible();
  await expect.poll(async () => (await env.api.raw('GET', '/api/jsonl/status')).status).toBe(200);
  await page.reload();
  expect(await stControls(page)).toEqual(all);
});
