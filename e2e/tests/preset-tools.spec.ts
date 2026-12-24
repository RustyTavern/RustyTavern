// SPDX-License-Identifier: AGPL-3.0-or-later

// Tool entries of a preset (PRM-16, #185): added and edited on the Presets
// page, shown in the prompt inspector, sent with a reply, and kept when the
// preset is exported and imported again.

import { readFileSync } from 'node:fs';
import { type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let presetId = 0;
let file = '';

test.beforeAll(async ({}, info) => {
  env = await seededServer('preset-tools', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'The road is wet.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
  await env.api.setUserSetting('tool.roll_dice', 'always');
  presetId = (await env.api.post('/api/presets', { op_id: `op-pt-${info.project.name}`, name: 'Tools' })).id;
  await env.api.setUserSetting('preset', presetId);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openSettings(page: Page, name: string) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name, exact: true }).click();
}

async function openPreset(page: Page, name: string) {
  await openSettings(page, 'Presets…');
  const box = page.getByRole('combobox', { name: 'Preset to edit' });
  await box.click();
  await box.fill(name);
  await page.getByRole('option', { name, exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Tool entries' })).toBeVisible();
}

const entries = (page: Page) => page.getByTestId('prompt-entry').filter({ visible: true });
const tools = async () => ((await env.api.get(`/api/presets/${presetId}`)).data.prompts ?? []).map((p: any) => p.rustytavern_tool);

async function fill(page: Page, label: string, value: string) {
  const box = page.getByLabel(label, { exact: true });
  await box.fill(value);
  await box.press('Tab');
}

test('tool entries are added, edited and switched on the Presets page', { tag: '@phone' }, async ({ page }) => {
  await openPreset(page, 'Tools');
  const add = page.getByRole('combobox', { name: 'Add an entry' });

  // An entry opens once it is saved; until then its labels match the one before.
  await choose(add, 'Tool the preset answers');
  await expect(entries(page)).toHaveCount(1);
  await fill(page, 'Tool name', 'weather');
  await fill(page, 'What the model reads about it', 'Tells the weather.');
  await fill(page, 'Parameters (JSON Schema)', '{ nope');
  await expect(page.getByText('This is not a JSON object')).toBeVisible();
  await fill(page, 'Parameters (JSON Schema)', '{"properties": {"place": {"type": "string"}}}');
  await fill(page, 'Answer', 'Rain over {{char}}.');
  await expect.poll(tools).toEqual([
    { type: 'declare', tool: 'weather', description: 'Tells the weather.', parameters: { properties: { place: { type: 'string' } } }, result: 'Rain over {{char}}.' },
  ]);
  // The server says why a name cannot be used.
  await fill(page, 'Tool name', 'two words');
  await expect(page.getByText(/"two words" cannot be a tool's name/)).toBeVisible();

  await choose(add, 'State as a tool result');
  await expect(entries(page)).toHaveCount(2);
  await fill(page, 'Tool name', 'world_state');
  await fill(page, 'State', '{{char}} stands at the gate.');
  await choose(add, 'Call every reply starts with');
  await expect(entries(page)).toHaveCount(3);
  await expect(page.getByRole('combobox', { name: 'Tool', exact: true })).toContainText('Roll dice');
  await fill(page, 'Arguments (JSON)', '{"dice": "3d1+4"}');
  await expect.poll(async () => (await tools()).at(-1)).toEqual({ type: 'call', tool: 'roll_dice', arguments: { dice: '3d1+4' } });

  await choose(add, 'State as a tool result');
  await expect(entries(page)).toHaveCount(4);
  await entries(page).last().getByRole('button', { name: 'Remove State' }).click();
  await expect(entries(page)).toHaveCount(3);
  await expect.poll(async () => (await tools()).length).toBe(3);
  // None of this came from another tab, and the page does not say so.
  await expect(page.getByText('Updated from another tab.')).toHaveCount(0);
});

test('fields filled in while the save before is on its way are all kept', { tag: '@phone' }, async ({ page }) => {
  const { id } = await env.api.post('/api/presets', { op_id: `op-slow-${test.info().project.name}`, name: 'Slow' });
  const stored = async () => (await env.api.get(`/api/presets/${id}`)).data;
  await page.route('**/api/presets/*/edit', async (r) => {
    await new Promise((ok) => setTimeout(ok, 300));
    await r.continue();
  });
  await openPreset(page, 'Slow');
  const add = page.getByRole('combobox', { name: 'Add an entry' });
  await choose(add, 'Tool the preset answers');
  await fill(page, 'Tool name', 'weather');
  await fill(page, 'What the model reads about it', 'Tells the weather.');
  await fill(page, 'Entry name', 'Weather');
  await fill(page, 'Parameters (JSON Schema)', '{"type": "object"}');
  await fill(page, 'Answer', 'Rain.');
  await expect
    .poll(async () => (await stored()).prompts?.[0])
    .toMatchObject({ name: 'Weather', rustytavern_tool: { tool: 'weather', description: 'Tells the weather.', parameters: { type: 'object' }, result: 'Rain.' } });

  await choose(add, 'State as a tool result');
  await expect(entries(page)).toHaveCount(2);
  // Two switches, one right after the other, both change the prompt order.
  for (const i of [0, 1]) await entries(page).nth(i).getByRole('checkbox').click();
  await expect.poll(async () => (await stored()).prompt_order[0].order.map((o: any) => o.enabled)).toEqual([false, false]);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('the inspector shows them and a reply uses them', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list button.row').filter({ hasText: 'Seed 000' }).click();
  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('The preset starts the reply with: First call (roll_dice).');
  for (const [source, text] of [
    ['tools', 'Tells the weather.'],
    ['tool calls from the preset', 'world_state'],
    ['tool results from the preset', 'Seed 000 stands at the gate.'],
  ] as const) {
    const part = dialog.locator('details').filter({ has: page.getByText(source, { exact: true }) });
    await part.locator('summary').click();
    await expect(part.locator('pre').last()).toContainText(text);
  }
  await dialog.getByRole('button', { name: 'Close', exact: true }).first().click();

  model.setReplies(['<tool_call>{"name":"weather","arguments":{"place":"road"}}</tool_call>']);
  await page.getByRole('textbox', { name: 'Message' }).fill('Is the road wet?');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  const last = page.locator('article.msg').last();
  await expect(last).toContainText('The road is wet.');
  const calls = last.getByRole('list', { name: 'Tool calls' }).locator('details');
  await expect(calls).toHaveCount(2);
  await expect(calls.first()).toContainText('Roll dice done');
  await expect(calls.last()).toContainText('New tool done');
  const sent = model.requests.at(-1).prompt as string;
  expect(sent).toContain('Seed 000 stands at the gate.');
  expect(sent).toContain('3d1+4: 7');
  expect(sent).toContain('Rain over Seed 000.');
});

test('an exported preset comes back with its entries', { tag: '@phone' }, async ({ page }) => {
  await openPreset(page, 'Tools');
  const download = page.waitForEvent('download');
  await page.getByRole('link', { name: 'Export', exact: true }).click();
  file = readFileSync(await (await download).path(), 'utf8');

  await openSettings(page, 'Generation and presets…');
  await expect(page.getByRole('button', { name: 'Import a preset…' })).toBeVisible();
  await page.getByTestId('own-preset-file').setInputFiles({ name: 'Back.json', mimeType: 'application/json', buffer: Buffer.from(file) });
  await expect(page.getByText('Imported "Back".')).toBeVisible();
  const back = (await env.api.get('/api/presets')).find((p: any) => p.name === 'Back');
  expect(back.kind).toBe('generation');
  expect(await env.api.get(`/api/presets/${back.id}/export`)).toEqual(JSON.parse(file));
  await openPreset(page, 'Back');
  await expect(entries(page)).toHaveCount(3);
});
