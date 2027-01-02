// SPDX-License-Identifier: AGPL-3.0-or-later

// "Try in this tab" (#493): reply length is set for this tab only, goes out
// with the next reply, and is kept for the chat only when the user says so.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let openai: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('tab-tweaks', { cards: 1, chats: 1, quickReplies: false });
  openai = await startFakeModel({ kind: 'openai', reply: 'Noted.', delayMs: 5 });
  const conn = await env.api.addConnection(`${openai.url}/v1`, { kind: 'openai_chat' });
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await openai?.close();
  cleanScratch();
});

test('reply length set in Try in this tab goes out with the next reply', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();

  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Reply length (max tokens)').fill('77');
  await dialog.getByLabel('Reply length (max tokens)').blur();
  await dialog.getByRole('button', { name: 'Close' }).click();

  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Hello there');
  await box.press('Enter');
  await expect(page.getByText('Noted.', { exact: true })).toHaveCount(1);
  await expect.poll(() => openai.requests.length).toBe(1);
  expect(openai.requests[0].max_tokens ?? openai.requests[0].max_completion_tokens).toBe(77);

  // Clear puts the saved value back for the next reply.
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  await dialog.getByRole('button', { name: 'Clear', exact: true }).click();
  await expect(dialog.getByLabel('Reply length (max tokens)')).toHaveValue('');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await box.fill('And again');
  await box.press('Enter');
  await expect.poll(() => openai.requests.length).toBe(2);
  expect(openai.requests[1].max_tokens ?? openai.requests[1].max_completion_tokens).not.toBe(77);
});

test('empty boxes show the number a reply would use, and none where the backend decides', async ({ page }) => {
  await env.api.setUserSetting('sampler.temperature', 0.35);
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByLabel('Temperature')).toHaveAttribute('placeholder', '0.35');
  // No setting gives a number here, so none is made up.
  await expect(dialog.getByLabel('Top P')).toHaveAttribute('placeholder', 'backend default');
  await expect(dialog.getByLabel('Reply length (max tokens)')).toHaveAttribute('placeholder', '300');
});

/** A chat that sets nothing itself, and its character. */
async function newChat(): Promise<{ id: number; character: number }> {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const { chat_id } = await env.api.post('/api/chats', { character_id: character });
  return { id: chat_id, character };
}

async function set(scope: string, values: Record<string, number>): Promise<void> {
  const changes = Object.entries(values).map(([key, value]) => ({ scope, key, value, base_rev: 0 }));
  await env.api.post('/api/settings', { changes });
}

async function openTabValues(page: Page, chat: number): Promise<void> {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
}

const box = (page: Page, name: string) => page.getByRole('dialog').getByLabel(name);

// #806: each scenario uses settings of its own, so none depends on another.
scenario('an empty box shows the number of the active preset, not your default', async ({ page }) => {
  const chat = await Given('a reply length and a temperature in your defaults', async () => {
    await env.api.setUserSetting('max_tokens', 300);
    await env.api.setUserSetting('sampler.temperature', 0.35);
    return newChat();
  });
  await And('an active preset with other ones', async () => {
    const { id } = await env.api.post('/api/presets', { name: 'Long replies' });
    await set(`preset:${id}`, { max_tokens: 800, 'sampler.temperature': 1.15 });
    await env.api.setUserSetting('preset', id);
  });
  await When('you open Try in this tab', () => openTabValues(page, chat.id));
  await Then('the reply length is the one of the preset', () =>
    expect(box(page, 'Reply length (max tokens)')).toHaveAttribute('placeholder', '800'));
  await And('so is the temperature', () => expect(box(page, 'Temperature')).toHaveAttribute('placeholder', '1.15'));
});

scenario('an empty box shows the number of the connection, not your default', async ({ page }) => {
  const chat = await Given('a Top P in your defaults', async () => {
    await env.api.setUserSetting('sampler.top_p', 0.9);
    return newChat();
  });
  await And('another one on the connection', async () => {
    const connection = (await env.api.get('/api/connections'))[0].id;
    await set(`connection:${connection}`, { 'sampler.top_p': 0.55 });
  });
  await When('you open Try in this tab', () => openTabValues(page, chat.id));
  await Then('the one of the connection shows', () => expect(box(page, 'Top P')).toHaveAttribute('placeholder', '0.55'));
});

scenario('an empty box shows the number of the character, not your default', async ({ page }) => {
  const chat = await Given('a Min P in your defaults', async () => {
    await env.api.setUserSetting('sampler.min_p', 0.05);
    return newChat();
  });
  await And('another one on the character', () => set(`character:${chat.character}`, { 'sampler.min_p': 0.12 }));
  await When('you open Try in this tab', () => openTabValues(page, chat.id));
  await Then('the one of the character shows', () => expect(box(page, 'Min P')).toHaveAttribute('placeholder', '0.12'));
});
