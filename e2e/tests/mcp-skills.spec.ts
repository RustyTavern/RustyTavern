// SPDX-License-Identifier: AGPL-3.0-or-later

// MCP servers bring tools with a permission each, one that is down never
// stops a reply, and a model can load a skill (EXT-04).

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { type Page, expect, test } from '@playwright/test';
import { startFakeMcp } from '../fake-mcp.mjs';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch, scratch } from '../lib/server.ts';

const FAKE_MCP = fileURLToPath(new URL('../fake-mcp.mjs', import.meta.url));

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('mcp-skills', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'All done.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openTools(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByRole('button', { name: 'Tools…' }).click();
}

async function say(page: Page, text: string) {
  await page.goto(env.server.url);
  const row = page.locator('.list button.row').filter({ hasText: 'Seed 000' });
  // A phone opens the tab it had last, which is not the chat list.
  if (test.info().project.name === 'phone') await page.getByRole('button', { name: 'Chats', exact: true }).click();
  await row.click();
  await page.getByRole('textbox', { name: 'Message' }).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  // Until it shows, the last message is the reply before, which may read the same.
  await expect(page.locator('article.msg.user').filter({ hasText: text })).toBeVisible();
}

/** The call name of a server's tool, as the model writes it. */
async function callName(label: string): Promise<string> {
  const tools = await env.api.get<{ name: string; label: string }[]>('/api/tools');
  return tools.find((x) => x.label === label)!.name;
}

const callOf = (name: string, args: unknown) => `<tool_call>${JSON.stringify({ name, arguments: args })}</tool_call>`;
const last = (page: Page) => page.locator('article.msg').last();
const item = (page: Page, name: string) => page.getByRole('listitem').filter({ has: page.getByRole('checkbox', { name: `${name} is on` }) });

test('a server at an address: approve it, turn a tool on, use it, and lose it', { tag: '@phone' }, async ({ page }) => {
  const mcp = await startFakeMcp({ key: 'sesame' });
  await openTools(page);
  await page.getByRole('button', { name: 'Add MCP server' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add an MCP server' });
  await dialog.getByLabel('Name').fill('Words');
  await dialog.getByLabel('Address', { exact: true }).fill(mcp.url);
  await dialog.getByRole('button', { name: 'Check and save' }).click();
  await dialog.getByRole('button', { name: /^Approve/ }).click();
  await expect(dialog.getByRole('alert')).toContainText('This MCP server wants an API key');
  await dialog.getByLabel('API key').fill('sesame');
  await dialog.getByRole('button', { name: 'Check and save' }).click();
  await expect(dialog).toBeHidden();

  const row = item(page, 'Words');
  await expect(row).toContainText('2 tools');
  await row.getByText('Show the tools of Words').click();
  const shout = row.getByRole('combobox', { name: 'Permission for Words: Shout' });
  await expect(shout).toContainText('Off');
  await choose(row.getByRole('combobox', { name: 'All tools of Words' }), 'Ask first');
  await expect(row.getByRole('combobox', { name: 'Permission for Words: Reverse' })).toContainText('Ask first');
  await choose(shout, 'Always');
  await expect(shout).toContainText('Always');

  const name = await callName('Words: Shout');
  model.setReplies([callOf(name, { text: 'hello' })]);
  await say(page, 'Shout it.');
  await expect(last(page)).toContainText('All done.');
  await expect(last(page)).toContainText('Shout done');
  expect(model.requests.at(-1).prompt).toContain('HELLO');
  expect(mcp.calls).toEqual(['shout']);

  await mcp.close();
  model.setReplies([callOf(name, { text: 'again' })]);
  await say(page, 'Once more.');
  await expect(last(page)).toContainText('All done.');

  await openTools(page);
  await item(page, 'Words').getByRole('button', { name: 'Delete' }).click();
  await expect(item(page, 'Words')).toHaveCount(0);
  await expect(page.getByText('No MCP servers yet.')).toBeVisible();
  model.setReplies(['Just talking.']);
  await say(page, 'And now?');
  await expect(last(page)).toContainText('Just talking.');
  expect(model.requests.at(-1).prompt).not.toContain(name);
});

test('an admin adds a program, renames it, and turns it off', async ({ page }) => {
  await openTools(page);
  await page.getByRole('button', { name: 'Add MCP server' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('A program on the computer').check();
  await dialog.getByLabel('Name', { exact: true }).fill('Local');
  await dialog.getByLabel('Program', { exact: true }).fill(process.execPath);
  await dialog.getByLabel('Arguments, one per line').fill(FAKE_MCP);
  await dialog.getByLabel('Environment variables').fill('not a variable');
  await dialog.getByRole('button', { name: 'Check and save' }).click();
  await expect(dialog.getByRole('alert')).toContainText('Write it as NAME=value');
  await dialog.getByLabel('Environment variables').fill('WORDS=1');
  await dialog.getByRole('button', { name: 'Check and save' }).click();
  await expect(dialog).toBeHidden();
  await expect(item(page, 'Local')).toContainText('2 tools');

  await item(page, 'Local').getByRole('button', { name: 'Edit' }).click();
  await expect(dialog.getByRole('checkbox', { name: 'WORDS' })).toBeChecked();
  await dialog.getByLabel('Name', { exact: true }).fill('Renamed');
  await dialog.getByRole('button', { name: 'Check and save' }).click();
  await expect(dialog).toBeHidden();
  await item(page, 'Renamed').getByRole('button', { name: 'Check again' }).click();
  await expect(page.getByText('Renamed has 2 tools.')).toBeVisible();

  await page.getByRole('checkbox', { name: 'Renamed is on' }).uncheck();
  await expect(page.getByText('Show the tools of Renamed')).toBeHidden();
  expect((await env.api.get<{ label: string }[]>('/api/tools')).map((x) => x.label)).not.toContain('Renamed: Shout');
});

test('a skill folder is added, loaded by the model, and turned off', async ({ page }) => {
  const dir = path.join(scratch('skill'), 'haiku');
  fs.mkdirSync(path.join(dir, 'examples'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'SKILL.md'), '---\nname: haiku\ndescription: Writes a haiku.\n---\nCount the syllables: 5, 7, 5. See examples/one.md.\n');
  fs.writeFileSync(path.join(dir, 'examples', 'one.md'), 'An old silent pond\n');
  fs.writeFileSync(path.join(dir, 'cover.png'), Buffer.from([0x89, 0, 1, 2]));

  await openTools(page);
  await page.getByTestId('skill-folder').setInputFiles(dir);
  await expect(page.getByText('Added the skill haiku.')).toBeVisible();
  await expect(page.getByText('1 file is not text and was left out.')).toBeVisible();
  await expect(item(page, 'haiku')).toContainText('2 files');

  model.setReplies([callOf('load_skill', { name: 'haiku' })]);
  await say(page, 'A haiku, please.');
  await expect(last(page)).toContainText('All done.');
  await expect(last(page)).toContainText('Load skill done');
  expect(model.requests.at(-2).prompt).toContain('Writes a haiku.');
  expect(model.requests.at(-2).prompt).not.toContain('Count the syllables');
  expect(model.requests.at(-1).prompt).toContain('Count the syllables: 5, 7, 5.');

  await openTools(page);
  await page.getByRole('checkbox', { name: 'haiku is on' }).uncheck();
  await expect.poll(async () => (await env.api.get<{ enabled: boolean }[]>('/api/skills'))[0]?.enabled).toBe(false);
  await item(page, 'haiku').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByText('No skills yet.')).toBeVisible();
});

test('a single SKILL.md file can be added', { tag: '@phone' }, async ({ page }) => {
  await openTools(page);
  await page.getByTestId('skill-file').setInputFiles({
    name: 'SKILL.md',
    mimeType: 'text/markdown',
    buffer: Buffer.from('---\nname: limerick\ndescription: Writes a limerick.\n---\nFive lines.\n'),
  });
  await expect(page.getByText('Added the skill limerick.')).toBeVisible();
  await expect(item(page, 'limerick')).toContainText('1 file');
});
