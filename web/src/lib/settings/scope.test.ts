// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, http, NetworkError } from '../api/http';
import type { Entry, Event } from '../api/types';
import { app } from '../app.svelte';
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
