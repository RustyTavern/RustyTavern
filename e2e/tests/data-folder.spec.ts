// SPDX-License-Identifier: AGPL-3.0-or-later

// Where the library is when nobody names a data folder (#1311). The rules
// with many cases are in crates/rt-server/tests/data_folder.rs.

import { existsSync, mkdirSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { seedStFolder } from '../lib/seed.ts';
import { cleanScratch, cli, type Place, scratch, type Server, startServer } from '../lib/server.ts';

let server: Server | undefined;

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
  cleanScratch();
});

/** A home folder, two folders to start from, and a SillyTavern folder with one chat. */
function computer() {
  const root = scratch('data-folder');
  const at = (name: string) => {
    mkdirSync(join(root, name));
    return join(root, name);
  };
  const home = at('home');
  const env = { HOME: home, USERPROFILE: home, LOCALAPPDATA: join(home, 'local'), XDG_DATA_HOME: join(home, 'share') };
  const st = join(root, 'default-user');
  seedStFolder(st, { cards: 1, chats: 1 });
  return { home, st, a: at('a'), b: at('b'), from: (cwd: string): Place => ({ cwd, env }) };
}

function importChat(dataDir: string | undefined, st: string, place: Place) {
  const r = cli(dataDir, ['import-st', st], undefined, place);
  expect(r.status, r.stderr).toBe(0);
}

scenario('chats are still there when RustyTavern is started from another folder', async ({ page }) => {
  const pc = await Given('a chat imported while in one folder', () => {
    const pc = computer();
    importChat(undefined, pc.st, pc.from(pc.a));
    return pc;
  });

  await When('RustyTavern is started from another folder', async () => {
    server = await startServer(pc.from(pc.b));
    await page.goto(server.url);
  });

  await Then('the chat is in the list', () => expect(page.locator('.list .row').filter({ hasText: 'Seed 000' })).toBeVisible());
  await And('neither folder got a data folder', () => {
    expect(readdirSync(pc.a)).toEqual([]);
    expect(readdirSync(pc.b)).toEqual([]);
  });
});

scenario('a library in the data folder next to the start stays in use', async ({ page }) => {
  const pc = await Given('a library in ./data, as earlier versions made it', () => {
    const pc = computer();
    importChat('data', pc.st, pc.from(pc.a));
    expect(existsSync(join(pc.a, 'data', 'rustytavern.db'))).toBe(true);
    return pc;
  });

  await When('RustyTavern is started there without naming a folder', async () => {
    server = await startServer(pc.from(pc.a));
    await page.goto(server.url);
  });

  await Then('the chat is in the list', () => expect(page.locator('.list .row').filter({ hasText: 'Seed 000' })).toBeVisible());
  await And('nothing was made in the home folder', () => expect(readdirSync(pc.home)).toEqual([]));
});
