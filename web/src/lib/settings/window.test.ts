// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { engineFrom } from './window';

it('knows the desktop window from a browser', () => {
  expect(engineFrom('?window=servo')).toBe('servo');
  expect(engineFrom('?window=system')).toBe('system');
  expect(engineFrom('')).toBeNull();
  expect(engineFrom('?window=other')).toBeNull();
});
