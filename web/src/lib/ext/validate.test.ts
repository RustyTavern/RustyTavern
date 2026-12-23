// SPDX-License-Identifier: AGPL-3.0-or-later

import { expect, test } from 'vitest';
import { Refused, bool, int, json, obj, orNull, str, view } from './validate';

const code = (fn: () => unknown) => {
  try {
    fn();
  } catch (e) {
    return e instanceof Refused ? e.code : `not a Refused: ${String(e)}`;
  }
  return 'accepted';
};

test('objects take exactly their fields and come back as copies', () => {
  const check = obj({ id: int(1), text: str(5) }, { on: bool });
  const sent = { id: 1, text: 'hi', on: undefined };
  const got = check(sent, 'p');
  expect(got).toEqual({ id: 1, text: 'hi' });
  expect(got).not.toBe(sent);
  for (const bad of [null, [], 'x', new Map(), { id: 1 }, { id: 0, text: 'a' }, { id: 1.5, text: 'a' }, { id: 1, text: 'a', more: 1 }, { id: 1, text: 'a', on: 1 }]) {
    expect(code(() => check(bad, 'p')), JSON.stringify(bad)).toBe('bad_params');
  }
  expect(code(() => check({ id: 1, text: 'abcdef' }, 'p'))).toBe('too_large');
  // A field named like something every object has is still unknown.
  expect(code(() => check(JSON.parse('{"id":1,"text":"a","__proto__":{"x":1}}'), 'p'))).toBe('bad_params');
  expect(code(() => check({ id: 1, text: 'a', constructor: 1 }, 'p'))).toBe('bad_params');
});

test('JSON values lose what JSON cannot hold', () => {
  const loop: Record<string, unknown> = {};
  loop.me = loop;
  expect(code(() => json(100)(loop, 'v'))).toBe('bad_params');
  expect(code(() => json(100)(10n, 'v'))).toBe('bad_params');
  expect(code(() => json(5)('abcdef', 'v'))).toBe('too_large');
  expect(orNull(json(9))(null, 'v')).toBeNull();
  expect(json(100)({ a: [1, null] }, 'v')).toEqual({ a: [1, null] });
});

test('a view holds only known nodes and stays small', () => {
  const button = { type: 'button', id: '0', label: 'Go' };
  expect(view([{ type: 'row', children: [button] }], 'nodes')).toEqual([{ type: 'row', children: [button] }]);
  for (const bad of [
    [{ type: 'html', html: '<b>' }],
    [{ ...button, style: 'position: fixed' }],
    [{ type: 'text', text: 'x', tone: 'loud' }],
    [{ type: 'button', label: 'no id' }],
    [{ type: 'slider', id: '0', label: 'x', value: NaN, min: 0, max: 1 }],
    ['text'],
    'text',
  ]) {
    expect(code(() => view(bad, 'nodes')), JSON.stringify(bad)).toBe('bad_params');
  }
  let deep: unknown = { type: 'text', text: 'x' };
  for (let i = 0; i < 20; i++) deep = { type: 'section', children: [deep] };
  expect(code(() => view([deep], 'nodes'))).toBe('too_large');
  // The limit counts the whole view, not each list in it.
  const row = { type: 'row', children: Array.from({ length: 500 }, () => ({ type: 'text', text: 'x' })) };
  expect(code(() => view([row, row, row, row, row], 'nodes'))).toBe('too_large');
});
