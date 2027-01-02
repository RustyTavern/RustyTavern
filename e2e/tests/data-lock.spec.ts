// SPDX-License-Identifier: AGPL-3.0-or-later

// One server per data folder (#1321). The other cases, such as a crash and a
// quick restart, are in crates/rt-server/tests/data_lock.rs.

import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, cli, startServer, until } from '../lib/server.ts';

// Long enough for a second server to start and give up meanwhile.
const REPLY = Array.from({ length: 60 }, (_, i) => `word${i + 1}`).join(' ');

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('data-lock', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: REPLY, delayMs: 250 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

scenario('a second server on the same data folder stops and the running reply is finished', async ({ page }) => {
  const reply = page.locator('article.msg').last();
  await Given('a reply that is being written', async () => {
    const character = (await env.api.get('/api/characters')).characters[0].id;
    await env.api.post('/api/chats', { character_id: character });
    await page.goto(env.server.url);
    await page.locator('.list .row').first().click();
    const box = page.getByRole('textbox', { name: 'Message' });
    await box.fill('Count for me.');
    await box.press('Enter');
    await expect(reply).toContainText('word3');
  });

  const second = await When('a second server is started on that folder and another port', () =>
    startServer({ dataDir: env.dataDir }).then(
      async (s) => {
        await s.stop();
        return 'it ran';
      },
      (e) => String(e),
    ),
  );

  await Then('the reply is finished in full', () => expect(reply).toContainText('word60', { timeout: 30_000 }));
  await And('the second server said which folder is in use and what to do', () => {
    expect(second).toContain(env.dataDir);
    expect(second).toContain('--data-dir');
  });
});

scenario('accounts and imports work from the command line while the server runs', async () => {
  await Given('a running server', () => until('the server', async () => (await env.api.get('/api/characters')).characters));

  const [add, again] = await When('an account is added and a SillyTavern folder is imported', () => [
    cli(env.dataDir, ['user', 'add', 'mira'], 'scratch-pass\n'),
    cli(env.dataDir, ['import-st', env.st]),
  ]);

  await Then('both work', () => {
    expect(add.status, add.stderr).toBe(0);
    expect(again.status, again.stderr).toBe(0);
  });
});
