// SPDX-License-Identifier: AGPL-3.0-or-later

// The chat summary panel (SUM-03, #488): summarize and accept, "Summarize up
// to here", editing by hand with a conflict from another tab, restoring an
// earlier version, stopping a job and finding the draft again. Runs on
// desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('summary-panel', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'They met at the gate.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const WORDS = ['alpha', 'bravo', 'charlie', 'delta', 'echo'];

async function chatWithMessages(title: string): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { character_id: character });
  const id = c.chat_id as number;
  for (const w of WORDS) await env.api.post(`/api/chats/${id}/messages`, { text: `${w} ${title}` });
  return id;
}

const messages = async (id: number) => (await env.api.get<any>(`/api/chats/${id}`)).messages as any[];

async function open(page: Page, title: string) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
}

function panel(page: Page) {
  return page.getByRole('dialog', { name: 'Chat summary' });
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await expect(panel(page)).toBeVisible();
}

const marked = (page: Page) => page.locator('article.msg .tag[title="In the summary, so not sent to the model"]');

test('summarize, accept, see the marker, and the next request leaves the messages out', { tag: '@phone' }, async ({ page }) => {
  const title = 'accept';
  const id = await chatWithMessages(title);
  const count = (await messages(id)).length;
  await open(page, title);
  await openPanel(page);
  await expect(marked(page)).toHaveCount(0);

  model.setReply('Alpha to echo happened at the gate.');
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  const draft = panel(page).getByRole('textbox', { name: 'Draft summary' });
  await expect(draft).toHaveValue('Alpha to echo happened at the gate.');
  await draft.fill('Alpha to echo happened at the gate, edited.');
  await panel(page).getByRole('button', { name: 'Accept' }).click();

  await expect(panel(page).getByTestId('summary-reach')).toHaveText(`Covers messages 1 to ${count}`);
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('Alpha to echo happened at the gate, edited.');
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.source).toBe('generated');

  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  // The newest message is sent all the same (#854).
  await expect(marked(page)).toHaveCount(count - 1);

  await env.api.post(`/api/chats/${id}/messages`, { text: `foxtrot ${title}` });
  const gen = await env.api.post<any>(`/api/chats/${id}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${gen.id ?? gen.generation?.id}`)).status).toBe('done');
  const prompt: string = model.requests.at(-1).prompt;
  expect(prompt).toContain('Alpha to echo happened at the gate, edited.');
  expect(prompt).toContain(`foxtrot ${title}`);
  for (const w of WORDS) expect(prompt).not.toContain(`${w} ${title}`);
});

test('a draft accepted after one of its messages was edited says it is out of date', async ({ page }) => {
  const title = 'edited';
  const id = await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toBeVisible();

  const bravo = (await messages(id)).find((m) => m.parts[0].content === `bravo ${title}`);
  await env.api.post(`/api/messages/${bravo.id}/edit`, { base_rev: bravo.rev, text: `zulu ${title}` });
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  const mark = panel(page).getByTestId('summary-stale');
  await expect(mark).toBeVisible();

  // An update does not read that message again, so the mark stays (#966).
  await env.api.post(`/api/chats/${id}/messages`, { text: `golf ${title}` });
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toBeVisible();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveCount(0);
  await expect(mark).toBeVisible();

  // Saving the text as it is clears it.
  await expect(mark).toContainText('Saving the text clears this mark.');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(mark).toHaveCount(0);
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.stale).toBe(false);
});

test('a summary whose last message was deleted can still be saved (#1030)', { tag: '@phone' }, async ({ page }) => {
  const title = 'lastgone';
  const id = await chatWithMessages(title);
  const count = (await messages(id)).length;
  await open(page, title);
  await openPanel(page);
  const box = panel(page).getByRole('textbox', { name: 'Summary text' });
  const save = panel(page).getByRole('button', { name: 'Save', exact: true });
  const mark = panel(page).getByTestId('summary-stale');
  const reach = panel(page).getByTestId('summary-reach');
  await box.fill('Alpha to echo.');
  await save.click();
  await expect(reach).toHaveText(`Covers messages 1 to ${count}`);

  const deleteLast = async () => {
    const last = (await messages(id)).at(-1);
    await env.api.post(`/api/chats/${id}/messages/delete`, { items: [{ id: last.id, base_rev: last.rev }] });
    await expect(mark).toContainText('Saving the text clears this mark.');
  };
  await deleteLast();
  await box.fill('Alpha to delta.');
  await save.click();
  await expect(mark).toHaveCount(0);
  await expect(reach).toHaveText(`Covers messages 1 to ${count - 1}`);

  // The text as it is can be saved too.
  await deleteLast();
  await save.click();
  await expect(mark).toHaveCount(0);
  await expect(reach).toHaveText(`Covers messages 1 to ${count - 2}`);
  const saved = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(saved).toMatchObject({ content: 'Alpha to delta.', stale: false, last_message_id: (await messages(id)).at(-1).id });
});

test('a cleared summary with none of its messages left can be written by hand (#1054)', { tag: '@phone' }, async ({ page }) => {
  const title = 'allgone';
  const id = await chatWithMessages(title);
  const [greeting] = await messages(id);
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'A greeting.', last_message_id: greeting.id });
  await env.api.post(`/api/chats/${id}/messages/delete`, { items: [{ id: greeting.id, base_rev: greeting.rev }] });
  await open(page, title);
  await openPanel(page);
  const box = panel(page).getByRole('textbox', { name: 'Summary text' });
  const save = panel(page).getByRole('button', { name: 'Save', exact: true });
  await expect(box).toHaveValue('A greeting.');
  // Refused with what to do; doing that saves the text that was typed.
  await box.fill('Alpha to echo.');
  await save.click();
  await expect(panel(page).getByRole('alert')).toContainText('clear the summary, then write a new one');
  await panel(page).getByRole('button', { name: 'Clear', exact: true }).click();
  await expect(panel(page).getByRole('button', { name: 'Clear', exact: true })).toBeDisabled();
  await expect(box).toHaveValue('Alpha to echo.');
  await save.click();
  await expect(panel(page).getByTestId('summary-reach')).toHaveText(`Covers messages 1 to ${WORDS.length}`);
  await expect(panel(page).getByRole('alert')).toHaveCount(0);
  const saved = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(saved).toMatchObject({ content: 'Alpha to echo.', cleared: false, stale: false, last_message_id: (await messages(id)).at(-1).id });
});

test('a summary of another branch is not offered to be saved as it is after its last message was deleted (#1030)', { tag: '@phone' }, async ({ page }) => {
  const title = 'otherbranch';
  const id = await chatWithMessages(title);
  const all = await messages(id);
  const echo = all.at(-1);
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'Alpha to echo.', last_message_id: echo.id });
  await env.api.post(`/api/chats/${id}/messages`, { text: `echo ${title}`, parent_id: all.at(-2).id });
  await open(page, title);
  await openPanel(page);
  // The panel asks again once the summary is marked.
  const asked = page.waitForResponse(async (r) => r.url().endsWith(`/api/chats/${id}/summary`) && (await r.json()).summary?.stale);
  await env.api.post(`/api/chats/${id}/messages/delete`, { items: [{ id: echo.id, base_rev: echo.rev }] });
  const mark = panel(page).getByTestId('summary-stale');
  const save = panel(page).getByRole('button', { name: 'Save', exact: true });
  await expect(mark).toBeVisible();
  expect((await (await asked).json()).save_confirms).toBe(false);
  await expect(mark).not.toContainText('Saving the text');
  await expect(save).toBeDisabled();
  // A text written here can be saved.
  await panel(page).getByRole('textbox', { name: 'Summary text' }).fill('Alpha to delta.');
  await expect(save).toBeEnabled();
});

test('Summarize up to here ends the summary at that message, and Discard drops the draft', { tag: '@phone' }, async ({ page }) => {
  const title = 'upto';
  const id = await chatWithMessages(title);
  const all = await messages(id);
  const at = all.findIndex((m) => m.parts[0].content === `charlie ${title}`);
  await open(page, title);

  const row = page.locator('article.msg').filter({ has: page.getByText(`charlie ${title}`, { exact: true }) });
  await row.getByRole('button', { name: 'Message actions' }).click();
  await row.getByRole('button', { name: 'Summarize up to here' }).click();
  await expect(panel(page)).toBeVisible();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('Alpha to echo happened at the gate.');

  await panel(page).getByRole('button', { name: 'Discard' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveCount(0);
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary).toBeNull();
  await panel(page).getByRole('button', { name: 'Close summary' }).click();

  await row.getByRole('button', { name: 'Message actions' }).click();
  await row.getByRole('button', { name: 'Summarize up to here' }).click();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toHaveText(`Covers messages 1 to ${at + 1}`);
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.last_message_id).toBe(all[at].id);
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(marked(page)).toHaveCount(at + 1);
});

test('hand edits save; a save that lost to another tab keeps the typed text; old versions restore', { tag: '@phone' }, async ({ page }) => {
  const title = 'hand';
  const id = await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);

  const box = panel(page).getByRole('textbox', { name: 'Summary text' });
  await box.fill('First version by hand.');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel(page).getByTestId('summary-reach')).toBeVisible();
  const first = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(first.content).toBe('First version by hand.');

  // Another tab saves a newer one while this page still holds the old revision.
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: first.rev, content: 'Newer from another tab.', last_message_id: first.last_message_id });
  await expect(box).toHaveValue('Newer from another tab.');
  await box.fill('Mine, typed after.');
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: first.rev + 1, content: 'Newest from another tab.', last_message_id: first.last_message_id });
  await expect(box).toHaveValue('Mine, typed after.');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel(page)).toContainText('Newer summary');
  await expect(box).toHaveValue('Mine, typed after.');
  await panel(page).getByRole('button', { name: 'Save mine over it' }).click();
  await expect.poll(async () => (await env.api.get<any>(`/api/chats/${id}/summary`)).summary.content).toBe('Mine, typed after.');

  const list = panel(page).locator('.versions li');
  await expect(list).toHaveCount(4);
  await panel(page).getByRole('button', { name: 'Restore Version 1' }).click();
  await expect(box).toHaveValue('First version by hand.');
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.content).toBe('First version by hand.');
});

test('stopping keeps the draft, and it is still there after closing and reopening the panel', { tag: '@phone' }, async ({ page }) => {
  const title = 'stop';
  const id = await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);

  model.setReply('One two three four five six seven eight nine ten eleven twelve.');
  model.setDelay(1000);
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel(page).locator('.stream')).toContainText('One');
  await expect(panel(page).getByText('Writing the summary…')).toBeVisible();
  await panel(page).getByRole('button', { name: 'Stop', exact: true }).click();
  const draft = panel(page).getByRole('textbox', { name: 'Draft summary' });
  await expect(draft).toBeVisible();
  const kept = await draft.inputValue();
  expect(kept).toContain('One');
  model.setDelay(1);

  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await openPanel(page);
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue(kept);
  await panel(page).getByRole('button', { name: 'Discard' }).click();
  await expect.poll(async () => (await env.api.get<any>(`/api/chats/${id}/summary/draft`)).generation).toBeNull();
});

test('settings: covered messages can be shown to the model again', { tag: '@phone' }, async ({ page }) => {
  const title = 'hide';
  const id = await chatWithMessages(title);
  const all = await messages(id);
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'Short.', last_message_id: all[2].id });
  await open(page, title);
  await expect(marked(page)).toHaveCount(3);
  await openPanel(page);
  await panel(page).getByText('Settings', { exact: true }).click();
  await panel(page).getByLabel('Leave out messages the summary covers').uncheck();
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(marked(page)).toHaveCount(0);
});

test('messages after the summary carry no marker when it ends before the loaded ones', { tag: '@phone' }, async ({ page }) => {
  const title = 'long';
  const id = await chatWithMessages(title);
  const last = (await messages(id))[2].id;
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'Short.', last_message_id: last });
  // More than one page, so the summary's last message is not loaded.
  for (let i = 0; i < 70; i++) await env.api.post(`/api/chats/${id}/messages`, { text: `filler ${i}` });
  await env.api.post(`/api/chats/${id}/messages`, { text: `echo ${title}, again` });
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await expect(page.getByText(`echo ${title}, again`, { exact: true })).toBeVisible();
  await openPanel(page);
  await expect(panel(page).getByTestId('summary-reach')).toHaveText('Covers the earlier messages in this chat');
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(marked(page)).toHaveCount(0);
});

test('settings: the longest summary goes into the request, and an empty answer is an error', { tag: '@phone' }, async ({ page }) => {
  const title = 'length';
  const id = await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);
  await panel(page).getByText('Settings', { exact: true }).click();
  const longest = panel(page).getByRole('spinbutton', { name: 'Longest summary' });
  await longest.fill('900');
  await longest.blur();
  await expect
    .poll(async () => (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_max_tokens?.value)
    .toBe(900);
  model.setReply(' ');
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel(page)).toContainText('The model wrote no summary.');
  expect(model.requests.at(-1).max_length).toBe(900);
  model.setReply('They met at the gate.');
});

test('the panel fits the screen width', { tag: '@phone' }, async ({ page }) => {
  const title = 'fit';
  await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);
  const dialog = panel(page).locator('.dialog');
  const box = (await dialog.boundingBox())!;
  const view = page.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(view.width);
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test('the summary and its draft open full screen and keep their text (#938)', { tag: '@phone' }, async ({ page }) => {
  const title = 'expand';
  await chatWithMessages(title);
  await open(page, title);
  await openPanel(page);

  async function roundTrip(name: string, box: ReturnType<typeof panel>) {
    await panel(page).getByRole('button', { name: `Open ${name} full screen` }).click();
    const full = page.getByRole('dialog', { name, exact: true });
    await expect(full).toBeVisible();
    await expect(box).toBeFocused();
    const view = page.viewportSize()!;
    expect((await box.boundingBox())!.height).toBeGreaterThan(view.height * 0.6);
    await page.keyboard.type(' More.');
    await full.getByRole('button', { name: 'Close full screen' }).click();
    await expect(full).toBeHidden();
  }

  // The draft first: it is what a Summarize makes.
  model.setReply('Alpha to echo happened at the gate.');
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  const draft = panel(page).getByRole('textbox', { name: 'Draft summary' });
  await expect(draft).toHaveValue('Alpha to echo happened at the gate.');
  await roundTrip('Draft summary', draft);
  await expect(draft).toHaveValue('Alpha to echo happened at the gate. More.');

  await panel(page).getByRole('button', { name: 'Accept' }).click();
  const text = panel(page).getByRole('textbox', { name: 'Summary text' });
  await expect(text).toHaveValue('Alpha to echo happened at the gate. More.');
  await roundTrip('Summary text', text);
  await expect(text).toHaveValue('Alpha to echo happened at the gate. More. More.');
  await expect(panel(page).getByRole('button', { name: 'Save' })).toBeEnabled();
});
