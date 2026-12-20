// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part C: the JSONL destination, pointed at a scratch folder from
// the Settings page. Status counts must match the files on disk, a new
// message must reach its chat's file, and a folder change or an off and on
// writes every chat again.

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, scratch, until } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let folder: string;

function jsonlFiles(dir: string): string[] {
  const out: string[] = [];
  const walk = (d: string) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.name.endsWith('.jsonl')) out.push(p);
    }
  };
  walk(dir);
  return out.sort();
}

const status = () => env.api.get<{ enabled: boolean; folder: string | null; written: number; total: number }>('/api/jsonl/status');

async function caughtUp(dir: string, total: number) {
  return until(`all ${total} chats to be written to ${dir}`, async () => {
    const s = await status();
    return s.folder === dir && s.written === total && jsonlFiles(dir).length === total ? s : null;
  }, 30_000);
}

test.beforeAll(async () => {
  env = await seededServer('jsonl', { cards: 4, chats: 4, quickReplies: false });
  folder = scratch('jsonl-out');
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('turned on, then given a folder in Settings: every chat is written there and the counts match the files', async ({ page }) => {
  // The runbook's order: tick the box first, then paste the folder.
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('checkbox', { name: /Also save my chats as SillyTavern/ }).check();
  await expect(page.getByText(/chats written/)).toBeVisible();
  const box = page.getByRole('textbox', { name: 'Folder for chat files' });
  await box.fill(folder);
  await page.getByRole('button', { name: 'Save folder' }).click();

  const s = await caughtUp(folder, env.seeded.chats);
  expect(s.enabled).toBe(true);
  await expect(page.getByText(`Writing to ${folder}`)).toBeVisible();
  await expect(page.getByText(`${s.total} of ${s.total} chats written`)).toBeVisible();
});

test("a new message reaches its chat's file", async () => {
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  const file = jsonlFiles(folder).find((f) => f.includes('Seed 000'))!;
  expect(file).toBeTruthy();
  const lines = readFileSync(file, 'utf8').trim().split('\n').length;
  const mtime = statSync(file).mtimeMs;

  await env.api.post(`/api/chats/${chat.id}/messages`, { text: 'A line written by the e2e test.' });
  await until('the chat file to gain a line', () => readFileSync(file, 'utf8').trim().split('\n').length === lines + 1, 15_000);
  expect(statSync(file).mtimeMs).toBeGreaterThan(mtime);
  expect(readFileSync(file, 'utf8')).toContain('A line written by the e2e test.');
});

test('changing the folder writes every chat again in the new place', async () => {
  const second = scratch('jsonl-out2');
  await env.api.setUserSetting('chats.jsonl_folder', second);
  await caughtUp(second, env.seeded.chats);
});

test('turning it off and on writes every chat again', async () => {
  const s = await status();
  const dir = s.folder!;
  for (const f of jsonlFiles(dir)) {
    // Removing the files proves they are written again, not just counted.
    (await import('node:fs')).rmSync(f);
  }
  await env.api.setUserSetting('chats.jsonl', null);
  expect((await status()).enabled).toBe(false);
  await env.api.setUserSetting('chats.jsonl', true);
  await caughtUp(dir, env.seeded.chats);
});
