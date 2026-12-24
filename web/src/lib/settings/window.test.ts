// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { engineFrom, remoteFrom } from './window';

it('knows the desktop window from a browser', () => {
  expect(engineFrom('?window=servo')).toBe('servo');
  expect(engineFrom('?window=system')).toBe('system');
  expect(engineFrom('')).toBeNull();
  expect(engineFrom('?window=other')).toBeNull();
  expect(engineFrom('?window=remote')).toBeNull();
  expect(remoteFrom('?window=remote')).toBe(true);
  expect(remoteFrom('?window=servo')).toBe(false);
});
