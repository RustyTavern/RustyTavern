// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// The check-then-add flow on the Connections page (#348): a successful Check
// must put the Add step in a dialog that takes focus, and nothing is saved
// until Add is pressed.
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { app } from '../../lib/app.svelte';
import { ApiError, http } from '../../lib/api/http';
import type { Connection, Probed } from '../../lib/api/types';
import ConnectionsPage from './ConnectionsPage.svelte';

const found: Probed = {
  base_url: 'http://127.0.0.1:5001',
  caps: { kind: 'koboldcpp', model: 'mythomax-13b', version: '1.80', context_length: 8192, can_stream: true, can_abort: true, can_count_tokens: true, parallel: 1 },
};

let saved: Connection[];
let posts: { path: string; body: Record<string, unknown> }[];
let page: ReturnType<typeof mount>;
let probeAnswer: () => Promise<Probed>;

const tick = async () => {
  await new Promise((r) => setTimeout(r));
  flushSync();
};
const $ = <T extends HTMLElement>(sel: string) => document.querySelector<T>(sel);
const dialog = () => $('[role="dialog"]');
const button = (text: string) => Array.from(document.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);

async function check(url = 'http://127.0.0.1:5001') {
  const input = $<HTMLInputElement>('input[type="url"]')!;
  input.value = url;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  input.focus();
  input.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await tick();
}

beforeEach(async () => {
  saved = [];
  posts = [];
  probeAnswer = async () => found;
  vi.spyOn(http, 'get').mockImplementation(async () => saved as never);
  vi.spyOn(http, 'post').mockImplementation(async (path: string, body?: unknown) => {
    posts.push({ path, body: body as Record<string, unknown> });
    if (path === '/api/connections/probe') return (await probeAnswer()) as never;
    if (path === '/api/connections') {
      const b = body as { name?: string; url: string };
      const c = { id: 7, rev: 1, name: b.name ?? 'mythomax-13b', base_url: b.url, kind: 'koboldcpp', caps: found.caps, has_key: false } as unknown as Connection;
      saved = [c];
      return c as never;
    }
    return undefined as never;
  });
  vi.spyOn(app, 'setUserSetting').mockResolvedValue(true);
  page = mount(ConnectionsPage, { target: document.body });
  await tick();
});

afterEach(async () => {
  await unmount(page);
  document.body.innerHTML = '';
  app.toasts = [];
  vi.restoreAllMocks();
});

describe('adding a connection', () => {
  it('opens a dialog with what Check found and focuses its Add button', async () => {
    expect(dialog()).toBeNull();
    await check();
    const d = dialog()!;
    expect(d.getAttribute('aria-modal')).toBe('true');
    expect(d.textContent).toContain('KoboldCpp');
    expect(d.textContent).toContain('mythomax-13b');
    expect(d.textContent).toContain('http://127.0.0.1:5001');
    expect(d.textContent).toContain('not saved yet');
    expect(document.activeElement).toBe(button('Add connection'));
    // Check alone saves nothing.
    expect(posts.map((p) => p.path)).toEqual(['/api/connections/probe']);
  });

  it('warns that automatic summaries stay off for NovelAI, and only for NovelAI', async () => {
    await check();
    expect(dialog()!.textContent).not.toContain('Automatic summaries');
    button('Cancel')!.click();
    await tick();
    probeAnswer = async () => ({ base_url: 'https://text.novelai.net', caps: { ...found.caps, kind: 'novelai', model: 'glm-4-6' } });
    await check('https://text.novelai.net');
    expect(dialog()!.textContent).toContain('Automatic summaries stay off for NovelAI');
  });

  it('adds with the optional name, uses it for replies and closes', async () => {
    await check();
    const name = dialog()!.querySelector<HTMLInputElement>('input:not([type])')!;
    name.value = 'Home';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    button('Add connection')!.click();
    await tick();
    const add = posts.find((p) => p.path === '/api/connections')!;
    expect(add.body).toMatchObject({ url: 'http://127.0.0.1:5001', name: 'Home', kind: 'koboldcpp' });
    expect(typeof add.body.op_id).toBe('string');
    expect(app.setUserSetting).toHaveBeenCalledWith('connection', 7);
    expect(dialog()).toBeNull();
    expect(document.querySelector('li')!.textContent).toContain('Home');
    expect($<HTMLInputElement>('input[type="url"]')!.value).toBe('');
  });

  it('Cancel closes without adding, keeps the address and returns focus to the page', async () => {
    await check();
    button('Cancel')!.click();
    await tick();
    expect(dialog()).toBeNull();
    expect(posts.some((p) => p.path === '/api/connections')).toBe(false);
    const url = $<HTMLInputElement>('input[type="url"]')!;
    expect(url.value).toBe('http://127.0.0.1:5001');
    expect(document.activeElement).toBe(url);
  });

  it('keeps Tab inside the dialog', async () => {
    await check();
    const addBtn = button('Add connection')!;
    addBtn.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
    const first = dialog()!.querySelector<HTMLElement>('input, select, button')!;
    expect(document.activeElement).toBe(first);
    first.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
    expect(document.activeElement).toBe(addBtn);
  });

  it('shows a failed add inside the dialog and keeps it open', async () => {
    await check();
    vi.mocked(http.post).mockRejectedValueOnce(new ApiError(502, { error: 'backend_unreachable', message: 'The server stopped answering. Start it and try again.', outcome: 'not_run' } as never));
    button('Add connection')!.click();
    await tick();
    const alert = dialog()!.querySelector('[role="alert"]')!;
    expect(alert.textContent).toContain('stopped answering');
    expect(saved).toEqual([]);
  });

  it('shows no dialog when Check fails', async () => {
    probeAnswer = async () => {
      throw new ApiError(502, { error: 'backend_unreachable', message: 'Nothing answered at that address.', outcome: 'not_run' } as never);
    };
    await check();
    expect(dialog()).toBeNull();
    expect($('[role="alert"]')!.textContent).toContain('Nothing answered');
  });
});

describe('adding after approving an address', () => {
  it('returns focus to the address field when the Approve button is gone', async () => {
    let first = true;
    probeAnswer = async () => {
      if (first) {
        first = false;
        throw new ApiError(403, { error: 'endpoint_not_approved', message: 'This address is not approved yet.', outcome: 'not_run', details: { origin: 'http://127.0.0.1:5001' } } as never);
      }
      return found;
    };
    await check();
    const approve = button('Approve http://127.0.0.1:5001')!;
    approve.focus();
    approve.click();
    await tick();
    await tick();
    expect(dialog()).not.toBeNull();
    button('Cancel')!.click();
    await tick();
    expect(document.activeElement).toBe($('input[type="url"]'));
  });
});
