// SPDX-License-Identifier: AGPL-3.0-or-later

// A model can call the tools the user turned on, asks first when told to,
// and what it did stays with the reply (EXT-03).

import { type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';

const ROLL = 'I roll for it. <tool_call>{"name":"roll_dice","arguments":{"dice":"3d1+4"}}</tool_call>';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('tool-calls', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'Seven it is.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list button.row').filter({ hasText: 'Seed 000' }).click();
}

async function say(page: Page, text: string) {
  await page.getByRole('textbox', { name: 'Message' }).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
}

const last = (page: Page) => page.locator('article.msg').last();

test('a tool is off until it is turned on in Settings', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByRole('button', { name: 'Tools…' }).click();
  const select = page.getByRole('combobox', { name: 'Permission for Roll dice' });
  await expect(select).toContainText('Off');
  await choose(select, 'Ask first');
  await expect(select).toContainText('Ask first');
  await expect.poll(async () => (await env.api.get<{ name: string; permission: string }[]>('/api/tools')).find((x) => x.name === 'roll_dice')?.permission).toBe('ask');
});

test('a call waits for Allow, also across a reload, and its result stays', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  model.setReplies([ROLL]);
  await say(page, 'Can I open the door?');
  await expect(last(page)).toContainText('The model wants to use Roll dice.');
  await expect(last(page)).toContainText('dice: 3d1+4');
  await expect(page.getByText('The reply goes on when you answer the tool call.')).toBeVisible();

  await page.reload();
  await last(page).getByRole('button', { name: 'Allow', exact: true }).click();
  await expect(last(page)).toContainText('Seven it is.');
  await expect(last(page)).toContainText('I roll for it.');
  const call = last(page).getByRole('list', { name: 'Tool calls' }).locator('details');
  await expect(call.locator('summary')).toContainText('Roll dice done');
  await call.locator('summary').click();
  await expect(call).toContainText('3d1+4: 7 (rolled 1, 1, 1 +4)');
  const sent = model.requests.at(-1).prompt as string;
  expect(sent).toContain('3d1+4: 7');

  await page.reload();
  await expect(last(page).getByRole('list', { name: 'Tool calls' })).toContainText('Roll dice');
});

test('a refused call does not run, and Stop ends a reply that asks', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  model.setReplies([ROLL]);
  await say(page, 'And the window?');
  await last(page).getByRole('button', { name: 'Refuse' }).click();
  await expect(last(page)).toContainText('Seven it is.');
  await expect(last(page)).toContainText('Roll dice did not run');

  model.setReplies([ROLL]);
  await say(page, 'The roof?');
  await expect(last(page).getByRole('button', { name: 'Refuse' })).toBeVisible();
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(last(page)).toContainText('Roll dice did not run');
  await expect(last(page)).toContainText('I roll for it.');
});

test('Always allow runs this call and the next without asking', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  model.setReplies([ROLL]);
  await say(page, 'The cellar?');
  await last(page).getByRole('button', { name: 'Always allow' }).click();
  await expect(last(page)).toContainText('Roll dice done');
  await expect(last(page)).toContainText('Seven it is.');

  model.setReplies([ROLL, ROLL]);
  await say(page, 'The attic?');
  await expect(last(page)).toContainText('Seven it is.');
  await expect(last(page).getByRole('list', { name: 'Tool calls' }).locator('details')).toHaveCount(2);

  const { entries } = await env.api.get<{ entries: Record<string, { rev: number }> }>('/api/settings?scope=user');
  await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'tool.roll_dice', value: null, base_rev: entries['tool.roll_dice']!.rev }] });
});
