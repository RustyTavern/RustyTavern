// @vitest-environment jsdom
// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, http } from './api/http';
import { app } from './app.svelte';
import { outbox } from './sync/outbox';

const conflict = () => new ApiError(409, { error: 'conflict', message: 'stale revision', outcome: 'not_applied' });
const texts = () => app.toasts.map((x) => x.text);

beforeEach(() => {
  app.toasts = [];
  app.userSettings = {};
  vi.spyOn(outbox, 'send').mockImplementation(() => Promise.reject(conflict()));
});

afterEach(() => vi.restoreAllMocks());

describe('a setting saved from a stale revision (#750)', () => {
  it('says so when the person made the change', async () => {
    vi.spyOn(http, 'get').mockResolvedValue({ entries: { tool_rounds: { value: 4, rev: 9 } } });
    expect(await app.setUserSetting('tool_rounds', 2)).toBe(false);
    expect(texts()).toEqual([expect.stringContaining('changed in another tab')]);
    expect(app.userSettings.tool_rounds).toEqual({ value: 4, rev: 9 });
  });

  it('only loads the current value when the page saved its clock offset by itself', async () => {
    const now = { value: 12345, rev: 9 };
    const get = vi.spyOn(http, 'get').mockResolvedValue({ entries: { utc_offset_minutes: now } });
    (app as unknown as { syncTimeZone(): void }).syncTimeZone();
    await vi.waitFor(() => expect(app.userSettings.utc_offset_minutes).toEqual(now));
    expect(get).toHaveBeenCalledOnce();
    expect(outbox.send).toHaveBeenCalledOnce();
    expect(texts()).toEqual([]);
  });
});
