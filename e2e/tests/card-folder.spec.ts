// SPDX-License-Identifier: AGPL-3.0-or-later

// The PNG folder mirror (LIB-14), turned on from the Settings page: the
// space it needs is shown first, every character gets a card file, and the
// folder follows edits, renames, the trash and a crash.

import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, scratch, startServer, until } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let folder: string;

const files = () => readdirSync(folder).sort();
const characters = async () => (await env.api.get<any>('/api/characters')).characters as { id: number; name: string; rev: number }[];

/** The card's fields, from the `chara` chunk of a PNG file. */
function card(file: string): any {
  const png = readFileSync(join(folder, file));
  for (let at = 8; at < png.length; ) {
    const len = png.readUInt32BE(at);
    const data = png.subarray(at + 8, at + 8 + len);
    if (png.toString('latin1', at + 4, at + 8) === 'tEXt' && data.toString('latin1', 0, 6) === 'chara\0') {
      return JSON.parse(Buffer.from(data.toString('latin1', 6), 'base64').toString('utf8')).data;
    }
    at += 12 + len;
  }
  throw new Error(`${file} has no card in it`);
}

async function edit(name: string, fields: Record<string, unknown>) {
  const c = (await characters()).find((c) => c.name === name)!;
  await env.api.post(`/api/characters/${c.id}/update`, { base_rev: c.rev, fields });
}

test.beforeAll(async () => {
  env = await seededServer('cards', { cards: 3, chats: 1, quickReplies: false });
  folder = scratch('cards-out');
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('ticking the box shows the folder and the space, and Start writing fills it', async ({ page }) => {
  writeFileSync(join(folder, 'Seed 001.png'), 'someone else made this');
  await page.goto(env.server.url);
  await openSettings(page, 'Files and SillyTavern');
  const box = page.getByRole('checkbox', { name: /keep my characters as PNG cards/ });
  await box.check();
  const dialog = page.getByRole('dialog', { name: 'Write card files' });
  await expect(dialog.getByText(/They need \d.* of disk space\./)).toBeVisible();

  // The drop folder is refused, with the reason in the dialog.
  await dialog.getByRole('textbox', { name: 'Folder' }).fill(join(env.dataDir, 'default', 'drop'));
  await dialog.getByRole('button', { name: 'Start writing' }).click();
  await expect(dialog.getByText(/drop folder/)).toBeVisible();

  await dialog.getByRole('textbox', { name: 'Folder' }).fill(folder);
  await expect(dialog.getByText(`3 cards will be written to ${folder}`)).toBeVisible();
  expect(files()).toEqual(['Seed 001.png']);
  await dialog.getByRole('button', { name: 'Start writing' }).click();
  await expect(page.getByText(`Writing to ${folder}.`)).toBeVisible();
  await expect(page.getByText('3 of 3 cards up to date')).toBeVisible({ timeout: 15_000 });
  await expect(box).toBeChecked();
  expect(files()).toEqual(['Seed 000.png', 'Seed 001 (2).png', 'Seed 001.png', 'Seed 002.png']);
  expect(readFileSync(join(folder, 'Seed 001.png'), 'utf8')).toBe('someone else made this');
  expect(card('Seed 001 (2).png').name).toBe('Seed 001');
});

test('an edit, a rename and the trash reach the folder', async () => {
  await edit('Seed 000', { description: 'Edited by the e2e test.' });
  await until('the card file to change', () => card('Seed 000.png').description === 'Edited by the e2e test.', 15_000);
  await edit('Seed 000', { name: 'Renamed' });
  await until('the file to be renamed', () => existsSync(join(folder, 'Renamed.png')) && !existsSync(join(folder, 'Seed 000.png')), 15_000);
  const c = (await characters()).find((c) => c.name === 'Seed 002')!;
  await env.api.post('/api/trash/delete', { kind: 'character', id: c.id, base_rev: c.rev });
  await until('the file to be removed', () => !existsSync(join(folder, 'Seed 002.png')), 15_000);
});

test('a change made just before a crash is written after the restart', async () => {
  await edit('Renamed', { description: 'Saved, then the server was killed.' });
  await env.server.stop('SIGKILL');
  env.server = await startServer({ dataDir: env.dataDir, port: env.server.port });
  await until('the card file to catch up', () => card('Renamed.png').description === 'Saved, then the server was killed.', 15_000);
  expect(files()).toEqual(['Renamed.png', 'Seed 001 (2).png', 'Seed 001.png']);
});
