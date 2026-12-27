// SPDX-License-Identifier: AGPL-3.0-or-later
// The colored copy over a message box must wrap exactly like the textarea
// under it, also once the box scrolls. Headless Chromium hides scrollbars by
// default; Windows does not, so they are turned back on here.
import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

const LINE =
  '*He waits\u2014the taste of rain, *bitter and cold\u2014like old iron* on his tongue.* ' +
  '"As you asked\u2014and no more," she says quietly\u2014then stops.';
const LONG = Array(30).fill(LINE).join('\n\n');
let env: Env;

test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

test.beforeAll(async () => {
  env = await seededServer('overlay', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** Fails unless the box scrolls and both layers have the same text width and height. */
async function aligned(page: Page, label: string): Promise<void> {
  const box = page.locator(`.pane:not(.hidden) .live textarea[aria-label="${label}"]`);
  await expect(async () => {
    const m = await box.evaluate((ta: HTMLTextAreaElement) => {
      const copy = ta.parentElement!.querySelector<HTMLElement>('.mirror')!;
      return {
        scrolls: ta.scrollHeight > ta.clientHeight,
        ta: [ta.clientWidth, ta.scrollHeight, ta.scrollTop],
        copy: [copy.clientWidth, copy.scrollHeight, copy.scrollTop],
      };
    });
    expect(m.scrolls).toBe(true);
    expect(m.copy).toEqual(m.ta);
  }).toPass({ timeout: 5000 });
}

async function openChat(page: Page): Promise<void> {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
}

test('the message box wraps like its colored copy, also full screen', async ({ page }) => {
  await openChat(page);
  await page.locator('.pane:not(.hidden) textarea[aria-label="Message"]').fill(LONG);
  await aligned(page, 'Message');
  await page.getByRole('button', { name: 'Open Message full screen' }).click();
  await aligned(page, 'Message');
});

test('the edit box wraps like its colored copy, also full screen', async ({ page }) => {
  await openChat(page);
  const message = page.locator('.pane:not(.hidden) article.msg').last();
  await message.getByRole('button', { name: 'Message actions' }).click();
  await message.getByRole('button', { name: 'Edit', exact: true }).click();
  await page.locator('.pane:not(.hidden) textarea[aria-label="Edit message"]').fill(LONG);
  await aligned(page, 'Edit message');
  await page.getByRole('button', { name: 'Open Edit message full screen' }).click();
  await aligned(page, 'Edit message');
});
