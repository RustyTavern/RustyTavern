// SPDX-License-Identifier: AGPL-3.0-or-later
// The lifecycle of message renderers (EXT-12): what the app sends as rows
// come and go, and what the SDK runtime makes of it.

import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { start } from '../../../../sdk/ui/runtime.js';
import type { MessageRenderer, RustyTavern } from '../../../../sdk/ui';
import type { Message } from '../api/types';
import { ROWS, type Batch, rows } from './rows.svelte';

const msg = (id: number, more: Partial<Message> = {}) => ({ id, chat_id: 1, status: 'complete', ...more }) as Message;
const text = (t: string) => ({ view: 1, nodes: [{ type: 'text' as const, text: t }] });

/** How long the page takes to draw a frame. */
let frameMs = 16;
let sent: { extension: string; mount: number[]; update: number[]; unmount: number[] }[] = [];

beforeEach(() => {
  vi.useFakeTimers();
  frameMs = 16;
  vi.stubGlobal('requestAnimationFrame', (fn: () => void) => setTimeout(fn, frameMs));
  sent = [];
  rows.send = (extension: string, b: Batch) => sent.push({ extension, mount: b.mount.map((s) => s.id), update: b.update.map((s) => s.id), unmount: b.unmount });
});
afterEach(() => {
  rows.clear('a');
  rows.clear('b');
  if (vi.isFakeTimers()) vi.runAllTimers();
  vi.useRealTimers();
});
const settle = () => vi.advanceTimersByTime(Math.max(ROWS.settleMs, ROWS.settleFrames * frameMs) + frameMs);

test('a row is mounted, updated and unmounted once each, and rows passed in a scroll never are', () => {
  const stays = rows.open('a', 'r', msg(1));
  const passed = rows.open('a', 'r', msg(2));
  rows.close(passed);
  rows.update(stays, msg(1, { rev: 2 }));
  settle();
  expect(sent).toEqual([{ extension: 'a', mount: [stays.id], update: [], unmount: [] }]);
  expect(stays.message.rev).toBe(2);

  rows.update(stays, msg(1, { rev: 3 }));
  rows.update(stays, msg(1, { rev: 4 }));
  settle();
  rows.update(stays, msg(1, { rev: 5 }));
  rows.close(stays);
  settle();
  vi.runAllTimers();
  expect(sent.slice(1)).toEqual([
    { extension: 'a', mount: [], update: [stays.id], unmount: [] },
    { extension: 'a', mount: [], update: [], unmount: [stays.id] },
  ]);
});

// 150 ms a frame: a slow phone, where a row that passes stays for longer than `settleMs`.
test.each([16, 150])('a fast scroll mounts only where it stops, at %i ms a frame', (ms) => {
  frameMs = ms;
  let last = rows.open('a', 'r', msg(1));
  for (let i = 2; i < 100; i++) {
    vi.advanceTimersByTime(2 * ms);
    const next = rows.open('a', 'r', msg(i));
    rows.close(last);
    last = next;
  }
  expect(sent).toEqual([]);
  settle();
  expect(sent).toEqual([{ extension: 'a', mount: [last.id], update: [], unmount: [] }]);
});

test('a reply being written is told in steps, and nothing else waits for it', () => {
  const reply = rows.open('a', 'r', msg(1, { status: 'streaming' }));
  settle();
  for (let i = 0; i < 30; i++) {
    rows.update(reply, msg(1, { status: 'streaming' }));
    vi.advanceTimersByTime(10);
  }
  expect(sent).toHaveLength(2);
  rows.update(reply, msg(1, { status: 'streaming' }));
  const other = rows.open('a', 'r', msg(2));
  settle();
  expect(sent.at(-1)?.mount).toEqual([other.id]);
});

test('a row that comes back shows its last view until the extension draws it again', () => {
  const first = rows.open('a', 'r', msg(1));
  settle();
  rows.draw('a', first.id, text('one'));
  expect(first.live).toBe(true);
  rows.close(first);
  settle();
  // Too late, or from another extension: neither is shown.
  rows.draw('a', first.id, text('late'));
  const again = rows.open('a', 'r', msg(1));
  rows.draw('b', again.id, text('forged'));
  expect(again.view).toEqual(text('one'));
  expect(again.live).toBe(false);
  settle();
  // Nothing to show any more: the kept view goes too.
  rows.draw('a', again.id, { view: 1, nodes: [] });
  rows.close(again);
  expect(rows.open('a', 'r', msg(1)).view).toBeNull();
});

test('kept views are limited and go with their extension', () => {
  for (let i = 1; i <= ROWS.kept + 1; i++) {
    const s = rows.open('a', 'r', msg(i));
    rows.draw('a', s.id, text(String(i)));
    rows.close(s);
  }
  expect(rows.open('a', 'r', msg(1)).view).toBeNull();
  expect(rows.open('a', 'r', msg(2)).view).not.toBeNull();
  rows.clear('a');
  expect(rows.open('a', 'r', msg(3)).view).toBeNull();
  settle();
  expect(sent).toHaveLength(1);
});

// ---- the extension's side ----

/** Runs an extension against a plain port that answers every call. */
async function extension(renderer: MessageRenderer) {
  vi.useRealTimers();
  const { port1, port2 } = new MessageChannel();
  const calls: { m: string; p: any }[] = [];
  port1.onmessage = ({ data: d }) => {
    calls.push(d);
    const r = d.m === 'ui.messageViews' ? d.p.views.filter((v: any) => v.nodes[0]?.text === 'refuse').map((v: any) => ({ slot: v.slot, code: 'too_large', message: 'no' })) : null;
    port1.postMessage({ id: d.id, ok: true, r });
  };
  start(port2, { id: 'a', version: '1.0.0', sdk: '0.1.2' }, () => Promise.resolve({ default: (rt: RustyTavern) => rt.ui.messageRenderer(renderer) }));
  await vi.waitFor(() => expect(calls.map((c) => c.m)).toContain('ext.started'));
  const emit = (d: object) => port1.postMessage({ ev: 'messages', d: { mount: [], update: [], unmount: [], ...d } });
  const mount = (slot: number, t = '') => ({ slot, renderer: 'r', chatId: 1, message: { id: slot * 10, text: t } });
  const views = () => calls.filter((c) => c.m === 'ui.messageViews').map((c) => c.p.views);
  return { emit, mount, views, calls, press: (d: object) => port1.postMessage({ ev: 'run', d: { run: 1, ...d } }), close: () => port1.close() };
}

test('the runtime draws many messages in one call and only the newest view of each', async () => {
  const x = await extension({
    id: 'r',
    mount(slot) {
      void slot.render([{ type: 'text', text: 'old' }]);
      void slot.render([{ type: 'text', text: `new ${slot.message.id}` }]);
    },
  });
  x.emit({ mount: Array.from({ length: 40 }, (_, i) => x.mount(i + 1)) });
  await vi.waitFor(() => expect(x.views()).toHaveLength(1));
  expect(x.views()[0]).toHaveLength(40);
  expect(x.views()[0][0].nodes).toEqual([{ type: 'text', text: 'new 10' }]);
  x.close();
});

test('one message that fails leaves the others alone, and a mount without a view clears it', async () => {
  const errors = vi.spyOn(console, 'error').mockImplementation(() => undefined);
  const outcome: Record<number, string> = {};
  const x = await extension({
    id: 'r',
    async mount(slot) {
      const n = slot.message.id / 10;
      if (n === 1) throw new Error('broken');
      if (n === 2) return;
      const view: any = n === 3 ? [{ type: 'text', text: () => 'code' }] : [{ type: 'text', text: n === 4 ? 'refuse' : 'fine' }];
      await slot.render(view).then(
        () => (outcome[n] = 'drawn'),
        (e) => (outcome[n] = e.code ?? 'failed'),
      );
    },
  });
  x.emit({ mount: [1, 2, 3, 4, 5].map((n) => x.mount(n)) });
  await vi.waitFor(() => expect(outcome).toEqual({ 3: 'bad_params', 4: 'too_large', 5: 'drawn' }));
  await vi.waitFor(() => {
    const all = x.views().flat();
    for (const n of [1, 2]) expect(all.find((v) => v.slot === n)?.nodes).toEqual([]);
  });
  expect(errors).toHaveBeenCalledTimes(1);
  errors.mockRestore();
  x.close();
});

test('updates reach the same slot, presses find their view, and nothing is drawn after the unmount', async () => {
  const log: string[] = [];
  let late: () => Promise<void> = () => Promise.reject(new Error('not mounted'));
  const x = await extension({
    id: 'r',
    mount: (slot) => {
      log.push(`mount ${slot.message.text}`);
      late = () => slot.render([{ type: 'text', text: 'late' }]);
      return slot.render([{ type: 'button', label: 'b', onClick: () => void log.push(`press ${slot.message.text}`) }]);
    },
    unmount: (slot) => void log.push(`unmount ${slot.mounted}`),
  });
  x.emit({ mount: [x.mount(1, 'one')] });
  await vi.waitFor(() => expect(x.views()).toHaveLength(1));
  const [{ view, nodes }] = x.views()[0];
  // Without `update`, `mount` runs again with the new text.
  x.emit({ update: [{ slot: 1, message: { id: 10, text: 'two' } }] });
  await vi.waitFor(() => expect(x.views()).toHaveLength(2));
  x.press({ target: 'message:1', view, node: nodes[0].id });
  await vi.waitFor(() => expect(log).toContain('press two'));
  x.emit({ unmount: [1] });
  await vi.waitFor(() => expect(log.at(-1)).toBe('unmount false'));
  await late();
  await new Promise((r) => setTimeout(r, 60));
  expect(x.views()).toHaveLength(2);
  expect(log).toEqual(['mount one', 'mount two', 'press two', 'unmount false']);
  x.close();
});
