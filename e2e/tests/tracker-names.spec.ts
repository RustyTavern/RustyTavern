// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1206: a tracker that keeps something for each character starts with
// the names of who is in the chat, and an answer that puts a character right
// under the tracker's name is read.

import { expect, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;
let characters: { id: number; name: string }[];

scenario.beforeAll(async () => {
  env = await seededServer('tracker-names', { cards: 2, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  await env.api.post('/api/personas', { name: 'Sam', description: '', is_default: true });
  characters = (await env.api.get<any>('/api/characters')).characters;
});

scenario.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Trackers' }).or(page.getByRole('complementary', { name: 'Trackers' }));
const box = (page: Page, name: string) => panel(page).getByRole('textbox', { name, exact: true });

/** Turns the built-in Outfit tracker on in a chat. */
async function outfitOn(chat: number): Promise<number> {
  const template = (await env.api.get<any[]>('/api/trackers/templates')).find((t) => t.key === 'outfit');
  const made = await env.api.post<any>('/api/trackers', { name: template.name, fields: template.fields });
  await env.api.post(`/api/chats/${chat}/trackers/${made.id}/turn`, { on: true, base_rev: 0 });
  return made.id;
}

const outfitOf = async (chat: number, id: number) => (await env.api.get<any>(`/api/chats/${chat}/trackers`)).trackers.find((t: any) => t.tracker.id === id);

scenario('an outfit answered right under the tracker is stored, beside the user’s name', { tag: '@phone' }, async ({ page }) => {
  const [mira] = characters;
  await Given('a chat with the Outfit tracker on and nothing in it', async () => {
    const chat = (await env.api.post<any>('/api/chats', { character_id: mira.id })).chat_id;
    await env.api.post(`/api/chats/${chat}/messages`, { text: 'You look great.' });
    await outfitOn(chat);
    await page.goto(`${env.server.url}/#/chat/${chat}`);
    await page.getByRole('button', { name: 'Chat menu' }).click();
    await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
    await expect(panel(page)).toBeVisible();
  });
  await And('a model that leaves out the "Characters" level', () => model.setReplies([JSON.stringify({ Outfit: { [mira.name]: { Wears: 'a red dress' } } })]));

  await When('the user updates it', () => panel(page).getByRole('button', { name: 'Update now', exact: true }).click());

  await Then('the character wears what the answer says', () => expect(box(page, `${mira.name}, Wears`)).toHaveValue('a red dress'));
  await And('the user is listed with nothing filled in', () => expect(box(page, 'Sam, Wears')).toHaveValue(''));
  await And('no failure is shown', () => expect(panel(page).getByTestId('tracker-status')).not.toContainText('failed'));
});

scenario('the model is given the names of who is in a group, not of who left', async () => {
  const [stays, left] = characters;
  const { chat, outfit } = await Given('a group that one member left, with the Outfit tracker on', async () => {
    const chat = (await env.api.post<any>('/api/chats/group', { character_ids: [stays.id, left.id] })).chat_id as number;
    const { rev } = await env.api.get<any>(`/api/chats/${chat}`);
    await env.api.post(`/api/chats/${chat}/members/remove`, { character_id: left.id, base_rev: rev });
    await env.api.post(`/api/chats/${chat}/messages`, { text: 'Just us now.' });
    return { chat, outfit: await outfitOn(chat) };
  });
  model.setReplies(['{}']);

  await When('it is updated and the answer changes nothing', async () => {
    await env.api.post(`/api/chats/${chat}/trackers/update`, {});
    await expect.poll(async () => (await outfitOf(chat, outfit)).state).not.toBeNull();
  });

  await Then('the request lists the member who stayed and the user', () => {
    const asked = (model.requests.at(-1).prompt as string).split('The notes so far:')[1];
    expect(asked).toContain(`"${stays.name}": {`);
    expect(asked).toContain('"Sam": {');
    expect(asked).not.toContain(left.name);
  });
  await And('the tracker has those two names', async () => {
    const { state, tracker } = await outfitOf(chat, outfit);
    expect(state.values).toEqual({ [tracker.fields[0].id]: { [stays.name]: {}, Sam: {} } });
  });
});
