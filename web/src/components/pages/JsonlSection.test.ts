// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// Turning on the SillyTavern chat files (#364): ticking the box only opens a
// dialog that names the folder and the number of chats; nothing is saved or
// written until Start writing.
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { app } from '../../lib/app.svelte';
import { http } from '../../lib/api/http';
import JsonlSection from './JsonlSection.svelte';

const off = {
  enabled: false,
  folder: null,
  default_folder: '/data/default/chats',
  can_choose_folder: true,
  written: 0,
  total: 566,
  last_written_at: null,
};

let posts: { path: string; body: Record<string, unknown> }[];
let page: ReturnType<typeof mount>;

const tick = async () => {
  await new Promise((r) => setTimeout(r));
  flushSync();
};
const dialog = () => document.querySelector('[role="dialog"]');
const button = (text: string) => Array.from(document.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);
const box = () => document.querySelector<HTMLInputElement>('input[type="checkbox"]')!;

beforeEach(async () => {
  posts = [];
  app.userSettings = {};
  vi.spyOn(http, 'get').mockImplementation(async () => off as never);
  vi.spyOn(http, 'post').mockImplementation(async (path: string, body?: unknown) => {
    posts.push({ path, body: body as Record<string, unknown> });
    const folder = (body as { folder: string }).folder || off.default_folder;
    return { ...off, enabled: true, folder } as never;
  });
  vi.spyOn(app, 'setUserSetting').mockResolvedValue(true);
  page = mount(JsonlSection, { target: document.body });
  await tick();
});

afterEach(async () => {
  await unmount(page);
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});

describe('turning on chat files', () => {
  it('asks first, naming the folder and the count, and saves nothing', async () => {
    box().click();
    await tick();
    const d = dialog()!;
    expect(d.getAttribute('aria-modal')).toBe('true');
    expect(d.textContent!.replace(/\s+/g, ' ')).toContain('566 chats will be written to /data/default/chats');
    expect(document.activeElement).toBe(button('Start writing'));
    expect(posts).toEqual([]);
    expect(app.setUserSetting).not.toHaveBeenCalled();
  });

  it('names the typed folder and sends it with Start writing', async () => {
    box().click();
    await tick();
    const input = dialog()!.querySelector<HTMLInputElement>('input[type="text"]')!;
    input.value = '/scratch/jsonl';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await tick();
    expect(dialog()!.textContent).toContain('written to /scratch/jsonl');
    button('Start writing')!.click();
    await tick();
    expect(posts).toEqual([{ path: '/api/jsonl/start', body: expect.objectContaining({ folder: '/scratch/jsonl' }) }]);
    expect(dialog()).toBeNull();
    expect(document.body.textContent).toContain('Writing to /scratch/jsonl');
  });

  it('Cancel writes nothing and leaves the box unticked', async () => {
    box().click();
    await tick();
    button('Cancel')!.click();
    await tick();
    expect(dialog()).toBeNull();
    expect(box().checked).toBe(false);
    expect(posts).toEqual([]);
    expect(app.setUserSetting).not.toHaveBeenCalled();
  });
});
