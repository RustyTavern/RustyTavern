// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { changes, markBreaks, phrases } from './diff';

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

it('shows a phrase written anew as one change', () => {
  const joined = (a: string, b: string) => phrases(changes(a, b)).map((p) => ({ same: p.text, added: `[+${p.text}]`, removed: `[-${p.text}]` })[p.kind]).join('');
  expect(joined('the gate creak now', 'some old door squeaks now')).toBe('[-the gate creak][+some old door squeaks] now');
  expect(joined('One two.\n\nThree.', 'Six ten.\n\nFour.')).toBe('[-One two.][+Six ten.]\n\n[-Three.][+Four.]');
  expect(joined('Same words.', 'Same words.')).toBe('Same words.');
  for (const [a, b] of [['a b c d', 'b x d a'], ['x', '']] as const) {
    const all = phrases(changes(a, b));
    expect(all.filter((p) => p.kind !== 'added').map((p) => p.text).join('')).toBe(a);
    expect(all.filter((p) => p.kind !== 'removed').map((p) => p.text).join('')).toBe(b);
  }
});

it('marks a paragraph break that was joined or split', () => {
  const seen = (a: string, b: string) => phrases(changes(a, b)).filter((p) => p.kind !== 'same').map((p) => [p.kind, markBreaks(p.text)]);
  expect(seen('She waits.\n\nHe goes.', 'She waits. He goes.')).toEqual([['removed', '¶\n\n'], ['added', ' ']]);
  expect(seen('She waits. He goes.', 'She waits.\n\nHe goes.')).toEqual([['removed', ' '], ['added', '¶\n\n']]);
  expect(markBreaks('no break')).toBe('no break');
});

it('shows a change that is too long to compare as a whole', () => {
  const long = (w: string) => Array.from({ length: 1500 }, (_, i) => `${w}${i}`).join(' ');
  expect(changes(`Same ${long('a')}`, `Same ${long('b')}`).map((p) => p.kind)).toEqual(['same', 'removed', 'added']);
});
