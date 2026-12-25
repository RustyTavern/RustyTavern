// SPDX-License-Identifier: AGPL-3.0-or-later

// Presets (PRM-06, #40): SillyTavern preset files import from the UI, go
// into sections, show in a searchable picker grouped by section, export
// back unchanged; prompt entries group into collapsible sections with one
// switch each and reorder by drag and by the arrow buttons; two tabs that
// edit different keys both keep their change, and a stale edit to the same
// key offers keep mine or take theirs. Runs on the desktop and the phone
// projects. The preset files are written here in SillyTavern's format.

import { type Browser, type Page, expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openPreset as pick, openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

const story = {
  chat_completion_source: 'openai',
  temperature: 0.9,
  openai_max_context: 16384,
  a_field_with_no_control: { kept: [1, 2, 3] },
  proxy_password: 'not-for-export',
  prompts: [
    { identifier: 'main', name: 'Main', role: 'system', content: 'Write the next reply.', system_prompt: true },
    { identifier: 'chatHistory', name: 'Chat History', marker: true, system_prompt: true },
    { identifier: 'style-note', name: 'Style note', role: 'system', content: 'Keep it short.' },
  ],
  prompt_order: [
    {
      character_id: 100001,
      order: [
        { identifier: 'main', enabled: true },
        { identifier: 'style-note', enabled: false },
        { identifier: 'chatHistory', enabled: true },
      ],
    },
  ],
};
const plain = { name: 'Plain', input_sequence: '### In:', output_sequence: '### Out:', wrap: true, unused_flag: 7 };

let env: Env;
let storyId = 0;

test.beforeAll(async () => {
  env = await seededServer('presets', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openPresets(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Presets');
  await expect(page.getByRole('heading', { name: 'Presets', exact: true })).toBeVisible();
}

function file(name: string, body: unknown) {
  return { name, mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(body)) };
}

async function exported(id: number): Promise<any> {
  return env.api.get(`/api/presets/${id}/export`);
}

const entries = (page: Page) => page.getByTestId('prompt-entry').filter({ visible: true }).locator('button.link');

test('preset files import, go into a section, show grouped in the picker and export back', { tag: '@phone' }, async ({ page }) => {
  await openPresets(page);
  const input = page.getByTestId('preset-file');
  await input.setInputFiles(file('Story.json', story));
  await expect(page.getByText('Imported “Story” without proxy_password')).toBeVisible();
  await expect(page.getByRole('heading', { name: /^Story ./ })).toContainText('Chat completion');
  const section = page.getByRole('combobox', { name: 'Section', exact: true });
  await section.fill('Roleplay');
  await section.press('Tab');
  await expect.poll(async () => (await env.api.get('/api/presets'))[0]?.section).toBe('Roleplay');

  await input.setInputFiles(file('Plain.json', plain));
  await expect(page.getByRole('heading', { name: /^Plain/ })).toContainText('Instruct template');

  // The list has a heading for each section.
  await page.getByRole('button', { name: 'All presets' }).click();
  await expect(page.getByRole('list', { name: 'From SillyTavern, Roleplay' }).getByRole('listitem')).toHaveCount(1);
  await expect(page.getByRole('list', { name: 'From SillyTavern', exact: true }).getByRole('button', { name: 'Plain', exact: true })).toBeVisible();

  // The picker lists sections as groups and searches names and sections.
  const box = page.getByRole('combobox', { name: 'Active preset' });
  await box.click();
  const list = page.getByRole('listbox', { name: 'Active preset' });
  await expect(list.getByRole('group', { name: 'Roleplay' }).getByRole('option', { name: 'Story' })).toBeVisible();
  await box.fill('role');
  await expect(list.getByRole('option')).toHaveCount(1);
  await list.getByRole('option', { name: 'Story' }).click();
  await expect(page.getByRole('listitem').filter({ has: page.getByRole('button', { name: 'Story', exact: true }) })).toContainText('In use');
  await pick(page, 'Story');
  await expect(page.getByRole('heading', { name: /^Story ./ })).toBeVisible();

  const all: { id: number; name: string }[] = await env.api.get('/api/presets');
  storyId = all.find((p) => p.name === 'Story')!.id;
  const plainId = all.find((p) => p.name === 'Plain')!.id;
  const { proxy_password: _, ...want } = story;
  expect(await exported(storyId)).toEqual(want);
  expect(await exported(plainId)).toEqual(plain);
  const href = await page.getByRole('link', { name: 'Export for SillyTavern' }).getAttribute('href');
  expect(href).toBe(`/api/presets/${storyId}/export`);
});

test('prompt entries group into a collapsible section with one switch and reorder', { tag: '@phone' }, async ({ page }, info) => {
  await openPresets(page);
  await pick(page, 'Story');
  await expect(entries(page)).toHaveText(['Main', 'Style note', 'Chat History']);

  await page.getByRole('button', { name: 'Add section' }).click();
  const name = page.getByRole('textbox', { name: 'Section name' });
  await expect(name).toHaveValue('New section');
  await name.fill('Style');
  await name.press('Tab');
  await expect.poll(async () => (await env.api.get(`/api/presets/${storyId}`)).layout.prompt_sections?.[0]?.name).toBe('Style');

  // Two steps down take "Style note" past "Chat History" and into the
  // section, with the buttons a phone uses.
  const row = (label: string) => page.getByTestId('prompt-entry').filter({ hasText: label });
  await row('Style note').getByRole('button', { name: 'Move down' }).click();
  await expect(entries(page)).toHaveText(['Main', 'Chat History', 'Style note']);
  await row('Style note').getByRole('button', { name: 'Move down' }).click();
  await expect.poll(async () => (await env.api.get(`/api/presets/${storyId}`)).layout.prompt_sections?.[0]?.at).toBe('style-note');

  // One switch turns on every entry in the section.
  const sw = page.getByRole('checkbox', { name: 'Use every entry in Style' });
  await expect(sw).not.toBeChecked();
  await sw.check();
  await expect(page.getByRole('checkbox', { name: 'Use Style note' })).toBeChecked();
  await expect.poll(async () => (await exported(storyId)).prompt_order[0].order.map((o: any) => `${o.identifier}:${o.enabled}`))
    .toEqual(['main:true', 'chatHistory:true', 'style-note:true']);

  // Collapsing hides the section's entries; expanding shows them again.
  await page.getByRole('button', { name: 'Collapse Style' }).click();
  await expect(entries(page)).toHaveText(['Main', 'Chat History']);
  await page.getByRole('button', { name: 'Expand Style' }).click();
  await expect(entries(page)).toHaveText(['Main', 'Chat History', 'Style note']);

  if (info.project.name === 'desktop') {
    // With a mouse: drag "Chat History" by its handle above "Main".
    const handle = row('Chat History').getByRole('button', { name: 'Drag to reorder' });
    const target = await row('Main').boundingBox();
    const from = await handle.boundingBox();
    await page.mouse.move(from!.x + from!.width / 2, from!.y + from!.height / 2);
    await page.mouse.down();
    await page.mouse.move(target!.x + 60, target!.y + 4, { steps: 8 });
    await page.mouse.up();
    await expect(entries(page)).toHaveText(['Chat History', 'Main', 'Style note']);
  } else {
    await row('Chat History').getByRole('button', { name: 'Move up' }).click();
    await expect(entries(page)).toHaveText(['Chat History', 'Main', 'Style note']);
  }
  await expect.poll(async () => (await exported(storyId)).prompt_order[0].order.map((o: any) => o.identifier))
    .toEqual(['chatHistory', 'main', 'style-note']);
  // The section is RustyTavern's own and never goes into the export.
  expect(JSON.stringify(await exported(storyId))).not.toContain('prompt_sections');
});

/** A second tab that misses live updates, so its view goes stale. */
async function staleTab(browser: Browser, url: string): Promise<Page> {
  const ctx = await browser.newContext();
  await ctx.addInitScript(() => {
    (window as any).SharedWorker = undefined;
    (window as any).EventSource = class {
      static CLOSED = 2;
      readyState = 0;
      close() {
        this.readyState = 2;
      }
      addEventListener() {}
    };
  });
  const page = await ctx.newPage();
  await page.goto(url);
  return page;
}

test('two tabs keep edits to different keys; a stale edit to the same key offers a choice', { tag: '@phone' }, async ({ page, browser }) => {
  await openPresets(page);
  await pick(page, 'Story');
  const b = await staleTab(browser, env.server.url);
  await openSettings(b, 'Presets');
  await pick(b, 'Story');

  const field = (p: Page, key: string) => p.locator('label').filter({ has: p.getByText(key, { exact: true }) }).locator('input');
  const set = async (p: Page, key: string, value: string) => {
    await field(p, key).fill(value);
    await field(p, key).press('Tab');
  };

  await set(page, 'openai_max_context', '8000');
  await expect.poll(async () => (await exported(storyId)).openai_max_context).toBe(8000);
  await set(b, 'temperature', '0.5');
  await expect.poll(async () => (await exported(storyId)).temperature).toBe(0.5);
  let out = await exported(storyId);
  expect([out.openai_max_context, out.temperature]).toEqual([8000, 0.5]);

  // Same key from the stale tab: keep mine. This tab must have heard of the
  // last value first, or it is the one that asks.
  await expect(field(page, 'temperature')).toHaveValue('0.5');
  await set(page, 'temperature', '1.5');
  await expect.poll(async () => (await exported(storyId)).temperature).toBe(1.5);
  await set(b, 'temperature', '0.1');
  await expect(b.getByRole('alert')).toContainText('also changed in another tab');
  await expect(field(b, 'temperature')).toHaveValue('1.5');
  await b.getByRole('button', { name: 'Keep mine' }).click();
  await expect.poll(async () => (await exported(storyId)).temperature).toBe(0.1);

  // And take theirs.
  await expect(field(page, 'temperature')).toHaveValue('0.1');
  await set(page, 'temperature', '1.7');
  await expect.poll(async () => (await exported(storyId)).temperature).toBe(1.7);
  await set(b, 'temperature', '0.3');
  await expect(b.getByRole('alert')).toBeVisible();
  await b.getByRole('button', { name: 'Take theirs' }).click();
  await expect(b.getByRole('alert')).toHaveCount(0);
  await expect(field(b, 'temperature')).toHaveValue('1.7');
  out = await exported(storyId);
  expect(out.temperature).toBe(1.7);
  await b.context().close();
});
