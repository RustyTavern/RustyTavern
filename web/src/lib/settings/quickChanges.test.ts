// SPDX-License-Identifier: AGPL-3.0-or-later
// A setting changed again before the first change is answered (#921): the
// saves go out one after the other, each from the revision the last one made.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, http } from '../api/http';
import type { Entry, SetSettings } from '../api/types';
import { app } from '../app.svelte';
import { chatState, forgetChat } from '../chat/chat.svelte';
import { outbox } from '../sync/outbox';

const KEY = 'k';

/** What the server holds, and the saves it has not answered, oldest first. */
let server: Record<string, Entry>;
let waiting: { change: SetSettings['changes'][number]; settle: () => void }[];
let bases: number[];

const tick = () => new Promise((r) => setTimeout(r));

beforeEach(() => {
  server = {};
  waiting = [];
  bases = [];
  app.toasts = [];
  app.userSettings = {};
  vi.spyOn(outbox, 'send').mockImplementation(((_: string, op: { body: SetSettings }) =>
    new Promise((done, fail) => {
      const change = op.body.changes[0]!;
      bases.push(change.base_rev);
      const settle = () => {
        if (change.value === 'bad') return fail(new ApiError(400, { error: 'bad_request', message: 'no', outcome: 'not_applied' }));
        if (change.base_rev !== (server[KEY]?.rev ?? 0)) return fail(new ApiError(409, { error: 'conflict', message: 'stale revision', outcome: 'not_applied' }));
        const rev = change.value === null ? 0 : change.base_rev + 1;
        if (change.value === null) delete server[KEY];
        else server[KEY] = { value: change.value, rev } as Entry;
        done({ revs: [rev] });
      };
      waiting.push({ change, settle });
    })) as never);
  vi.spyOn(http, 'get').mockImplementation((() => Promise.resolve({ entries: { ...server } })) as never);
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
    entries: () => app.userSettings,
  },
  {
    name: "a chat's settings",
    scope: 'chat:1',
    save: (value: unknown): Promise<unknown> => chatState(1).setSetting(KEY, value).then(() => true, () => false),
    entries: () => chatState(1).settings,
  },
];

describe.each(views)('$name', ({ scope, save, entries }) => {
  const hear = (value: unknown, rev: number) =>
    (app as unknown as { onEvent(e: unknown): void }).onEvent({ kind: 'setting', payload: { scope, key: KEY, value, rev } });
  const answer = async () => {
    waiting.shift()!.settle();
    await tick();
  };
  const elsewhere = (value: unknown) => {
    const rev = (server[KEY]?.rev ?? 0) + 1;
    server[KEY] = { value, rev } as Entry;
    return rev;
  };

  beforeEach(() => void entries());

  it('keep the last of three quick changes', async () => {
    const saves = [save(1), save(2), save(3)];
    await tick();
    expect(bases).toEqual([0]);
    for (let i = 0; i < 3; i++) await answer();
    expect(await Promise.all(saves)).toEqual([true, true, true]);
    expect(bases).toEqual([0, 1, 2]);
    expect(server[KEY]).toEqual({ value: 3, rev: 3 });
    expect(entries()[KEY]).toEqual({ value: 3, rev: 3 });
  });

  it('show the newest pick while the ones before it are answered, also by event', async () => {
    void save(1);
    void save(2);
    await answer();
    expect(entries()[KEY]).toEqual({ value: 2, rev: 1 });
    void save(null);
    hear(2, 2);
    expect(entries()).toEqual({});
    await answer();
    expect(entries()).toEqual({});
    void save(4);
    await answer();
    await answer();
    expect(entries()[KEY]).toEqual({ value: 4, rev: 1 });
    expect(server[KEY]).toEqual({ value: 4, rev: 1 });
  });

  it('keep later picks when the events of saves come after their answers', async () => {
    void save(901);
    void save(902);
    void save(903);
    await answer();
    hear(901, 1);
    expect(entries()[KEY]).toEqual({ value: 903, rev: 1 });
    // Only the last save is left, on its way: the event of the one before it.
    await answer();
    hear(902, 2);
    expect(entries()[KEY]).toEqual({ value: 903, rev: 2 });
    void save(904);
    await answer();
    await answer();
    hear(903, 3);
    expect(entries()[KEY]).toEqual({ value: 904, rev: 4 });
    hear(904, 4);
    expect(entries()[KEY]).toEqual({ value: 904, rev: 4 });
  });

  it('keep the last save when all events come after all answers', async () => {
    const saves = [save(1), save(null), save(2)];
    for (let i = 0; i < 3; i++) await answer();
    await Promise.all(saves);
    for (const [value, rev] of [[1, 1], [null, 0]] as const) {
      hear(value, rev);
      expect(entries()[KEY]).toEqual({ value: 2, rev: 1 });
    }
    hear(2, 1);
    expect(entries()[KEY]).toEqual({ value: 2, rev: 1 });
    // All heard: a change from elsewhere with an old value is taken as it is.
    hear(1, 1);
    expect(entries()[KEY]).toEqual({ value: 1, rev: 1 });
  });

  it('go on from a removal', async () => {
    hear(1, elsewhere(1));
    const saves = [save(null), save(2)];
    await answer();
    await answer();
    expect(await Promise.all(saves)).toEqual([true, true]);
    expect(entries()[KEY]).toEqual({ value: 2, rev: 1 });
  });

  it('refuse a waiting change when another tab saved first', async () => {
    const saves = [save(1), save(2)];
    await answer();
    elsewhere('theirs');
    await answer();
    expect(await Promise.all(saves)).toEqual([true, false]);
    expect(server[KEY]!.value).toBe('theirs');
    expect(entries()[KEY]).toEqual({ value: 'theirs', rev: 2 });
  });

  it('refuse it too when that change was heard before the first answer', async () => {
    const saves = [save(1), save(2)];
    const [first] = waiting.splice(0);
    first!.settle();
    hear(1, 1);
    hear('theirs', elsewhere('theirs'));
    await tick();
    await answer();
    expect(await Promise.all(saves)).toEqual([true, false]);
    expect(entries()[KEY]).toEqual({ value: 'theirs', rev: 2 });
  });

  it('save over a change from another tab that was on screen', async () => {
    const first = save(1);
    waiting.shift()!.settle();
    hear(1, 1);
    hear('theirs', elsewhere('theirs'));
    const second = save(2);
    await tick();
    await answer();
    expect(await Promise.all([first, second])).toEqual([true, true]);
    expect(server[KEY]).toEqual({ value: 2, rev: 3 });
  });

  it('show what is stored when a later change is refused, and still save the next', async () => {
    const saves = [save(1), save('bad')];
    await answer();
    await answer();
    expect(await Promise.all(saves)).toEqual([true, false]);
    expect(entries()[KEY]).toEqual({ value: 1, rev: 1 });

    const more = [save('bad'), save(2)];
    await answer();
    await answer();
    expect(await Promise.all(more)).toEqual([false, true]);
    expect(entries()[KEY]).toEqual({ value: 2, rev: 2 });
  });
});
