// SPDX-License-Identifier: AGPL-3.0-or-later

// Message edit history (#505): an edit keeps the earlier text, the "edited"
// tag shows it, and restoring brings it back while keeping the replaced text.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let kobold: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('message-versions', { cards: 2, chats: 1, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice.', delayMs: 10 });
});

test.afterAll(async () => {
  await env?.server.stop();
  await kobold?.close();
  cleanScratch();
});

test('edits keep earlier versions and one can be restored', async ({ page }) => {
  await env.api.addConnection(kobold.url);
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Open the north gate.');
  await box.press('Enter');
  await expect(page.getByText('The lantern flickers twice.', { exact: true })).toBeVisible();

  const mine = page.locator('article.msg', { hasText: 'gate.' });
  const edited = mine.getByRole('button', { name: 'edited', exact: true });
  await expect(edited).toHaveCount(0);

  await mine.getByRole('button', { name: 'Message actions' }).click();
  await mine.getByRole('button', { name: 'Edit', exact: true }).click();
  const edit = page.getByRole('textbox', { name: 'Edit message' });
  await edit.fill('Open the south gate.');
  await edit.press('Control+Enter');
  await expect(edit).toHaveCount(0);
  await expect(page.getByText('Open the south gate.', { exact: true })).toBeVisible();

  await edited.click();
  const panel = mine.getByRole('region', { name: 'Earlier versions of this message' });
  await expect(panel.locator('li')).toHaveCount(1);
  await expect(panel.locator('li').first()).toContainText('Open the north gate.');

  await panel.getByRole('button', { name: 'Restore' }).click();
  // The text the restore replaced is now the newest version, and the
  // message shows the restored text (once in the message, once in the list).
  await expect(panel.locator('li')).toHaveCount(2);
  await expect(panel.locator('li').first()).toContainText('Open the south gate.');
  await expect(mine.getByText('Open the north gate.', { exact: true })).toHaveCount(2);
  await expect(mine.getByText('Open the south gate.', { exact: true })).toHaveCount(1);

  // The server holds the restored text; export writes only that.
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  const full = JSON.stringify(await env.api.get<any>(`/api/chats/${chat.id}`));
  expect(full).toContain('Open the north gate.');
  expect(full).not.toContain('Open the south gate.');
  const exported = await (await env.api.raw('GET', `/api/chats/${chat.id}/export?format=st-jsonl`)).text();
  expect(exported).toContain('Open the north gate.');
  expect(exported).not.toContain('Open the south gate.');
});
