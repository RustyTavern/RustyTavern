// SPDX-License-Identifier: AGPL-3.0-or-later
// #356: message text is formatted the same while typing, while a reply
// streams and once posted, and nested emphasis keeps a sensible color.
// The unit and DOM tests (src/lib/chat/format.test.ts) cover the rules
// without a browser; this checks the real CSS at desktop width and 390 px.
import { expect, test, type Locator, type Page } from '@playwright/test';
import { startFakeKobold, type FakeKobold } from './fake-kobold';

const SENT = '*She **really** smiles.* "Hello **there**," she says. "I *said* no." *She whispers "**run**" and leaves.*';
const REPLY = '*She leans in, **very** close.* "I never **said** that," *she laughs.* "Not *once*."';
const FAKE_PORT = Number(process.env.RT_E2E_PORT ?? '8810') + 9;
const csrf = { 'x-rt-csrf': '1' };

let model: FakeKobold;

test.beforeAll(async ({ request }) => {
  model = await startFakeKobold(FAKE_PORT, REPLY, 120);
  const approve = await request.post('/api/endpoints/approve', {
    headers: csrf,
    data: { op_id: 'e2e-format-approve', url: model.url },
  });
  expect(approve.ok()).toBe(true);
  // Both projects share one server; add the connection once.
  const existing = (await (await request.get('/api/connections')).json()) as { base_url: string }[];
  if (!existing.some((c) => c.base_url.startsWith(model.url))) {
    const made = await request.post('/api/connections', {
      headers: csrf,
      data: { op_id: 'e2e-format-connect', url: model.url, name: 'fake' },
    });
    expect(made.ok()).toBe(true);
  }
});

test.afterAll(async () => {
  await model?.close();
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

test('nested emphasis keeps its color, and typing, streaming and posting agree', async ({ page }) => {
  await page.goto('/');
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

  // The reply, while it streams and once it is done.
  const streaming = page.locator('.pane:not(.hidden) .md.streaming');
  await expect(streaming).toBeVisible();
  await expect(streaming).toContainText('very close');
  const mid = await colors(streaming);
  await expect(streaming).toBeHidden({ timeout: 30_000 });
  const reply = page.locator('.pane:not(.hidden) .md', { hasText: 'leans in' }).last();
  const done = await colors(reply);
  // The closed action seen mid-stream is colored as it is at the end.
  const closed = '*She leans in, **very** close.*'.replace(/[*\s]/g, '').length;
  expect(mid.slice(0, closed)).toEqual(done.slice(0, closed));

  await box(page).fill(REPLY);
  expect(await colors(overlay(page))).toEqual(done);
  await box(page).fill('');
});
