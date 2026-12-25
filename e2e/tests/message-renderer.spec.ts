// SPDX-License-Identifier: AGPL-3.0-or-later

// Message renderers of extensions (EXT-12): the sample one under messages
// that come and go, and in a chat of 2,000 messages.

import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { enable, extension, install, sample, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, cli } from '../lib/server.ts';

const MESSAGES = 2000;
/**
 * The most work a scroll through the long chat may cause, as counts
 * (ARCHITECTURE.md section 12). Fixed: these do not move with the code.
 */
const BUDGET = { inViewAtOnce: 60, keptPlacePx: 2 };

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('message-renderer', { cards: 2, chats: 2, quickReplies: false });
  // The second chat becomes a long one, with messages of different heights.
  const rows = [JSON.stringify({ user_name: 'You', character_name: 'Seed 001', chat_metadata: {} })];
  for (let i = 1; i <= MESSAGES; i++) {
    const user = i % 2 === 0;
    const mes = `Number ${i}.${' Some more words to fill the line.'.repeat((i * 7) % 23)}`;
    rows.push(JSON.stringify({ name: user ? 'You' : 'Seed 001', is_user: user, is_system: false, send_date: '2026-01-02T00:00:00.000Z', mes, extra: {} }));
  }
  writeFileSync(join(env.st, 'chats', 'Seed 001', 'long.jsonl'), rows.join('\n') + '\n');
  const imported = cli(env.dataDir, ['import-st', env.st]);
  expect(imported.status, imported.stderr).toBe(0);
  model = await startFakeModel({ reply: 'one two three four five' });
  await env.api.addConnection(model.url);
});

test.beforeEach(async () => {
  await install(env.api, sample('message-marks'));
  await enable(env.api, 'message-marks');
});

test.afterEach(async () => {
  for (const e of await env.api.get<any[]>('/api/extensions')) await uninstall(env.api, e.id);
});

test.afterAll(async () => {
  await model?.close();
  await env?.server.stop();
  cleanScratch();
});

async function openChat(page: Page, long = false) {
  const chats = await env.api.get<any[]>('/api/chats');
  // By name: the order of the list changes with every message.
  const chat = chats.find((c) => (long ? c.message_count === MESSAGES : c.members.includes('Seed 000')));
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${chat.id}`);
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

const views = (page: Page) => page.getByRole('group', { name: 'Message marks' });

test('it draws under messages, follows a new reply and keeps a mark', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  const rows = page.locator('article.msg');
  const greeting = rows.filter({ hasText: 'Hello, I am Seed 000.' });
  await expect(greeting.getByText('5 words')).toBeVisible();
  const mark = greeting.getByRole('checkbox', { name: 'Marked' });
  await mark.click();
  await expect(mark).toBeChecked();

  // The reply is counted as it is written, and again when it is done.
  await page.getByRole('textbox', { name: 'Message' }).fill('Tell me more');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(rows.last()).toContainText('one two three four five');
  await expect(rows.last().getByText('5 words')).toBeVisible();

  // A new page builds it again from the message and storage.
  await openChat(page);
  await expect(greeting.getByRole('checkbox', { name: 'Marked' })).toBeChecked();
  await expect(rows.last().getByRole('checkbox', { name: 'Marked' })).not.toBeChecked();

  // Off: the messages are as they were.
  await enable(env.api, 'message-marks', false);
  await expect(views(page)).toHaveCount(0);
  await expect(rows.last()).toContainText('one two three four five');
});

test('one that fails on some messages still draws the others', async ({ page }) => {
  const code = `export default (rt) => rt.ui.messageRenderer({ id: 'r', mount(slot) {
    if (slot.message.author === 'user') throw new Error('no');
    return slot.render([{ type: 'text', text: 'drawn <b>' + slot.message.id + '</b>' }]);
  } });`;
  await install(env.api, extension('picky', code, { permissions: ['ui:message-renderer', 'chat:read'] }));
  await enable(env.api, 'picky');
  await openChat(page);
  const drawn = page.getByRole('group', { name: 'picky' });
  await expect(drawn.first()).toContainText('drawn <b>');
  await expect(page.locator('article.msg.user').getByRole('group', { name: 'picky' })).toHaveCount(0);
  await expect(views(page).first()).toBeVisible();
});

test('a scroll through 2,000 messages keeps its place and its budget', async ({ page }) => {
  test.setTimeout(120_000);
  // Counts what goes to the extension and what comes back.
  await page.addInitScript(() => {
    const seen = { live: 0, most: 0, mounted: 0, batches: 0 };
    (window as any).seen = seen;
    const post = MessagePort.prototype.postMessage;
    MessagePort.prototype.postMessage = function (this: MessagePort, ...a: any) {
      const d = a[0];
      if (d?.ev === 'messages') {
        seen.batches += 1;
        seen.mounted += d.d.mount.length;
        seen.live += d.d.mount.length - d.d.unmount.length;
        seen.most = Math.max(seen.most, seen.live);
      }
      return post.apply(this, a);
    } as typeof post;
  });
  const refused: string[] = [];
  page.on('console', (m) => m.type() === 'error' && refused.push(m.text()));
  await openChat(page, true);
  const list = page.locator('.vl').filter({ has: page.locator('article.msg') });
  await expect(list.getByText(`Number ${MESSAGES}.`)).toBeVisible();
  await expect(views(page).last()).toBeVisible();

  // The message the list holds in place: the last one that starts at or above
  // the top edge. A row cut by the edge that grows or shrinks once its view is
  // drawn moves, and that is right: the list keeps the row being read, and a
  // row's drawn height lags its measured one by a frame (#769).
  const place = () =>
    list.evaluate((el) => {
      const top = el.getBoundingClientRect().top;
      const rows = [...el.querySelectorAll('article.msg')];
      const row = rows.filter((r) => r.getBoundingClientRect().top <= top + 1).reduce((a, b) => (b.getBoundingClientRect().top > a.getBoundingClientRect().top ? b : a), rows[0]!);
      return { row: /Number \d+\./.exec(row.textContent!)![0], y: row.getBoundingClientRect().top - top };
    });
  const at = (row: string) =>
    list.evaluate((el, name) => {
      const r = [...el.querySelectorAll('article.msg')].find((x) => x.textContent!.includes(name));
      return r ? r.getBoundingClientRect().top - el.getBoundingClientRect().top : null;
    }, row);
  /** Every row on screen has its view, drawn anew. */
  const settled = () =>
    expect
      .poll(() =>
        list.evaluate((el) => {
          const box = el.getBoundingClientRect();
          const shown = [...el.querySelectorAll('article.msg')].filter((r) => r.getBoundingClientRect().bottom > box.top && r.getBoundingClientRect().top < box.bottom);
          return shown.length > 0 && shown.every((r) => r.querySelector('[data-testid=message-view]:not([inert])'));
        }),
      )
      .toBe(true);

  async function step(by: number) {
    await list.evaluate((el, d) => el.scrollBy(0, d), by);
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    const before = await place();
    await settled();
    const y = await at(before.row);
    expect(y, `${before.row} is still there`).not.toBeNull();
    expect(Math.abs(y! - before.y), `${before.row} moved`).toBeLessThanOrEqual(BUDGET.keptPlacePx);
  }

  await settled();
  for (let i = 0; i < 6; i++) await step(-900);
  // All the way up; older pages load on the way.
  await expect
    .poll(
      async () => {
        await list.evaluate((el) => (el.scrollTop = 0));
        return list.getByText('Number 1.', { exact: false }).filter({ hasText: /Number 1\./ }).count();
      },
      { timeout: 60_000, intervals: [100] },
    )
    .toBeGreaterThan(0);
  await settled();
  for (let i = 0; i < 6; i++) await step(900);
  // Back over rows that were drawn before, where nothing may jump either.
  for (let i = 0; i < 6; i++) await step(-700);

  // A fling over the whole chat: rows that only pass are never mounted. The
  // first part runs as on a slow device, where each stays longer (#695).
  const passed = await page.evaluate(() => (window as any).seen.mounted as number);
  const fling = (frames: number) =>
    list.evaluate(async (el, n) => {
      for (let i = 0; i < n && el.scrollTop + el.clientHeight < el.scrollHeight - 1; i++) {
        el.scrollTop += 1500;
        await new Promise((r) => requestAnimationFrame(r));
      }
    }, frames);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setCPUThrottlingRate', { rate: 6 });
  await fling(50);
  await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 });
  await fling(MESSAGES);
  await settled();
  const seen = await page.evaluate(() => (window as any).seen as { most: number; mounted: number; batches: number });
  expect(seen.most).toBeLessThanOrEqual(BUDGET.inViewAtOnce);
  expect(seen.mounted - passed).toBeLessThanOrEqual(2 * BUDGET.inViewAtOnce);
  expect(await list.locator('article.msg').count()).toBeLessThanOrEqual(BUDGET.inViewAtOnce);
  expect(refused).toEqual([]);
});
