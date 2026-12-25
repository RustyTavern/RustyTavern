// @vitest-environment jsdom
// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, http } from '../api/http';
import type { Entry } from '../api/types';
import { app } from '../app.svelte';
import { fontSettings } from '../theme/look.svelte';
import { resetSetting } from './changed.svelte';
import { PAGES, type PageId } from './pages';

/** A server that keeps revisions the way the real one does. */
let server: Record<string, Entry>;
let post: ReturnType<typeof vi.spyOn>;

interface Body {
  changes: { key: string; value: unknown; base_rev: number }[];
}

beforeEach(() => {
  app.toasts = [];
  vi.spyOn(http, 'get').mockImplementation(() => Promise.resolve({ entries: structuredClone(server) }) as never);
  post = vi.spyOn(http, 'post').mockImplementation(((path: string, body: Body) => {
    if (path !== '/api/settings') return Promise.resolve({});
    if (body.changes.some((c) => (server[c.key]?.rev ?? 0) !== c.base_rev)) {
      return Promise.reject(new ApiError(409, { error: 'conflict', message: 'stale revision', outcome: 'not_applied' }));
    }
    const revs = body.changes.map(({ key, value, base_rev }) => {
      if (value === null) return delete server[key], 0;
      server[key] = { value, rev: base_rev + 1 } as Entry;
      return base_rev + 1;
    });
    return Promise.resolve({ revs });
  }) as never);
});

afterEach(() => vi.restoreAllMocks());

function stored(entries: Record<string, Entry>): void {
  server = structuredClone(entries);
  app.userSettings = structuredClone(entries);
}

function reset(page: PageId, id: string): Promise<boolean> {
  const setting = PAGES[page].settings.find((s) => s.id === id)!;
  return resetSetting({ page, setting: { ...setting, stored: setting.stored! }, value: '' });
}

const offered = () => app.toasts.filter((x) => x.action).at(-1)!;
const undo = () => offered().action!.run() as unknown as Promise<unknown>;

describe('resetting a changed setting', () => {
  it('removes the value it saw, and undo brings it back', async () => {
    stored({ max_tokens: { value: 400, rev: 7 } });
    expect(await reset('replies', 'max_tokens')).toBe(true);
    expect((post.mock.calls[0]![1] as Body).changes).toMatchObject([{ key: 'max_tokens', value: null, base_rev: 7 }]);
    expect(app.userSettings).toEqual({});
    await undo();
    expect(app.userSettings.max_tokens?.value).toBe(400);
  });

  it('leaves a change made elsewhere alone, and shows it', async () => {
    stored({ tool_rounds: { value: 8, rev: 2 } });
    server.tool_rounds = { value: 9, rev: 3 };
    expect(await reset('tools', 'tool_rounds')).toBe(false);
    expect(server.tool_rounds.value).toBe(9);
    expect(app.userSettings.tool_rounds?.value).toBe(9);
    expect(app.toasts.some((x) => x.action)).toBe(false);
  });

  it('undo does not overwrite a value set since', async () => {
    stored({ tool_rounds: { value: 8, rev: 2 } });
    await reset('tools', 'tool_rounds');
    server.tool_rounds = { value: 3, rev: 1 };
    await undo();
    expect(app.userSettings.tool_rounds?.value).toBe(3);
  });

  it('offers undo again when it could not be saved', async () => {
    stored({ system_prompt: { value: 'Dear to me.', rev: 1 } });
    await reset('prompt', 'system_prompt');
    post.mockRejectedValueOnce(new TypeError('offline'));
    const first = offered();
    await first.action!.run();
    expect(offered().id).not.toBe(first.id);
    await undo();
    expect(app.userSettings.system_prompt?.value).toBe('Dear to me.');
  });

  it('takes one sampler out of the older object, and undo puts only that back', async () => {
    stored({ samplers: { value: { temperature: 0.7, min_p: 0.05 }, rev: 4 } });
    await reset('replies', 'sampler.temperature');
    expect(server).toMatchObject({ samplers: { value: { min_p: 0.05 }, rev: 5 } });
    await undo();
    expect(server).toEqual({ samplers: { value: { temperature: 0.7, min_p: 0.05 }, rev: 6 } });
  });

  it('starts a folder of files again through its own call', async () => {
    stored({ 'library.folder': { value: true, rev: 1 }, 'library.folder_path': { value: '/cards', rev: 1 } });
    await reset('files', 'card_folder');
    expect(Object.keys(server)).toEqual(['library.folder_path']);
    await undo();
    expect(post).toHaveBeenLastCalledWith('/api/card-folder/start', expect.objectContaining({ folder: '/cards' }));
  });

  it('resets a font of this device', async () => {
    stored({});
    fontSettings.setFamily('chat', 'serif');
    fontSettings.setSize('chat', 18);
    await reset('appearance', 'font.chat');
    expect(fontSettings.fonts.chat).toEqual({ family: '', size: null });
    expect(localStorage.getItem('rt.font.chat')).toBeNull();
    await undo();
    expect(fontSettings.fonts.chat).toEqual({ family: 'serif', size: 18 });
    expect(post).not.toHaveBeenCalled();
  });
});
