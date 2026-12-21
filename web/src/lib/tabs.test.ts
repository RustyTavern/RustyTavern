// SPDX-License-Identifier: AGPL-3.0-or-later
// Same cases as crates/rt-client/src/tabs.rs.
import { describe, expect, it } from 'vitest';
import type { TabTarget } from './api/types';
import { activeTarget, close, emptyTabs, focus, neighbour, open, reorder, retainChats } from './tabs';

const chat = (id: number): TabTarget => ({ kind: 'chat', id });

describe('tabs', () => {
  it('opening twice focuses the same tab', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    expect(open(t, chat(1))).toBe(0);
    expect(t.tabs).toHaveLength(2);
    expect(t.active).toBe(0);
  });

  it('opens next to the active tab', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    focus(t, 0);
    open(t, chat(3));
    expect(t.tabs).toEqual([chat(1), chat(3), chat(2)]);
  });

  it('closing the front tab returns to the previous one', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    open(t, chat(3));
    focus(t, 0);
    focus(t, 2);
    close(t, 2);
    expect(activeTarget(t)).toEqual(chat(1));
  });

  it('closing another tab keeps the front one', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    open(t, chat(3));
    close(t, 0);
    expect(activeTarget(t)).toEqual(chat(3));
    close(t, 0);
    close(t, 0);
    expect(t.active).toBeNull();
  });

  it('reorder keeps the front tab', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    open(t, chat(3));
    reorder(t, 2, 0);
    expect(t.tabs).toEqual([chat(3), chat(1), chat(2)]);
    expect(activeTarget(t)).toEqual(chat(3));
  });

  it('drops tabs of deleted chats', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, { kind: 'settings' });
    open(t, chat(2));
    retainChats(t, (id) => id !== 2);
    expect(t.tabs).toEqual([chat(1), { kind: 'settings' }]);
    expect(activeTarget(t)).toEqual({ kind: 'settings' });
  });

  it('steps to the next and previous tab, wrapping', () => {
    const t = emptyTabs();
    expect(neighbour(t, 1)).toBeUndefined();
    open(t, chat(1));
    open(t, chat(2));
    open(t, chat(3));
    expect(neighbour(t, 1)).toBe(0);
    expect(neighbour(t, -1)).toBe(1);
    focus(t, 0);
    expect(neighbour(t, -1)).toBe(2);
  });
});
