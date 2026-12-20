// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { RandomPool, eligible } from './random';

const chars = (n: number, chatted: number[] = []) =>
  Array.from({ length: n }, (_, i) => ({ id: i + 1, last_chat_at: chatted.includes(i + 1) ? 100 : null }));

function seeded(seed: number) {
  return () => {
    seed = (seed * 1103515245 + 12345) % 2 ** 31;
    return seed / 2 ** 31;
  };
}

describe('random picker', () => {
  it('shows every character once before any repeats', () => {
    const p = new RandomPool();
    const list = chars(10);
    const seen = new Set<number>();
    for (let i = 0; i < 10; i++) seen.add(p.pick(list, 'any', 'f', seeded(1))!.id);
    expect(seen.size).toBe(10);
    expect(p.left).toBe(0);
  });

  it('never repeats the last pick when a new round starts', () => {
    const p = new RandomPool();
    const list = chars(3);
    const rng = seeded(7);
    let prev = 0;
    for (let i = 0; i < 60; i++) {
      const id = p.pick(list, 'any', 'f', rng)!.id;
      expect(id).not.toBe(prev);
      prev = id;
    }
  });

  it('only picks characters with no chat in unchatted mode', () => {
    const p = new RandomPool();
    const list = chars(5, [1, 2, 3]);
    expect(eligible(list, 'unchatted').map((c) => c.id)).toEqual([4, 5]);
    const got = new Set([p.pick(list, 'unchatted', 'f')!.id, p.pick(list, 'unchatted', 'f')!.id]);
    expect(got).toEqual(new Set([4, 5]));
    expect(p.pick(chars(2, [1, 2]), 'unchatted', 'f')).toBeNull();
  });

  it('starts a new pool when the filter changes', () => {
    const p = new RandomPool();
    p.pick(chars(10), 'any', 'a');
    expect(p.left).toBe(9);
    p.pick(chars(4), 'any', 'b');
    expect(p.left).toBe(3);
  });

  it('drops characters that left the list from the pool', () => {
    const p = new RandomPool();
    p.pick(chars(5), 'any', 'f', seeded(3));
    const fewer = chars(5).slice(0, 2);
    const picks = [p.pick(fewer, 'any', 'f')!.id, p.pick(fewer, 'any', 'f')!.id];
    expect(picks.every((id) => id <= 2)).toBe(true);
  });
});
