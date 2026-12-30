// SPDX-License-Identifier: AGPL-3.0-or-later

// Files sent from the Servo desktop window (#1126). The window runs
// crates/rt-servo-host/src/upload.js in every page, because Servo panics when
// a request body is a picked file. This runs that script the way the window
// does and checks that the page's own uploads still work with it. The panic
// itself is covered by crates/rt-servo-host/tests/upload.rs.

import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { cardPng } from '../lib/seed.ts';
import { openSettings } from '../lib/settings.ts';

const UPLOAD = readFileSync(new URL('../../crates/rt-servo-host/src/upload.js', import.meta.url), 'utf8');

/** Stands in for Servo: a file that is still a file here would freeze it. */
const REFUSE_FILES = `{
  const real = window.fetch;
  window.fetch = (input, init) => {
    if (init?.body instanceof Blob) throw new Error('a file reached fetch');
    return real.call(window, input, init);
  };
}`;

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('servo-upload', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test.beforeEach(async ({ page }) => {
  // One script, because the order of several is not defined.
  await page.addInitScript(`${REFUSE_FILES}\n${UPLOAD}`);
});

test('a preset file imports', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Presets');
  await page.getByTestId('preset-file').setInputFiles({
    name: 'Servo pick.json',
    mimeType: 'application/json',
    buffer: Buffer.from(JSON.stringify({ chat_completion_source: 'openai', temperature: 0.7, prompts: [], prompt_order: [] })),
  });
  await expect(page.getByText('Servo pick').first()).toBeVisible();
});

test('an image picked in a chat is attached with its type', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').first().click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  const sent = page.waitForRequest((r) => r.url().endsWith('/api/attachments'));
  await page.locator('.chat input[type=file]').first().setInputFiles({
    name: 'pic.png',
    mimeType: 'image/png',
    buffer: cardPng({ name: 'Pic', imageSeed: 1, size: 32 }),
  });
  expect((await sent).headers()['content-type']).toBe('image/png');
  await expect(page.locator('.attached img')).toHaveCount(1);
});
