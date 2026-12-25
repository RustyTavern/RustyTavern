// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { fillRange, hasGaps, ordered, rangeBetween, span, toggle } from './selection';

const order = [10, 11, 12, 13, 14];

describe('message selection', () => {
  it('ranges run either way and ignore ids off the path', () => {
    expect(rangeBetween(order, 11, 13)).toEqual([11, 12, 13]);
    expect(rangeBetween(order, 13, 11)).toEqual([11, 12, 13]);
    expect(rangeBetween(order, 11, 99)).toEqual([]);
  });

  it('a plain click toggles one message', () => {
    let s = toggle(new Set(), order, 12, null, false);
    expect(ordered(s, order)).toEqual([12]);
    s = toggle(s, order, 12, 12, false);
    expect(ordered(s, order)).toEqual([]);
  });

  it('shift+click adds the run from the last picked message', () => {
    const s = toggle(new Set([11]), order, 14, 11, true);
    expect(ordered(s, order)).toEqual([11, 12, 13, 14]);
    // With no anchor, shift+click is a plain toggle.
    expect(ordered(toggle(new Set(), order, 14, null, true), order)).toEqual([14]);
  });

  it('fill range picks everything between the first and last picked', () => {
    const s = new Set([14, 11]);
    expect(hasGaps(s, order)).toBe(true);
    const filled = fillRange(s, order);
    expect(ordered(filled, order)).toEqual([11, 12, 13, 14]);
    expect(hasGaps(filled, order)).toBe(false);
    expect(ordered(fillRange(new Set([12]), order), order)).toEqual([12]);
  });

  it('messages gone from the path drop out', () => {
    expect(ordered(new Set([11, 99, 13]), order)).toEqual([11, 13]);
  });
});

describe('the run a memory is made of', () => {
  it('goes from the first picked to the last and says when some between were not', () => {
    const path = [1, 2, 3, 4, 5];
    expect(span(new Set([4, 2]), path)).toEqual({ ids: [2, 3, 4], gaps: true });
    expect(span(new Set([2, 3]), path)).toEqual({ ids: [2, 3], gaps: false });
    expect(span(new Set([9]), path)).toBeNull();
  });
});
