// SPDX-License-Identifier: AGPL-3.0-or-later

// Contrast as the page shows it, in both built-in themes (#763): messages
// that are left out of the prompt, text box borders, and the focus ring.
// Colors are measured with every fade on the way up, so an opacity counts.

import { expect, test, type Locator, type Page } from '@playwright/test';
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

const TEXT = 4.5;
const SHAPE = 3;

interface Seen {
  what: string;
  ratio: number;
}

/**
 * The contrast of every piece of text inside `root`, or with `border` of
 * the element's own border against its inside and against what is around it.
 */
function contrasts(root: Locator, border = false): Promise<Seen[]> {
  return root.evaluate((top, border) => {
    type Rgba = [number, number, number, number];
    const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
    const rgba = (css: string): Rgba => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = css;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return [r!, g!, b!, a! / 255];
    };
    const over = (t: Rgba, alpha: number, u: Rgba): Rgba => [0, 1, 2].map((i) => t[i]! * alpha + u[i]! * (1 - alpha)).concat(1) as Rgba;
    /** What `el` shows where `ink` is drawn on it, or its bare surface. */
    const shown = (el: Element | null, ink: Rgba | null): Rgba => {
      if (!el) return ink ?? [255, 255, 255, 1];
      const style = getComputedStyle(el);
      const under = shown(el.parentElement, null);
      const back = rgba(style.backgroundColor);
      let c = over(back, back[3], under);
      if (ink) c = over(ink, ink[3], c);
      return over(c, Number(style.opacity), under);
    };
    /** The same, with the fades of the elements around `el` as well. */
    const seen = (el: Element, ink: Rgba | null): Rgba => {
      let c = shown(el, ink);
      for (let p = el.parentElement; p; p = p.parentElement) c = over(c, Number(getComputedStyle(p).opacity), shown(p.parentElement, null));
      return c;
    };
    const light = (c: Rgba) => {
      const [r, g, b] = c.slice(0, 3).map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
    };
    const ratio = (a: Rgba, b: Rgba) => {
      const [x, y] = [light(a), light(b)];
      return Math.round(((Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)) * 100) / 100;
    };
    if (border) {
      const line = seen(top, rgba(getComputedStyle(top).borderTopColor));
      return [
        { what: 'border on the box', ratio: ratio(line, seen(top, null)) },
        { what: 'border on what is around it', ratio: ratio(line, seen(top.parentElement!, null)) },
      ];
    }
    return [...top.querySelectorAll('*')]
      .filter((el) => el.checkVisibility() && [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim()))
      .map((el) => ({ what: `${el.tagName.toLowerCase()} "${el.textContent!.trim().slice(0, 30)}"`, ratio: ratio(seen(el, rgba(getComputedStyle(el).color)), seen(el, null)) }));
  }, border);
}

const below = (seen: Seen[], least: number) => seen.filter((s) => s.ratio < least);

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
