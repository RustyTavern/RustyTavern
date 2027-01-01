// SPDX-License-Identifier: AGPL-3.0-or-later

// Connection profiles (#1215): one server with several profiles, each with
// its own model and settings.

import { expect, type Locator, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let moved: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('connection-profiles', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'openai', models: ['small', 'large'], reply: 'Here I am.' });
  moved = await startFakeModel({ kind: 'openai', models: ['small', 'large'] });
  await env.api.post('/api/endpoints/approve', { url: moved.url });
  await env.api.addConnection(model.url, { name: 'Quick', model: 'small' });
  await env.api.post('/api/presets', { name: 'Tales' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  await moved?.close();
  cleanScratch();
});

const row = (page: Page, name: string) => page.locator('.cn li').filter({ has: page.locator('b', { hasText: name }) });
const all = (): Promise<{ id: number; name: string; rev: number; kind: string; base_url: string; caps: { model: string } }[]> => env.api.get('/api/connections');
const byName = async (name: string) => (await all()).find((c) => c.name === name)!;

async function connections(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Connections');
  await expect(row(page, 'Quick')).toBeVisible();
}

/** Opens the page of a profile. */
async function profile(page: Page, name: string): Promise<Locator> {
  await connections(page);
  await page.getByRole('button', { name: `Edit ${name}` }).click();
  await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
  return page.locator('.profile');
}

async function answer(page: Page, text: string) {
  const box = page.getByRole('dialog').getByRole('textbox');
  await box.fill(text);
  await box.press('Enter');
}

scenario('a second profile gets another model on the same server', async ({ page }) => {
  await Given('a connection with one profile', () => connections(page));

  await When('a profile is added and gets another model', async () => {
    await page.getByRole('button', { name: 'Add profile' }).click();
    await answer(page, 'Slow');
    await expect(page.getByRole('heading', { name: 'Slow', exact: true })).toBeVisible();
    await choose(page.locator('.profile').getByRole('combobox', { name: 'Model' }), 'large');
  });

  await Then('both are on one server with their own model', async () => {
    await expect.poll(async () => (await all()).map((c) => [c.name, c.caps.model])).toEqual([['Quick', 'small'], ['Slow', 'large']]);
    await page.getByRole('button', { name: 'All connections' }).click();
    await expect(page.locator('.cn .server')).toHaveCount(1);
    await expect(row(page, 'Slow')).toContainText('large');
  });
});

scenario('a chat that picks a profile gets its model and settings', async ({ page }) => {
  await Given('a profile with a reply length, a preset and an instruct format of its own', async () => {
    const p = await profile(page, 'Slow');
    const length = p.getByTestId('reply-max_tokens');
    await length.fill('77');
    await length.blur();
    await choose(p.getByRole('combobox', { name: 'Preset' }), 'Tales');
    await choose(p.getByRole('combobox', { name: 'Instruct format' }), 'chatml');
    const slow = await byName('Slow');
    await expect.poll(async () => {
      const { entries } = await env.api.get(`/api/settings?scope=connection:${slow.id}`);
      return [entries.max_tokens?.value, typeof entries.preset?.value, entries.instruct_format?.value];
    }).toEqual([77, 'number', 'chatml']);
  });

  await When('the chat is switched to it and a message is sent', async () => {
    await page.goto(env.server.url);
    await page.locator('.list button.row').first().click();
    await page.getByTestId('chat-connection').click();
    const dialog = page.getByRole('dialog', { name: 'Profile and preset' });
    await choose(dialog.getByRole('combobox', { name: 'Profile for This chat' }), 'Slow');
    await expect(dialog.getByTestId('chat-connection-now')).toContainText('Preset: Tales (set in the profile)');
    await dialog.getByRole('button', { name: 'Close' }).click();
    const box = page.getByRole('textbox', { name: 'Message' });
    await box.fill('Who is there?');
    await box.press('Enter');
    await expect(page.getByText('Here I am.', { exact: true })).toBeVisible();
  });

  await Then('the request has what the profile says', () => {
    const sent = model.requests.at(-1);
    expect([sent.model, sent.max_tokens]).toEqual(['large', 77]);
    expect(sent.prompt).toContain('<|im_start|>');
  });
});

scenario('a profile shows what it follows and can go back to it', async ({ page }) => {
  await Given('300 tokens for replies in all chats and 77 in the profile', async () => {
    await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'max_tokens', value: 300, base_rev: 0 }] });
  });
  const p = await And('its page is open', () => profile(page, 'Slow'));
  await And('it shows its own', () => expect(p.getByTestId('reply-max_tokens')).toHaveValue('77'));

  await When('the reply length and the preset are reset', async () => {
    await p.getByRole('button', { name: 'Reset Reply length' }).click();
    await p.getByRole('button', { name: 'Reset Preset' }).click();
  });

  await Then('it says what is used instead', async () => {
    await expect(p.getByTestId('reply-max_tokens')).toHaveValue('');
    await expect(p.getByTestId('reply-max_tokens')).toHaveAttribute('placeholder', '300');
    await expect(p.getByRole('combobox', { name: 'Preset' })).toContainText('Same (None)');
  });
});

scenario('a profile wins over the preset it picks', async ({ page }) => {
  await Given('a profile and its preset that both set the temperature and the order of the prompt', async () => {
    const { id } = await byName('Slow');
    const tales = (await env.api.get('/api/presets')).find((p: { name: string }) => p.name === 'Tales').id;
    const order = (on: boolean) => [{ part: 'summary', on }];
    await env.api.post('/api/settings', {
      changes: [
        { scope: `preset:${tales}`, key: 'sampler.temperature', value: 0.1, base_rev: 0 },
        { scope: `preset:${tales}`, key: 'prompt_parts_order', value: order(false), base_rev: 0 },
        { scope: `connection:${id}`, key: 'preset', value: tales, base_rev: 0 },
        { scope: `connection:${id}`, key: 'sampler.temperature', value: 0.7, base_rev: 0 },
        { scope: `connection:${id}`, key: 'prompt_parts_order', value: order(true), base_rev: 0 },
      ],
    });
  });

  const p = await When('its page is opened', () => profile(page, 'Slow'));

  await Then('no row says that the preset is used instead', async () => {
    await expect(p.getByTestId('reply-sampler.temperature')).toHaveValue('0.7');
    await expect(p.getByTestId('prompt-order').getByRole('listitem').first()).toBeVisible();
    await expect(p.getByText('Tales').filter({ visible: true })).toHaveCount(1);
  });
  await And('without its own temperature it shows the one of the preset', async () => {
    await p.getByRole('button', { name: 'Reset Temperature' }).click();
    await expect(p.getByTestId('reply-sampler.temperature')).toHaveAttribute('placeholder', '0.1');
  });
});

scenario('a profile turns a tool off, and never on', async ({ page }) => {
  await Given('a tool that is on for all chats', () =>
    env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'tool.roll_dice', value: 'always', base_rev: 0 }] }));
  const p = await And('the page of a profile', () => profile(page, 'Slow'));

  await When('the tool is turned off there', () => choose(p.getByRole('combobox', { name: 'Roll dice' }), 'Off'));

  await Then('only that profile has it off', async () => {
    const [quick, slow] = [await byName('Quick'), await byName('Slow')];
    const of = async (id: number) => (await env.api.get(`/api/settings?scope=connection:${id}`)).entries['tool.roll_dice']?.value;
    await expect.poll(() => of(slow.id)).toBe('off');
    expect(await of(quick.id)).toBeUndefined();
  });
  await And('one that is off for all chats has no choice', () =>
    expect(p.locator('[data-setting="tool.current_time"]').getByRole('combobox')).toHaveCount(0));
});

scenario('a profile is renamed and duplicated with its settings', async ({ page }) => {
  const p = await Given('the page of a profile with a tool off', () => profile(page, 'Slow'));

  await When('it is renamed and then duplicated', async () => {
    const name = p.getByRole('textbox', { name: 'Name', exact: true });
    await name.fill('Careful');
    await name.press('Enter');
    await expect(page.getByRole('heading', { name: 'Careful', exact: true })).toBeVisible();
    await p.getByRole('button', { name: 'Duplicate' }).click();
    await answer(page, 'Careful too');
    await expect(page.getByRole('heading', { name: 'Careful too', exact: true })).toBeVisible();
  });

  await Then('the copy has the settings', async () => {
    const copy = await byName('Careful too');
    expect((await env.api.get(`/api/settings?scope=connection:${copy.id}`)).entries['tool.roll_dice'].value).toBe('off');
    expect((await all()).map((c) => c.name)).toEqual(['Careful', 'Careful too', 'Quick']);
  });
});

scenario('Reply settings and Prompt list the profiles', async ({ page }) => {
  await Given('the settings', () => page.goto(env.server.url));

  await When('Reply settings is opened', () => openSettings(page, 'Reply settings'));

  await Then('the profiles are places to change them for', async () => {
    await page.getByRole('combobox', { name: 'Change these for' }).click();
    await expect(page.getByRole('option', { name: 'Careful too' })).toBeVisible();
    await expect(page.getByText('Profiles', { exact: true })).toBeVisible();
  });
});

scenario('a new address counts for every profile of the connection', async ({ page }) => {
  await Given('a connection with three profiles', () => connections(page));

  await When('its address is changed', async () => {
    await page.getByRole('button', { name: 'Change address' }).click();
    await page.getByRole('textbox', { name: 'New address' }).fill(moved.url);
    await page.getByRole('button', { name: 'Save address' }).click();
  });

  await Then('all of them are there', async () => {
    await expect(page.locator('.cn .server')).toContainText(moved.url);
    expect(new Set((await all()).map((c) => c.base_url)).size).toBe(1);
  });
});

scenario('a style switch that joins two connections asks first', async ({ page }) => {
  await Given('a second connection to the server, through chat completions', async () => {
    await env.api.addConnection(moved.url, { name: 'Chatty', model: 'small', kind: 'openai_chat' });
    await connections(page);
    await expect(page.locator('.cn .server')).toHaveCount(2);
  });

  const chatty = page.locator('.cn .server').filter({ hasText: 'Chatty' });
  await When('it is switched to text', () => chatty.getByRole('checkbox', { name: 'Chat completions' }).click());

  await Then('the page names what it becomes one with', () => expect(page.getByRole('alertdialog')).toContainText('Careful, Careful too, Quick'));
  await And('no leaves both as they are', async () => {
    await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel' }).click();
    await expect(chatty.getByRole('checkbox', { name: 'Chat completions' })).toBeChecked();
    expect((await byName('Chatty')).kind).toBe('openai_chat');
  });
});

scenario('removing a connection names its profiles, and the trash brings them back', async ({ page }) => {
  await Given('a connection with three profiles and another one', () => connections(page));

  await When('it is removed', async () => {
    await page.locator('.cn .server').filter({ hasText: 'Quick' }).getByRole('button', { name: 'Remove connection' }).click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('Careful, Careful too, Quick');
    await dialog.getByRole('button', { name: 'Remove' }).click();
  });

  await Then('its profiles are gone', () => expect.poll(async () => (await all()).map((c) => c.name)).toEqual(['Chatty']));
  await And('restoring it brings them back', async () => {
    const [item] = await env.api.get('/api/trash');
    await env.api.post('/api/trash/restore', { kind: item.kind, id: item.id });
    expect((await all()).map((c) => c.name)).toEqual(['Careful', 'Careful too', 'Chatty', 'Quick']);
  });
});
