// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { changes } from './diff';

const marked = (a: string, b: string) => changes(a, b).map((p) => ({ same: p.text, added: `[+${p.text}]`, removed: `[-${p.text}]` })[p.kind]).join('');

it('marks the words that differ and keeps both texts whole', () => {
  expect(marked('They swore an oath.', 'They swore an oath.')).toBe('They swore an oath.');
  expect(marked('They swore an oath.', 'They broke an oath.')).toBe('They [-swore][+broke] an oath.');
  expect(marked('One.', 'One.\n\nTwo.')).toBe('One.[+\n\nTwo.]');
  expect(marked('', 'New')).toBe('[+New]');
  for (const [a, b] of [['a b c d', 'b x d a'], ['  a  b', 'a b  '], ['x', '']] as const) {
    const all = changes(a, b);
    expect(all.filter((p) => p.kind !== 'added').map((p) => p.text).join('')).toBe(a);
    expect(all.filter((p) => p.kind !== 'removed').map((p) => p.text).join('')).toBe(b);
  }
});

it('shows a change that is too long to compare as a whole', () => {
  const long = (w: string) => Array.from({ length: 1500 }, (_, i) => `${w}${i}`).join(' ');
  expect(changes(`Same ${long('a')}`, `Same ${long('b')}`).map((p) => p.kind)).toEqual(['same', 'removed', 'added']);
});
