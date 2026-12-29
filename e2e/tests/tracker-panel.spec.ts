// SPDX-License-Identifier: AGPL-3.0-or-later

// The tracker panel of a chat (MEM-09, #855): turn a tracker on, reply, read
// and edit its state, follow alternate replies, settle a conflict, stop and
// try again an update, and make, change, copy and delete trackers.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;

const answer = (health: number, mood = 'calm') => JSON.stringify({ Stats: { Characters: { Mira: { Health: health, Mood: mood } } } });

test.beforeAll(async () => {
  env = await seededServer('tracker-panel', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
});

test.beforeEach(async () => {
  model.setDelay(1);
  for (const t of await env.api.get<any[]>('/api/trackers')) await env.api.post('/api/trash/delete', { kind: 'tracker', id: t.id, base_rev: t.rev });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const view = (chat: number) => env.api.get<any>(`/api/chats/${chat}/trackers`);
const prompt = async (chat: number) => (await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' })).prompt as string;
const panel = (page: Page) => page.getByRole('dialog', { name: 'Trackers' }).or(page.getByRole('complementary', { name: 'Trackers' }));
const box = (page: Page, name: string) => panel(page).getByRole('textbox', { name, exact: true });
const button = (page: Page, name: string) => panel(page).getByRole('button', { name, exact: true });
const phone = (page: Page) => page.viewportSize()!.width < 600;

async function newChat(title: string): Promise<number> {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  await env.api.post(`/api/chats/${chat}/messages`, { text: title });
  return chat;
}

/** A chat with Stats on, made over the API. */
async function trackedChat(title: string): Promise<{ chat: number; stats: any }> {
  const chat = await newChat(title);
  const template = (await env.api.get<any[]>('/api/trackers/templates')).find((t) => t.key === 'stats');
  const stats = await env.api.post<any>('/api/trackers', { name: template.name, fields: template.fields });
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/turn`, { on: true, base_rev: 0 });
  return { chat, stats };
}

const edit = async (chat: number, stats: any, health: number) => {
  const s = (await view(chat)).trackers.find((t: any) => t.tracker.id === stats.id).state;
  const [who] = stats.fields;
  const inner = who.fields.find((f: any) => f.name === 'Health').id;
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/state`, { seen: s && { id: s.id, rev: s.rev }, values: { [who.id]: { Mira: { [inner]: health } } } });
};

async function openChat(page: Page, chat: number) {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(page.locator('article.msg').first()).toBeVisible();
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
  await expect(panel(page)).toBeVisible();
}

/** The sheet of a phone covers the chat; the panel beside it does not. */
async function inChat(page: Page, act: () => Promise<unknown>) {
  if (phone(page)) await button(page, 'Close trackers').click();
  await act();
  if (phone(page)) await openPanel(page);
}

test('turn one on, reply, see the state, edit it, swipe and check the prompt', { tag: '@phone' }, async ({ page }) => {
  const chat = await newChat('I trip you.');
  await openChat(page, chat);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await expect(page.getByRole('menuitem', { name: /^Trackers…/ })).toContainText('Off. Each update is a job for the model.');
  await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
  await expect(panel(page).getByTestId('tracker')).toHaveCount(0);
  await button(page, 'Stats').click();
  await expect(panel(page).getByRole('switch', { name: 'Use Stats in this chat' })).toBeChecked();

  model.setReplies(['Ouch.', answer(60)]);
  await inChat(page, async () => {
    await page.getByRole('textbox', { name: 'Message' }).fill('Again.');
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    await expect(page.locator('article.msg').last().getByText('Ouch.')).toBeVisible();
  });
  await expect(box(page, 'Mira, Health')).toHaveValue('60');
  await expect(box(page, 'Mira, Mood')).toHaveValue('calm');

  await box(page, 'Mira, Health').fill('75');
  await box(page, 'Mira, Conditions').fill('bruised knee\ntired');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
  await expect(box(page, 'Mira, Health')).toHaveValue('75');
  const said = await prompt(chat);
  expect(said).toContain('Health: 75');
  expect(said).toContain('bruised knee');

  model.setReplies(['You catch me.', answer(90, 'glad')]);
  const last = page.locator('article.msg').last();
  await inChat(page, async () => {
    await last.getByRole('button', { name: 'New alternate reply' }).click();
    await expect(last).toContainText('You catch me.');
  });
  await expect(box(page, 'Mira, Health')).toHaveValue('90');
  await inChat(page, () => last.getByRole('button', { name: 'Previous alternate reply' }).click());
  await expect(box(page, 'Mira, Health')).toHaveValue('75');
  expect(await prompt(chat)).toContain('Health: 75');

  // Off again: its state is not sent, and comes back with it.
  await panel(page).getByRole('switch', { name: 'Use Stats in this chat' }).click();
  await expect(box(page, 'Mira, Health')).toHaveCount(0);
  await until('it is not sent', async () => !(await prompt(chat)).includes('Health: 75'));
  await panel(page).getByRole('switch', { name: 'Use Stats in this chat' }).click();
  await expect(box(page, 'Mira, Health')).toHaveValue('75');
});

test('typed text survives a tab switch and a reload, and a conflict offers both versions', { tag: '@phone' }, async ({ page }) => {
  await newChat('Another one.');
  const { chat, stats } = await trackedChat('Two of us.');
  await edit(chat, stats, 50);
  await openChat(page, chat);
  await openPanel(page);
  await box(page, 'Mira, Health').fill('55');
  await inChat(page, async () => {
    const chats = page.getByRole('button', { name: /^Chats/ });
    if (await chats.isVisible()) await chats.click();
    await page.locator('.list .row').filter({ hasText: 'Another one.' }).click();
    await expect(page.locator('article.msg:visible').last()).toContainText('Another one.');
    if (await chats.isVisible()) await chats.click();
    await page.locator('.list .row').filter({ hasText: 'Two of us.' }).click();
    await expect(page.locator('article.msg:visible').last()).toContainText('Two of us.');
  });
  await expect(box(page, 'Mira, Health')).toHaveValue('55');
  // What is typed goes to this device a moment later.
  await page.waitForTimeout(500);
  await page.reload();
  await expect(page.locator('article.msg').first()).toBeVisible();
  await openPanel(page);
  await expect(box(page, 'Mira, Health')).toHaveValue('55');

  await edit(chat, stats, 20);
  const conflict = panel(page).getByTestId('tracker-conflict');
  await expect(conflict).toContainText('Now: 20');
  await expect(button(page, 'Save')).toBeDisabled();
  await conflict.getByRole('button', { name: 'Keep mine: Mira, Health' }).click();
  await expect(conflict).toHaveCount(0);
  await expect(button(page, 'Save')).toHaveCount(0);
  expect(await prompt(chat)).toContain('Health: 55');

  await box(page, 'Mira, Health').fill('56');
  await edit(chat, stats, 30);
  await conflict.getByRole('button', { name: 'Take theirs: Mira, Health' }).click();
  await expect(box(page, 'Mira, Health')).toHaveValue('30');
  await box(page, 'Mira, Health').fill('500');
  await button(page, 'Save').click();
  await expect(panel(page).getByRole('alert')).toContainText('from 0 to 100');
  await expect(box(page, 'Mira, Health')).toHaveValue('500');
});

test('an update that waits, runs or fails says so and can be stopped and tried again', { tag: '@phone' }, async ({ page }) => {
  const { chat } = await trackedChat('Careful.');
  await openChat(page, chat);
  await openPanel(page);
  const status = panel(page).getByTestId('tracker-status');
  // The model sends a word at a time, so this one goes on until it is stopped.
  model.setDelay(400);
  model.setReplies(['word '.repeat(200)]);
  await button(page, 'Update now').click();
  await expect(status).toContainText('Updating Stats…');
  await button(page, 'Stop').click();
  await expect(button(page, 'Update now')).toBeVisible();
  model.setDelay(1);

  model.setReplies(['Let me think about that.']);
  await button(page, 'Update now').click();
  await expect(status).toContainText('The last update failed:');
  model.setReplies([answer(45)]);
  await button(page, 'Try again').click();
  await expect(box(page, 'Mira, Health')).toHaveValue('45');
  await expect(status).not.toContainText('failed');

  model.setReplies([answer(46)]);
  await button(page, 'Update again').click();
  await expect(box(page, 'Mira, Health')).toHaveValue('46');
  model.setReplies(['No.']);
  await button(page, 'Update again').click();
  await expect(status).toContainText('The last update failed:');
  await button(page, 'Dismiss').click();
  await expect(status).not.toContainText('failed');
});

test('make, change, copy and delete a tracker, and add and remove a character', { tag: '@phone' }, async ({ page }) => {
  const chat = await newChat('Hello.');
  await openChat(page, chat);
  await openPanel(page);
  await button(page, 'Make your own…').click();
  let dialog = page.getByRole('dialog', { name: 'New tracker' });
  await dialog.getByRole('textbox', { name: 'Name', exact: true }).fill('Trip');
  await dialog.getByRole('textbox', { name: 'Name of field 1', exact: true }).fill('Miles');
  await dialog.getByRole('combobox', { name: 'What field 1 holds' }).click();
  await page.getByRole('option', { name: 'Number' }).click();
  await dialog.getByRole('textbox', { name: 'Lowest number of field 1' }).fill('ten');
  await dialog.getByRole('button', { name: 'Create and turn on' }).click();
  await expect(dialog.getByRole('alert')).toContainText('must be numbers');
  await dialog.getByRole('textbox', { name: 'Lowest number of field 1' }).fill('0');
  await dialog.getByRole('button', { name: 'Create and turn on' }).click();
  await expect(dialog).toHaveCount(0);
  await box(page, 'Miles').fill('12');
  await box(page, 'Miles').press('Enter');
  await expect(button(page, 'Save')).toHaveCount(0);

  await button(page, 'Edit Trip').click();
  dialog = page.getByRole('dialog', { name: 'Edit tracker' });
  await dialog.getByRole('textbox', { name: 'Name of field 1', exact: true }).fill('Distance');
  await dialog.getByRole('button', { name: 'Add field', exact: true }).click();
  await page.keyboard.type('Party');
  await dialog.getByRole('combobox', { name: 'What field 2 holds' }).click();
  await page.getByRole('option', { name: 'Per character' }).click();
  await dialog.getByRole('textbox', { name: 'Name of field 2.1' }).fill('Tired');
  // Changed elsewhere meanwhile.
  const [trip] = await env.api.get<any[]>('/api/trackers');
  await env.api.post(`/api/trackers/${trip.id}/update`, { base_rev: trip.rev, name: 'Journey' });
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByRole('alert')).toContainText('changed somewhere else');
  await dialog.getByRole('button', { name: 'Keep mine' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(box(page, 'Distance')).toHaveValue('12');

  await button(page, 'Add a character to Party').click();
  await page.getByRole('dialog').getByRole('textbox').last().fill('Bo');
  await page.keyboard.press('Enter');
  await box(page, 'Bo, Tired').fill('a little');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
  await button(page, 'Remove Bo from Party').click();
  await expect(box(page, 'Bo, Tired')).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(box(page, 'Bo, Tired')).toHaveValue('a little');

  await button(page, 'Copy Trip').click();
  await expect(panel(page).getByRole('switch', { name: 'Use Trip copy in this chat' })).not.toBeChecked();
  await button(page, 'Move Trip copy to the trash').click();
  await expect(panel(page).getByTestId('tracker')).toHaveCount(1);
  expect(JSON.stringify(await env.api.get<any>('/api/trash'))).toContain('Trip copy');
});

test('the settings are this chat’s own, and the keyboard is enough', async ({ page }) => {
  const { chat, stats } = await trackedChat('Quiet.');
  await edit(chat, stats, 50);
  await env.api.setUserSetting('tracker_connection', 1);
  await openChat(page, chat);
  await page.getByRole('button', { name: 'Chat menu' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('menuitem', { name: /^Trackers…/ }).focus();
  await page.keyboard.press('Enter');
  await expect(panel(page).getByRole('heading', { name: 'Trackers' })).toBeFocused();
  // It stands beside the chat and does not cover it.
  const [side, list] = [(await panel(page).boundingBox())!, (await page.locator('.composer-wrap').boundingBox())!];
  expect(list.x + list.width).toBeLessThanOrEqual(side.x + 1);

  await panel(page).getByText('Settings for this chat').click();
  await panel(page).getByRole('spinbutton', { name: 'Update trackers every' }).fill('0');
  await page.keyboard.press('Tab');
  await expect(panel(page).getByTestId('tracker-status')).toContainText('Automatic updates are off.');
  await panel(page).getByRole('spinbutton', { name: 'Tracker depth' }).fill('3');
  await page.keyboard.press('Tab');
  await panel(page).getByRole('combobox', { name: 'Connection for trackers' }).click();
  await page.getByRole('option', { name: 'The one this chat replies with' }).click();
  const own = () => env.api.get<any>(`/api/settings?scope=chat:${chat}`).then((s) => Object.fromEntries(Object.entries<any>(s.entries).map(([k, v]) => [k, v.value])));
  await expect.poll(own).toMatchObject({ tracker_every: 0, tracker_depth: 3, tracker_connection: 'chat' });

  await box(page, 'Mira, Health').focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type('70');
  await page.keyboard.press('Enter');
  await expect.poll(() => prompt(chat)).toContain('Health: 70');
  await page.keyboard.press('Escape');
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Chat menu' })).toBeFocused();
});
