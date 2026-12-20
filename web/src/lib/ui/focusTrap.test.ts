// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { wrapFocus } from './focusTrap';

describe('wrapFocus', () => {
  it('wraps Tab from the last item to the first', () => {
    expect(wrapFocus(3, 2, false)).toBe(0);
  });
  it('wraps Shift+Tab from the first item to the last', () => {
    expect(wrapFocus(3, 0, true)).toBe(2);
  });
  it('leaves moves inside the list to the browser', () => {
    expect(wrapFocus(3, 1, false)).toBeNull();
    expect(wrapFocus(3, 1, true)).toBeNull();
    expect(wrapFocus(3, 0, false)).toBeNull();
  });
  it('pulls focus back in when it is outside the dialog', () => {
    expect(wrapFocus(3, -1, false)).toBe(0);
    expect(wrapFocus(3, -1, true)).toBe(2);
  });
  it('does nothing when there is nothing to focus', () => {
    expect(wrapFocus(0, -1, false)).toBeNull();
  });
});
