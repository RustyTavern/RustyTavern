// SPDX-License-Identifier: AGPL-3.0-or-later

// Search by meaning says when it is ready (#1140): an empty message and a
// reply that failed part of the way are never prepared, so nobody waits for
// them. The server runs with the stand-in embedder, as in search.spec.ts.

import { expect } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { startFakeModel } from '../fake-model.mjs';

let env: Env;

scenario.beforeEach(async () => {
  env = await seededServer('search-ready', { cards: 1, chats: 0, quickReplies: false }, { env: { RUSTYTAVERN_TEST_EMBEDDER: 'hash' } });
});

scenario.afterEach(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** A chat with a message that has text, one without, and half a reply whose model went away. */
async function chatWithLeftovers() {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const { chat_id: chat } = await env.api.post('/api/chats', { character_id: character });
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'The dragons were sleeping under the old oak tree.' });
  await env.api.post(`/api/chats/${chat}/messages`, { text: '' });
  const model = await startFakeModel({ kind: 'kobold', reply: 'word '.repeat(500), delayMs: 20 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  const last = async () => (await env.api.get(`/api/chats/${chat}`)).messages.at(-1);
  await until('half a reply', async () => (await last()).parts.some((p: any) => p.content.includes('word word')));
  await model.close();
  await until('the reply to fail', async () => (await last()).status === 'error', 30_000);
}

/** Waits until the index has nothing left to read: the message with text is found. */
const prepared = () =>
  until('the message with text to be prepared', async () => {
    const found = await env.api.get('/api/search/messages?mode=meaning&q=dragons+sleeping+under+oaks');
    return found.results.length > 0;
  }, 30_000);

scenario('search by meaning is ready although a message is empty and a reply failed', async ({ page }) => {
  await Given('a chat with an empty message and a reply that failed part of the way', chatWithLeftovers);

  await When('search by meaning is turned on and has prepared the rest', async () => {
    await env.api.setUserSetting('search.meaning', true);
    await prepared();
  });

  await Then('the search page says that all messages are ready', async () => {
    await page.goto(env.server.url);
    await page.getByTitle('Search messages in all chats').click();
    await expect(page.getByText(/^All \d+ messages are ready\.$/)).toBeVisible();
  });
  await And('it shows no progress bar', () => expect(page.getByRole('progressbar', { name: 'Messages prepared' })).toHaveCount(0));
});

scenario('background work lists no message as not ready for an empty one and a failed reply', async () => {
  await Given('a chat with an empty message and a reply that failed part of the way', chatWithLeftovers);
  await And('search by meaning that has prepared the rest', async () => {
    await env.api.setUserSetting('search.meaning', true);
    await prepared();
  });

  const jobs = await When('an administrator reads the background work', () => env.api.get('/api/admin/jobs'));

  await Then('no message is still to be prepared', () => expect(jobs.search_unindexed).toBe(0));
});

/** A complete reply that is not prepared yet, shown again after an alternate reply whose model went away (#1290). */
async function goodReplyAndFailedAlternate() {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const { chat_id: chat } = await env.api.post('/api/chats', { character_id: character });
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'Hello there.' });
  const last = async () => (await env.api.get(`/api/chats/${chat}`)).messages.at(-1);
  const good = await startFakeModel({ kind: 'kobold', reply: 'The dragons were sleeping under the old oak tree.' });
  const first = await env.api.addConnection(good.url);
  await env.api.setUserSetting('connection', first.id ?? first.connection?.id);
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  await until('the reply', async () => {
    const m = await last();
    return m.status === 'complete' && m.parts.some((p: any) => p.content.includes('oak tree'));
  });
  await good.close();

  const failing = await startFakeModel({ kind: 'kobold', reply: 'lighthouse '.repeat(500), delayMs: 20 });
  const second = await env.api.addConnection(failing.url);
  await env.api.setUserSetting('connection', second.id ?? second.connection?.id);
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'swipe' });
  await until('half an alternate reply', async () => (await last()).parts.some((p: any) => p.content.includes('lighthouse lighthouse')));
  await failing.close();
  await until('the alternate reply to fail', async () => (await last()).status === 'error', 30_000);
  const m = await last();
  await env.api.post(`/api/messages/${m.id}/swipe`, { base_rev: m.rev, index: 0 });
  return { chat, reply: m.id };
}

const byMeaning = async (words: string) => (await env.api.get(`/api/search/messages?mode=meaning&q=${words}`)).results;

scenario('a good reply is found by meaning although an alternate reply of it failed', async () => {
  const { reply } = await Given('a complete reply that is shown again after an alternate reply failed', goodReplyAndFailedAlternate);

  await When('search by meaning is turned on', () => env.api.setUserSetting('search.meaning', true));

  await Then('the complete reply is found', () =>
    until('the complete reply to be found', async () =>
      (await byMeaning('dragons+sleeping+under+oaks')).some((h: any) => h.message_id === reply && h.swipe_index === 0), 30_000));
  await And('the failed one is not', async () => {
    const found = await byMeaning('lighthouse');
    expect(found.filter((h: any) => h.message_id === reply && h.swipe_index === 1)).toEqual([]);
  });
});

scenario('the progress counts a good reply and not the alternate reply that failed', async () => {
  const { chat } = await Given('a complete reply that is shown again after an alternate reply failed', goodReplyAndFailedAlternate);
  await When('search by meaning is turned on and has prepared the rest', async () => {
    await env.api.setUserSetting('search.meaning', true);
    await until('messages to be prepared', async () => {
      const status = await env.api.get('/api/search/status');
      return status.indexed > 0 && status.indexed === status.total;
    }, 30_000);
  });

  await Then('all complete texts are ready, and no other', async () => {
    // Of the reply only one of two counts; the other messages have all theirs.
    const { messages } = await env.api.get(`/api/chats/${chat}`);
    const texts = messages.reduce((n: number, m: any) => n + (m.status === 'error' ? 1 : m.swipe_count), 0);
    const status = await env.api.get('/api/search/status');
    expect([status.indexed, status.total]).toEqual([texts, texts]);
  });
  await And('an administrator is told of none to prepare', async () => expect((await env.api.get('/api/admin/jobs')).search_unindexed).toBe(0));
});
