// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part B: the drop folder. A card dropped in is imported and moved
// to drop/imported/; a card already in the library is matched, not copied.

import { existsSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch, until } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let drop: string;

test.beforeAll(async () => {
  env = await seededServer('drop', { cards: 3, chats: 1, quickReplies: false });
  drop = join(env.dataDir, 'default', 'drop');
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const names = async () => (await env.api.get<any>('/api/characters?limit=500')).characters.map((c: any) => c.name);

test('a card already in the library is matched and moved, not imported twice', async ({ page }) => {
  const before = await names();
  expect(before).toHaveLength(3);
  // The same bytes the importer read.
  writeFileSync(join(drop, 'rt-drop-test.png'), cardPng({ name: 'Seed 000', imageSeed: 1, tags: ['synthetic', 'group-0'] }));
  await until('the dropped file to move to drop/imported', () => existsSync(join(drop, 'imported', 'rt-drop-test.png')), 30_000);
  expect(existsSync(join(drop, 'rt-drop-test.png'))).toBe(false);

  // The file moves before the row leaves "importing", so wait for a settled row.
  const inbox = await until('the inbox to list the dropped card as settled', async () => {
    const j = await env.api.get<any>('/api/inbox');
    return j.items.length && j.items[0].status !== 'importing' ? j : null;
  });
  const seed0 = (await env.api.get<any>('/api/characters')).characters.find((c: any) => c.name === 'Seed 000');
  expect(inbox.items[0]).toMatchObject({ kind: 'drop', status: 'existing', character_id: seed0.id });
  expect(await names()).toHaveLength(3);

  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Inbox', exact: true }).click();
  await expect(page.getByText('Seed 000', { exact: true }).last()).toBeVisible();
  await expect(page.getByText('Already in your library')).toBeVisible();
});

test('a new card dropped in becomes a new character', async () => {
  writeFileSync(join(drop, 'brand-new.png'), cardPng({ name: 'Dropped Newcomer', imageSeed: 99 }));
  await until('the new card to be imported', async () => (await names()).includes('Dropped Newcomer'), 30_000);
  expect(await names()).toHaveLength(4);
  expect(readdirSync(join(drop, 'imported')).sort()).toEqual(['brand-new.png', 'rt-drop-test.png']);
});
