// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, test } from 'vitest';
import { effects } from './effects';
import { KNOWN } from './permissions';

test('what an extension can do follows from its permissions', () => {
  expect(effects([])).toEqual({ servers: 'no', money: 'no', chats: 'no' });
  expect(effects(['storage', 'chat:read', 'ui:panel'])).toEqual({ servers: 'no', money: 'no', chats: 'no' });
  expect(effects(['generate', 'chat:write'])).toEqual({ servers: 'no', money: 'yes', chats: 'yes' });
  expect(effects(['server', 'hook:schedule', 'net:api.example'])).toEqual({ servers: 'yes', money: 'no', chats: 'no' });
});

test('full access and unknown permissions count as everything', () => {
  const all = { servers: 'could', money: 'could', chats: 'could' };
  expect(effects(['full'])).toEqual(all);
  expect(effects(['generate', 'something:newer'])).toEqual(all);
});

test('every permission has been given its effects', () => {
  // A new one that is missing in effects.ts would scare people for nothing.
  const missing = KNOWN.filter((p) => p !== 'full' && effects([p], true).money === 'could');
  expect(missing).toEqual([]);
});

test('a SillyTavern extension could always contact servers, and nobody else gets its permissions', () => {
  expect(effects(['storage', 'tools'], true)).toEqual({ servers: 'could', money: 'no', chats: 'no' });
  expect(effects(['generate:chat', 'message:data'], true)).toEqual({ servers: 'could', money: 'yes', chats: 'yes' });
  expect(effects(['prompt:read']).servers).toBe('could');
});
