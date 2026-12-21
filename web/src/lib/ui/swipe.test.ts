// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { swipeDirection } from './swipe';

describe('swipeDirection', () => {
  it('maps a swipe left to next and right to previous', () => {
    expect(swipeDirection(-100, 5, 200)).toBe(1);
    expect(swipeDirection(100, -5, 200)).toBe(-1);
  });
  it('ignores short, slow and mostly vertical moves', () => {
    expect(swipeDirection(-30, 0, 100)).toBe(0);
    expect(swipeDirection(-100, 0, 900)).toBe(0);
    expect(swipeDirection(-100, 90, 200)).toBe(0);
  });
});
