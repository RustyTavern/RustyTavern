// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, test } from 'vitest';
import { format, keysOf, lookup } from './format';
import { pseudoCatalog, pseudoText } from './pseudo';
import type { ArgsIn, Leaves } from './types';

const sample = {
  chat: {
    branches: {
      empty: 'Use "{action}" on a message to start another.',
      count: { one: '{count} branch', other: '{count} branches' },
    },
    action: 'Branch from here',
  },
} as const;

describe('format', () => {
  test('fills placeholders and formats numbers for the locale', () => {
    expect(format('en', 'Linked {n} of {total} cards.', { n: 1234, total: 5000 })).toBe('Linked 1,234 of 5,000 cards.');
    expect(format('de', '{n} Karten', { n: 1234 })).toBe('1.234 Karten');
  });

  test('picks the plural form with Intl.PluralRules', () => {
    const m = sample.chat.branches.count;
    expect(format('en', m, { count: 1 })).toBe('1 branch');
    expect(format('en', m, { count: 2 })).toBe('2 branches');
    expect(format('en', m, { count: 0 })).toBe('0 branches');
    // Polish has a "few" form; a catalog without it falls back to other.
    expect(format('pl', { one: '{count} gałąź', few: '{count} gałęzie', other: '{count} gałęzi' }, { count: 3 })).toBe('3 gałęzie');
    expect(format('pl', { one: '{count} gałąź', other: '{count} gałęzi' }, { count: 3 })).toBe('3 gałęzi');
  });

  test('uses zero when given and the count is 0', () => {
    expect(format('en', { zero: 'No branches', one: '{count} branch', other: '{count} branches' }, { count: 0 })).toBe('No branches');
  });

  test('leaves a missing placeholder visible', () => {
    expect(format('en', 'Hello {name}', {})).toBe('Hello {name}');
  });

  test('looks up dotted keys and lists every key', () => {
    expect(lookup(sample, 'chat.action')).toBe('Branch from here');
    expect(lookup(sample, 'chat.branches.count')).toEqual(sample.chat.branches.count);
    expect(lookup(sample, 'chat.branches')).toBeUndefined();
    expect(lookup(sample, 'chat.branches.count.one')).toBeUndefined();
    expect(lookup(sample, 'nope.x')).toBeUndefined();
    expect(keysOf(sample)).toEqual(['chat.branches.empty', 'chat.branches.count', 'chat.action']);
  });
});

describe('pseudo-locale', () => {
  test('accents letters, keeps placeholders, grows and brackets', () => {
    const s = pseudoText('Branch {name}');
    expect(s.startsWith('[Ɓŕáñçĥ {name}')).toBe(true);
    expect(s.endsWith(']')).toBe(true);
    expect(s.length).toBeGreaterThan('Branch {name}'.length * 1.3);
  });

  test('keeps the catalog shape', () => {
    const p = pseudoCatalog(sample);
    expect(keysOf(p)).toEqual(keysOf(sample));
    expect(format('en-XA', lookup(p, 'chat.branches.count')!, { count: 2 })).toMatch(/^\[2 /);
  });
});

// Compile-time checks: svelte-check fails if any of these stop holding.
type S = typeof sample;
const keys: Leaves<S>[] = ['chat.action', 'chat.branches.empty', 'chat.branches.count'];
// @ts-expect-error a group is not a message
const notAKey: Leaves<S> = 'chat.branches';
const none: ArgsIn<S, 'chat.action'> = [];
const action: ArgsIn<S, 'chat.branches.empty'> = [{ action: 'x' }];
// @ts-expect-error the action param is required
const missing: ArgsIn<S, 'chat.branches.empty'> = [{}];
const count: ArgsIn<S, 'chat.branches.count'> = [{ count: 2 }];
// @ts-expect-error count must be a number
const badCount: ArgsIn<S, 'chat.branches.count'> = [{ count: '2' }];
void [keys, notAKey, none, action, missing, count, badCount];
