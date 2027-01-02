// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { arrowTo, MENU_KEYS, TAB_KEYS } from './arrowKeys';

const to = (key: string, index: number, keys = MENU_KEYS, count = 3) => arrowTo({ key } as KeyboardEvent, keys, count, index);

describe('arrowTo', () => {
  it('goes to the next and previous item and wraps', () => {
    expect([to('ArrowDown', 0), to('ArrowDown', 2), to('ArrowUp', 2), to('ArrowUp', 0)]).toEqual([1, 0, 1, 2]);
  });
  it('goes to the ends with Home and End', () => {
    expect([to('Home', 1), to('End', 1)]).toEqual([0, 2]);
  });
  it('uses Left and Right for tabs, and leaves the other pair alone', () => {
    expect([to('ArrowRight', 0, TAB_KEYS), to('ArrowLeft', 0, TAB_KEYS)]).toEqual([1, 2]);
    expect([to('ArrowDown', 0, TAB_KEYS), to('ArrowRight', 0)]).toEqual([null, null]);
  });
  it('enters at the near end when no item has focus', () => {
    expect([to('ArrowDown', -1), to('ArrowUp', -1)]).toEqual([0, 2]);
  });
  it('does nothing for an empty list or with a modifier key', () => {
    expect(to('ArrowDown', -1, MENU_KEYS, 0)).toBeNull();
    for (const mod of ['ctrlKey', 'altKey', 'metaKey', 'shiftKey']) {
      expect(arrowTo({ key: 'Home', [mod]: true } as unknown as KeyboardEvent, MENU_KEYS, 3, 1)).toBeNull();
    }
  });
});
