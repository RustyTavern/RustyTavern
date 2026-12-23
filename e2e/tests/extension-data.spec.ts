// SPDX-License-Identifier: AGPL-3.0-or-later

// Extension storage (#190): an extension's data in the trash can be restored
// or deleted for good from the Trash page.

import { expect, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { enable, extension, install } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('extension-data', { cards: 1, chats: 1, quickReplies: false });
  await install(env.api, extension('memory', 'export default () => {};', { permissions: ['storage'] }));
  await enable(env.api, 'memory');
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const find = () => env.api.call<any[]>('POST', '/api/ext/memory/search/notes', { text: 'dragon' });

async function moveToTrash() {
  const { id, rev } = await env.api.get<any>('/api/ext/memory/storage');
  await env.api.post('/api/trash/delete', { op_id: opId(), kind: 'extension_data', id, base_rev: rev });
}

test('extension data is restored or deleted forever from the trash', { tag: '@phone' }, async ({ page }) => {
  await env.api.post('/api/ext/memory/docs', {
    op_id: opId(),
    changes: [{ collection: 'notes', key: 'n1', base_rev: 0, doc: { text: 'The dragon sleeps.' } }],
  });
  await moveToTrash();
  expect(await find()).toEqual([]);

  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Trash', exact: true }).first().click();
  const row = page.getByRole('listitem').filter({ hasText: 'extension data' });
  await expect(row).toContainText('memory');
  await row.getByRole('button', { name: 'Restore' }).click();
  await expect(row).toHaveCount(0);
  expect((await find()).map((h) => h.key)).toEqual(['n1']);

  await moveToTrash();
  await page.reload();
  await row.getByRole('button', { name: 'Delete forever' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Confirm' }).click();
  await expect(row).toHaveCount(0);
  expect((await env.api.get<any>('/api/ext/memory/storage')).id).toBeNull();
});
