// SPDX-License-Identifier: AGPL-3.0-or-later

// MEM-11 (#96): a book made with the MemoryBooks extension arrives as a
// memory book in its chat, the plain entries stay in the lorebook, and a
// lorebook imported by itself is turned over from its page. All made up.

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { Api } from '../lib/api.ts';
import { cleanScratch, cli, scratch, startServer, type Server } from '../lib/server.ts';
import { seedStFolder } from '../lib/seed.ts';

test.describe.configure({ mode: 'serial' });

const scene = (uid: number, title: string, first: number, last: number) => ({
  uid,
  key: ['lantern'],
  comment: title,
  content: `What happened: ${title}.`,
  constant: true,
  disable: false,
  order: 100 + uid,
  position: 0,
  stmemorybooks: true,
  STMB_chatId: 'first',
  STMB_start: first,
  STMB_end: last,
});
const castle = { uid: 9, key: ['castle'], comment: 'Castle', content: 'A castle.', order: 5, position: 0 };
const msg = (name: string, user: boolean, mes: string) => JSON.stringify({ name, is_user: user, is_system: false, mes, extra: {} });

let server: Server;
let api: Api;
let world: string;
let original: string;
let report: string;

test.beforeAll(async () => {
  const st = join(scratch('memorybooks-st'), 'default-user');
  seedStFolder(st, { cards: 1, chats: 1, quickReplies: false });
  writeFileSync(
    join(st, 'chats', 'Seed 000', 'first.jsonl'),
    [
      JSON.stringify({ user_name: 'You', character_name: 'Seed 000', chat_metadata: { world_info: 'Harbor' } }),
      msg('Seed 000', false, 'Hello.'),
      msg('You', true, 'Hi!'),
      msg('Seed 000', false, 'Welcome.'),
      msg('You', true, 'Thanks.'),
    ].join('\n') + '\n',
  );
  mkdirSync(join(st, 'worlds'), { recursive: true });
  world = join(st, 'worlds', 'Harbor.json');
  original = JSON.stringify({ entries: { 0: scene(0, 'The harbor', 0, 1), 1: scene(1, 'Too far', 2, 40), 9: castle } });
  writeFileSync(world, original);
  const dataDir = scratch('memorybooks-data');
  const r = cli(dataDir, ['import-st', st]);
  expect(r.status, r.stderr).toBe(0);
  report = r.stdout;
  server = await startServer({ dataDir });
  api = new Api(server.url);
});

test.afterAll(async () => {
  await server?.stop();
  cleanScratch();
});

async function openWorldInfo(page: Page, book: string) {
  await page.goto('about:blank');
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'World Info…', exact: true }).click();
  await page.getByRole('button', { name: book, exact: true }).click();
  await expect(page.getByRole('heading', { name: book, exact: true })).toBeVisible();
}

const turn = (page: Page) => page.getByRole('button', { name: 'Turn into a memory book…' });

test('the chat has the memories, and one covers its messages', async ({ page }) => {
  expect(report).toContain('MemoryBooks entries turned into memories: 2. Memory books made or added to: 1.');
  expect(report).toContain('1 memory kept the text');
  expect(readFileSync(world, 'utf8')).toBe(original);

  const chat = (await api.get<any[]>('/api/chats'))[0].id;
  const [book] = await api.get<any[]>(`/api/chats/${chat}/memory`);
  const messages = (await api.get<any>(`/api/chats/${chat}`)).messages as any[];
  expect(book.memories.map((m: any) => m.ranges)).toEqual([[{ first: messages[0].id, last: messages[1].id }], []]);

  await page.goto(`${server.url}/#/chat/${chat}`);
  await expect(page.getByText('Thanks.', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  const panel = page.getByRole('dialog', { name: 'Memories' });
  await expect(panel.getByRole('button', { name: 'The harbor', exact: true })).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Too far', exact: true })).toBeVisible();
});

test('the lorebook kept its plain entry and offers no button', async ({ page }) => {
  await openWorldInfo(page, 'Harbor');
  await expect(page.locator('.entries')).toContainText('Castle');
  await expect(page.locator('.entries')).not.toContainText('The harbor');
  await expect(turn(page)).toHaveCount(0);
});

test('a lorebook from before is turned over from its page', async ({ page }) => {
  const character = (await api.get<any>('/api/characters')).characters[0].id;
  const old = await api.post<any>('/api/lorebooks', { name: 'Old scenes', data: { entries: { 0: scene(0, 'The pier', 2, 3), 9: castle } } });
  await api.post(`/api/lorebooks/${old.id}/attach`, { scope: `character:${character}`, base_rev: 0, mode: 'on' });

  await openWorldInfo(page, 'Old scenes');
  await turn(page).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Confirm', exact: true }).click();
  await expect(page.getByText('Made 1 memory.')).toBeVisible();
  await expect(turn(page)).toHaveCount(0);
  await expect(page.locator('.entries')).toContainText('Castle');
  await expect(page.locator('.entries')).not.toContainText('The pier');

  const book = (await api.get<any[]>('/api/memory/books')).find((b) => b.name === 'Old scenes');
  expect(book).toMatchObject({ scope: `character:${character}`, memories: 1 });
});
