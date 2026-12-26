// SPDX-License-Identifier: AGPL-3.0-or-later

// The Memories panel of a chat and the memory books page (#843): make a
// book, add, edit, switch, reorder, move, delete and restore memories, a
// conflict with another tab, going to the covered messages, and what the
// last prompt had no room for, and where a memory is placed (#874). Runs on
// desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { indexRow, openSettings as openSettingsPage, settingsPage } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;

test.beforeAll(async () => {
  env = await seededServer('memory-panel', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'The gate creaks open.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** A chat with five messages after the greeting, open in the page. */
async function openChat(page: Page, title: string): Promise<number> {
  const id = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  for (const w of ['alpha', 'bravo', 'charlie', 'delta', 'echo']) await env.api.post(`/api/chats/${id}/messages`, { text: `${w} ${title}` });
  // The address of a chat counts when the page loads, not when only its end changes.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${id}`);
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
  return id;
}

const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
}

async function openSettings(page: Page) {
  await page.goto('about:blank');
  await page.goto(env.server.url);
  await openSettingsPage(page);
}

const books = (chat: number) => env.api.get<any[]>(`/api/chats/${chat}/memory`);
const messages = async (chat: number) => (await env.api.get<any>(`/api/chats/${chat}`)).messages as any[];
const makeBook = (chat: number, name: string) => env.api.post<any>('/api/memory/books', { name, scope: `chat:${chat}` });
const makeMemory = (book: number, body: Record<string, unknown>) => env.api.post<any>(`/api/memory/books/${book}/memories`, body);
const row = (page: Page, name: string) => panel(page).locator('[data-memory]').filter({ has: page.getByRole('button', { name, exact: true }) });

test('make a book, add a memory, edit it and bring its first text back', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'add');
  await openPanel(page);
  await expect(panel(page)).toContainText('No memory books here yet');
  await panel(page).getByRole('textbox', { name: 'Name of the new book' }).fill('Scenes');
  await page.keyboard.press('Enter');
  const book = panel(page).getByRole('region', { name: 'Scenes' });
  await book.getByRole('button', { name: 'Add a memory to Scenes' }).click();
  await book.getByRole('textbox', { name: 'Title' }).fill('The gate');
  await book.getByRole('textbox', { name: 'Memory text' }).fill('They met at the gate.');
  await book.getByRole('textbox', { name: 'Keywords, one per line' }).fill('gate\n/gu(ard|ide),?/');
  await book.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(row(page, 'The gate')).toContainText('Scene');
  await expect(panel(page).getByTestId('memory-tokens')).toContainText('about 6 tokens');
  expect((await books(chat))[0].memories[0]).toMatchObject({ title: 'The gate', keywords: ['gate', '/gu(ard|ide),?/'], mode: 'always' });

  await row(page, 'The gate').getByRole('button', { name: 'The gate', exact: true }).click();
  const text = row(page, 'The gate').getByRole('textbox', { name: 'Memory text' });
  await text.fill('They met at the gate at dawn.');
  await row(page, 'The gate').getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(async () => (await books(chat))[0].memories[0].content).toBe('They met at the gate at dawn.');

  await row(page, 'The gate').getByRole('button', { name: 'Versions' }).click();
  await row(page, 'The gate').getByRole('button', { name: 'Restore version 1' }).click();
  await expect(text).toHaveValue('They met at the gate.');
  expect((await books(chat))[0].memories[0].content).toBe('They met at the gate.');
});

test('a text saved from another tab is a conflict, and typed text survives closing the panel', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'conflict');
  const m = await makeMemory((await makeBook(chat, 'Scenes')).id, { title: 'Dawn', content: 'First.' });
  const theirs = (base_rev: number, body: Record<string, unknown>) => env.api.post<any>(`/api/memory/entries/${m.id}/update`, { base_rev, ...body });
  await openPanel(page);
  await row(page, 'Dawn').getByRole('button', { name: 'Dawn', exact: true }).click();
  const text = row(page, 'Dawn').getByRole('textbox', { name: 'Memory text' });
  const save = row(page, 'Dawn').getByRole('button', { name: 'Save', exact: true });

  await text.fill('Mine, one.');
  // A switch is not the text, so it does not get in the way.
  await theirs(1, { enabled: false });
  await expect(row(page, 'Dawn').getByRole('checkbox', { name: 'Use Dawn' })).not.toBeChecked();
  await save.click();
  await expect.poll(async () => (await books(chat))[0].memories[0]).toMatchObject({ content: 'Mine, one.', enabled: false, rev: 3 });

  await text.fill('Mine, two.');
  await theirs(3, { content: 'Theirs, two.' });
  await save.click();
  await expect(row(page, 'Dawn').getByRole('alert')).toContainText('Theirs, two.');
  await expect(text).toHaveValue('Mine, two.');
  await row(page, 'Dawn').getByRole('button', { name: 'Keep mine' }).click();
  await expect.poll(async () => (await books(chat))[0].memories[0].content).toBe('Mine, two.');

  await text.fill('Mine, three.');
  await theirs(5, { content: 'Theirs, three.' });
  // Closing the panel and loading the page again keep what is typed, and where it started.
  await panel(page).getByRole('button', { name: 'Close memories' }).click();
  await openPanel(page);
  await row(page, 'Dawn').getByRole('button', { name: 'Dawn', exact: true }).click();
  await expect(text).toHaveValue('Mine, three.');
  await page.reload();
  await openPanel(page);
  await row(page, 'Dawn').getByRole('button', { name: 'Dawn', exact: true }).click();
  await expect(text).toHaveValue('Mine, three.');
  await save.click();
  await row(page, 'Dawn').getByRole('button', { name: 'Take theirs' }).click();
  await expect(text).toHaveValue('Theirs, three.');
  expect((await books(chat))[0].memories[0].content).toBe('Theirs, three.');
});

test('typed text survives switching tabs', { tag: '@phone' }, async ({ page }) => {
  await openSettings(page);
  const chat = await openChat(page, 'tabs');
  await makeBook(chat, 'Scenes');
  await openPanel(page);
  await panel(page).getByRole('button', { name: 'Add a memory to Scenes' }).click();
  await panel(page).getByRole('textbox', { name: 'Memory text' }).fill('Half a thought');
  await page.keyboard.press('Alt+1');
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await expect(panel(page)).toBeHidden();
  await page.keyboard.press('Alt+2');
  await expect(panel(page).getByRole('textbox', { name: 'Memory text' })).toHaveValue('Half a thought');
});

test('switch, reorder with the keyboard, move to another book, delete and undo', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'order');
  const scenes = (await makeBook(chat, 'Scenes')).id;
  await makeBook(chat, 'Other');
  for (const title of ['One', 'Two', 'Three']) await makeMemory(scenes, { title, content: `${title}.` });
  const stored = async (i = 0) => (await books(chat))[i].memories.map((m: any) => m.title);
  await openPanel(page);

  await panel(page).getByRole('button', { name: 'Move Three up' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(stored).toEqual(['One', 'Three', 'Two']);
  await expect(panel(page).getByRole('button', { name: 'Move Three up' })).toBeFocused();
  // Right away, before the list has caught up.
  await page.keyboard.press('Enter');
  await expect.poll(stored).toEqual(['Three', 'One', 'Two']);
  // It is first now, so the other button has the focus.
  await expect(panel(page).getByRole('button', { name: 'Move Three down' })).toBeFocused();

  await row(page, 'One').getByRole('checkbox', { name: 'Use One' }).click();
  await expect.poll(async () => (await books(chat))[0].memories[1].enabled).toBe(false);
  await row(page, 'Two').getByRole('button', { name: 'Two', exact: true }).click();
  await choose(row(page, 'Two').getByRole('combobox', { name: 'When it is in the prompt' }), 'By keyword');
  await expect(row(page, 'Two')).toContainText('It has no keywords');
  await choose(row(page, 'Two').getByRole('combobox', { name: 'In book' }), 'Other');
  await expect.poll(() => stored(1)).toEqual(['Two']);
  expect((await books(chat))[1].memories[0].mode).toBe('keyword');

  await row(page, 'One').getByRole('button', { name: 'One', exact: true }).click();
  await row(page, 'One').getByRole('button', { name: 'Delete memory' }).click();
  await expect(row(page, 'One')).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(row(page, 'One')).toBeVisible();

  await panel(page).getByRole('button', { name: 'Delete Scenes' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(panel(page).getByRole('region', { name: 'Scenes' })).toHaveCount(0);
  const gone = (await env.api.get<any[]>('/api/trash')).find((x) => x.kind === 'memory_book');
  await env.api.post('/api/trash/restore', { kind: 'memory_book', id: gone.id });
  await expect(row(page, 'Three')).toBeVisible();
});

test('a book moves from the chat to its character and then applies in another chat', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'move');
  const book = (await makeBook(chat, 'Travels')).id;
  const all = await messages(chat);
  await makeMemory(book, { title: 'Road', content: 'They left.', ranges: [{ first: all[1].id, last: all[2].id }] });
  await openPanel(page);
  await panel(page).getByRole('spinbutton', { name: 'Priority of Travels' }).fill('7');
  await page.keyboard.press('Tab');
  await expect.poll(async () => (await books(chat))[0].book.priority).toBe(7);
  await panel(page).getByRole('button', { name: 'Rename Travels' }).click();
  await page.getByRole('textbox', { name: 'New name' }).fill('Journeys');
  await page.keyboard.press('Enter');
  const place = panel(page).getByRole('combobox', { name: 'Where Journeys applies' });
  await choose(place, 'Character: Seed 000');
  await expect.poll(async () => (await books(chat))[0].book).toMatchObject({ scope: `character:${character}`, name: 'Journeys' });
  await expect(place).toContainText('Character: Seed 000');
  const [saved] = await Promise.all([page.waitForEvent('download'), panel(page).getByRole('link', { name: /Export Journeys/ }).click()]);
  expect(saved.suggestedFilename()).toContain('Journeys');

  await openChat(page, 'second');
  await openPanel(page);
  await row(page, 'Road').getByRole('button', { name: /^Messages in / }).click();
  await expect(page.getByText('alpha move', { exact: true })).toBeVisible();
  // Out of the way of the tests after this one.
  const b = (await books(chat))[0].book;
  await env.api.post('/api/trash/delete', { kind: 'memory_book', id: b.id, base_rev: b.rev });
});

test('shows what a memory covers, goes there, and says when it is out of date', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'range');
  const all = await messages(chat);
  const at = (w: string) => all.findIndex((m) => m.parts[0].content === `${w} range`);
  await makeMemory((await makeBook(chat, 'Scenes')).id, { title: 'Early', content: 'Early.', ranges: [{ first: all[at('alpha')].id, last: all[at('bravo')].id }] });
  // More than a page, so the covered messages are not loaded when the chat opens.
  for (let i = 0; i < 60; i++) await env.api.post(`/api/chats/${chat}/messages`, { text: `filler ${i}` });
  await page.reload();
  await expect(page.getByText('filler 59', { exact: true })).toBeVisible();
  await openPanel(page);
  await expect(row(page, 'Early')).not.toContainText('Out of date');
  await env.api.post(`/api/messages/${all[at('bravo')].id}/edit`, { base_rev: all[at('bravo')].rev, text: 'bravo range, changed' });
  await expect(row(page, 'Early')).toContainText('Out of date');
  // Saving the text as it is says it was checked.
  await row(page, 'Early').getByRole('button', { name: 'Early', exact: true }).click();
  await row(page, 'Early').getByRole('button', { name: 'Save', exact: true }).click();
  await expect(row(page, 'Early')).not.toContainText('Out of date');

  await row(page, 'Early').getByRole('button', { name: `Messages ${at('alpha') + 1} to ${at('bravo') + 1}` }).click();
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByText('alpha range', { exact: true })).toBeInViewport();
});

test('lists what the last prompt had no room for', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'budget');
  await makeMemory((await makeBook(chat, 'Scenes')).id, { title: 'Long', content: 'word '.repeat(300) });
  await openPanel(page);
  await expect(panel(page).getByTestId('memory-tokens')).toBeVisible();
  await expect(panel(page).getByTestId('memory-left-out')).toHaveCount(0);
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${chat}`, key: 'lore_budget', value: 50, base_rev: 0 }] });
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect(panel(page).getByTestId('memory-left-out')).toContainText('Long (Scenes): no room in the World Info budget');
});

test('the settings page lists every book, leads to Long chats and credits MemoryBooks', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'page');
  await makeMemory((await makeBook(chat, 'Paged')).id, { title: 'Kept', content: 'Kept.' });
  await openSettings(page);
  await indexRow(page, 'Memory books').click();
  await expect(page.getByText('MemoryBooks by Aiko Hanasaki')).toBeVisible();
  const line = page.getByRole('button', { name: /^Paged/ });
  await expect(line).toContainText('1 memory');
  await line.click();
  await expect(page.getByRole('button', { name: 'Kept', exact: true })).toBeVisible();
  await settingsPage(page, 'Memory books').getByRole('button', { name: 'Long chats' }).click();
  await expect(settingsPage(page, 'Long chats')).toBeVisible();
  await page.getByRole('switch', { name: 'Leave out messages a memory covers' }).uncheck();
  await expect.poll(async () => (await env.api.get<any>('/api/settings?scope=user')).entries.memory_hide?.value).toBe(false);
});

test('the newest messages stay in the prompt, as many as the settings say', { tag: '@phone' }, async ({ page }) => {
  // The test before this one turned it off.
  await env.api.setUserSetting('memory_hide', true);
  const chat = await openChat(page, 'newest');
  const all = await messages(chat);
  await makeMemory((await makeBook(chat, 'Whole')).id, { title: 'All', content: 'ALL OF IT.', ranges: [{ first: all[0].id, last: all.at(-1).id }] });
  await env.api.post(`/api/chats/${chat}/summary`, { base_rev: 0, content: 'IN SHORT.', last_message_id: all.at(-1).id });
  const sent = async () => {
    const { prompt } = await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' });
    expect(prompt).toContain('ALL OF IT.');
    expect(prompt).toContain('IN SHORT.');
    return ['alpha', 'bravo', 'charlie', 'delta', 'echo'].filter((w) => prompt.includes(`${w} newest`));
  };
  const number = page.getByRole('spinbutton', { name: 'Always send the newest' });
  expect(await sent()).toEqual(['echo']);

  // For every chat.
  await openSettings(page);
  await indexRow(page, 'Long chats').click();
  await expect(number).toHaveValue('1');
  // A value that can't be used gives way to the number in use.
  for (const typed of ['0', '-4', '']) {
    await number.fill(typed);
    await number.blur();
    await expect(number).toHaveValue('1');
  }
  await number.fill('2');
  await number.blur();
  await expect.poll(sent).toEqual(['delta', 'echo']);

  // For this chat, where the marks on the messages follow.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  const marks = page.locator('article.msg .tag[title="In the summary, so not sent to the model"]');
  await expect(marks).toHaveCount(all.length - 2);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await page.getByRole('dialog', { name: 'Summary' }).getByText('Settings', { exact: true }).click();
  await expect(number).toHaveValue('2');
  await number.fill('4');
  await number.blur();
  await expect.poll(sent).toEqual(['bravo', 'charlie', 'delta', 'echo']);
  await expect(marks).toHaveCount(all.length - 4);
  // Memories follow it too, so it stays when the summary hides nothing.
  await page.getByRole('switch', { name: 'Leave out messages the summary covers' }).uncheck();
  await expect(number).toHaveValue('4');
  await expect.poll(sent).toEqual(['bravo', 'charlie', 'delta', 'echo']);
  // Empty: the number for every chat again.
  await number.fill('');
  await number.blur();
  await expect.poll(sent).toEqual(['delta', 'echo']);
  await expect(number).toHaveValue('2');
});

test('the panel fits the screen width with a memory open', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'fit');
  const all = await messages(chat);
  await makeMemory((await makeBook(chat, 'A book with quite a long name for a phone')).id, {
    title: 'A memory with a long title that has to wrap on a narrow screen',
    content: 'Text.',
    ranges: [{ first: all[0].id, last: all[3].id }],
  });
  await openPanel(page);
  await panel(page).getByRole('button', { name: /^A memory with a long title/ }).click();
  await panel(page).getByRole('button', { name: 'Versions' }).click();
  const dialog = panel(page).locator('.dialog');
  const box = (await dialog.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test('a memory is placed in the prompt order or at a depth', { tag: '@phone' }, async ({ page }) => {
  const chat = await openChat(page, 'place');
  const book = (await makeBook(chat, 'Scenes')).id;
  await makeMemory(book, { title: 'Dawn', content: 'The bridge burned at dawn.' });
  const stored = async () => (await books(chat))[0].memories[0];
  await openPanel(page);
  await row(page, 'Dawn').getByRole('button', { name: 'Dawn', exact: true }).click();
  const place = row(page, 'Dawn').getByRole('combobox', { name: 'Placement' });
  const depth = row(page, 'Dawn').getByRole('spinbutton', { name: 'Depth (messages from the end)' });
  const role = row(page, 'Dawn').getByRole('combobox', { name: 'Said by' });
  await expect(place).toContainText('In the prompt order');
  await expect(depth).toHaveCount(0);
  await expect(role).toHaveCount(0);

  // Typed text is not the placement, so changing one keeps the other.
  const text = row(page, 'Dawn').getByRole('textbox', { name: 'Memory text' });
  await text.fill('Typed and not saved.');
  await choose(place, 'In the chat, at a depth');
  await expect(depth).toHaveValue('4');
  await depth.fill('1');
  await depth.press('Enter');
  await expect.poll(async () => (await stored()).depth).toBe(1);
  await choose(role, 'Character');
  await expect.poll(stored).toMatchObject({ place: 'depth', depth: 1, role: 'assistant', content: 'The bridge burned at dawn.' });
  await expect(text).toHaveValue('Typed and not saved.');

  await depth.fill('1001');
  await depth.press('Enter');
  await expect(page.getByText('The depth must be a whole number from 0 to 1,000.')).toBeVisible();
  await expect(depth).toHaveValue('1');
  expect((await stored()).depth).toBe(1);

  // At depth 1 the memory is just before the newest message.
  const before = model.requests.length;
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(() => model.requests.length).toBeGreaterThan(before);
  const prompt: string = model.requests.at(-1).prompt;
  const at = prompt.indexOf('The bridge burned at dawn.');
  expect(at).toBeGreaterThan(prompt.indexOf('delta place'));
  expect(at).toBeLessThan(prompt.indexOf('echo place'));

  await openSettings(page);
  await indexRow(page, 'Memory books').click();
  // Books of earlier tests are called Scenes too; this one's memory is listed last.
  await page.getByRole('button', { name: /^Scenes/ }).last().click();
  const there = page.locator('[data-memory]').filter({ has: page.getByRole('button', { name: 'Dawn', exact: true }) }).last();
  await there.getByRole('button', { name: 'Dawn', exact: true }).click();
  await expect(there.getByRole('spinbutton', { name: 'Depth (messages from the end)' })).toHaveValue('1');
  await choose(there.getByRole('combobox', { name: 'Placement' }), 'In the prompt order');
  await expect.poll(async () => (await stored()).place).toBe('after_card');
});
