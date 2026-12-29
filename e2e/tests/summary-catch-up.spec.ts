// SPDX-License-Identifier: AGPL-3.0-or-later

// Summary catch-up (MEM-05, #90): Summarize on a chat too long for one
// request works through it in parts, shows how far it got, and leaves one
// draft; Stop keeps the finished parts for review.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('summary-catch-up', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'The road went on and on for them.', delayMs: 150 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  // A small context, so the chat takes several requests.
  await env.api.setUserSetting('context_length', 400);
  await env.api.setUserSetting('summary_max_tokens', 50);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function longChat(title: string): Promise<{ id: number; last: number }> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { character_id: character });
  const id = c.chat_id as number;
  let last = 0;
  for (let i = 0; i < 8; i++) {
    const m = await env.api.post<any>(`/api/chats/${id}/messages`, {
      text: `${title} ${i} ${'and the road went on '.repeat(8)}`,
    });
    last = m.id ?? m.message?.id;
  }
  return { id, last };
}

async function openChat(page: Page, title: string) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await expect(page.getByText(new RegExp(`^${title} 7 `))).toBeVisible();
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await expect(panel(page)).toBeVisible();
}

async function open(page: Page, title: string) {
  await openChat(page, title);
  await openPanel(page);
}

function panel(page: Page) {
  return page.getByRole('dialog', { name: 'Chat summary' });
}

const summaryRequests = () => model.requests.filter((r) => String(r.prompt ?? '').includes('running summary')).length;

test('Summarize works through a long chat in parts and leaves one draft', async ({ page }) => {
  const { id, last } = await longChat('catchup');
  await open(page, 'catchup');
  const before = summaryRequests();

  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await expect(panel(page).getByTestId('summary-progress')).toContainText(/part [2-9]/);
  const draft = panel(page).getByRole('textbox', { name: 'Draft summary' });
  await expect(draft).toHaveValue('The road went on and on for them.', { timeout: 30_000 });
  await expect(panel(page).getByTestId('summary-progress')).toHaveCount(0);
  expect(summaryRequests() - before).toBeGreaterThan(1);

  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toBeVisible();
  const s = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(s.last_message_id).toBe(last);
});

test('Stop keeps the finished parts for review', async ({ page }) => {
  const { id, last } = await longChat('stopping');
  await open(page, 'stopping');

  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await expect(panel(page).getByTestId('summary-progress')).toContainText(/part [2-9]/);
  await panel(page).getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(panel(page).getByTestId('summary-progress')).toContainText('Stopped after');
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('The road went on and on for them.');

  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toBeVisible();
  const s = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(s.last_message_id).toBeLessThan(last);
});

// #1004
test('After the finished part is accepted, a reload no longer says that it waits', async ({ page }) => {
  await longChat('failing');
  await open(page, 'failing');

  // The second part comes back empty, which stops the run.
  model.setReplies(['The road began.', ' ']);
  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('The road began.', { timeout: 30_000 });
  await expect(panel(page).getByText('The finished part waits for review')).toBeVisible();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toBeVisible();

  // As on a device that never showed the failure, where the mark would come back.
  await page.evaluate(() => {
    for (const k of Object.keys(localStorage)) if (k.startsWith('rt.summary.seen.')) localStorage.removeItem(k);
  });
  const answered = page.waitForResponse((r) => r.url().endsWith('/summary/draft'));
  await openChat(page, 'failing');
  await (await answered).finished();
  await expect(page.getByTestId('summary-dot')).toHaveCount(0);
  await openPanel(page);
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('The road began.');
  await expect(panel(page).getByText('The finished part waits for review')).toHaveCount(0);
});
