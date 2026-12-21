// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part A: importing a SillyTavern folder with Quick Reply sets.
// The folder is only read, a second run changes nothing, and no imported
// script runs by itself.

import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { Api } from '../lib/api.ts';
import { scratch, cli, cleanScratch, startServer, type Server } from '../lib/server.ts';
import { seedStFolder, type Seeded } from '../lib/seed.ts';

test.describe.configure({ mode: 'serial' });

/** Every file under `dir` with its size, modified time and content hash. */
function listing(dir: string): string[] {
  const out: string[] = [];
  const walk = (d: string) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else {
        const s = statSync(p);
        out.push(`${p}|${s.size}|${s.mtimeMs}|${createHash('sha256').update(readFileSync(p)).digest('hex')}`);
      }
    }
  };
  walk(dir);
  return out.sort();
}

let st: string;
let seeded: Seeded;
let dataDir: string;
let before: string[];
let first: string;
let second: string;
let server: Server;
let api: Api;

test.beforeAll(async () => {
  st = join(scratch('import-st'), 'default-user');
  seeded = seedStFolder(st, { cards: 4, chats: 2 });
  before = listing(st);
  dataDir = scratch('import-data');
  const r1 = cli(dataDir, ['import-st', st]);
  const r2 = cli(dataDir, ['import-st', st]);
  expect(r1.status, r1.stderr).toBe(0);
  expect(r2.status, r2.stderr).toBe(0);
  first = r1.stdout;
  second = r2.stdout;
  server = await startServer({ dataDir });
  api = new Api(server.url);
});

test.afterAll(async () => {
  await server?.stop();
  cleanScratch();
});

test('the first import reports every quick reply button as new', () => {
  expect(first).toContain(`Characters: ${seeded.cards} new`);
  expect(first).toContain(`Chats: ${seeded.chats} new`);
  // Buttons, not sets: the one set has three.
  expect(first).toMatch(new RegExp(`Quick replies: ${seeded.quickReplyButtons} new, 0 unchanged\\. 2 of the new ones are slash commands`));
  expect(first).not.toMatch(/Skipped|Note, .*QuickReplies/);
});

test('a second import changes nothing', () => {
  expect(second).toContain(`Characters: 0 new, 0 updated, ${seeded.cards} unchanged`);
  expect(second).toMatch(new RegExp(`Quick replies: 0 new, ${seeded.quickReplyButtons} unchanged\\.`));
});

test('the SillyTavern folder is unchanged, byte for byte', () => {
  expect(listing(st)).toEqual(before);
});

test('quick replies show in a chat; nothing ran during the import or on page load', async ({ page }) => {
  const count = async () => (await api.get<any[]>('/api/chats')).reduce((n, c) => n + c.message_count, 0);
  expect(await count()).toBe(seeded.messages);

  await page.goto(server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Wave', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Go on', exact: true })).toBeVisible();
  // Give anything set to run on start, on chat change or on load the
  // chance to do it.
  await page.waitForTimeout(1000);
  expect(await count()).toBe(seeded.messages);
});

test('pressing the script button that needs STscript runs nothing', async ({ page }) => {
  const count = async () => (await api.get<any[]>('/api/chats')).reduce((n, c) => n + c.message_count, 0);
  await page.goto(server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const dice = page.getByRole('button', { name: /Dice/ });
  // The button may be hidden instead of shown as not runnable (#347).
  if (await dice.count()) {
    await dice.first().click();
    await page.waitForTimeout(500);
  }
  expect(await count()).toBe(seeded.messages);
  await expect(page.getByRole('textbox', { name: 'Message' })).toHaveValue('');
});

test('pressing a plain text button sends its text as written', async ({ page }) => {
  await page.goto(server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await page.getByRole('button', { name: 'Wave', exact: true }).click();
  // Markdown shows the asterisks as emphasis. Once on screen (#366).
  await expect(page.getByText('waves from the doorway', { exact: true })).toHaveCount(1);
  // The text shows as pending before the server has stored it, so wait for the write.
  const chats = await api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  await expect.poll(async () => JSON.stringify(await api.get(`/api/chats/${chat.id}`))).toContain('*waves from the doorway*');
});
