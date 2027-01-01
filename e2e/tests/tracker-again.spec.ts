// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1209: reading a message again starts from the state before it and
// what the user changed, also when no state stands before the message, and
// however often it is read (#1246).

import { expect, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;
let character: { id: number; name: string };
let stats: { id: number };

scenario.beforeAll(async () => {
  env = await seededServer('tracker-again', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0];
  const template = (await env.api.get<any[]>('/api/trackers/templates')).find((t) => t.key === 'stats');
  stats = await env.api.post<any>('/api/trackers', { name: template.name, fields: template.fields });
});

scenario.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Trackers' }).or(page.getByRole('complementary', { name: 'Trackers' }));
const button = (page: Page, name: string) => panel(page).getByRole('button', { name, exact: true });
const box = (page: Page, who: string) => panel(page).getByRole('textbox', { name: `${who}, Health`, exact: true });
const answer = (health: number) => JSON.stringify({ Stats: { Characters: { [character.name]: { Health: health } } } });
const notes = () => (model.requests.at(-1).prompt as string).split('The notes so far:')[1];

/** A chat whose first update found the character with 90 health, and Ash added in the panel. */
async function updatedWithAsh(page: Page) {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character.id })).chat_id as number;
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'I trip you.' });
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/turn`, { on: true, base_rev: 0 });
  model.setReplies([answer(90)]);
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
  await button(page, 'Update now').click();
  await expect(box(page, character.name)).toHaveValue('90');
  await button(page, 'Add a character to Characters').click();
  await page.getByRole('dialog').getByRole('textbox').last().fill('Ash');
  await page.keyboard.press('Enter');
  await box(page, 'Ash').fill('7');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
}

async function updateAgain(page: Page, health: number) {
  model.setReplies([answer(health)]);
  const before = model.requests.length;
  await button(page, 'Update again').click();
  await expect.poll(() => model.requests.length).toBeGreaterThan(before);
}

scenario('a first message read again starts from what the user added', { tag: '@phone' }, async ({ page }) => {
  await Given('a first update that found the character, and Ash added by hand', () => updatedWithAsh(page));

  await When('the user updates it again', () => updateAgain(page, 85));

  await Then('the request has Ash with 7 health', () => expect(notes()).toMatch(/"Ash": \{\s*"Health": 7\b/));
  await And('the character without the health the model counted before', () => expect(notes()).toMatch(new RegExp(`"${character.name}": \\{\\s*"Health": null`)));
  await And('the panel shows the new answer beside Ash', async () => {
    await expect(box(page, character.name)).toHaveValue('85');
    await expect(box(page, 'Ash')).toHaveValue('7');
  });
});

scenario('a first message read again a second time starts from the same place', async ({ page }) => {
  await Given('a first update that found the character, and Ash added by hand', () => updatedWithAsh(page));
  await And('it was updated again once', async () => {
    await updateAgain(page, 85);
    await expect(box(page, character.name)).toHaveValue('85');
  });

  await When('the user updates it again', () => updateAgain(page, 80));

  await Then('the request has Ash with 7 health', () => expect(notes()).toMatch(/"Ash": \{\s*"Health": 7\b/));
  await And('the character without the health the model counted before', () => expect(notes()).toMatch(new RegExp(`"${character.name}": \\{\\s*"Health": null`)));
});

/**
 * A chat where the character had 100 health and was calm, and the user emptied
 * the mood after the next message was read.
 */
async function updatedAndMoodEmptied(page: Page) {
  const named = (values: unknown) => JSON.stringify({ Stats: { Characters: { [character.name]: values } } });
  const chat = (await env.api.post<any>('/api/chats', { character_id: character.id })).chat_id as number;
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'I wave.' });
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/turn`, { on: true, base_rev: 0 });
  model.setReplies([named({ Health: 100, Mood: 'calm' })]);
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
  await button(page, 'Update now').click();
  await expect(box(page, character.name)).toHaveValue('100');
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'You leave.' });
  model.setReplies(['{}']);
  await button(page, 'Update now').click();
  await expect(button(page, 'Update again')).toBeVisible();
  await panel(page).getByRole('textbox', { name: `${character.name}, Mood`, exact: true }).fill('');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
}

scenario('a character the model dropped is there when the message is read again', async ({ page }) => {
  await Given('a character whose mood the user emptied', () => updatedAndMoodEmptied(page));
  await And('an update that dropped the character', async () => {
    model.setReplies([JSON.stringify({ Stats: { Characters: { [character.name]: null } } })]);
    await button(page, 'Update again').click();
    await expect(box(page, character.name)).toHaveCount(0);
  });

  await When('the user updates it again', () => updateAgain(page, 95));

  await Then('the request has the character with the health from before the message', () => expect(notes()).toMatch(new RegExp(`"${character.name}": \\{\\s*"Health": 100\\b`)));
  await And('without the mood the user emptied', () => expect(notes()).not.toContain('calm'));
  await And('the panel shows the new answer', () => expect(box(page, character.name)).toHaveValue('95'));
});

/** A chat where the character had 100 health and was calm, the next message was read as 90, and the user wrote 50. */
async function updatedAndSetTo50(page: Page) {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character.id })).chat_id as number;
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'I wave.' });
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/turn`, { on: true, base_rev: 0 });
  model.setReplies([JSON.stringify({ Stats: { Characters: { [character.name]: { Health: 100, Mood: 'calm' } } } })]);
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /^Trackers…/ }).click();
  await button(page, 'Update now').click();
  await expect(box(page, character.name)).toHaveValue('100');
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'You lose 10.' });
  model.setReplies([answer(90)]);
  await button(page, 'Update now').click();
  await expect(box(page, character.name)).toHaveValue('90');
  await box(page, character.name).fill('50');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
}

scenario('a number changed by hand is where every reading again starts', async ({ page }) => {
  await Given('a health of 50 that the user wrote', () => updatedAndSetTo50(page));
  await And('it was updated again once', async () => {
    await updateAgain(page, 40);
    await expect(box(page, character.name)).toHaveValue('40');
  });

  await When('the user updates it again', () => updateAgain(page, 30));

  await Then('the request has the 50 the user wrote', () => expect(notes()).toMatch(new RegExp(`"${character.name}": \\{\\s*"Health": 50\\b`)));
  await And('the panel shows the new answer', () => expect(box(page, character.name)).toHaveValue('30'));
});

/** Presses "Update again" and makes a change before the answer comes. */
async function changeDuringUpdate(page: Page, reply: string, change: () => Promise<void>) {
  model.setDelay(1500);
  model.setReplies([reply]);
  const before = model.requests.length;
  await button(page, 'Update again').click();
  await expect.poll(() => model.requests.length).toBeGreaterThan(before);
  await change();
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toHaveCount(0);
  await expect(button(page, 'Stop')).toBeVisible();
  model.setDelay(1);
  await expect(button(page, 'Update again')).toBeVisible();
}

scenario('a number typed back while the message is read again stays', async ({ page }) => {
  await Given('a health of 50 that the user wrote and the model made 40', async () => {
    await updatedAndSetTo50(page);
    await updateAgain(page, 40);
    await expect(box(page, character.name)).toHaveValue('40');
  });

  await When('the user types 50 again before the answer 30 comes', () => changeDuringUpdate(page, answer(30), () => box(page, character.name).fill('50')));

  await Then('the panel shows 50', () => expect(box(page, character.name)).toHaveValue('50'));
  await And('the next request starts from it', async () => {
    await updateAgain(page, 20);
    expect(notes()).toMatch(new RegExp(`"${character.name}": \\{\\s*"Health": 50\\b`));
  });
});

scenario('a dropped character added again with the same values during an update stays', async ({ page }) => {
  await Given('a character with 50 health that the model dropped', async () => {
    await updatedAndSetTo50(page);
    model.setReplies([JSON.stringify({ Stats: { Characters: { [character.name]: null } } })]);
    await button(page, 'Update again').click();
    await expect(box(page, character.name)).toHaveCount(0);
  });

  await When('the user adds them with 50 health before an answer without them comes', () =>
    changeDuringUpdate(page, JSON.stringify({ Stats: { Characters: { [character.name]: null } } }), async () => {
      await button(page, 'Add a character to Characters').click();
      await page.getByRole('dialog').getByRole('textbox').last().fill(character.name);
      await page.keyboard.press('Enter');
      await box(page, character.name).fill('50');
      await panel(page).getByRole('textbox', { name: `${character.name}, Mood`, exact: true }).fill('calm');
    }),
  );

  await Then('the panel shows them with 50', () => expect(box(page, character.name)).toHaveValue('50'));
});

scenario('the number of a dropped character added again during an update stays', async ({ page }) => {
  await Given('a character with 50 health that the model dropped', async () => {
    await updatedAndSetTo50(page);
    model.setReplies([JSON.stringify({ Stats: { Characters: { [character.name]: null } } })]);
    await button(page, 'Update again').click();
    await expect(box(page, character.name)).toHaveCount(0);
  });

  await When('the user adds them with 50 health before the answer 30 comes', () =>
    changeDuringUpdate(page, answer(30), async () => {
      await button(page, 'Add a character to Characters').click();
      await page.getByRole('dialog').getByRole('textbox').last().fill(character.name);
      await page.keyboard.press('Enter');
      await box(page, character.name).fill('50');
    }),
  );

  await Then('the panel shows them with 50', () => expect(box(page, character.name)).toHaveValue('50'));
});

scenario('a number emptied during an update stays empty in a character the model listed again', async ({ page }) => {
  await Given('a character that the user took out and the model listed again with 40 health', async () => {
    await updatedAndSetTo50(page);
    await button(page, `Remove ${character.name} from Characters`).click();
    await expect(box(page, character.name)).toHaveCount(0);
    await updateAgain(page, 40);
    await expect(box(page, character.name)).toHaveValue('40');
  });

  await When('the user empties the health before the answer 30 comes', () => changeDuringUpdate(page, answer(30), () => box(page, character.name).fill('')));

  await Then('the health is empty', () => expect(box(page, character.name)).toHaveValue(''));
});
