// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1326: a draft made from a memory of a message that Ann did not hear
// waits while that chat is deleted for good. Saved then, it must not tell her.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { And, Given, Then, When, scenario } from '../lib/scenario.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

const TEXT = 'The locket opens the crypt.';

test.beforeAll(async () => {
  env = await seededServer('memory-private-chat-gone', { cards: 2, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: TEXT, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });
const draft = (page: Page) => panel(page).getByRole('region', { name: 'Memory draft' });

/** A group with a message, heard by the other member only if `isPrivate`, and a chat with Ann whose own book has two memories, one of them of that message. */
async function world(name: string, isPrivate: boolean) {
  const [sera, ann] = (await env.api.get<any>('/api/characters')).characters.map((c: any) => c.id) as number[];
  const group = (await env.api.post<any>('/api/chats/group', { character_ids: [sera, ann] })).chat_id as number;
  const said = await env.api.post<any>(`/api/chats/${group}/messages`, { text: TEXT, heard_by: isPrivate ? [sera] : [] });
  const chat = (await env.api.post<any>('/api/chats', { character_id: ann })).chat_id as number;
  // The scenarios share Ann: no memory of another one may be in her prompt.
  for (const { book } of await env.api.get<any[]>(`/api/chats/${chat}/memory`)) await env.api.post('/api/trash/delete', { kind: 'memory_book', id: book.id, base_rev: book.rev });
  const book = (await env.api.post<any>('/api/memory/books', { name, scope: `character:${ann}` })).id as number;
  const add = (title: string, ranges: { first: number; last: number }[]) => env.api.post(`/api/memory/books/${book}/memories`, { title, content: `${title} happened.`, ranges });
  await add('The locket', [{ first: said.message.id, last: said.message.id }]);
  await add('The key', []);
  return { group, chat, book };
}

async function openMemories(page: Page, chat: number) {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
}

async function combine(page: Page, name: string) {
  await panel(page).getByRole('button', { name: `Combine memories of ${name}` }).click();
  for (const title of ['The locket', 'The key']) await panel(page).getByRole('checkbox', { name: `Combine ${title}` }).check();
  await panel(page).getByRole('button', { name: 'Combine 2 memories' }).click();
  await expect(draft(page)).toContainText('Draft to review');
}

async function askTopic(page: Page, name: string) {
  await panel(page).getByRole('button', { name: `New topic in ${name}` }).click();
  await panel(page).getByRole('textbox', { name: 'Topic' }).fill('The crypt');
  await panel(page).getByRole('textbox', { name: 'Keywords' }).fill('Welcome, hello');
  await panel(page).getByRole('button', { name: 'Write entry' }).click();
  await expect(draft(page)).toContainText('Draft to review');
}

async function deleteForGood(chat: number) {
  const { rev } = await env.api.get<any>(`/api/chats/${chat}`);
  await env.api.post('/api/trash/delete', { kind: 'chat', id: chat, base_rev: rev });
  expect((await env.api.post<any>('/api/trash/purge', { kind: 'chat', id: chat, base_rev: 0 })).purged).toBe(true);
}

/** Saves the draft as it is, and says yes when asked whether what changed is fine. */
async function save(page: Page) {
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  const anyway = draft(page).getByRole('button', { name: 'Save anyway' });
  await expect(async () => {
    if (await anyway.isVisible()) await anyway.click();
    await expect(draft(page)).toHaveCount(0, { timeout: 500 });
  }).toPass();
}

const annesPrompt = async (chat: number) => (await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' })).prompt as string;

for (const [what, ask] of [['combined memory', combine], ['topic', askTopic]] as const) {
  for (const isPrivate of [true, false]) {
    const heard = isPrivate ? 'that Ann did not hear' : 'that everybody heard';
    scenario(`a ${what} of a message ${heard}, saved after its chat is deleted for good`, async ({ page }) => {
      const name = `${what} ${isPrivate}`;
      const w = await Given(`a memory of a message ${heard} in Ann's book`, () => world(name, isPrivate));
      await And(`a ${what} made from it waits as a draft`, async () => {
        await openMemories(page, w.chat);
        await ask(page, name);
      });
      await And('the chat of that message is deleted for good', () => deleteForGood(w.group));
      await When('the draft is saved', () => save(page));
      await Then(`it is ${isPrivate ? 'not ' : ''}in Ann's prompt`, async () => {
        const list = (await env.api.get<any>(`/api/memory/books/${w.book}`)).memories as any[];
        expect(list.find((m) => m.content === TEXT)?.enabled).toBe(!isPrivate);
        await env.api.post(`/api/chats/${w.chat}/messages`, { text: 'Welcome, hello.' });
        const prompt = await annesPrompt(w.chat);
        if (isPrivate) expect(prompt).not.toContain(TEXT);
        else expect(prompt).toContain(TEXT);
      });
    });
  }
}
