// SPDX-License-Identifier: AGPL-3.0-or-later

// The notice on a summary draft the length limit cut off (#1005). It stays
// after the draft was edited, so it has to be true of a finished one too.

import { expect, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { Given, scenario, Then, When, And } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const FINISHED = 'They crossed the river and then the bridge fell.';

let env: Env;
let model: FakeModel;

scenario.beforeAll(async () => {
  env = await seededServer('summary-cut', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: FINISHED, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

scenario.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Chat summary' });
const draftBox = (page: Page) => panel(page).getByRole('textbox', { name: 'Draft summary' });
const notice = (page: Page) => panel(page).getByTestId('summary-cut');

async function newChat(title: string): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const { chat_id } = await env.api.post<any>('/api/chats', { character_id: character });
  await env.api.post(`/api/chats/${chat_id}/messages`, { text: title });
  await env.api.post('/api/settings', {
    changes: [{ scope: `chat:${chat_id}`, key: 'summary_max_tokens', value: 4, base_rev: 0 }],
  });
  return chat_id;
}

async function openChat(page: Page, title: string) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await openSummary(page, title);
}

async function openSummary(page: Page, title: string) {
  await expect(page.getByText(title, { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await expect(panel(page)).toBeVisible();
}

async function summarize(page: Page) {
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(draftBox(page)).toHaveValue('They crossed the river');
}

scenario('a cut off draft that was finished by hand is not said to miss its end', { tag: '@phone' }, async ({ page }) => {
  const title = 'finished by hand';
  await Given('a draft the length limit cut off, finished and stored', async () => {
    const id = await newChat(title);
    await openChat(page, title);
    await summarize(page);
    await draftBox(page).fill(FINISHED);
    await draftBox(page).blur();
    await expect
      .poll(async () => (await env.api.get<any>(`/api/chats/${id}/summary/draft`)).generation.output)
      .toBe(FINISHED);
  });

  await When('the app is loaded again and the summary opened', async () => {
    // The app opens the chat again by itself.
    await page.reload();
    await openSummary(page, title);
  });

  await Then('the draft has the finished text', () => expect(draftBox(page)).toHaveValue(FINISHED));
  await And('the notice asks to check the end and does not say it is missing', async () => {
    await expect(notice(page)).toContainText('Check that its end is complete');
    await expect(notice(page)).not.toContainText('missing');
  });
});

scenario('a cut off draft nobody edited says what happened and how to get a longer one', async ({ page }) => {
  const title = 'not edited';
  await Given('a chat with a very short longest summary', async () => {
    await newChat(title);
    await openChat(page, title);
  });

  await When('the model is cut off by it', () => summarize(page));

  await Then('the notice says the model reached the length limit', () =>
    expect(notice(page)).toContainText('The model reached the length limit while writing this summary.'));
  await And('it says how to get a longer summary', () =>
    expect(notice(page)).toContainText('raise the longest summary in the settings below and Summarize again'));
});
