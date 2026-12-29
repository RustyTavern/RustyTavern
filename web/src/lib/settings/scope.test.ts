// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, http, NetworkError } from '../api/http';
import type { Entry, Event, SetSettings } from '../api/types';
import { app } from '../app.svelte';
import { unsetting } from './generationFields';
import { ScopeSettings } from './scope.svelte';

const KEY = 'sampler.temperature';
const SCOPE = 'preset:3';

/** Answers the save that is on its way. */
let answer: (rev: number) => void;
/** Sends the page an event, as the server does for every change. */
let hear: (value: unknown, rev: number, key?: string) => void;
let settings: ScopeSettings;
let stop: () => void;

beforeEach(() => {
  vi.spyOn(http, 'post').mockImplementation((() => new Promise((done) => (answer = (rev) => done({ revs: [rev] })))) as never);
  vi.spyOn(app, 'onAnyEvent').mockImplementation((fn) => {
    hear = (value, rev, key = KEY) => fn({ kind: 'setting', payload: { scope: SCOPE, key, value, rev } } as unknown as Event);
    return () => {};
  });
  settings = new ScopeSettings(SCOPE);
  stop = settings.follow();
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
});

const holds = (value: unknown, rev: number) => (settings.entries = { [KEY]: { value, rev } as Entry });

describe('a save whose answer comes after later changes', () => {
  it('leaves out a value that was cleared elsewhere since', async () => {
    const save = settings.set(KEY, 0.2);
    hear(0.2, 1);
    hear(null, 0);
    answer(1);
    expect(await save).toBe(true);
    expect(settings.has(KEY)).toBe(false);
  });

  it('keeps a value set again after that, though its revision is lower', async () => {
    holds(0.1, 4);
    const save = settings.set(KEY, 0.2);
    hear(0.2, 5);
    hear(null, 0);
    hear(0.3, 1);
    answer(5);
    await save;
    expect(settings.entries[KEY]).toEqual({ value: 0.3, rev: 1 });
  });

  it('keeps a value set elsewhere since this tab cleared it', async () => {
    holds(0.1, 4);
    const save = settings.set(KEY, null);
    hear(null, 0);
    hear(0.3, 1);
    answer(0);
    await save;
    expect(settings.entries[KEY]).toEqual({ value: 0.3, rev: 1 });
  });
});

describe('a save whose answer comes first', () => {
  it('shows the value, and follows the changes after it', async () => {
    const save = settings.set(KEY, 0.2);
    hear(0.9, 1, 'sampler.top_p');
    answer(1);
    await save;
    expect(settings.entries[KEY]).toEqual({ value: 0.2, rev: 1 });
    hear(0.2, 1);
    hear(null, 0);
    expect(settings.has(KEY)).toBe(false);
  });

  it('saves again after the setting was cleared', async () => {
    const first = settings.set(KEY, 0.2);
    hear(0.2, 1);
    hear(null, 0);
    answer(1);
    await first;
    const second = settings.set(KEY, 0.4);
    answer(1);
    await second;
    expect(settings.entries[KEY]).toEqual({ value: 0.4, rev: 1 });
  });
});

describe('a page load whose answer comes after changes made elsewhere', () => {
  let loaded: (entries: Record<string, Entry>) => void;
  beforeEach(() => {
    vi.spyOn(http, 'get').mockImplementation((() => new Promise((done) => (loaded = (entries) => done({ scope: SCOPE, entries })))) as never);
  });

  it('shows the change, and the rest of the answer', async () => {
    const load = settings.load();
    hear(2, 2);
    loaded({ [KEY]: { value: 1, rev: 1 }, 'sampler.top_p': { value: 0.9, rev: 1 } });
    await load;
    expect(settings.entries).toEqual({ [KEY]: { value: 2, rev: 2 }, 'sampler.top_p': { value: 0.9, rev: 1 } });
  });

  it('leaves out a value cleared meanwhile', async () => {
    const load = settings.load();
    hear(null, 0);
    loaded({ [KEY]: { value: 1, rev: 1 } });
    await load;
    expect(settings.has(KEY)).toBe(false);
  });

  it('shows a value set again after a clearing, though its revision is lower', async () => {
    const load = settings.load();
    hear(null, 0);
    hear(0.3, 1);
    loaded({ [KEY]: { value: 1, rev: 4 } });
    await load;
    expect(settings.entries[KEY]).toEqual({ value: 0.3, rev: 1 });
  });

  it('keeps an answer that is newer than what was heard', async () => {
    const load = settings.load();
    hear(2, 2);
    loaded({ [KEY]: { value: 3, rev: 3 } });
    await load;
    expect(settings.entries[KEY]).toEqual({ value: 3, rev: 3 });
  });

  it('leaves out a change to the scope it showed before', async () => {
    const load = settings.load('preset:4');
    hear(2, 2);
    loaded({ [KEY]: { value: 7, rev: 1 } });
    await load;
    expect(settings.entries[KEY]).toEqual({ value: 7, rev: 1 });
  });
});

describe('a save that did not get through', () => {
  it.each([
    ['no answer', new NetworkError('offline'), /was not saved/],
    ['a server problem', new ApiError(500, { error: 'internal', message: 'boom', outcome: 'may_have_run' }), /may not be saved/],
  ])('does not promise to send it again after %s', async (_, error, says) => {
    vi.mocked(http.post).mockRejectedValue(error);
    const toast = vi.spyOn(app, 'toast').mockImplementation(() => 0);
    expect(await settings.set(KEY, 0.2)).toBe(false);
    expect(toast).toHaveBeenCalledWith(expect.stringMatching(says), 'error');
  });
});

describe('a save whose answer comes after the view went to another scope', () => {
  const OTHER = { [KEY]: { value: 7, rev: 3 } as Entry };
  let refuse: (e: Error) => void;
  beforeEach(() => {
    vi.spyOn(http, 'get').mockImplementation((async () => ({ scope: 'preset:4', entries: { ...OTHER } })) as never);
  });

  it('leaves a value out of the other scope', async () => {
    const save = settings.set('sampler.top_p', 0.9);
    await settings.load('preset:4');
    answer(1);
    expect(await save).toBe(true);
    expect(settings.entries).toEqual(OTHER);
  });

  it('does not clear the same key of the other scope', async () => {
    holds(0.1, 4);
    const save = settings.set(KEY, null);
    await settings.load('preset:4');
    answer(0);
    await save;
    expect(settings.entries).toEqual(OTHER);
  });

  it('says that it was refused, and does not load the other scope again', async () => {
    vi.mocked(http.post).mockImplementation((() => new Promise((_, no) => (refuse = no))) as never);
    const toast = vi.spyOn(app, 'toast').mockImplementation(() => 0);
    const save = settings.save({ [KEY]: 0.2 });
    await settings.load('preset:4');
    refuse(new ApiError(409, { error: 'conflict', message: 'stale', outcome: 'not_applied' }));
    expect(await save).toBe('conflict');
    expect(toast).toHaveBeenCalledWith(expect.stringMatching(/changed somewhere else/), 'info');
    expect(http.get).toHaveBeenCalledTimes(1);
    expect(settings.entries).toEqual(OTHER);
  });

  it('brings the app-wide settings up to date when it saved those', async () => {
    const load = vi.spyOn(app, 'loadSettings').mockResolvedValue(undefined);
    settings.scope = 'user';
    const save = settings.set(KEY, 0.2);
    await settings.load('preset:4');
    answer(1);
    await save;
    expect(load).toHaveBeenCalledTimes(1);
  });
});

describe('quick resets of values in one older object', () => {
  const OLD = 'samplers';
  /** What the server holds, and the saves it has not answered, oldest first. */
  let server: Record<string, Entry>;
  let waiting: (() => void)[];
  let toast: ReturnType<typeof vi.spyOn>;

  const store = (key: string, value: unknown) => {
    if (value === null) delete server[key];
    else server[key] = { value, rev: (server[key]?.rev ?? 0) + 1 } as Entry;
    return server[key]?.rev ?? 0;
  };
  const elsewhere = (value: unknown) => hear(value, store(OLD, value), OLD);
  const reset = (name: string) => settings.rework((entries) => unsetting(entries, `sampler.${name}`));
  const tick = () => new Promise((r) => setTimeout(r));
  const answerNext = async () => {
    await tick();
    waiting.shift()!();
    await tick();
  };

  beforeEach(() => {
    server = { [OLD]: { value: { temperature: 0.9, min_p: 0.1, top_p: 0.8 }, rev: 1 } as Entry };
    settings.entries = { ...server };
    waiting = [];
    toast = vi.spyOn(app, 'toast').mockImplementation(() => 0);
    vi.spyOn(http, 'get').mockImplementation((async () => ({ scope: SCOPE, entries: { ...server } })) as never);
    vi.mocked(http.post).mockImplementation(((_: string, { changes }: SetSettings) =>
      new Promise((done, refuse) =>
        waiting.push(() => {
          if (changes.some((c) => c.base_rev !== (server[c.key]?.rev ?? 0))) refuse(new ApiError(409, { error: 'conflict', message: 'stale', outcome: 'not_applied' }));
          else done({ revs: changes.map((c) => store(c.key, c.value)) });
        }),
      )) as never);
  });

  it('takes out each one, and the object with the last', async () => {
    const saves = [reset('temperature'), reset('min_p'), reset('top_p')];
    await tick();
    expect(waiting).toHaveLength(1);
    await answerNext();
    expect(server[OLD]!.value).toEqual({ min_p: 0.1, top_p: 0.8 });
    await answerNext();
    expect(server[OLD]!.value).toEqual({ top_p: 0.8 });
    await answerNext();
    expect((await Promise.all(saves)).every(Array.isArray)).toBe(true);
    expect(server).toEqual({});
    expect(settings.entries).toEqual({});
    expect(toast).not.toHaveBeenCalled();
  });

  it('does not wait for a reset of something else', async () => {
    void reset('temperature');
    void reset('top_k');
    await tick();
    expect(waiting).toHaveLength(2);
  });

  it('goes on after one that did not get through', async () => {
    vi.mocked(http.post).mockRejectedValueOnce(new NetworkError('offline'));
    const saves = [reset('temperature'), reset('min_p')];
    await answerNext();
    expect(await Promise.all(saves)).toEqual([null, [0, 2]]);
    expect(server[OLD]!.value).toEqual({ temperature: 0.9, top_p: 0.8 });
  });

  it('refuses the one that waits when another tab changed the object', async () => {
    const saves = [reset('temperature'), reset('min_p')];
    await tick();
    waiting.shift()!();
    hear(server[OLD]!.value, 2, OLD);
    elsewhere({ min_p: 0.3 });
    await answerNext();
    expect(await Promise.all(saves)).toEqual([[0, 2], 'conflict']);
    expect(server[OLD]!.value).toEqual({ min_p: 0.3 });
    expect(settings.entries[OLD]!.value).toEqual({ min_p: 0.3 });
  });

  it('starts from a change of another tab that was on screen', async () => {
    const first = reset('temperature');
    await tick();
    waiting.shift()!();
    hear(server[OLD]!.value, 2, OLD);
    elsewhere({ min_p: 0.3, top_p: 0.5 });
    const second = reset('min_p');
    await answerNext();
    expect(await Promise.all([first, second])).toEqual([[0, 2], [0, 4]]);
    expect(server[OLD]!.value).toEqual({ top_p: 0.5 });
  });

  it('stays with the scope it was made for', async () => {
    const saves = [reset('temperature'), reset('min_p')];
    await tick();
    settings.scope = 'preset:4';
    settings.entries = { [OLD]: { value: { top_k: 5 }, rev: 9 } as Entry };
    await answerNext();
    await answerNext();
    await Promise.all(saves);
    expect(vi.mocked(http.post).mock.calls.every(([, body]) => (body as SetSettings).changes.every((c) => c.scope === SCOPE))).toBe(true);
    expect(server[OLD]!.value).toEqual({ top_p: 0.8 });
    expect(settings.entries[OLD]!.rev).toBe(9);
  });
});
