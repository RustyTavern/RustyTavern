// SPDX-License-Identifier: AGPL-3.0-or-later

// Contrast as the page shows it, in both built-in themes (#763): messages
// that are left out of the prompt, text box borders, and the focus ring.
// Rows that are off and extension pages are in contrast-off.spec.ts.

import { expect, test, type Page } from '@playwright/test';
import { below, contrasts, SHAPE, TEXT } from '../lib/contrast.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('contrast', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** A chat of its own with these messages, found by the last one. */
async function chatWith(texts: string[]): Promise<{ id: string; messages: any[] }> {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const { chat_id } = await env.api.post('/api/chats', { character_id: character });
  for (const text of texts) await env.api.post(`/api/chats/${chat_id}/messages`, { text });
  return { id: chat_id, messages: (await env.api.get(`/api/chats/${chat_id}`)).messages };
}

async function openChat(page: Page, last: string) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: last }).click();
  await expect(page.locator('article.msg', { hasText: last })).toBeVisible();
}

const useTheme = (theme: string) => env.api.setUserSetting('ui.theme', theme);
const themed = (page: Page, theme: string) => expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe(theme);

for (const theme of ['dark', 'light']) {
  scenario(`a hidden message can be read in the ${theme} theme`, async ({ page }) => {
    const text = `The ${theme} gate is shut.`;
    const row = page.locator('article.msg', { hasText: text });
    await Given('a message with plain text, speech and an action', async () => {
      await useTheme(theme);
      await chatWith([`${text} "Who goes there?" *She waits.*`]);
      await openChat(page, text);
      await themed(page, theme);
    });

    const before = await row.locator('.md p').evaluate((el) => getComputedStyle(el).color);
    await When('I hide it', async () => {
      await row.getByRole('button', { name: 'Message actions' }).click();
      await row.getByRole('button', { name: 'Hide from the model' }).click();
      await expect(row.locator('.tag', { hasText: /^hidden$/ })).toBeVisible();
    });

    await Then('all of its text is at least 4.5:1', async () => {
      const seen = await contrasts(row.locator('.main'));
      expect(seen.map((s) => s.what).join()).toContain('Who goes there?');
      expect(below(seen, TEXT)).toEqual([]);
    });
    await And('its plain text is quieter than before', async () => {
      expect(await row.locator('.md p').evaluate((el) => getComputedStyle(el).color)).not.toBe(before);
    });
  });

  scenario(`a summarized message can be read in the ${theme} theme`, async ({ page }) => {
    const [old, last] = [`An old ${theme} tale.`, `The newest ${theme} line.`];
    await Given('a chat with a summary over its first messages', async () => {
      await useTheme(theme);
      const { id, messages } = await chatWith([`${old} "Long ago."`, last]);
      await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'A tale was told.', last_message_id: messages.at(-2).id });
    });

    await When('I open it', async () => {
      await openChat(page, last);
      await themed(page, theme);
    });

    await Then('all text in the summarized row is at least 4.5:1', async () => {
      const row = page.locator('article.msg', { hasText: old });
      await expect(row.locator('.tag').first()).toBeVisible();
      const seen = await contrasts(row.locator('.main'));
      expect(seen.length).toBeGreaterThan(3);
      expect(below(seen, TEXT)).toEqual([]);
    });
  });

  scenario(`text boxes have a border that can be seen in the ${theme} theme`, async ({ page }) => {
    const last = `A ${theme} room.`;
    await Given('a chat', async () => {
      await useTheme(theme);
      await chatWith([last]);
    });

    await When('I open it', async () => {
      await openChat(page, last);
      await themed(page, theme);
    });

    await Then('the border of the chat search box is at least 3:1', async () => {
      expect(below(await contrasts(page.getByRole('searchbox', { name: 'Search chats' }), true), SHAPE)).toEqual([]);
    });
    await And('so is the border of the message box', async () => {
      expect(below(await contrasts(page.getByRole('textbox', { name: 'Message' }), true), SHAPE)).toEqual([]);
    });
  });

  scenario(`the chat search box shows the focus ring of a button in the ${theme} theme`, async ({ page }) => {
    const ring = () =>
      page.evaluate(() => {
        const s = getComputedStyle(document.activeElement!);
        return { on: document.activeElement!.tagName, style: s.outlineStyle, width: s.outlineWidth, color: s.outlineColor, offset: s.outlineOffset };
      });
    const search = page.getByRole('searchbox', { name: 'Search chats' });
    const button = await Given('the ring of the button next to the search box', async () => {
      await useTheme(theme);
      await page.goto(env.server.url);
      await themed(page, theme);
      await search.focus();
      await page.keyboard.press('Tab');
      const r = await ring();
      expect(r).toMatchObject({ on: 'BUTTON', style: 'solid' });
      return r;
    });

    await When('I go back to the search box with the keyboard', () => page.keyboard.press('Shift+Tab'));

    await Then('the search box has the same ring', async () => {
      await expect(search).toBeFocused();
      expect(await ring()).toEqual({ ...button, on: 'INPUT' });
    });
  });
}
