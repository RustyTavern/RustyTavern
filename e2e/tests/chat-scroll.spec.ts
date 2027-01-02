// SPDX-License-Identifier: AGPL-3.0-or-later

// Scrolling up in a long chat while older messages load (#1192).

import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, cli } from '../lib/server.ts';

const MESSAGES = 400;
/** What one notch of a mouse wheel scrolls in the Servo window. */
const NOTCH = 152;

let env: Env;

scenario.beforeAll(async () => {
  env = await seededServer('chat-scroll', { cards: 2, chats: 2, quickReplies: false });
  const rows = [JSON.stringify({ user_name: 'You', character_name: 'Seed 001', chat_metadata: {} })];
  for (let i = 1; i <= MESSAGES; i++) {
    const user = i % 2 === 0;
    const mes = `Number ${i}.${' Some more words to fill the line.'.repeat((i * 7) % 23)}`;
    rows.push(JSON.stringify({ name: user ? 'You' : 'Seed 001', is_user: user, is_system: false, send_date: '2026-01-02T00:00:00.000Z', mes, extra: {} }));
  }
  writeFileSync(join(env.st, 'chats', 'Seed 001', 'long.jsonl'), rows.join('\n') + '\n');
  const imported = cli(env.dataDir, ['import-st', env.st]);
  expect(imported.status, imported.stderr).toBe(0);
});

scenario.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const messages = (page: Page) => page.locator('.vl').filter({ has: page.locator('article.msg') });

async function openLongChat(page: Page) {
  const chat = (await env.api.get<any[]>('/api/chats')).find((c) => c.message_count === MESSAGES);
  await page.goto(`${env.server.url}/#/chat/${chat.id}`);
  await expect(messages(page).getByText(`Number ${MESSAGES}.`)).toBeVisible();
}

/** The number of the message at the top edge. */
const atTop = (page: Page) =>
  messages(page).evaluate((el) => {
    const top = el.getBoundingClientRect().top;
    const rows = [...el.querySelectorAll('article.msg')].filter((r) => r.getBoundingClientRect().bottom > top + 1);
    const first = rows.reduce((a, b) => (b.getBoundingClientRect().top < a.getBoundingClientRect().top ? b : a));
    return Number(/Number (\d+)\./.exec(first.textContent!)![1]);
  });

async function wheel(page: Page, notches: number) {
  for (let i = 0; i < Math.abs(notches); i++) {
    await page.mouse.wheel(0, Math.sign(notches) * NOTCH);
    await page.waitForTimeout(16);
  }
}

/** Nothing has moved or grown for a while. */
async function still(page: Page) {
  let last = '';
  await expect
    .poll(
      async () => {
        const now = await messages(page).evaluate((el) => `${el.scrollTop} ${el.scrollHeight}`);
        const same = now === last;
        last = now;
        return same;
      },
      { intervals: [300] },
    )
    .toBe(true);
}

scenario('older messages that arrive during a scroll leave the reader where they scrolled to', async ({ page }) => {
  await Given('a long chat scrolled up to where older messages load', async () => {
    // Scrolls at the moment the older messages are read, before the browser
    // has told the page about it, as happens with a wheel that keeps turning.
    await page.addInitScript(() => {
      const text = Response.prototype.text;
      Response.prototype.text = async function () {
        const body = await text.call(this);
        if (this.url.includes('before=') && !(window as any).reached) {
          const el = [...document.querySelectorAll('.vl')].find((v) => v.querySelector('article.msg'))!;
          el.scrollTop -= 100;
          const top = el.getBoundingClientRect().top;
          const rows = [...el.querySelectorAll('article.msg')].filter((r) => r.getBoundingClientRect().bottom > top + 1);
          const first = rows.reduce((a, b) => (b.getBoundingClientRect().top < a.getBoundingClientRect().top ? b : a));
          (window as any).reached = Number(/Number (\d+)\./.exec(first.textContent!)![1]);
        }
        return body;
      };
    });
    await openLongChat(page);
    await still(page);
  });
  await When('older messages arrive just as the reader scrolls a little further', async () => {
    await messages(page).evaluate((el) => (el.scrollTop = 500));
    await page.waitForFunction(() => (window as any).reached);
    await still(page);
  });
  await Then('the message they scrolled to is still at the top edge', async () => {
    expect(await atTop(page)).toBe(await page.evaluate(() => (window as any).reached));
  });
});

scenario('a wheel turn applied to the position from before older messages came moves one notch', async ({ page }) => {
  await Given('a long chat that has just moved its scroll position for older messages', async () => {
    await openLongChat(page);
    await still(page);
    // The Servo window adds a wheel turn that was already on its way to the
    // position it had before the page moved it.
    await page.evaluate((notch) => {
      const el = [...document.querySelectorAll('.vl')].find((v) => v.querySelector('article.msg'))!;
      let last = el.scrollTop;
      const put = () => {
        const from = last;
        last = el.scrollTop;
        if (last - from < 3000) return;
        el.removeEventListener('scroll', put);
        requestAnimationFrame(() => {
          const edge = el.getBoundingClientRect().top - notch;
          const row = [...el.querySelectorAll('article.msg')].find((r) => r.getBoundingClientRect().top <= edge && r.getBoundingClientRect().bottom > edge + 1)!;
          (window as any).reached = Number(/Number (\d+)\./.exec(row.textContent!)![1]);
          el.scrollTop = from - notch;
        });
      };
      el.scrollTop = last = 500;
      el.addEventListener('scroll', put);
    }, NOTCH);
  });
  await When('the window applies a wheel turn to the position from before', async () => {
    await page.waitForFunction(() => (window as any).reached);
    await still(page);
  });
  await Then('the reader is one notch above where they were', async () => {
    expect(await atTop(page)).toBe(await page.evaluate(() => (window as any).reached));
  });
});

scenario('a fast scroll up and back ends at the message where it began, however slow older messages are', async ({ page }) => {
  let hold = false;
  const release: (() => void)[] = [];
  let start = 0;
  await Given('a long chat scrolled up and left for a while', async () => {
    await page.route(/\/api\/chats\/\d+\?.*before=/, async (route) => {
      if (hold) await new Promise<void>((go) => release.push(go));
      await route.continue();
    });
    await openLongChat(page);
    await messages(page).hover();
    await wheel(page, -20);
    await still(page);
    start = await atTop(page);
  });
  await When('the reader scrolls 30 notches up and 30 down before older messages arrive', async () => {
    hold = true;
    await wheel(page, -30);
    await still(page);
    await wheel(page, 30);
    await still(page);
  });
  await Then('the message from the start is at the top edge', async () => {
    expect(await atTop(page)).toBe(start);
  });
  await And('it stays there when the older messages arrive', async () => {
    hold = false;
    release.forEach((go) => go());
    await still(page);
    expect(await atTop(page)).toBe(start);
  });
});
