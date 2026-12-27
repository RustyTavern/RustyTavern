// SPDX-License-Identifier: AGPL-3.0-or-later
// The app-wide settings and a chat's own hear of changes made in other tabs
// while an answer is on its way. The answer must not put an older value back (#952).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { http } from '../api/http';
import type { Entry } from '../api/types';
import { app } from '../app.svelte';
import { chatState, forgetChat } from '../chat/chat.svelte';
import { outbox } from '../sync/outbox';

const KEY = 'k';

/** Answers the save, or the load, that is on its way. */
let saved: (rev: number) => void;
let loaded: (entries: Record<string, Entry>) => void;

beforeEach(() => {
  vi.spyOn(outbox, 'send').mockImplementation((() => new Promise((done) => (saved = (rev) => done({ revs: [rev] })))) as never);
  vi.spyOn(http, 'get').mockImplementation((() => new Promise((done) => (loaded = (entries) => done({ entries })))) as never);
  app.userSettings = {};
});

afterEach(() => {
  forgetChat(1);
  vi.restoreAllMocks();
});

const views = [
  {
    name: 'the app-wide settings',
    scope: 'user',
    save: (value: unknown): Promise<unknown> => app.setUserSetting(KEY, value),
    load: () => app.loadSettings(),
    entries: () => app.userSettings,
  },
  {
    name: "a chat's settings",
    scope: 'chat:1',
    save: (value: unknown): Promise<unknown> => chatState(1).setSetting(KEY, value),
    load: () => chatState(1).loadSettings(),
    entries: () => chatState(1).settings,
  },
];

describe.each(views)('$name', ({ scope, save, load, entries }) => {
  const hear = (value: unknown, rev: number) =>
    (app as unknown as { onEvent(e: unknown): void }).onEvent({ kind: 'setting', payload: { scope, key: KEY, value, rev } });

  // The chat has to be open to hear of anything.
  beforeEach(() => void entries());

  it('leave out a value that was cleared elsewhere after the save', async () => {
    const done = save(1);
    hear(1, 1);
    hear(null, 0);
    saved(1);
    await done;
    expect(entries()).toEqual({});
  });

  it('keep a value set elsewhere after the save', async () => {
    const done = save(1);
    hear(1, 1);
    hear(2, 2);
    saved(1);
    await done;
    expect(entries()[KEY]).toEqual({ value: 2, rev: 2 });
  });

  it('keep a value set elsewhere after this tab cleared it', async () => {
    hear(1, 4);
    const done = save(null);
    hear(null, 0);
    hear(2, 1);
    saved(0);
    await done;
    expect(entries()[KEY]).toEqual({ value: 2, rev: 1 });
  });

  it('take an answer that comes before its event', async () => {
    const done = save(1);
    saved(1);
    await done;
    expect(entries()[KEY]).toEqual({ value: 1, rev: 1 });
    const cleared = save(null);
    saved(0);
    await cleared;
    expect(entries()).toEqual({});
  });

  it('keep a change heard while they load', async () => {
    const done = load();
    hear(2, 2);
    loaded({ [KEY]: { value: 1, rev: 1 } });
    await done;
    expect(entries()[KEY]).toEqual({ value: 2, rev: 2 });
  });

  it('leave out a value cleared elsewhere while they load', async () => {
    const done = load();
    hear(null, 0);
    loaded({ [KEY]: { value: 1, rev: 1 } });
    await done;
    expect(entries()).toEqual({});
  });
});
