// SPDX-License-Identifier: AGPL-3.0-or-later
// The host's end of the port, against a plain port and against the real SDK
// runtime.

import { afterEach, expect, test, vi } from 'vitest';
import { start } from '../../../../sdk/ui/runtime.js';
import { Connection, LIMITS, type Method, method } from './connection';
import { Refused, obj, str } from './validate';

const open: (() => void)[] = [];
afterEach(() => {
  vi.useRealTimers();
  for (const close of open.splice(0)) close();
});

function connect(methods: [string, Method<null>][] = [], granted: string[] = []) {
  const { port1, port2 } = new MessageChannel();
  const stopped: string[] = [];
  const c = new Connection<null>(port1, {
    context: null,
    methods: new Map(methods),
    granted: (p) => granted.includes(p),
    explain: (e) => ({ code: 'failed', message: String(e) }),
    onstop: (why) => stopped.push(why),
  });
  open.push(() => (c.close(), port2.close()));
  const answers: any[] = [];
  port2.onmessage = (e) => answers.push(e.data);
  return { c, port: port2, stopped, answers };
}

const echo = method('chat:read', obj({ text: str(10) }), (_: null, p) => p.text);

test('a call needs a known method, its permission and good parameters', async () => {
  const { port, answers } = connect([['echo', echo]], ['chat:read']);
  port.postMessage({ id: 1, m: 'echo', p: { text: 'hi' } });
  port.postMessage({ id: 2, m: '__proto__' });
  port.postMessage({ id: 3, m: 'echo', p: { text: 1 } });
  await vi.waitFor(() => expect(answers).toHaveLength(3));
  const by = (id: number) => answers.find((a) => a.id === id);
  expect(by(1)).toEqual({ id: 1, ok: true, r: 'hi' });
  expect(by(2).e.code).toBe('unknown_method');
  expect(by(3).e.code).toBe('bad_params');

  const without = connect([['echo', echo]]);
  without.port.postMessage({ id: 1, m: 'echo', p: { text: 'hi' } });
  await vi.waitFor(() => expect(without.answers[0].e.code).toBe('not_granted'));
});

test('a refusal by the method itself is no strike, junk is', async () => {
  const no = method(null, obj({}), () => {
    throw new Refused('no_chat', 'no chat is open');
  });
  const { port, stopped, answers } = connect([['no', no]]);
  for (let i = 1; i <= 40; i++) port.postMessage({ id: i, m: 'no' });
  await vi.waitFor(() => expect(answers).toHaveLength(40));
  expect(stopped).toEqual([]);
  for (let i = 0; i <= LIMITS.strikes; i++) port.postMessage('junk');
  await vi.waitFor(() => expect(stopped).toEqual(['misbehaved']));
});

test('a burst over the limit is refused, not queued', async () => {
  const { port, answers } = connect([['ok', method(null, obj({}), () => 1)]]);
  for (let i = 1; i <= LIMITS.burst * 2; i++) port.postMessage({ id: i, m: 'ok' });
  await vi.waitFor(() => expect(answers).toHaveLength(LIMITS.burst * 2));
  expect(answers.filter((a) => a.e?.code === 'rate_limited').length).toBeGreaterThan(LIMITS.burst / 2);
});

test('silence stops it, counted in pings and not in time', () => {
  vi.useFakeTimers();
  const { c, stopped } = connect();
  c.watch();
  vi.advanceTimersByTime(LIMITS.pingEveryMs * LIMITS.bootPings);
  expect(stopped).toEqual([]);
  vi.advanceTimersByTime(LIMITS.pingEveryMs);
  expect(stopped).toEqual(['unresponsive']);
});

test('closing settles a press that still waits', async () => {
  const { c } = connect();
  const run = c.run('panel:p', {});
  c.close();
  await run;
});

test('the runtime sends each press to the function of the view that was on screen', async () => {
  const views: any[] = [];
  const state = { started: false };
  const any = (v: unknown) => v as any;
  let done = (_: any) => {};
  const { c, port } = connect(
    [
      ['ui.panel', method(null, any, (_: null, p: any) => void views.push(p))],
      ['ext.started', method(null, any, () => void (state.started = true))],
      ['ext.done', method(null, any, (_: null, p: any) => done(p))],
    ],
  );
  done = (p) => c.finished(p.run, p.error);
  const pressed: unknown[] = [];
  start(port, { id: 'x', version: '1.0.0', sdk: '0.1.0' }, async () => ({
    default: async (rt: any) => {
      const panel = rt.ui.panel({ id: 'p', title: 'P' });
      for (const n of [1, 2]) {
        await panel.render([
          { type: 'section', children: [{ type: 'button', label: 'Go', onClick: () => pressed.push(n) }] },
          { type: 'input', key: 'name', label: 'Name', value: '', onChange: (v: string) => { throw new Error(`no ${v}`); } },
        ]);
      }
    },
  }));
  await vi.waitFor(() => expect(state.started).toBe(true));
  expect(views[1].nodes).toEqual([
    { type: 'section', children: [{ type: 'button', label: 'Go', id: '0/0' }] },
    { type: 'input', label: 'Name', value: '', id: '=name' },
  ]);
  await c.run('panel:p', { view: views[0].view, node: '0/0' });
  await c.run('panel:p', { view: views[1].view, node: '0/0' });
  expect(pressed).toEqual([1, 2]);
  await expect(c.run('panel:p', { view: views[1].view, node: '=name', value: 'x' })).rejects.toThrow('no x');
});

test('a write is based on the revision the extension last saw', async () => {
  const sent: any[] = [];
  const any = (v: unknown) => v as any;
  let result: unknown;
  const { port } = connect([
    ['storage.list', method(null, any, () => ({ k: { value: 'old', rev: 4 } }))],
    ['storage.set', method(null, any, (_: null, p: any) => (sent.push(p), { rev: 5 + sent.length }))],
    ['ext.started', method(null, any, () => void (result = 'started'))],
    ['ext.failed', method(null, any, (_: null, p: any) => void (result = p.message))],
  ]);
  start(port, { id: 'x', version: '1.0.0', sdk: '0.1.0' }, async () => ({
    default: async (rt: any) => {
      await rt.storage.set('new', 1);
      if ((await rt.storage.get('k')) !== 'old') throw new Error('wrong value');
      await rt.storage.set('k', 2);
      await rt.storage.delete('k');
    },
  }));
  await vi.waitFor(() => expect(result).toBe('started'));
  expect(sent.map((p) => [p.key, p.value, p.rev])).toEqual([['new', 1, 0], ['k', 2, 4], ['k', null, 7]]);
});
