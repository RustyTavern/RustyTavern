// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { http } from '../api/http';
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
