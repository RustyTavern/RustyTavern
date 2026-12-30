// SPDX-License-Identifier: AGPL-3.0-or-later

// Small layout slips found in the UI check: the card links row keeps its
// margin and the message box hint stays on one line. Runs on the desktop and
// the phone projects.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openFold } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('layout-slips', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openTab(page: Page, kind: string): Promise<void> {
  await page.addInitScript((k) => {
    localStorage.setItem('rt.tabs', JSON.stringify({ tabs: [{ kind: k }], active: 0, history: [], side: null, focused: 'main' }));
  }, kind);
  await page.goto(env.server.url);
}

test('the card links row keeps a margin on both sides', { tag: '@phone' }, async ({ page }) => {
  await openTab(page, 'library');
  const form = page.locator('form.url');
  await expect(form).toBeVisible();
  const view = page.viewportSize()!;
  const submit = await form.locator('button[type="submit"]').boundingBox();
  const field = await form.locator('textarea').boundingBox();
  expect(field!.x).toBeGreaterThanOrEqual(8);
  expect(submit!.x + submit!.width).toBeLessThanOrEqual(view.width - 8);
});

test('the message box hint is cut to one line, not wrapped', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  const box = page.locator('.pane:not(.hidden) textarea[aria-label="Message"]');
  await expect(box).toBeVisible();
  const ws = await box.evaluate((el) => getComputedStyle(el, '::placeholder').whiteSpace);
  expect(ws).toBe('nowrap');
});

test('sampler boxes do not overlap or leave the page', { tag: '@phone' }, async ({ page }) => {
  await openTab(page, 'generation');
  for (const fold of ['More samplers', 'Limits']) await openFold(page, fold);
  for (const width of test.info().project.name === 'phone' ? [390] : [1024, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(page.getByTestId('reply-sampler.temperature')).toBeVisible();
    const boxes = await page.locator('.setting :is(input, .select, button)').filter({ visible: true }).evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON() as DOMRect));
    for (const [i, a] of boxes.entries()) {
      expect(a.right).toBeLessThanOrEqual(width);
      for (const b of boxes.slice(i + 1)) expect(a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top).toBe(true);
    }
  }
});

// Servo widened this dialog with an ordinary line of text (#1088). Chromium
// wraps that line, so a model name that cannot wrap stands in for it. More
// than 12 models show the search box, fewer a plain list.
for (const count of [13, 2]) {
  test(`the Add connection dialog is not wider than its frame with ${count} long model names`, { tag: '@phone' }, async ({ page }) => {
    const models = Array.from({ length: count }, (_, i) => `model-${i}-${'long_name_'.repeat(12)}`);
    const caps = { kind: 'openai_chat', version: null, model: models[0], context_length: null, can_stream: true, can_count_tokens: false, can_abort: false, vision: false, models };
    await page.route('**/api/connections/probe', (r) => r.fulfill({ json: { base_url: 'https://models.example/v1/', caps } }));
    await openTab(page, 'connections');
    await page.getByRole('textbox', { name: 'Server address' }).fill('https://models.example/v1');
    await page.getByRole('button', { name: 'Check', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Server found' });
    await expect(dialog.getByRole('button', { name: 'Add connection' })).toBeFocused();
    const form = await dialog.locator('form').evaluate((el) => ({ left: el.scrollLeft, content: el.scrollWidth, frame: el.clientWidth }));
    expect(form.content).toBeLessThanOrEqual(form.frame);
    expect(form.left).toBe(0);
    await expect(dialog.getByRole('heading', { name: 'Server found' })).toBeInViewport();
  });
}
