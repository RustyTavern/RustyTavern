// SPDX-License-Identifier: AGPL-3.0-or-later

// Copying characters and chats from one server to another (OPS-14), by link
// and as a file. Both servers run here; a real phone stays a manual check.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { Api } from '../lib/api.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, scratch, type Server, startServer } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let from: Env;
let to: Server;
let there: Api;

test.beforeAll(async () => {
  from = await seededServer('copy-from', { cards: 3, chats: 1 });
  to = await startServer({ dataDir: scratch('copy-to') });
  there = new Api(to.url);
});

test.afterAll(async () => {
  await from?.server.stop();
  await to?.stop();
  cleanScratch();
});

async function openCopy(page: Page, url: string) {
  await page.goto(url);
  await openSettings(page, 'Copy to another server');
  await expect(page.getByRole('heading', { name: 'Copy to another server', level: 1 })).toBeVisible();
}

const chatsOf = async (api: Api) => (await api.call('GET', '/api/chats/index')).chats as { id: number; title: string; message_count: number }[];
const charactersOf = async (api: Api) => (await api.call('GET', '/api/characters')).characters as { id: number; name: string }[];

test('a link copies a character with its chats, after a look and an approval', async ({ browser }) => {
  const sender = await (await browser.newContext()).newPage();
  await openCopy(sender, from.server.url);
  await expect(sender.getByText('Pick characters or chats to copy.')).toBeVisible();
  await expect(sender.getByRole('button', { name: 'Make a copy link' })).toBeDisabled();

  const chat = (await chatsOf(from.api))[0]!;
  await sender.getByRole('searchbox', { name: 'Search chats' }).filter({ visible: true }).last().fill(chat.title);
  await sender.getByRole('group', { name: 'Chats' }).getByRole('checkbox').first().check();
  await expect(sender.getByText(/^About .+: 1 character, 1 chat, \d+ messages?/)).toBeVisible();
  await sender.getByRole('button', { name: 'Make a copy link' }).click();
  // Listening on localhost only: said, with the way to change it.
  await expect(sender.getByText(/listening on this computer only/)).toBeVisible();
  const link = (await sender.locator('code.link').textContent())!.trim();
  expect(link).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/#\/copy\/\w{4}-\w{4}-\w{4}$/);

  const receiver = await (await browser.newContext()).newPage();
  await openCopy(receiver, to.url);
  await receiver.getByLabel('Copy link from the other server').fill(link);
  await receiver.getByRole('button', { name: 'Look' }).click();
  await receiver.getByRole('button', { name: `Allow RustyTavern to connect to ${from.server.url}` }).click();
  await expect(receiver.getByText(/offers about .+: 1 character, 1 chat/)).toBeVisible();
  expect(await chatsOf(there)).toHaveLength(0);
  await receiver.getByRole('button', { name: 'Copy here' }).click();
  await expect(receiver.getByText(/Copy finished\. Added: 1 character, 1 chat/)).toBeVisible();
  const [copied] = await chatsOf(there);
  expect(copied).toMatchObject({ title: chat.title, message_count: chat.message_count });
  // The chat list caught up by itself.
  await expect(receiver.getByText(chat.title).filter({ visible: true }).first()).toBeVisible();

  // Again: nothing new.
  await receiver.getByRole('button', { name: 'Look' }).click();
  await receiver.getByRole('button', { name: 'Copy here' }).click();
  await expect(receiver.getByText('Everything in it was already here.')).toBeVisible();
  expect(await chatsOf(there)).toHaveLength(1);

  // Stopped sharing: the link is dead.
  await sender.getByRole('button', { name: 'Stop sharing' }).click();
  await expect(sender.locator('code.link')).toHaveCount(0);
  await receiver.getByRole('button', { name: 'Look' }).click();
  await expect(receiver.getByRole('alert')).toHaveText(/does not work any more/);
});

test('a saved file copies the rest, and a broken one adds nothing', async ({ page, browser }) => {
  await openCopy(page, from.server.url);
  const picker = page.locator('.picker').getByRole('option');
  await expect(picker).toHaveCount((await charactersOf(from.api)).length);
  for (const option of await picker.all()) await option.click();
  await expect(page.getByText(/^About /)).toBeVisible();
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Save as a file' }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe('rustytavern-copy.zip');

  const receiver = await (await browser.newContext()).newPage();
  await openCopy(receiver, to.url);
  const input = receiver.locator('input[type=file][accept*=zip]');
  await input.setInputFiles({ name: 'notes.zip', mimeType: 'application/zip', buffer: Buffer.from('not a copy') });
  await expect(receiver.getByText(/failed, and nothing was added\. This is not a whole RustyTavern copy/)).toBeVisible();
  expect(await charactersOf(there)).toHaveLength(1);

  await input.setInputFiles(await file.path());
  await expect(receiver.getByText(/Copy finished\. Added:/)).toBeVisible();
  const names = (list: { name: string }[]) => list.map((c) => c.name).sort();
  expect(names(await charactersOf(there))).toEqual(names(await charactersOf(from.api)));
  expect((await chatsOf(there)).length).toBe((await chatsOf(from.api)).length);
});

// Issue #865: memory books and memories are counted.

/** A new chat on the first server with a memory book and a memory in it. */
async function chatWithBook(title: string): Promise<{ chat: number; book: number }> {
  const character = (await charactersOf(from.api))[0]!.id;
  const chat = (await from.api.post('/api/chats', { character_id: character, title })).chat_id as number;
  const book = (await from.api.post<any>('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` })).id as number;
  await from.api.post(`/api/memory/books/${book}/memories`, { title: 'The gate', content: 'They opened the gate.' });
  return { chat, book };
}

/** A copy link for one chat, to an address the second server may connect to. */
async function linkTo(chat: number): Promise<string> {
  await there.post('/api/endpoints/approve', { url: from.server.url, all_users: false });
  const { code } = await from.api.post('/api/copy/offers', { characters: [], chats: [chat], character_chats: false });
  return `${from.server.url}/#/copy/${code}`;
}

/** Brings a copy in on the second server's page, up to its result. */
async function copyHere(page: Page, link: string) {
  await page.getByLabel('Copy link from the other server').fill(link);
  await page.getByRole('button', { name: 'Look' }).click();
  await page.getByRole('button', { name: 'Copy here' }).click();
  await expect(page.getByText('Copy finished.')).toBeVisible();
}

scenario('the size of a copy lists its memory books and memories', async ({ page }) => {
  await Given('a chat with a memory book and a memory in it', async () => {
    await chatWithBook('Size of a book');
    await openCopy(page, from.server.url);
  });

  await When('the chat is picked to copy', async () => {
    await page.getByRole('searchbox', { name: 'Search chats' }).filter({ visible: true }).last().fill('Size of a book');
    await page.getByRole('group', { name: 'Chats' }).getByRole('checkbox').first().check();
  });

  await Then('the size lists both', () => expect(page.getByText(/^About .+: 1 character, 1 chat, .*1 memory book, 1 memory\b/)).toBeVisible());
  await And('the page says that memory books come along', () => expect(page.getByText(/^Copy characters and chats to RustyTavern .*memory books/)).toBeVisible());
});

scenario('a first copy of a chat says that its memory book was added', async ({ page }) => {
  const link = await Given('a link to a chat with a memory book and a memory in it', async () => linkTo((await chatWithBook('First copy of a book')).chat));
  await And('the copy page of a server that does not have the chat', () => openCopy(page, to.url));

  await When('the chat is copied there', () => copyHere(page, link));

  await Then('the result lists both', () => expect(page.getByText(/Copy finished\. Added: .*1 chat.*1 memory book, 1 memory\b/)).toBeVisible());
  await And('so did the offer before it', () => expect(page.getByText(/offers about .*1 memory book, 1 memory\b/)).toBeVisible());
});

scenario('a second copy that adds only a memory says so', async ({ page }) => {
  const link = await Given('a chat that was copied before, with a memory added to its book since', async () => {
    const { chat, book } = await chatWithBook('Second copy of a book');
    const link = await linkTo(chat);
    await openCopy(page, to.url);
    await copyHere(page, link);
    await from.api.post(`/api/memory/books/${book}/memories`, { title: 'The inn', content: 'They slept.' });
    return link;
  });
  await And('the copy page opened again', async () => {
    await page.reload();
    await expect(page.getByLabel('Copy link from the other server')).toHaveValue('');
  });

  await When('the chat is copied again', () => copyHere(page, link));

  await Then('the result says that a memory was added', () => expect(page.getByText('Copy finished. Added: 1 memory.', { exact: true })).toBeVisible());
  await And('not that everything was already here', () => expect(page.getByText('Everything in it was already here.')).toHaveCount(0));
});

// Issue #1360: a chat in the trash gets no memories, and they come with its
// messages once it is restored.

/**
 * A chat that was copied before and is in the trash on the second server. On
 * the first one it went on with a message and a memory about it.
 */
async function chatInTrashThere(page: Page, title: string) {
  const { chat, book } = await chatWithBook(title);
  const link = await linkTo(chat);
  await openCopy(page, to.url);
  await copyHere(page, link);
  const copied = (await chatsOf(there)).find((c) => c.title === title)!.id;
  const { rev } = await there.get(`/api/chats/${copied}`);
  await there.post('/api/trash/delete', { kind: 'chat', id: copied, base_rev: rev });
  await from.api.post(`/api/chats/${chat}/messages`, { text: 'We sailed.' });
  const { messages } = await from.api.get(`/api/chats/${chat}`);
  const said = messages.at(-1).id;
  await from.api.post(`/api/memory/books/${book}/memories`, { title: 'The sea', content: 'They sailed.', ranges: [{ first: said, last: said }] });
  return { link, copied };
}

/** The copy page opened again, without the last result on it. */
async function copyPageAgain(page: Page) {
  await page.reload();
  await expect(page.getByLabel('Copy link from the other server')).toHaveValue('');
}

const memoriesOf = async (chat: number) => (await there.get<any[]>(`/api/chats/${chat}/memory`)).flatMap((b) => b.memories);
const restoreThere = (chat: number) => there.post('/api/trash/restore', { kind: 'chat', id: chat });

scenario('a copy adds no memory to a chat in the trash', async ({ page }) => {
  const { link, copied } = await Given('a copied chat that is in the trash, and went on with a new message and a memory of it', () => chatInTrashThere(page, 'Left in the trash'));
  await And('the copy page opened again', () => copyPageAgain(page));

  await When('the chat is copied again', () => copyHere(page, link));

  await Then('the result says that the chat was left in the trash', () => expect(page.getByText(/1 character or chat is in the trash here and was left there\./)).toBeVisible());
  await And('no memory was added', () => expect(page.getByText(/Added:.*memory/)).toHaveCount(0));
  await And('the chat does not have the memory when it is restored', async () => {
    await restoreThere(copied);
    expect((await memoriesOf(copied)).map((m) => m.title)).toEqual(['The gate']);
  });
});

scenario('a memory that waited for a chat in the trash comes with its messages', async ({ page }) => {
  const { link, copied } = await Given('a copied chat that was in the trash when it was copied again, and is restored', async () => {
    const chat = await chatInTrashThere(page, 'Back from the trash');
    await copyPageAgain(page);
    await copyHere(page, chat.link);
    await restoreThere(chat.copied);
    return chat;
  });
  await And('the copy page opened again', () => copyPageAgain(page));

  await When('the chat is copied once more', () => copyHere(page, link));

  await Then('the result lists the message and the memory', () => expect(page.getByText(/Copy finished\. Added: .*1 message.*1 memory\b/)).toBeVisible());
  await And('the memory covers the message', async () => {
    const { messages } = await there.get(`/api/chats/${copied}`);
    const said = messages.at(-1);
    const sea = (await memoriesOf(copied)).find((m) => m.title === 'The sea');
    expect(sea.ranges).toEqual([{ first: said.id, last: said.id }]);
  });
});

// Issue #1365: the same for a memory in the book of a character.

/**
 * A chat that was copied before and is in the trash on the second server. On
 * the first one it went on, and the character's own book got a memory about
 * the new message.
 */
async function herBookWentOn(page: Page, title: string) {
  const { chat } = await chatWithBook(title);
  const link = await linkTo(chat);
  await openCopy(page, to.url);
  await copyHere(page, link);
  const copied = (await chatsOf(there)).find((c) => c.title === title)!.id;
  const { rev } = await there.get(`/api/chats/${copied}`);
  await there.post('/api/trash/delete', { kind: 'chat', id: copied, base_rev: rev });
  await from.api.post(`/api/chats/${chat}/messages`, { text: 'We sailed.' });
  const { messages } = await from.api.get(`/api/chats/${chat}`);
  const said = messages.at(-1).id;
  const character = (await charactersOf(from.api))[0]!.id;
  const book = (await from.api.post<any>('/api/memory/books', { name: title, scope: `character:${character}` })).id as number;
  await from.api.post(`/api/memory/books/${book}/memories`, { title, content: 'They sailed.', ranges: [{ first: said, last: said }] });
  return { link, copied };
}

/** The memories with this title in all books of the second server. */
async function memoriesThere(title: string): Promise<any[]> {
  const books = await there.get<any[]>('/api/memory/books');
  const all = await Promise.all(books.map((b) => there.get<any>(`/api/memory/books/${b.id}`)));
  return all.flatMap((b) => b.memories).filter((m) => m.title === title);
}

scenario("a memory in a character's book waits for a chat in the trash", async ({ page }) => {
  const title = 'Her book waits';
  const { link } = await Given("a copied chat that is in the trash, and a new memory of it in the character's book", () => herBookWentOn(page, title));
  await And('the copy page opened again', () => copyPageAgain(page));

  await When('the chat is copied again', () => copyHere(page, link));

  await Then('the result says that the chat was left in the trash', () => expect(page.getByText(/1 character or chat is in the trash here and was left there\./)).toBeVisible());
  await And('it lists no added memory', () => expect(page.getByText(/Added:.*\d memor(y|ies)\b(?! book)/)).toHaveCount(0));
  await And('the memory is not there', async () => expect(await memoriesThere(title)).toEqual([]));
});

scenario("a memory in a character's book comes with its link once the chat is restored", async ({ page }) => {
  const title = 'Her book goes on';
  const { link, copied } = await Given('such a chat that was copied while it was in the trash, and is restored', async () => {
    const chat = await herBookWentOn(page, title);
    await copyPageAgain(page);
    await copyHere(page, chat.link);
    await restoreThere(chat.copied);
    return chat;
  });
  await And('the copy page opened again', () => copyPageAgain(page));

  await When('the chat is copied once more', () => copyHere(page, link));

  await Then('the result lists the message and the memory', () => expect(page.getByText(/Copy finished\. Added: .*1 message.*1 memory\b/)).toBeVisible());
  await And('the memory covers the message', async () => {
    const { messages } = await there.get(`/api/chats/${copied}`);
    const said = messages.at(-1).id;
    expect(await memoriesThere(title)).toMatchObject([{ chat_id: copied, ranges: [{ first: said, last: said }] }]);
  });
});
