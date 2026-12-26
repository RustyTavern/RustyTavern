// SPDX-License-Identifier: AGPL-3.0-or-later

// Combining memories into one of the next tier (MEM-07, #92): pick two in
// the Memories panel, review what the model wrote, see it in the prompt in
// place of both, and undo it. Moving it to another book takes both along
// (#869), and one the World Info budget has no room for gives way to both
// (#870). Also a source that changed before saving, and the prompt setting. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { choose } from '../lib/select.ts';
import { openFold, openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;

const ANSWER = 'Title: The way in\nKeywords: gate, key\nMemory:\nThey got past the gate with a stolen key.';

test.beforeAll(async () => {
  env = await seededServer('memory-combine', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: ANSWER, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
});

test.beforeEach(() => model.setReply(ANSWER));

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });
const draft = (page: Page) => panel(page).getByRole('region', { name: 'Memory draft' });
const books = (chat: number) => env.api.get<any[]>(`/api/chats/${chat}/memory`);
const lastPrompt = () => JSON.stringify(model.requests[model.requests.length - 1]);

/** A chat with a memory of bravo and one of delta, and charlie between them covered by neither. Its panel is open. */
async function scenes(page: Page, title: string) {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  for (const w of ['alpha', 'bravo', 'charlie', 'delta', 'echo']) await env.api.post(`/api/chats/${chat}/messages`, { text: `${w} ${title}` });
  const all = (await env.api.get<any>(`/api/chats/${chat}`)).messages as any[];
  const book = await env.api.post<any>('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` });
  const add = (name: string, at: number) =>
    env.api.post<any>(`/api/memory/books/${book.id}/memories`, { title: name, content: `${name} happened.`, ranges: [{ first: all[at].id, last: all[at].id }] });
  const made = [await add('The gate', 2), await add('The key', 4)];
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
  return { chat, all, made };
}

async function combine(page: Page) {
  await panel(page).getByRole('button', { name: 'Combine memories of Scenes' }).click();
  await panel(page).getByRole('checkbox', { name: 'Combine The gate' }).check();
  await expect(panel(page).getByRole('button', { name: 'Combine 1 memory' })).toBeDisabled();
  await panel(page).getByRole('checkbox', { name: 'Combine The key' }).check();
  await panel(page).getByRole('button', { name: 'Combine 2 memories' }).click();
  await expect(draft(page)).toContainText('Draft to review');
}

/** The prompt of the next reply. */
async function nextPrompt(chat: number): Promise<string> {
  model.setReply('A reply.');
  const g = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${g.id ?? g.generation?.id}`)).status).toBe('done');
  return lastPrompt();
}

test('combine two memories, see the arc in the prompt, and undo it', { tag: '@phone' }, async ({ page }) => {
  const title = 'flow';
  const { chat } = await scenes(page, title);
  await combine(page);
  await expect(draft(page)).toContainText('Combines The gate, The key');
  expect(lastPrompt()).toContain('The gate: The gate happened.');
  await expect(draft(page).getByRole('textbox', { name: 'Title' })).toHaveValue('The way in');
  // It goes where the memories are.
  await expect(draft(page).getByRole('combobox', { name: 'In book' })).toHaveCount(0);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);

  // The arc is listed with its scenes folded under it, turned off.
  const arc = panel(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: 'The way in', exact: true }) });
  await expect(arc).toContainText('Arc');
  await expect(arc).toContainText('Messages 3 to 5, not all of them');
  await expect(panel(page).getByRole('button', { name: 'The gate', exact: true })).toHaveCount(0);
  await arc.getByRole('button', { name: 'Made from 2 memories' }).click();
  await expect(arc.getByRole('checkbox', { name: 'Use The gate' })).not.toBeChecked();
  await expect(arc.getByRole('checkbox', { name: 'Use The key' })).not.toBeChecked();

  const with_ = await nextPrompt(chat);
  for (const said of ['They got past the gate with a stolen key.', `alpha ${title}`, `charlie ${title}`, `echo ${title}`]) expect(with_).toContain(said);
  for (const gone of ['The gate happened.', 'The key happened.', `bravo ${title}`, `delta ${title}`]) expect(with_).not.toContain(gone);

  await arc.getByRole('button', { name: 'The way in', exact: true }).click();
  await arc.getByRole('button', { name: 'Undo combine' }).click();
  await expect(page.locator('.toast', { hasText: 'turned 2 memories back on' })).toBeVisible();
  await expect(panel(page).getByRole('button', { name: 'The way in', exact: true })).toHaveCount(0);
  await expect(panel(page).getByRole('checkbox', { name: 'Use The gate' })).toBeChecked();
  const without = await nextPrompt(chat);
  for (const said of ['The gate happened.', 'The key happened.', `charlie ${title}`]) expect(without).toContain(said);
  for (const gone of ['They got past the gate', `bravo ${title}`]) expect(without).not.toContain(gone);
  expect((await books(chat))[0].memories).toHaveLength(2);
});

test('a combined memory moves to another book with what it was made from', { tag: '@phone' }, async ({ page }) => {
  const { chat, made } = await scenes(page, 'moves');
  await env.api.post('/api/memory/books', { name: 'Later', scope: `chat:${chat}` });
  await combine(page);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  const arc = panel(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: 'The way in', exact: true }) });
  await arc.getByRole('button', { name: 'Made from 2 memories' }).click();
  // One inside it has no book of its own to pick.
  await arc.getByRole('button', { name: 'The gate', exact: true }).click();
  await expect(arc.getByRole('textbox', { name: 'Title' })).toHaveValue('The gate');
  await expect(arc.getByRole('combobox', { name: 'In book' })).toHaveCount(0);
  await arc.getByRole('button', { name: 'The gate', exact: true }).click();

  await arc.getByRole('button', { name: 'The way in', exact: true }).click();
  await expect(arc).toContainText('In a character\'s book they are used only for that character\'s replies.');
  await choose(arc.getByRole('combobox', { name: 'In book' }), 'Later');
  await expect.poll(async () => (await books(chat)).map((b) => [b.book.name, b.memories.length])).toEqual([['Scenes', 0], ['Later', 3]]);
  await expect(arc.getByRole('button', { name: 'Made from 2 memories' })).toBeVisible();
  expect(await nextPrompt(chat)).toContain('They got past the gate with a stolen key.');

  // Before the end of what it covers, the first of the two is used instead.
  await env.api.post(`/api/chats/${chat}/head`, { message_id: made[0].ranges[0].last, exact: true });
  const before = await nextPrompt(chat);
  expect(before).toContain('The gate happened.');
  expect(before).not.toContain('They got past the gate');

  // Beside a combined one that is off, a memory that is on can go its own way.
  await arc.getByRole('checkbox', { name: 'Use The way in' }).uncheck();
  await arc.getByRole('button', { name: 'The way in', exact: true }).click();
  await expect(arc).toContainText('It is off, so the memories it was made from that are on stay where they are.');
  await arc.getByRole('button', { name: 'The way in', exact: true }).click();
  await arc.getByRole('button', { name: 'Made from 2 memories' }).click();
  await arc.getByRole('checkbox', { name: 'Use The gate' }).check();
  await arc.getByRole('button', { name: 'The gate', exact: true }).click();
  await choose(arc.getByRole('combobox', { name: 'In book' }), 'Scenes');
  await expect.poll(async () => (await books(chat)).map((b) => [b.book.name, b.memories.length])).toEqual([['Scenes', 1], ['Later', 2]]);
});

test('a memory that changed is asked about before saving, and later marks the arc', { tag: '@phone' }, async ({ page }) => {
  const { chat, made } = await scenes(page, 'asks');
  await combine(page);
  const edit = async (content: string) => {
    const { rev } = await env.api.get<any>(`/api/memory/entries/${made[0].id}`);
    await env.api.post(`/api/memory/entries/${made[0].id}/update`, { op_id: crypto.randomUUID(), base_rev: rev, content });
  };
  await edit('The gate fell.');
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page).getByRole('alert')).toContainText('The memories it combines changed after the model read them.');
  expect((await books(chat))[0].memories).toHaveLength(2);
  model.setReply(ANSWER.replace('The way in', 'Second'));
  await draft(page).getByRole('button', { name: 'Write again' }).click();
  await expect(draft(page).getByRole('textbox', { name: 'Title' })).toHaveValue('Second');
  expect(lastPrompt()).toContain('The gate fell.');
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  const arc = panel(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: 'Second', exact: true }) });
  await expect(arc).toBeVisible();
  await expect(arc).not.toContainText('Out of date');
  await edit('The gate stood.');
  await expect(arc).toContainText('Out of date');
});

test('a combined memory without room gives way to what it was made from', { tag: '@phone' }, async ({ page }) => {
  const title = 'room';
  const { chat } = await scenes(page, title);
  await combine(page);
  await draft(page).getByRole('textbox', { name: 'Memory', exact: true }).fill(`They got past the gate. ${'word '.repeat(80)}`);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${chat}`, key: 'lore_budget', value: 40, base_rev: 0 }] });
  const sent = await nextPrompt(chat);
  for (const said of ['The gate happened.', 'The key happened.', `charlie ${title}`]) expect(sent).toContain(said);
  for (const gone of ['They got past the gate.', `bravo ${title}`, `delta ${title}`]) expect(sent).not.toContain(gone);
  const left = panel(page).getByTestId('memory-left-out').getByRole('listitem');
  await expect(left).toHaveText(['The way in (Scenes): no room in the World Info budget']);
});

test('the prompt for combining is a setting', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Long chats');
  await openFold(page, 'More memory settings');
  const box = page.getByRole('textbox', { name: 'Combine prompt' });
  await box.fill('In one line, please.');
  await box.blur();
  await expect.poll(async () => (await env.api.get<any>('/api/settings?scope=user')).entries.memory_combine_prompt?.value).toBe('In one line, please.');
  await scenes(page, 'setting');
  await combine(page);
  expect(lastPrompt()).toContain('In one line, please.');
});
