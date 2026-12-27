// SPDX-License-Identifier: AGPL-3.0-or-later

// #884: fields of `extra` that RustyTavern does not use come back in the
// SillyTavern export of an imported chat, each on its own swipe.

import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { scratch, cli, cleanScratch, startServer, type Server } from '../lib/server.ts';
import { seedStFolder } from '../lib/seed.ts';

let server: Server;

test.afterAll(async () => {
  await server?.stop();
  cleanScratch();
});

test('an exported chat has the fields its messages were imported with', async ({ page }) => {
  const st = join(scratch('st-extra-st'), 'default-user');
  seedStFolder(st, { cards: 1, chats: 1, quickReplies: false });
  const first = { memory: 'They met.', bias: 'x' };
  const swipes = [{ model: 'one' }, { model: 'two', custom: { deep: [1, 2.5] } }];
  writeFileSync(
    join(st, 'chats', 'Seed 000', 'first.jsonl'),
    [
      { user_name: 'You', character_name: 'Seed 000', chat_metadata: {} },
      { name: 'You', is_user: true, is_system: false, mes: 'Hello.', extra: first },
      {
        name: 'Seed 000', is_user: false, is_system: false, mes: 'Two.', extra: swipes[1],
        swipes: ['One.', 'Two.'], swipe_id: 1, swipe_info: swipes.map((extra) => ({ extra })),
      },
    ].map((l) => JSON.stringify(l)).join('\n') + '\n',
  );
  const dataDir = scratch('st-extra-data');
  const r = cli(dataDir, ['import-st', st]);
  expect(r.status, r.stderr).toBe(0);
  server = await startServer({ dataDir });

  await page.goto(server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).first().click();
  await page.getByRole('button', { name: 'Chat menu' }).filter({ visible: true }).first().click();
  const download = page.waitForEvent('download');
  await page.getByRole('menuitem', { name: 'Export for SillyTavern (.jsonl)' }).filter({ visible: true }).click();
  const lines = readFileSync(await (await download).path(), 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  expect(lines[1].extra).toEqual(first);
  expect(lines[2].extra).toEqual(swipes[1]);
  expect(lines[2].swipe_info.map((s: any) => s.extra)).toEqual(swipes);
});
