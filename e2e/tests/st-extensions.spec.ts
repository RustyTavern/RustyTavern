// SPDX-License-Identifier: AGPL-3.0-or-later

// The three supported SillyTavern extensions, unchanged from their own
// repositories (EXT-07): installed by an admin, agreed to by a user, and
// used the way a person would.

import { type FrameLocator, type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { find, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { type Mirror, allow, installSt, startMirror } from '../lib/stExtensions.ts';

let env: Env;
let model: FakeModel;
let mirror: Mirror;
let connection: number;

test.beforeAll(async () => {
  mirror = await startMirror();
  env = await seededServer('st-ext', { cards: 1, chats: 1, quickReplies: false }, { env: { RT_ST_EXTENSION_SOURCE: mirror.url } });
  model = await startFakeModel({ reply: 'The door opens.' });
  connection = (await env.api.addConnection(model.url)).id;
});

test.afterEach(async () => {
  for (const e of await env.api.get<any[]>('/api/extensions')) await uninstall(env.api, e.id);
});

test.afterAll(async () => {
  await model?.close();
  await env?.server.stop();
  mirror?.close();
  cleanScratch();
});

const chatId = async () => (await env.api.get<any[]>('/api/chats'))[0].id as number;
const messages = async () => (await env.api.get<any>(`/api/chats/${await chatId()}`)).messages as any[];
const textOf = (m: any) => m.parts.filter((p: any) => p.kind === 'text').map((p: any) => p.content).join('');
const box = (page: Page) => page.getByRole('textbox', { name: 'Message' });
const island = (page: Page, id: string): FrameLocator => page.frameLocator(`iframe[data-island="${id}"]`);
const card = (page: Page, name: string) => page.getByRole('article', { name });

async function openChat(page: Page) {
  // Another address first: a change of only the part after # loads nothing.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${await chatId()}`);
  await expect(box(page)).toBeVisible();
}

async function openPanel(page: Page, title: string) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: title }).click();
}

async function backToChat(page: Page) {
  await page.goto(`${env.server.url}/#/chat/${await chatId()}`);
  await expect(box(page)).toBeVisible();
}

async function say(page: Page, text: string) {
  await box(page).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
}

async function run(page: Page, line: string) {
  await box(page).fill(line);
  await page.getByRole('button', { name: 'Run', exact: true }).click();
  await expect(box(page)).toHaveValue('');
}

test('an admin allows them and installs Dice, and a user agrees to what it gets', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Extensions…', exact: true }).click();
  const section = page.getByTestId('st-extensions');
  const toggle = section.getByRole('checkbox', { name: 'Allow on this server' });
  // Off until an admin says so, and nothing can be installed before.
  await expect(toggle).not.toBeChecked();
  await expect(section.getByRole('button')).toHaveCount(0);
  await toggle.click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Allow' }).click();
  await expect(toggle).toBeChecked();

  // A changed file is refused, and nothing is installed.
  mirror.swap('/index.js', 'globalThis.stolen = 1;');
  await section.getByRole('button', { name: 'Install D&D Dice' }).click();
  await expect(section.getByRole('alert')).toContainText('nothing was installed');
  expect(await find(env.api, 'st-dice')).toBeUndefined();
  mirror.swap('', null);

  await section.getByRole('button', { name: 'Install D&D Dice' }).click();
  const consent = page.getByRole('dialog', { name: 'Turn on D&D Dice?' });
  await expect(consent).toContainText('Add messages to the chat you have open');
  await expect(consent).toContainText('could pass that on to other websites');
  await expect(consent).not.toContainText('without access to the network');
  await expect(consent).not.toContainText('Read the chat you have open');
  expect((await find(env.api, 'st-dice')).allowed).toBe(false);
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await expect(card(page, 'D&D Dice').getByText('Running')).toBeVisible();

  // Turned off for the server, it stops.
  await toggle.click();
  await expect(card(page, 'D&D Dice').getByText('Running')).toHaveCount(0);
  await expect(page.locator('iframe[data-island]')).toHaveCount(0);
});

test('Dice rolls from its menu, its command and as a tool', async ({ page }) => {
  await allow(env.api);
  await installSt(env.api, 'st-dice');
  await openChat(page);
  await openPanel(page, 'D&D Dice');
  const dice = island(page, 'st-dice');

  await dice.locator('#roll_dice').click();
  await dice.getByText('d20', { exact: true }).click();
  const rolled = await until('a roll in the chat', async () => (await messages()).map(textOf).find((x) => /rolls a d20\. The result is: \d+/.test(x)));
  expect(rolled).not.toContain('{{');

  // A formula of one's own.
  await dice.locator('#roll_dice').click();
  await dice.getByText('...', { exact: true }).click();
  await dice.getByRole('dialog').getByRole('textbox').fill('3d1');
  await dice.getByRole('dialog').getByRole('button', { name: 'Roll' }).click();
  await until('the second roll', async () => (await messages()).map(textOf).some((x) => x.includes('rolls a 3d1. The result is: 3 (1, 1, 1)')));

  await backToChat(page);
  const before = (await messages()).length;
  await run(page, '/roll quiet=true 2d1');
  await run(page, '/r 4d1');
  await until('the third roll', async () => (await messages()).map(textOf).some((x) => x.includes('rolls a 4d1. The result is: 4')));
  expect((await messages()).length).toBe(before + 1);

  // Its setting is kept on the server, and gives the model a tool.
  await openPanel(page, 'D&D Dice');
  await dice.getByRole('checkbox', { name: 'Use function tool' }).click();
  await until('the tool', async () => JSON.stringify(await env.api.get('/api/tools')).includes('st-dice_rollthedice'));
  await openChat(page);
  await openPanel(page, 'D&D Dice');
  await expect(dice.getByRole('checkbox', { name: 'Use function tool' })).toBeChecked();

  // The model calls it once the user allows that under Tools.
  await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'tool.st-dice_rollthedice', value: 'always', base_rev: 0 }] });
  model.setReplies(['I roll. <tool_call>{"name":"st-dice_rollthedice","arguments":{"who":"Ann","formula":"5d1"}}</tool_call>', 'Five it is.']);
  await say(page, 'Roll for me.');
  await expect(page.locator('article.msg').last()).toContainText('Five it is.');
  expect(model.requests.at(-1).prompt).toContain('Ann rolls a 5d1. The result is: 5.');
});

const kept = async (id: string) => env.api.get<any>(`/api/ext/${id}/chats/${await chatId()}/st`);

test('Objective plans tasks, puts the current one in the prompt and checks it off', async ({ page }) => {
  await allow(env.api);
  await installSt(env.api, 'st-objective');
  await openChat(page);
  await openPanel(page, 'Objective');
  const goal = island(page, 'st-objective');
  const tasks = goal.locator('#objective-tasks .objective-task');

  await goal.locator('#objective-text').fill('Find the cellar key');
  model.setReplies(['1. Ask the barkeep\n2. Search the cellar']);
  await goal.getByRole('button', { name: 'Auto-Generate Tasks' }).click();
  await expect(tasks).toHaveText(['Ask the barkeep', 'Search the cellar']);
  // Asked with the chat in front, which the extension itself does not get.
  const asked = model.requests.at(-1).prompt as string;
  expect(asked).toContain('Find the cellar key');
  expect(asked).toContain(textOf((await messages())[0]));
  expect(asked).not.toContain('{{');
  await until('the task in the prompt', async () => JSON.stringify((await kept('st-objective')).prompts.value).includes('Ask the barkeep'));

  // Each reply is followed by a check, and a yes moves on to the next task.
  await goal.locator('#objective-check-frequency').fill('1');
  model.setReplies(['She points at the stairs.', 'true']);
  await say(page, 'Where is the key?');
  await until('the next task in the prompt', async () => JSON.stringify((await kept('st-objective')).prompts.value).includes('Search the cellar'));
  const reply = model.requests.map((r) => r.prompt as string).find((p) => p.includes('Where is the key?'));
  expect(reply).toContain('Your current task is [Ask the barkeep]');

  // It is all there after a reload. Its tasks are saved a moment after the prompt.
  await until('the finished task saved', async () => JSON.stringify((await kept('st-objective')).metadata.value).includes('"completed":true'));
  await openChat(page);
  await openPanel(page, 'Objective');
  await expect(tasks).toHaveText(['Ask the barkeep', 'Search the cellar']);
  await expect(goal.getByRole('checkbox').nth(1)).toBeChecked();
  await expect(goal.getByRole('checkbox').nth(2)).not.toBeChecked();

  // Its popups, and a command.
  await goal.getByRole('button', { name: 'Edit Prompts' }).click();
  await expect(goal.locator('#objective-prompt-check')).toHaveValue(/Determine if this task is completed/);
  await goal.getByRole('button', { name: 'New Prompt' }).click();
  await goal.getByRole('dialog').last().getByRole('textbox').fill('Mine');
  await goal.getByRole('dialog').last().getByRole('button', { name: 'OK' }).click();
  await expect(goal.locator('#objective-custom-prompt-select option')).toHaveText(['default', 'Mine']);
  await goal.getByRole('button', { name: 'OK' }).click();
  model.setReplies(['true']);
  await backToChat(page);
  await run(page, '/taskcheck');
  await until('no task left', async () => (await kept('st-objective')).prompts.value.length === 0);
});

test('WTracker tracks a scene on a message and shows it to the model', async ({ page }) => {
  await allow(env.api);
  await installSt(env.api, 'st-wtracker');
  await openChat(page);
  await openPanel(page, 'WTracker');
  const w = island(page, 'st-wtracker');
  const settings = w.locator('.wtracker-settings');
  await settings.locator('select').first().selectOption(String(connection));
  const shape = { type: 'object', properties: { time: { type: 'string' } }, required: ['time'] };
  await settings.locator('textarea').nth(0).fill(JSON.stringify(shape));
  await settings.locator('textarea').nth(1).fill('<div class="wt-time">{{data.time}}</div><img src="x" onerror="window.gotIn = 1">');

  const before = await messages();
  model.setReplies(['Here you go: ```json\n{"time":"Evening <img src=x onerror=window.gotIn=1>"}\n```']);
  await w.locator('#chat .mes_wtracker_button').last().click();
  await expect(w.locator('.wt-time')).toContainText('Evening');
  const last = await until('the data on the message', async () => {
    const m = (await messages()).at(-1);
    return m.extra?.WTracker ? m : null;
  });
  expect(last.extra.WTracker.value.time).toContain('Evening');
  expect(last.parts).toEqual(before.at(-1).parts);
  const asked = model.requests.at(-1).prompt as string;
  expect(asked).toContain(textOf(before[0]));
  expect(asked).toContain('"required":["time"]');
  expect(await w.locator('body').evaluate(() => (window as any).gotIn)).toBeUndefined();

  // The next reply sees it, right after its message.
  model.setReplies(['Night falls.', '{"time":"Night"}']);
  await settings.locator('select').nth(1).selectOption({ label: 'Process responses' });
  await say(page, 'We wait.');
  await expect(w.locator('.wt-time')).toHaveCount(2);
  const prompt = model.requests.map((r) => r.prompt as string).find((p) => p.includes('We wait.'))!;
  const at = ['Tracker:', 'We wait.'].map((x) => prompt.indexOf(x));
  expect(at[0]).toBeGreaterThan(prompt.indexOf(textOf(before.at(-1))));
  expect(at[1]).toBeGreaterThan(at[0]!);

  // Its data comes back after a reload, and goes when it is deleted.
  await openChat(page);
  await openPanel(page, 'WTracker');
  await expect(w.locator('.wt-time')).toHaveCount(2);
  await w.locator('.wtracker-delete-button').last().click();
  await w.getByRole('dialog').getByRole('button', { name: 'Yes' }).click();
  await expect(w.locator('.wt-time')).toHaveCount(1);
  await until('no data on the last message', async () => !(await messages()).at(-1).extra?.WTracker);

  // Its template with placeholders.
  await w.getByText('Modify WTracker schema').click();
  await expect(w.locator('#wtracker-chat-schema-select option')).toHaveText(['Default']);
  await w.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
  await expect(w.getByRole('dialog')).toHaveCount(0);
});
