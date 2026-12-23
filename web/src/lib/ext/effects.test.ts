// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, test } from 'vitest';
import { effects } from './effects';

test('what an extension can do follows from its permissions', () => {
  expect(effects([])).toEqual({ servers: 'no', money: 'no', chats: 'no' });
  expect(effects(['storage', 'chat:read', 'ui:panel'])).toEqual({ servers: 'no', money: 'no', chats: 'no' });
  expect(effects(['generate', 'chat:write'])).toEqual({ servers: 'no', money: 'yes', chats: 'yes' });
});

test('full access and unknown permissions count as everything', () => {
  const all = { servers: 'could', money: 'could', chats: 'could' };
  expect(effects(['full'])).toEqual(all);
  expect(effects(['generate', 'net:api.example'])).toEqual(all);
});
