// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { LoreUse } from '../api/types';
import { canOpenLore, loreReason } from './loreFocus.svelte';

const use = (more: Partial<LoreUse>): LoreUse => ({ book: 'Atlas', entry: 'Harbor', entry_id: '0', why: 'keyword', ...more });

describe('loreReason', () => {
  it('names the keyword', () => {
    expect(loreReason(use({ key: 'harbor' }))).toBe('keyword "harbor"');
  });
  it('says always on', () => {
    expect(loreReason(use({ why: 'constant' }))).toBe('always on');
  });
  it('names the entry that triggered it', () => {
    expect(loreReason(use({ why: 'recursion', key: 'salt', via: 'Atlas: Trade' }))).toBe('triggered by Atlas: Trade (keyword "salt")');
    expect(loreReason(use({ why: 'recursion' }))).toBe('triggered by another entry');
  });
});

describe('canOpenLore', () => {
  it('needs a lorebook or a character', () => {
    expect(canOpenLore(use({ book_id: 3 }))).toBe(true);
    expect(canOpenLore(use({ character_id: 9 }))).toBe(true);
    expect(canOpenLore(use({}))).toBe(false);
  });
});
