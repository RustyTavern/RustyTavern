// SPDX-License-Identifier: AGPL-3.0-or-later

// lib/walker.ts, which presses every button (#1107), on a page of its own.

import { expect, test } from '@playwright/test';
import { click, find } from '../lib/walker.ts';

test('a button that is gone before it is pressed is not waited for', async ({ page }) => {
  // "Queue (1)" in a chat goes away when the reply ends (#1133).
  await page.setContent('<button data-walk="0">Queue (1)</button>');
  await page.locator('button').evaluate((b) => b.remove());
  const outcome = await Promise.race([
    click(page, 0).then(() => 'pressed', () => 'gave up'),
    new Promise((ok) => setTimeout(() => ok('still waiting'), 10_000)),
  ]);
  expect(outcome).toBe('gave up');
});

test('a copy of a copy is not a new button', async ({ page }) => {
  // The walk copied its own copies until a press ran out of time (#1144).
  const names = ['Quests', 'Quests copy', 'Quests copy copy', 'Quests copy copy copy'];
  await page.setContent(names.map((n) => `<button>Copy ${n}</button><button>Move ${n} to the trash</button>`).join(''));
  const found = await find(page, false);
  const keys = (start: string) => new Set(found.filter((f) => f.name.startsWith(start)).map((f) => f.key)).size;
  // The original and its copy. A copy of the copy is the same button as the copy.
  expect(keys('Copy ')).toBe(2);
  expect(keys('Move ')).toBe(2);
});

test('a chat button is the same button when its time becomes a date or AM becomes PM', async ({ page }) => {
  // The chat list shows a time for today and a date for older chats, so the
  // walk lost every chat it had seen once midnight or noon passed (#1306).
  const keyOf = async (when: string) => {
    await page.setContent(`<ul><li><button>Both ${when} Seed 003, hello</button></li></ul>`);
    return (await find(page, false))[0].key;
  };
  const before = await keyOf('11:56 PM');
  expect(await keyOf('11:56 AM')).toBe(before);
  expect(await keyOf('23:56')).toBe(before);
  expect(await keyOf('1/2/2027')).toBe(before);
  expect(await keyOf('02.01.2027')).toBe(before);
  expect(await keyOf('Jan 2')).toBe(before);
  expect(await keyOf('2 Jan 2027')).toBe(before);
});
