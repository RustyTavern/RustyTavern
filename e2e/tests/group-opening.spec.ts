// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #22: how a group chat opens (everyone, one character, or a greeting
// written for the group) and the scenario the group shares, on two devices.

import { expect, type Page, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';

let env: Env;
const id: Record<string, number> = {};

test.beforeAll(async () => {
  env = await seededServer('group-opening', { cards: 0, chats: 0, quickReplies: false });
  for (const [i, name] of ['Ann', 'Bo'].entries()) {
    const png = cardPng({ name, imageSeed: i + 1, firstMessage: `${name} waves.`, groupGreetings: [`${name} greets everyone.`] });
    await env.api.call('POST', `/api/characters/import?filename=${name}.png&op_id=${opId()}`, png);
  }
  for (const c of (await env.api.get<any>('/api/characters')).characters) id[c.name] = c.id;
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openChat(page: Page, title: string) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: title }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

test('a new group opens with a greeting written for it, with alternates', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'New group chat' }).click();
  const dialog = page.getByRole('dialog', { name: 'New group chat' });
  await dialog.getByLabel('Group title').fill('Written opening');
  await dialog.getByRole('option', { name: 'Ann' }).click();
  await dialog.getByRole('option', { name: 'Bo' }).click();
  await dialog.getByRole('radio', { name: 'My own greeting' }).check();
  const start = dialog.getByRole('button', { name: 'Start group' });
  await expect(start).toBeDisabled();
  await dialog.getByRole('textbox', { name: 'Group greeting 1' }).fill('The inn is full tonight.');
  await dialog.getByRole('button', { name: 'Add an alternate greeting' }).click();
  await dialog.getByRole('textbox', { name: 'Group greeting 2' }).fill('Rain drums on the roof.');
  await start.click();

  const msgs = page.locator('article.msg');
  await expect(msgs).toHaveCount(1);
  await expect(msgs).toContainText('The inn is full tonight.');
  await msgs.getByRole('button', { name: 'Next alternate reply' }).click();
  await expect(msgs).toContainText('Rain drums on the roof.');
  // The narrator's last alternate is the end: no model writes another.
  await expect(msgs.getByRole('button', { name: 'Next alternate reply' })).toBeDisabled();
});

test('the opening and the scenario change on both devices', async ({ page, browser }) => {
  const made = await env.api.post('/api/chats/group', { character_ids: [id.Ann, id.Bo], title: 'Shared opening' });
  const ctx = await browser.newContext();
  const other = await ctx.newPage();
  for (const p of [page, other]) {
    await openChat(p, 'Shared opening');
    await expect(p.locator('article.msg')).toHaveCount(2);
    await p.getByRole('button', { name: 'Characters in this chat' }).click();
  }

  await page.getByRole('radio', { name: 'One character greets' }).check();
  await choose(page.getByTestId('greeting-member'), 'Bo');
  await page.getByRole('button', { name: 'Use this opening' }).click();
  for (const p of [page, other]) {
    await expect(p.locator('article.msg')).toHaveCount(1);
    await expect(p.locator('article.msg')).toContainText('Bo waves.');
    await expect(p.getByRole('radio', { name: 'One character greets' })).toBeChecked();
    await expect(p.getByTestId('greeting-member')).toContainText('Bo');
  }

  const scenario = (p: Page) => p.getByRole('dialog').getByPlaceholder("Leave empty to use each character's own scenario");
  await expect(page.getByRole('dialog')).toContainText('keeps the characters together in one place');
  await scenario(page).fill('Everyone is stuck in one lift.');
  await scenario(page).blur();
  await expect(scenario(other)).toHaveValue('Everyone is stuck in one lift.');
  // Leaving the box on the other device does not write its old text back.
  await scenario(other).focus();
  await scenario(other).blur();
  const stored = await env.api.get<any>(`/api/settings?scope=chat:${made.chat_id}`);
  expect(stored.entries.group_scenario).toEqual({ value: 'Everyone is stuck in one lift.', rev: 1 });

  // Once someone writes, the opening is history.
  await env.api.post(`/api/chats/${made.chat_id}/messages`, { text: 'Hello all.' });
  await expect(page.getByRole('radio', { name: 'Everyone greets' })).toHaveCount(0);
  await ctx.close();
});
