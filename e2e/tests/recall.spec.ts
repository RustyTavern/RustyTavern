// SPDX-License-Identifier: AGPL-3.0-or-later

// Recalling earlier messages (MEM-12, #189): switched on for all chats or
// for one, an old message comes back when its words do, and the prompt view
// says which and why. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';
import { openFold, openSettings } from '../lib/settings.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('recall', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'I still have it.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

// The desktop and phone runs share the server.
test.beforeEach(async () => {
  for (const key of ['recall_earlier', 'recall_level', 'recall_messages', 'recall_share']) await env.api.setUserSetting(key, null);
});

const SECRET = 'She hid the silver locket under the old bridge.';
const entries = async (scope: string) => (await env.api.get<any>(`/api/settings?scope=${scope}`)).entries as Record<string, { value: unknown }>;

/** A chat whose summary covers all of it, the secret too. */
async function longChat(): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const id = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  for (const text of [SECRET, 'It rained.', 'They slept.']) await env.api.post(`/api/chats/${id}/messages`, { text });
  const all = (await env.api.get<any>(`/api/chats/${id}`)).messages as any[];
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'Not much happened.', last_message_id: all.at(-1).id });
  return id;
}

async function ask(page: Page, id: number, text: string): Promise<string> {
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${id}`);
  await expect(page.getByText('They slept.', { exact: true })).toBeVisible();
  const before = model.requests.length;
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(page.getByText('I still have it.', { exact: true })).toHaveCount(1);
  expect(model.requests.length).toBe(before + 1);
  return model.requests.at(-1).prompt;
}

test('an old message comes back in the prompt, and the prompt view says why', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Long chats');
  const on = page.getByRole('switch', { name: 'Recall earlier messages' });
  await expect(on).not.toBeChecked();
  await on.click();
  await expect.poll(async () => (await entries('user')).recall_earlier?.value).toBe(true);
  await openFold(page, 'More recall settings');
  const most = page.getByRole('spinbutton', { name: 'Recall at most' });
  await expect(most).toHaveValue('4');
  await expect(page.getByRole('spinbutton', { name: 'Room for recalled messages' })).toHaveValue('10');
  await most.fill('2');
  await most.blur();
  await expect.poll(async () => (await entries('user')).recall_messages?.value).toBe(2);

  const id = await longChat();
  const prompt = await ask(page, id, 'Do you still have the locket?');
  expect(prompt).toContain(SECRET);
  expect(prompt).not.toContain('It rained.');
  expect(prompt.indexOf(SECRET)).toBeLessThan(prompt.indexOf('Do you still have the locket?'));

  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Recalled 1 earlier message')).toBeVisible();
  await expect(dialog.getByRole('listitem')).toHaveText(/^Message 2, .+\. Matched: locket$/);
  await expect(dialog.getByText('recalled messages', { exact: true })).toBeVisible();
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(wide).toBeLessThanOrEqual(0);
});

test('one chat can have it on while it is off for the others', { tag: '@phone' }, async ({ page }) => {
  const [mine, other] = [await longChat(), await longChat()];
  await page.goto(`${env.server.url}/#/chat/${mine}`);
  await expect(page.getByText('They slept.', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  const panel = page.getByRole('dialog', { name: 'Chat summary' });
  await panel.getByText('Settings', { exact: true }).click();
  await panel.getByRole('switch', { name: 'Recall earlier messages' }).click();
  await expect.poll(async () => (await entries(`chat:${mine}`)).recall_earlier?.value).toBe(true);
  expect(await ask(page, mine, 'The locket!')).toContain(SECRET);
  expect(await ask(page, other, 'The locket!')).not.toContain(SECRET);
});

test('the level decides whether a name in a long message is found', { tag: '@phone' }, async ({ page }) => {
  const words = 'I lean back against the wall and let out a long breath, watching the rain run down the glass. My coat is still wet from the walk, and I hang it over the back of the chair to dry by the fire. ';
  await env.api.setUserSetting('recall_earlier', true);
  expect(await ask(page, await longChat(), `${words}Do you still have the locket?`)).toContain(SECRET);

  await openSettings(page, 'Long chats');
  const level = page.getByRole('combobox', { name: 'How eagerly to recall' });
  await expect(level).toHaveText('Balanced');
  await choose(level, 'Quiet');
  await expect.poll(async () => (await entries('user')).recall_level?.value).toBe('quiet');
  if (process.env.SHOT) await page.screenshot({ path: `${process.env.SHOT}-${test.info().project.name}.png` });
  expect(await ask(page, await longChat(), `${words}Do you still have the locket?`)).not.toContain(SECRET);
});
