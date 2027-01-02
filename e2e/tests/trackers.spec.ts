// SPDX-License-Identifier: AGPL-3.0-or-later

// Trackers (MEM-09, #94) over the API, against a real server and a fake
// model: turn one on, reply, read the state, edit it and check the prompt;
// an answer that does not fit; an exported and imported chat; alternate
// replies, a branch and a restart.
// The panel has its own tests (#855).

import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { Api } from '../lib/api.ts';
import { seedStFolder } from '../lib/seed.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, cli, scratch, startServer, until } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;
let stats: any;

const answer = (health: number) => JSON.stringify({ Stats: { Characters: { Mira: { Health: health } } } });

test.beforeAll(async () => {
  env = await seededServer('trackers', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const template = (await env.api.get<any[]>('/api/trackers/templates')).find((t) => t.key === 'stats');
  stats = await env.api.post('/api/trackers', { name: template.name, fields: template.fields });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const view = (chat: number) => env.api.get<any>(`/api/chats/${chat}/trackers`);
const prompt = async (chat: number) => (await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' })).prompt as string;

async function trackedChat() {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  expect((await view(chat)).trackers[0].on).toBe(false);
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/turn`, { on: true, base_rev: 0 });
  return chat;
}

/** Has the model reply, and waits until its health in the state is `health`. */
async function reply(chat: number, kind: string, health: number) {
  model.setReplies(['Ouch.', answer(health)]);
  const job = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind });
  return until(`health ${health}`, async () => {
    const v = await view(chat);
    const state = v.trackers[0].state;
    return state?.message_id === job.message_id && shown(state) === health && !v.update && state;
  });
}

const who = () => String(stats.fields[0].id);
const what = () => String(stats.fields[0].fields.find((f: any) => f.name === 'Health').id);
const shown = (state: any) => state?.values[who()]?.Mira?.[what()];

test('turn one on, reply, read the state, edit it and check the prompt', async () => {
  const chat = await trackedChat();
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'I trip you.' });
  const state = await reply(chat, 'new', 60);
  expect(state.edited).toBe(false);
  expect(await prompt(chat)).toContain('Mira: Health: 60');

  const path = `/api/chats/${chat}/trackers/${stats.id}/state`;
  const seen = { id: state.id, rev: state.rev };
  const edited = await env.api.post<any>(path, { seen, values: { [who()]: { Mira: { [what()]: 75 } } } });
  expect(shown(edited)).toBe(75);
  expect(await prompt(chat)).toContain('Mira: Health: 75');
  const old = await env.api.raw('POST', path, { op_id: 'e2e-tracker-stale', seen, values: { [who()]: null } });
  expect(old.status).toBe(409);
  expect(shown((await old.json()).current)).toBe(75);
});

test('an answer that does not fit keeps the last state and can be tried again', async () => {
  const chat = await trackedChat();
  await reply(chat, 'new', 50);
  model.setReplies(['Hm.', 'Let me think about that.']);
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  const failed = await until('the update failed', async () => {
    const v = await view(chat);
    return v.update?.generation.status === 'error' && v;
  });
  expect(failed.update.generation.error).toContain('Stats');
  expect(shown(failed.trackers[0].state)).toBe(50);
  model.setReplies([answer(45)]);
  await env.api.post(`/api/chats/${chat}/trackers/update`, {});
  await until('it worked this time', async () => shown((await view(chat)).trackers[0].state) === 45);
  expect((await view(chat)).update).toBeNull();
});

/** Exports the chat, imports the file into a new server and turns its tracker on there. */
async function imported(chat: number, name: string) {
  const file = await (await env.api.raw('GET', `/api/chats/${chat}/export?format=st-jsonl`)).text();
  const st = join(scratch(`${name}-st`), 'default-user');
  seedStFolder(st, { cards: 1, chats: 1, quickReplies: false });
  writeFileSync(join(st, 'chats', 'Seed 000', 'first.jsonl'), file);
  const dataDir = scratch(name);
  const r = cli(dataDir, ['import-st', st]);
  expect(r.status, r.stderr).toBe(0);
  const server = await startServer({ dataDir });
  try {
    const api = new Api(server.url);
    const conn = await api.addConnection(model.url);
    await api.setUserSetting('connection', conn.id ?? conn.connection?.id);
    const copy = (await api.get<any>('/api/chats/index')).chats[0].id as number;
    const tracked = async () => (await api.get<any>(`/api/chats/${copy}/trackers`)).trackers[0];
    const { tracker } = await tracked();
    await api.post(`/api/chats/${copy}/trackers/${tracker.id}/turn`, { on: true, base_rev: 0 });
    return { server, api, copy, tracked };
  } catch (e) {
    await server.stop();
    throw e;
  }
}

async function rewrite(api: Api, id: number, text: string) {
  const message = await api.get<any>(`/api/messages/${id}`);
  await api.post(`/api/messages/${id}/edit`, { base_rev: message.rev, text });
}

test('an imported chat reads a message again that was edited after its update', async () => {
  const chat = await trackedChat();
  const state = await reply(chat, 'new', 60);
  await rewrite(env.api, state.message_id, 'A narrow miss.');
  const { server, api, copy, tracked } = await imported(chat, 'trackers-import');
  try {
    expect(shown((await tracked()).state)).toBe(60);
    model.setReplies([answer(95)]);
    await api.post(`/api/chats/${copy}/trackers/update`, {});
    await until('the message was read again', async () => shown((await tracked()).state) === 95);
  } finally {
    await server.stop();
  }
});

test('values changed by hand stay when a message is edited in an imported chat', async () => {
  const chat = await trackedChat();
  const state = await reply(chat, 'new', 60);
  const seen = { id: state.id, rev: state.rev };
  const values = { [who()]: { Ash: { [what()]: 7 } } };
  await env.api.post(`/api/chats/${chat}/trackers/${stats.id}/state`, { seen, values });
  const { server, api, copy, tracked } = await imported(chat, 'trackers-by-hand');
  try {
    const { state: before } = await tracked();
    expect(shown(before)).toBe(60);
    expect(before.values[who()].Ash[what()]).toBe(7);
    await rewrite(api, before.message_id, 'A narrow miss.');
    model.setReplies([answer(95)]);
    await api.post(`/api/chats/${copy}/trackers/update`, {});
    const after = await until('the message was read again', async () => {
      const { state: now } = await tracked();
      return shown(now) === 95 && now;
    });
    expect(after.values[who()].Ash?.[what()]).toBe(7);
  } finally {
    await server.stop();
  }
});

scenario('an imported chat keeps tracker values outside a range that was made narrower', async () => {
  const chat = await Given('a tracker where Mira has Health 90 and Bo has Health 5', async () => {
    const tracker = await env.api.post<any>('/api/trackers', { name: 'Wounds', fields: stats.fields.map((f: any) => ({ ...f, id: 0 })) });
    const id = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
    await env.api.post(`/api/chats/${id}/trackers/${tracker.id}/turn`, { on: true, base_rev: 0 });
    const values = { Mira: { Health: 90 }, Bo: { Health: 5 } };
    model.setReplies(['Ouch.', JSON.stringify({ Wounds: { Characters: values } })]);
    await env.api.post(`/api/chats/${id}/generate`, { kind: 'new' });
    await until('the update ended', async () => {
      const v = await view(id);
      return !v.update && v.trackers.find((t: any) => t.tracker.id === tracker.id).state;
    });
    return { id, tracker };
  });
  await And('a range that then became 0 to 50', async () => {
    const { tracker } = chat;
    const fields = tracker.fields.map((f: any) => ({
      ...f,
      fields: f.fields?.map((of: any) => (of.name === 'Health' ? { ...of, max: 50 } : of)),
    }));
    await env.api.post(`/api/trackers/${tracker.id}/update`, { base_rev: tracker.rev, fields });
  });

  const copy = await When('the chat is exported and imported', () => imported(chat.id, 'trackers-narrowed'));

  try {
    await Then('the imported chat shows both values', async () => {
      const { tracker, state } = await copy.tracked();
      const [field] = tracker.fields;
      const health = field.fields.find((f: any) => f.name === 'Health');
      expect(health.max).toBe(50);
      const of = (name: string) => state?.values[field.id]?.[name]?.[health.id];
      expect({ Mira: of('Mira'), Bo: of('Bo') }).toEqual({ Mira: 90, Bo: 5 });
    });
  } finally {
    await copy.server.stop();
  }
});

test('alternate replies and a restart', async () => {
  const chat = await trackedChat();
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'Careful.' });
  const first = await reply(chat, 'new', 90);
  const second = await reply(chat, 'swipe', 10);
  expect(second.swipe_index).toBe(1);
  const message = await env.api.get<any>(`/api/messages/${first.message_id}`);
  await env.api.post(`/api/messages/${first.message_id}/swipe`, { base_rev: message.rev, index: 0 });
  expect(shown((await view(chat)).trackers[0].state)).toBe(90);

  await env.server.stop('SIGKILL');
  env.server = await startServer({ dataDir: env.dataDir, port: env.server.port });
  expect(shown((await view(chat)).trackers[0].state)).toBe(90);
  expect(await prompt(chat)).toContain('Mira: Health: 90');
});
