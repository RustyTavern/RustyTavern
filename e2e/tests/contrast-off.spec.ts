// SPDX-License-Identifier: AGPL-3.0-or-later

// Contrast of rows that are off, whose controls still work, and of the pages
// of SillyTavern extensions, in both built-in themes (#1363).

import { expect, test, type Locator, type Page } from '@playwright/test';
import { below, contrasts, SHAPE, TEXT } from '../lib/contrast.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { openPreset, openSettings, settingsPage } from '../lib/settings.ts';
import { allow, installSt, MIRROR_TIMEOUT, type Mirror, startMirror } from '../lib/stExtensions.ts';

let env: Env;
let mirror: Mirror;

test.beforeAll(async () => {
  test.setTimeout(MIRROR_TIMEOUT);
  mirror = await startMirror();
  env = await seededServer('contrast-off', { cards: 1, chats: 0, quickReplies: false }, { env: { RT_ST_EXTENSION_SOURCE: mirror.url } });
});

test.afterAll(async () => {
  await env?.server.stop();
  mirror?.close();
  cleanScratch();
});

const useTheme = (theme: string) => env.api.setUserSetting('ui.theme', theme);
const themed = (page: Page, theme: string) => expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe(theme);
const set = (scope: string, key: string, value: unknown) => env.api.post('/api/settings', { changes: [{ scope, key, value, base_rev: 0 }] });
const newCharacter = async (fields: object) => (await env.api.post<{ id: number }>('/api/characters', { fields: { first_mes: 'Hello.', ...fields } })).id;

async function newChat(): Promise<number> {
  const character_id = (await env.api.get('/api/characters')).characters[0].id;
  return (await env.api.post('/api/chats', { character_id })).chat_id;
}

async function settings(page: Page, name: string): Promise<Locator> {
  await page.goto(env.server.url);
  await openSettings(page, name);
  return settingsPage(page, name);
}

async function chatDialog(page: Page, chat: number, item: string, name: string): Promise<Locator> {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: item }).click();
  return page.getByRole('dialog', { name });
}

async function editor(page: Page, character: string, fold: RegExp): Promise<Locator> {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: `Open ${character}` }).click();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  const box = page.locator('details').filter({ has: page.locator('summary', { hasText: fold }) });
  await box.locator('summary').click();
  return box;
}

interface Rows {
  on: Locator;
  off: Locator;
  /** The name in each row. */
  name: string;
}

/** Every kind of row that can be off: makes one that is on and one that is off, and opens their list. */
const KINDS: Record<string, { make: (tag: string) => Promise<(page: Page) => Promise<Rows>> }> = {
  'regex script': {
    make: async (tag) => {
      const script = { pattern: 'a', flags: 'g', replacement: 'b', on_input: false, on_output: true, prompt_only: true, order: 0 };
      await set('user', `regex_script.on-${tag}`, { ...script, name: `On ${tag}`, enabled: true });
      await set('user', `regex_script.off-${tag}`, { ...script, name: `Off ${tag}`, enabled: false });
      return async (page) => {
        const rows = (await settings(page, 'Regex scripts')).getByRole('listitem');
        return { on: rows.filter({ hasText: `On ${tag}` }), off: rows.filter({ hasText: `Off ${tag}` }), name: 'b' };
      };
    },
  },
  'World Info entry': {
    make: async (tag) => {
      const entry = (uid: number, comment: string, disable: boolean) => ({ uid, comment, key: ['fog'], content: 'Fog.', constant: true, disable });
      await env.api.post('/api/lorebooks', { name: `Isles ${tag}`, data: { entries: { 0: entry(0, 'Reef', false), 1: entry(1, 'Cave', true) } } });
      return async (page) => {
        const info = await settings(page, 'World Info');
        await info.getByRole('button', { name: `Isles ${tag}`, exact: true }).click();
        const rows = info.locator('.entries li');
        return { on: rows.filter({ hasText: 'Reef' }), off: rows.filter({ hasText: 'Cave' }), name: 'b' };
      };
    },
  },
  'part of the prompt': {
    make: async () => {
      await env.api.setUserSetting('prompt_parts_order', [{ part: 'description', on: false }]);
      return async (page) => {
        const list = await settings(page, 'Prompt');
        return { on: list.locator('li[data-part="personality"]'), off: list.locator('li[data-part="description"]'), name: '.name span' };
      };
    },
  },
  'prompt of a preset': {
    make: async (tag) => {
      const prompts = ['main', 'spare'].map((identifier) => ({ identifier, name: identifier, role: 'system', content: 'Be brief.' }));
      const order = prompts.map(({ identifier }) => ({ identifier, enabled: identifier === 'main' }));
      await env.api.post(`/api/presets/import?op_id=preset-${tag}&name=Haiku-${tag}`, { openai_max_context: 3000, prompts, prompt_order: [{ character_id: 100001, order }] });
      return async (page) => {
        await settings(page, 'Presets');
        await openPreset(page, `Haiku-${tag}`);
        const rows = page.getByTestId('prompt-entry');
        return { on: rows.filter({ hasText: 'main' }), off: rows.filter({ hasText: 'spare' }), name: '.link' };
      };
    },
  },
  "entry of a card's lorebook": {
    make: async (tag) => {
      const entry = (comment: string, enabled: boolean) => ({ comment, keys: ['fog'], content: 'Thick fog.', enabled, insertion_order: 0, extensions: {} });
      await newCharacter({ name: `Lore ${tag}`, character_book: { entries: [entry('Reef', true), entry('Cave', false)], extensions: {} } });
      return async (page) => {
        const rows = (await editor(page, `Lore ${tag}`, /^Lorebook/)).locator('.entry');
        return { on: rows.nth(0), off: rows.nth(1), name: '.title' };
      };
    },
  },
  'attached lorebook': {
    make: async (tag) => {
      const ids: number[] = [];
      for (const name of ['Atlas', 'Rumors']) ids.push((await env.api.post('/api/lorebooks', { name: `${name} ${tag}` })).id);
      await env.api.setUserSetting('lorebooks', ids);
      const chat = await newChat();
      return async (page) => {
        const books = await chatDialog(page, chat, 'Lorebooks…', 'Lorebooks');
        const off = books.locator(`li[data-book="${ids[1]}"]`);
        await off.getByRole('checkbox').click();
        await expect(off.getByRole('checkbox')).not.toBeChecked();
        return { on: books.locator(`li[data-book="${ids[0]}"]`), off, name: '.name' };
      };
    },
  },
  memory: { make: () => memories((title) => ({ title, content: 'They left.' })) },
  fact: { make: () => memories((content, character_id) => ({ kind: 'fact', character_id, content })) },
  account: {
    make: async (tag) => {
      for (const handle of [`on-${tag}`, `off-${tag}`]) await env.api.post('/api/admin/users', { handle, password: 'a long password', admin: false });
      const { id, rev } = (await env.api.get<any>('/api/admin/users')).users.find((u: any) => u.handle === `off-${tag}`);
      await env.api.post(`/api/admin/users/${id}/update`, { base_rev: rev, disabled: true });
      return async (page) => {
        const rows = (await settings(page, 'Server')).locator('.users li');
        return { on: rows.filter({ hasText: `on-${tag}` }), off: rows.filter({ hasText: `off-${tag}` }), name: 'b' };
      };
    },
  },
};

async function memories(body: (text: string, character: number) => object) {
  const chat = await newChat();
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const book = (await env.api.post('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` })).id;
  for (const text of ['Dawn', 'Dusk']) await env.api.post(`/api/memory/books/${book}/memories`, { ...body(text, character), enabled: text === 'Dawn' });
  return async (page: Page): Promise<Rows> => {
    const rows = (await chatDialog(page, chat, 'Memories…', 'Memories')).locator('[data-memory]');
    return { on: rows.filter({ hasText: 'Dawn' }), off: rows.filter({ hasText: 'Dusk' }), name: '.words' };
  };
}

/** How strongly the text of `text` shows in `row`, its fades included. */
const strength = async (row: Locator, text: string) => (await contrasts(row)).find((s) => s.what.includes(`"${text}`))!.ratio;
const nameIn = (row: Locator, name: string) => row.locator(name).first().evaluate((el) => (el instanceof HTMLInputElement ? el.value : el.textContent!.trim()));

for (const theme of ['dark', 'light']) {
  for (const [kind, { make }] of Object.entries(KINDS)) {
    scenario(`a row that is off can be read: ${kind}, ${theme} theme`, async ({ page }) => {
      const open = await Given('one that is on and one that is off', async () => {
        await useTheme(theme);
        return make(theme);
      });

      const rows = await When('I open their list', async () => {
        const r = await open(page);
        await themed(page, theme);
        await expect(r.on).toBeVisible();
        await expect(r.off).toBeVisible();
        return r;
      });

      await Then('all text in the row that is off is at least 4.5:1', async () => {
        const seen = await contrasts(rows.off);
        expect(seen.length).toBeGreaterThan(0);
        expect(below(seen, TEXT)).toEqual([]);
      });
      await And('its name is quieter than the name of the one that is on', async () => {
        const [off, on] = [await nameIn(rows.off, rows.name), await nameIn(rows.on, rows.name)];
        expect(await strength(rows.off, off)).toBeLessThan(await strength(rows.on, on));
      });
    });
  }

  for (const [id, title, box] of [
    ['st-objective', 'Objective', '#objective-text'],
    ['st-wtracker', 'WTracker', '.wtracker-settings textarea >> nth=0'],
  ] as const) {
    scenario(`a text box of ${title} has a border that can be seen in the ${theme} theme`, async ({ page }) => {
      const chat = await Given('the extension is on', async () => {
        await useTheme(theme);
        await withExtension(id);
        return newChat();
      });

      const field = await When('I open its page', async () => {
        const page_ = await openIsland(page, chat, id, title);
        await themed(page, theme);
        return page_.locator(box);
      });

      await Then('the border of the box is at least 3:1', async () => {
        await expect(field).toBeVisible();
        expect(below(await contrasts(field, true), SHAPE)).toEqual([]);
      });
    });
  }

  scenario(`a hidden message on the page of an extension can be read in the ${theme} theme`, async ({ page }) => {
    const chat = await Given('a chat with a message that is hidden from the model and one that is not', async () => {
      await useTheme(theme);
      await withExtension('st-wtracker');
      const id = await newChat();
      for (const text of ['The gate is shut.', 'The gate is open.']) await env.api.post(`/api/chats/${id}/messages`, { text });
      const m = (await env.api.get(`/api/chats/${id}`)).messages.at(-2);
      await env.api.post(`/api/messages/${m.id}/edit`, { base_rev: m.rev, hidden: true });
      return id;
    });

    const mes = await When('I open the page of WTracker', async () => {
      const island = await openIsland(page, chat, 'st-wtracker', 'WTracker');
      await themed(page, theme);
      return island.locator('#chat .mes');
    });

    const hidden = mes.filter({ hasText: 'The gate is shut.' });
    await Then('all of its text is at least 4.5:1', async () => {
      await expect(hidden).toHaveAttribute('is_system', 'true');
      const seen = await contrasts(hidden);
      expect(seen.length).toBeGreaterThan(1);
      expect(below(seen, TEXT)).toEqual([]);
    });
    await And('it is quieter than the other message', async () => {
      expect(await strength(hidden, 'The gate is shut.')).toBeLessThan(await strength(mes.filter({ hasText: 'The gate is open.' }), 'The gate is open.'));
    });
  });
}

scenario('the text boxes of a running extension follow a change of theme', async ({ page }) => {
  let chat = 0;
  const before = await Given('the page of Objective, seen in the dark theme', async () => {
    await useTheme('dark');
    await withExtension('st-objective');
    chat = await newChat();
    const field = (await openIsland(page, chat, 'st-objective', 'Objective')).locator('#objective-text');
    await themed(page, 'dark');
    await expect(field).toBeVisible();
    return edge(field);
  });

  const field = await When('I change to the light theme in Settings and come back', async () => {
    await openSettings(page, 'Appearance');
    await useTheme('light');
    await themed(page, 'light');
    return (await openIsland(page, chat, 'st-objective', 'Objective')).locator('#objective-text');
  });

  await Then('the border of the box has changed', async () => {
    await expect.poll(() => edge(field)).not.toBe(before);
  });
  await And('it is at least 3:1', async () => {
    expect(below(await contrasts(field, true), SHAPE)).toEqual([]);
  });
});

const edge = (l: Locator) => l.evaluate((el) => getComputedStyle(el).borderTopColor);

/** Installs it for the first scenario that needs it. */
async function withExtension(id: string) {
  if ((await env.api.get<any[]>('/api/extensions')).some((e) => e.id === id)) return;
  await allow(env.api);
  await installSt(env.api, id);
}

async function openIsland(page: Page, chat: number, id: string, title: string) {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: title }).click();
  return page.frameLocator(`iframe[data-island="${id}"]`);
}
