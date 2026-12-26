// SPDX-License-Identifier: AGPL-3.0-or-later

// The card creator (EXT-15): from the interview to a card that imports back,
// with a tab closed in the middle, the head-to-head mode, the test chat and
// the check. It is a normal sandboxed extension, so these also cover what
// the SDK gives any other one.

import { readFileSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { enable, find, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;
let model: FakeModel;

const CARD = `[[name]]
Oren Vale
[[description]]
{{char}} rows the last ferry.
[[personality]]
Dry, patient, afraid of deep water.
[[scenario]]
{{user}} is the only passenger tonight.
[[first_mes]]
{{char}} holds out a hand. "Mind the step."
[[mes_example]]
<START>
{{user}}: Long night?
{{char}}: They all are.
[[creator_notes]]
A quiet one.
[[tags]]
river, night`;

test.beforeAll(async () => {
  env = await seededServer('card-creator', { cards: 1, chats: 1, quickReplies: false }, { env: { RT_EXTENSION_CATALOG: 'off' } });
  model = await startFakeModel({ reply: CARD, delayMs: 1 });
  await env.api.addConnection(model.url);
});

test.beforeEach(() => {
  model.requests.length = 0;
  model.setReply(CARD);
  model.setDelay(1);
});

test.afterEach(async () => {
  await uninstall(env.api, 'card-creator');
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** Installs and turns it on, for the tests that are not about that. */
async function installed() {
  const offer = (await env.api.get<any[]>('/api/extension-offers')).find((o) => o.id === 'card-creator');
  await env.api.post('/api/extension-offers/install', { from: { catalog: 'card-creator' }, pin: offer.pin, base_rev: 0 });
  await enable(env.api, 'card-creator');
}

const panel = (page: Page) => page.getByTestId('extension-panel');
const button = (at: Page | Locator, name: string) => at.getByRole('button', { name, exact: true });
const box = (at: Page | Locator, name: string) => at.getByRole('textbox', { name, exact: true });
/** The section of one part of the card. */
const part = (page: Page, name: string) => panel(page).locator('section').filter({ has: page.getByRole('textbox', { name: new RegExp(`^${name}( now)?$`) }) });

async function openLibrary(page: Page) {
  await page.goto('about:blank');
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
}

async function openCreator(page: Page) {
  await openLibrary(page);
  await button(page, 'Card creator').click();
  await expect(panel(page)).toContainText('From the extension Card creator');
}

async function newDraft(page: Page, idea = 'A tired ferryman') {
  await openCreator(page);
  await button(panel(page), 'New character').click();
  await box(panel(page), 'Who do you have in mind?').fill(idea);
}

const total = async () => (await env.api.get<any>('/api/characters')).total as number;

test('from the first question to a card in the library', { tag: '@phone' }, async ({ page }) => {
  // It comes with the server: no catalog, no download.
  await page.goto(env.server.url);
  await openSettings(page, 'Extensions');
  await button(page, 'Install Card creator').click();
  await expect(page.getByRole('dialog')).toContainText('Comes with RustyTavern');
  await button(page.getByRole('dialog'), 'Install').click();
  const consent = page.getByRole('dialog', { name: 'Turn on Card creator?' });
  await expect(consent).toContainText('Hand you finished characters');
  await button(consent, 'Turn on').click();
  await expect(page.getByRole('article', { name: 'Card creator' })).toContainText('Running');
  expect((await find(env.api, 'card-creator')).full_access).toBe(false);

  await newDraft(page);
  model.setReplies(['1. Who taught him to row?\n2. What does he fear?']);
  await button(panel(page), 'Ask me questions').click();
  await box(panel(page), 'What does he fear?').fill('Deep water');
  await button(panel(page), 'Write the card').click();
  await expect(part(page, 'Scenario')).toContainText('{{user}} is the only passenger tonight.');
  const prompt = JSON.stringify(model.requests.at(-1));
  expect(prompt).toContain('A tired ferryman');
  expect(prompt).toContain('What does he fear? Deep water');

  // Nothing is part of the card before it is chosen.
  await expect(button(panel(page), 'Save the card…')).toBeDisabled();
  await button(part(page, 'Name'), 'Use this').click();
  await expect(box(panel(page), 'Name')).toHaveValue('Oren Vale');
  await button(panel(page), 'Use all new versions').click();
  await expect(panel(page)).toContainText(/Description · \d+ tokens/);

  // Edited, then redone, then the edit is taken back.
  await box(panel(page), 'Scenario').fill('Fog on the river.');
  model.setReplies(['Ice on the river.']);
  await box(panel(page), 'What should change in scenario?').fill('Colder');
  await button(part(page, 'Scenario'), 'Redo').click();
  await expect(part(page, 'Scenario')).toContainText('Ice on the river.');
  expect(JSON.stringify(model.requests.at(-1))).toContain('Colder');
  await button(part(page, 'Scenario'), 'Use this').click();
  await expect(box(panel(page), 'Scenario')).toHaveValue('Ice on the river.');
  await button(part(page, 'Scenario'), 'Undo').click();
  await expect(box(panel(page), 'Scenario')).toHaveValue('Fog on the river.');

  await button(panel(page), 'Preview').click();
  await expect(panel(page).getByRole('heading', { name: 'Oren Vale' }).last()).toBeVisible();
  await expect(panel(page)).toContainText('Oren Vale rows the last ferry.');
  await expect(panel(page)).toContainText(/About \d+ tokens in all, \d+ of them sent with every message/);

  const before = await total();
  await button(panel(page), 'Save the card…').click();
  const dialog = page.getByRole('dialog', { name: 'Save Oren Vale' });
  const [file] = await Promise.all([page.waitForEvent('download'), button(dialog, 'Download PNG card').click()]);
  expect(file.suggestedFilename()).toBe('Oren Vale.png');
  await expect(dialog).toBeHidden();
  expect(await total()).toBe(before);
  await button(panel(page), 'Save the card…').click();
  await button(dialog, 'Add to library').click();
  await expect(page.getByText('Oren Vale is in your library')).toBeVisible();
  expect(await total()).toBe(before + 1);

  // The file and the one in the library are the same card.
  await openLibrary(page);
  await page.getByRole('region', { name: 'Characters' }).locator('input[type=file]').setInputFiles({ name: 'Oren.png', mimeType: 'image/png', buffer: readFileSync(await file.path()) });
  await until('the file to be imported', async () => (await total()) === before + 2);
  const { characters } = await env.api.get<any>('/api/characters');
  const both = await Promise.all(characters.filter((c: any) => c.name === 'Oren Vale').map((c: any) => env.api.get<any>(`/api/characters/${c.id}/export?format=json`)));
  expect(both).toHaveLength(2);
  expect(both[1]).toEqual(both[0]);
  expect(both[0]).toMatchObject({ spec: 'chara_card_v3', data: { name: 'Oren Vale', scenario: 'Fog on the river.', tags: ['river', 'night'], creator_notes: 'A quiet one.' } });
});

test('saving a draft again updates the character it made', { tag: '@phone' }, async ({ page }) => {
  await installed();
  await newDraft(page);
  await button(panel(page), 'Write the card').click();
  await button(panel(page), 'Use all new versions').click();
  await expect(box(panel(page), 'Description')).toHaveValue('{{char}} rows the last ferry.');
  await box(panel(page), 'Name').fill('Ines Marr');
  const before = await total();
  const dialog = page.getByRole('dialog', { name: 'Save Ines Marr' });
  await button(panel(page), 'Save the card…').click();
  await button(dialog, 'Add to library').click();
  await expect(page.getByText('Ines Marr is in your library')).toBeVisible();
  const mine = async () => (await env.api.get<any>('/api/characters')).characters.filter((c: any) => c.name === 'Ines Marr');
  const [{ id }] = await mine();
  const view = () => env.api.get<any>(`/api/characters/${id}`);

  await box(panel(page), 'Description').fill('She rows the first ferry.');
  await button(panel(page), 'Save the card…').click();
  await expect(dialog).toContainText('You saved this card before, as Ines Marr.');
  await expect(dialog).not.toContainText('was changed in your library');
  await expect(button(dialog, 'Add to library')).toHaveCount(0);

  // Someone edits the character while the dialog is open: nothing is overwritten unseen.
  await env.api.post(`/api/characters/${id}/update`, { base_rev: (await view()).rev, fields: { scenario: 'Mine.', system_prompt: 'Stay calm.' } });
  await button(dialog, 'Update the character').click();
  await expect(dialog.getByRole('alert')).toBeVisible();
  await expect(dialog).toContainText('Ines Marr was changed in your library after that.');
  expect((await view()).fields.scenario).toBe('Mine.');

  await button(dialog, 'Update the character').click();
  await expect(page.getByText('Ines Marr is updated in your library')).toBeVisible();
  await expect(dialog).toBeHidden();
  expect(await total()).toBe(before + 1);
  expect((await view()).fields).toMatchObject({ description: 'She rows the first ferry.', scenario: '{{user}} is the only passenger tonight.', system_prompt: 'Stay calm.' });
});

test('a closed tab loses neither words nor the answer', async ({ page, context }) => {
  await installed();
  await newDraft(page);
  await box(panel(page), 'Setting').pressSequentially('A river in winter');
  // The focus never leaves the box, so only the pause saves it.
  await until('the words to be saved', async () => JSON.stringify(await env.api.get('/api/ext/card-creator/state')).includes('A river in winter'));
  model.setDelay(40);
  await button(panel(page), 'Write the card').click();
  await expect(panel(page)).toContainText('Writing: Card…');
  await until('the request to be sent', async () => (await env.api.get<any[]>('/api/ext/card-creator/generations')).length === 1);
  await page.close();
  await until('the model to finish with no tab open', async () => (await env.api.get<any[]>('/api/ext/card-creator/generations'))[0]?.status === 'done');

  const next = await context.newPage();
  await openCreator(next);
  await expect(part(next, 'Description')).toContainText('rows the last ferry');
  await button(panel(next), 'Idea').click();
  await expect(box(panel(next), 'Setting')).toHaveValue('A river in winter');
  await until('the answer to be marked as used', async () => (await env.api.get<any[]>('/api/ext/card-creator/generations')).length === 0);

  // Another tab shows the same draft and what is done to it.
  const other = await context.newPage();
  await openCreator(other);
  await button(panel(other), 'Card').click();
  await button(panel(next), 'Card').click();
  await button(part(next, 'Name'), 'Use this').click();
  await expect(box(panel(other), 'Name')).toHaveValue('Oren Vale');

  // A deleted draft can come back.
  await button(panel(next), 'All drafts').click();
  await button(panel(next), 'Delete').click();
  await expect(button(panel(other), 'New character')).toBeVisible();
  await button(panel(next), 'Restore').click();
  await button(panel(next), 'Open').click();
  await expect(box(panel(next), 'Name')).toHaveValue('Oren Vale');
});

test('head-to-head: two versions each round, and the winner stays', async ({ page }) => {
  await installed();
  await newDraft(page);
  await panel(page).getByRole('checkbox', { name: /Head-to-head/ }).click();
  await expect(panel(page).getByRole('checkbox', { name: /Head-to-head/ })).toBeChecked();
  model.setReplies(['[[name]]\nOren\n[[scenario]]\nFog.', '[[name]]\nBram\n[[scenario]]\nStorm.']);
  await button(panel(page), 'Write the card').click();
  const scenario = part(page, 'Scenario');
  await expect(scenario).toContainText('Version A');
  await expect(scenario).toContainText('Version B');
  await expect(scenario).toContainText('Storm.');
  expect(model.requests).toHaveLength(2);
  const loser = scenario.locator('section').filter({ hasText: 'Fog.' });
  await expect(loser).toBeVisible();
  await scenario.locator('section').filter({ hasText: 'Storm.' }).getByRole('button', { name: /^Pick version/ }).click();
  await expect(box(panel(page), 'Scenario')).toHaveValue('Storm.');
  await expect(loser).toHaveCount(0);

  model.setReplies(['Flood.']);
  await button(scenario, 'Next round').click();
  await expect(scenario).toContainText('Challenger');
  await expect(scenario).toContainText('Flood.');
  await button(scenario, 'Keep what I have').click();
  await expect(box(panel(page), 'Scenario')).toHaveValue('Storm.');
  await expect(scenario).toContainText('round 3');
});

test('a test chat stays out of the chats and the library', async ({ page }) => {
  await installed();
  await newDraft(page);
  await button(panel(page), 'Write the card').click();
  await button(panel(page), 'Use all new versions').click();
  const [chats, characters] = [(await env.api.get<any[]>('/api/chats')).length, await total()];
  await button(panel(page), 'Test chat').click();
  await expect(panel(page)).toContainText('Oren Vale holds out a hand.');
  model.setReplies(['{{char}} pulls on the oars.']);
  await box(panel(page), 'Message').fill('Take me across.');
  await button(panel(page), 'Send').click();
  await expect(panel(page)).toContainText('Oren Vale pulls on the oars.');
  await expect(box(panel(page), 'Message')).toHaveValue('');
  const prompt = JSON.stringify(model.requests.at(-1));
  expect(prompt).toContain('Oren Vale rows the last ferry.');
  expect(prompt).toContain('Take me across.');
  model.setReplies(['He says nothing.']);
  await button(panel(page), 'Another reply').click();
  await expect(panel(page)).toContainText('He says nothing.');
  await expect(panel(page)).not.toContainText('pulls on the oars');

  await openCreator(page);
  await expect(panel(page)).toContainText('He says nothing.');
  expect((await env.api.get<any[]>('/api/chats')).length).toBe(chats);
  expect(await total()).toBe(characters);
  await button(panel(page), 'Start over').click();
  await expect(panel(page)).not.toContainText('He says nothing.');
});

test('the check finds gaps and changes nothing by itself', async ({ page }) => {
  await installed();
  await newDraft(page);
  model.setReplies(['[[name]]\nOren\n[[description]]\nHe is 20 and has rowed for 40 years.']);
  await button(panel(page), 'Write the card').click();
  await button(panel(page), 'Use all new versions').click();
  await button(panel(page), 'Check').click();
  await expect(panel(page).getByRole('listitem').filter({ hasText: 'First message' })).toBeVisible();
  model.setReplies(['[[description]]\nProblem: The years do not add up.\nFix: Make him 60.']);
  await button(panel(page), 'Check the card').click();
  await expect(panel(page)).toContainText('The years do not add up.');
  model.setReplies(['He is 60 and has rowed for 40 years.']);
  await button(panel(page), 'Write a new version').click();
  await expect(part(page, 'Description')).toContainText('He is 60');
  await expect(box(panel(page), 'Description now')).toHaveValue('He is 20 and has rowed for 40 years.');
  expect(JSON.stringify(model.requests.at(-1))).toContain('Make him 60.');
});

test('a model that cannot be reached leaves the draft as it was', async ({ page }) => {
  await installed();
  await newDraft(page);
  model.setDelay(200);
  await button(panel(page), 'Write the card').click();
  await button(panel(page), 'Stop').click();
  await expect(panel(page)).not.toContainText('Writing');
  await button(panel(page), 'Idea').click();
  await expect(box(panel(page), 'Who do you have in mind?')).toHaveValue('A tired ferryman');
  await expect(button(panel(page), 'Write the card')).toBeEnabled();
});

test('Stop pressed before the server has answered still stops the model', async ({ page }) => {
  await installed();
  await newDraft(page);
  model.setDelay(200);
  let answer = () => {};
  const held = new Promise<void>((go) => (answer = go));
  await page.route('**/generate', async (route) => {
    await held;
    await route.continue();
  });
  const sent = page.waitForRequest('**/generate');
  const cancelled = page.waitForRequest('**/generations/*/cancel');
  await button(panel(page), 'Write the card').click();
  await sent;
  await button(panel(page), 'Stop').click();
  await expect(panel(page)).toContainText('Writing');
  answer();
  await cancelled;
  await expect(panel(page)).not.toContainText('Writing');
  await expect(box(panel(page), 'Description')).toHaveValue('');
  await button(panel(page), 'Idea').click();
  await expect(button(panel(page), 'Write the card')).toBeEnabled();
});
