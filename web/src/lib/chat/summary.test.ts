// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { covers, lastToCover, reach } from './summary.svelte';

const path = [1, 2, 3, 4, 5].map((id) => ({ id }));

describe('summary reach', () => {
  it('counts the messages up to the last covered one', () => {
    expect(reach(path, 3, false)).toEqual({ kind: 'count', count: 3 });
  });

  it('is none when the last message is on another branch', () => {
    expect(reach(path, 99, false)).toEqual({ kind: 'none' });
  });

  it('knows an older end while earlier messages are not loaded', () => {
    expect(reach(path, 0, true)).toEqual({ kind: 'earlier' });
    expect(reach(path, 3, true)).toEqual({ kind: 'earlier' });
  });

  it('marks exactly the covered messages', () => {
    expect(path.map((_, i) => covers(path, i, 2))).toEqual([true, true, false, false, false]);
    expect(path.map((_, i) => covers(path, i, 99))).toEqual([false, false, false, false, false]);
  });

  it('marks nothing when the summary ends before the oldest loaded message', () => {
    expect(path.map((_, i) => covers(path, i, 0))).toEqual([false, false, false, false, false]);
  });
});

it('a first summary by hand leaves the newest visible messages out', () => {
  const seen = path.map((m) => ({ ...m, hidden: m.id === 4 }));
  expect(lastToCover(seen, 0)).toBe(null);
  expect(lastToCover(seen, 2)).toBe(2);
  expect(lastToCover(seen, 50)).toBe(1);
  expect(lastToCover([], 2)).toBe(null);
});
