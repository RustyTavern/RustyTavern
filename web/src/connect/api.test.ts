// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { unencrypted } from './api';

it('warns about addresses that send passwords in the clear', () => {
  for (const typed of ['http://192.168.1.20:8800', '192.168.1.20:8800', ' tavern:8800/x', 'http://localhost.example', '[fd00::1]:8800']) {
    expect(unencrypted(typed), typed).toBe(true);
  }
  for (const typed of ['', 'tavern.example', 'https://tavern:8800', 'http://localhost:8800', '127.0.0.1:9000', '[::1]:8800', 'http://']) {
    expect(unencrypted(typed), typed).toBe(false);
  }
});
