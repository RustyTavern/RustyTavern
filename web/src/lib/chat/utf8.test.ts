// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { utf8Length } from './utf8';

describe('utf8Length', () => {
  it('counts bytes like the server', () => {
    for (const s of ['', 'abc', 'é', '日本', '👋 hi', 'a\u{1F600}b', '“quoted”']) {
      expect(utf8Length(s)).toBe(new TextEncoder().encode(s).length);
    }
  });
});
