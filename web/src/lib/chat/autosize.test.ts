// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { fitHeight } from './autosize';

describe('fitHeight', () => {
  it('fits the text', () => {
    expect(fitHeight(58, 20, 10, true)).toEqual({ height: 58, scroll: false });
  });

  it('stops growing at the row limit and scrolls', () => {
    expect(fitHeight(900, 20, 10, true)).toEqual({ height: 216, scroll: true });
  });

  // #357: a draft restored into a hidden tab measured 0 and collapsed the box.
  it('leaves a box that is not laid out alone', () => {
    expect(fitHeight(0, 20, 10, false)).toBeNull();
    expect(fitHeight(0, 20, 10, true)).toBeNull();
  });
});
