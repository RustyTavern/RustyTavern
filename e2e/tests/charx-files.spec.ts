// SPDX-License-Identifier: AGPL-3.0-or-later

// Every file of a CHARX card is kept, not only its icon (#807). There is no
// page that shows them yet (#808), so this looks in the data folder.

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { Api } from '../lib/api.ts';
import { charx } from '../lib/charx.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch, scratch, type Server, startServer, until } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('charx-files', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const ICON = 'assets/icon/image/main.png';

/** Files nothing else in the test server holds. */
const filesOf = (name: string): Record<string, Buffer> => ({
  [ICON]: cardPng({ name, imageSeed: name.length }),
  'assets/emotion/image/happy.png': Buffer.from(`${name} is happy`),
  'assets/background/image/inn.png': Buffer.from(`the inn of ${name}`),
  'module.risum': Buffer.from(`\x00the module of ${name}`),
});

/** The files of a card that are not in the image store of this data folder. */
function missing(dataDir: string, files: Record<string, Buffer>): string[] {
  const root = join(dataDir, 'blobs');
  const stored = (readdirSync(root, { recursive: true }) as string[])
    .map((f) => join(root, f))
    .filter((f) => statSync(f).isFile())
    .map((f) => readFileSync(f));
  return Object.keys(files).filter((path) => !stored.some((s) => s.equals(files[path]!)));
}

scenario('importing a CHARX card keeps every file in it', async ({ page }) => {
  const files = filesOf('Mira of the Inn');
  await Given('the character library', async () => {
    await page.goto(env.server.url);
    await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  });
  await When('a CHARX card with four files is imported', async () => {
    await page.locator('input[type=file][accept*=".charx"]').setInputFiles({
      name: 'mira.charx',
      mimeType: 'application/zip',
      buffer: charx('Mira of the Inn', ICON, files),
    });
    await expect(page.getByText('Mira of the Inn').filter({ visible: true }).first()).toBeVisible();
  });
  await Then('the data folder holds all four', () => expect(missing(env.dataDir, files)).toEqual([]));
});

scenario('a copy on another server has every file of a CHARX card', async () => {
  const files = filesOf('Borin');
  const { there, id } = await Given('a character from a CHARX card, and another server', async () => {
    const res = await fetch(`${env.server.url}/api/characters/import?op_id=import-borin-1`, {
      method: 'POST',
      headers: { 'x-rt-csrf': '1' },
      body: new Uint8Array(charx('Borin', ICON, files)),
    });
    expect(res.status).toBe(200);
    const dataDir = scratch('charx-files-to');
    const server: Server = await startServer({ dataDir });
    return { there: { server, dataDir, api: new Api(server.url) }, id: (await res.json()).id as number };
  });
  try {
    await When('the character is copied there as a file', async () => {
      const offer = await env.api.call('POST', '/api/copy/offers', { characters: [id] });
      const file = await fetch(`${env.server.url}/api/copy/offers/${offer.id}/file`);
      const sent = await fetch(`${there.server.url}/api/copy/import?op_id=copy-borin-1`, {
        method: 'POST',
        headers: { 'x-rt-csrf': '1' },
        body: await file.arrayBuffer(),
      });
      expect(sent.status).toBe(200);
      await until('the copy to end', async () => (await there.api.call('GET', '/api/copy/status')).phase === 'done');
    });
    await Then('its data folder holds all four', () => expect(missing(there.dataDir, files)).toEqual([]));
    await And('nothing is reported missing', async () => {
      expect((await there.api.call('GET', '/api/copy/status')).report).toMatchObject({ missing_images: 0, missing_files: 0 });
    });
  } finally {
    await there.server.stop();
  }
});
