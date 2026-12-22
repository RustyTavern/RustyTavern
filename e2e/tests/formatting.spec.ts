// SPDX-License-Identifier: AGPL-3.0-or-later
// #356: message text is formatted the same while typing, while a reply
// streams and once posted, and nested emphasis keeps a sensible color.
// The unit and DOM tests (src/lib/chat/format.test.ts) cover the rules
// without a browser; this checks the real CSS at desktop width and 390 px.
import { expect, test, type Locator, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const SENT = '*She **really** smiles.* "Hello **there**," she says. "I *said* no." *She whispers "**run**" and leaves.*';
const REPLY = '*She leans in, **very** close.* "I never **said** that," *she laughs.* "Not *once*."';
let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('format', { cards: 3, chats: 3, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: REPLY, delayMs: 120 });
  await env.api.addConnection(model.url, { name: 'fake' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openChat(page: Page, n: number): Promise<void> {
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').nth(n).click();
}

const box = (page: Page) => page.locator('.pane:not(.hidden) textarea[aria-label="Message"]');
const overlay = (page: Page) => page.locator('.pane:not(.hidden) .live .mirror');

/** Color of each visible character, markers (.mk) and the caret skipped. */
function colors(root: Locator): Promise<string[]> {
  return root.evaluate((el) => {
    const out: string[] = [];
    const walk = (n: Node) => {
      if (n.nodeType === Node.TEXT_NODE) {
        const parent = n.parentElement!;
        if (parent.closest('.mk, .caret')) return;
        const color = getComputedStyle(parent).color;
        for (const ch of n.textContent ?? '') if (!/\s/.test(ch)) out.push(`${ch} ${color}`);
        return;
      }
      n.childNodes.forEach(walk);
    };
    walk(el);
    return out;
  });
}

test('nested emphasis keeps its color, and typing, streaming and posting agree', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  // Chat 2: the other tests type drafts into chats 0 and 1.
  await openChat(page, 2);
  await box(page).fill(SENT);
  const typed = await colors(overlay(page));

  // The overlay must not move a glyph: same height as the textarea, no
  // sideways scroll on a phone.
  const fit = await page.evaluate(() => {
    const pane = document.querySelector('.pane:not(.hidden)')!;
    const ta = pane.querySelector<HTMLTextAreaElement>('.live textarea')!;
    const mirror = pane.querySelector<HTMLElement>('.live .mirror')!;
    return { ta: ta.scrollHeight, mirror: mirror.scrollHeight, page: document.documentElement.scrollWidth };
  });
  expect(fit.mirror).toBe(fit.ta);
  expect(fit.page).toBeLessThanOrEqual(page.viewportSize()!.width);

  await page.locator('.pane:not(.hidden) button.send', { hasText: 'Send' }).click();
  const posted = page.locator('.pane:not(.hidden) .md', { hasText: 'really smiles' }).last();
  await expect(posted).toBeVisible();
  // The pending message is replaced by the stored one right after sending, and
  // a detached element reports no color (#375, #376): retry on the current one.
  await expect(async () => {
    const role = await posted.evaluate((el) => {
      const c = (sel: string) => getComputedStyle(el.querySelector(sel)!).color;
      return {
        action: c('p > em'),
        boldInAction: c('p > em > strong'),
        boldWeight: getComputedStyle(el.querySelector('p > em > strong')!).fontWeight,
        speech: c('p > q.dq'),
        boldInSpeech: c('p > q.dq > strong'),
        italicInSpeech: c('p > q.dq > em'),
        boldSpeechInAction: c('em > q.dq > strong'),
      };
    });
    expect(role.action).not.toBe(role.speech);
    expect(role.boldInAction).toBe(role.action);
    expect(role.boldWeight).toBe('700');
    expect(role.boldInSpeech).toBe(role.speech);
    expect(role.italicInSpeech).toBe(role.speech);
    expect(role.boldSpeechInAction).toBe(role.speech);
    expect(await colors(posted)).toEqual(typed);
  }).toPass({ timeout: 10_000 });

  // The reply, while it streams and once it is done.
  const streaming = page.locator('.pane:not(.hidden) .md.streaming');
  await expect(streaming).toBeVisible();
  await expect(streaming).toContainText('very close');
  const mid = await colors(streaming);
  await expect(streaming).toBeHidden({ timeout: 30_000 });
  const reply = page.locator('.pane:not(.hidden) .md', { hasText: 'leans in' }).last();
  // The closed action seen mid-stream is colored as it is at the end.
  const closed = '*She leans in, **very** close.*'.replace(/[*\s]/g, '').length;
  let done: string[] = [];
  await expect(async () => {
    done = await colors(reply);
    expect(mid.slice(0, closed)).toEqual(done.slice(0, closed));
  }).toPass({ timeout: 10_000 });

  await box(page).fill(REPLY);
  expect(await colors(overlay(page))).toEqual(done);
  await box(page).fill('');
});
