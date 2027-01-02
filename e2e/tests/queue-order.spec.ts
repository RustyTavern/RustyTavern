// SPDX-License-Identifier: AGPL-3.0-or-later

// The order of the queue while a reply starts (#714). The server calls such a
// reply `queued` until its prompt is built and its model is loaded.

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { enable, install, serverGuest, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, until } from '../lib/server.ts';

let env: Env;
let chats: { id: number; rev: number }[];
const NAMES = ['Alpha', 'Bravo', 'Charlie'];
const models: FakeModel[] = [];

test.beforeAll(async () => {
  env = await seededServer('queue-order', { cards: 3, chats: 3, quickReplies: false });
  chats = await env.api.get('/api/chats');
  expect(chats).toHaveLength(3);
  for (const [i, c] of chats.entries()) await env.api.post(`/api/chats/${c.id}/rename`, { title: NAMES[i], base_rev: c.rev });
});

test.afterAll(async () => {
  await env?.server.stop();
  for (const m of models) await m.close();
  cleanScratch();
});

/** A connection to a fake model of its own, so no scenario waits for another. */
async function connection(options: Parameters<typeof startFakeModel>[0], extra: Record<string, unknown> = {}) {
  const model = await startFakeModel(options);
  models.push(model);
  const { id } = await env.api.addConnection(model.url, extra);
  return { model, id: id as number };
}

/** Asks for a reply in every chat, in order; the ids of the jobs. */
async function replies(connection_id: number): Promise<number[]> {
  const ids: number[] = [];
  for (const c of chats) ids.push((await env.api.post(`/api/chats/${c.id}/generate`, { kind: 'new', connection_id })).id);
  return ids;
}

const jobs = () => env.api.get<{ id: number; starting: boolean }[]>('/api/generations');
const listed = async () => (await jobs()).map((g) => g.id);
const allDone = () => until('the replies to end', async () => (await jobs()).length === 0, 60_000);

scenario('a reply that is being prepared stays before a job moved to the front', async () => {
  const { model, id } = await Given('a model', () => connection({ reply: 'Aye.' }));
  await And('an extension that holds every prompt up for 3 seconds', async () => {
    await install(env.api, serverGuest('slow', { name: 'Slow', permissions: ['storage', 'hook:before-prompt'] }));
    await enable(env.api, 'slow');
    await env.api.post('/api/ext/slow/state', { key: 'before-prompt', value: { do: 'loop' }, base_rev: 0 });
  });
  const [a, b, c] = await And('a reply being prepared in one chat, and two that wait', async () => {
    const ids = await replies(id);
    // Until the queue has picked it up, a move really goes first.
    await until('the first to start', async () => (await jobs())[0]?.starting === true);
    return ids;
  });

  const order = await When('the last one is moved to the front', async () => {
    await env.api.post(`/api/generations/${c}/move`);
    return listed();
  });

  await Then('the list starts with the one being prepared', () => expect(order).toEqual([a, c, b]));
  await And('they run in that order', async () => {
    await allDone();
    expect(model.requests.map((r: any) => r.genkey)).toEqual([a, c, b].map((n) => `rustytavern-${n}`));
    await uninstall(env.api, 'slow');
  });
});

scenario('the Queue page keeps a reply whose model loads before a job moved to the front', async ({ page }) => {
  const files = [
    { file: 'small.gguf', model: 'small', context: 8192 },
    { file: 'big.gguf', model: 'big', context: 8192 },
  ];
  const { id } = await Given('a model that takes longer to load than this test needs', () =>
    connection({ reply: 'Aye.', admin: { files, loadMs: 20_000 } }, { model: 'big.gguf' }));
  await And('a reply that loads it in one chat, and two that wait', () => replies(id));
  const rows = page.locator('.queue li');
  await And('the Queue page', async () => {
    await openQueue(page);
    await expect(rows).toHaveCount(3);
    await expect(rows.first()).toContainText('Loading model big.gguf');
  });

  await When('"Next" is pressed on the last one', () => rows.nth(2).getByRole('button', { name: 'Next', exact: true }).click());

  await Then('the page lists the one that loads, the moved one and the other', () =>
    expect(rows).toContainText(['Alpha', 'Charlie', 'Bravo']));
  await And('the first still loads and has no button to move it', async () => {
    await expect(rows.first()).toContainText('Loading model big.gguf');
    await expect(rows.first().getByRole('button', { name: 'Next', exact: true })).toHaveCount(0);
  });
  for (const g of (await jobs()).reverse()) await env.api.post(`/api/generations/${g.id}/cancel`);
  await allDone();
});

async function openQueue(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: /^Queue/ }).first().click();
}
