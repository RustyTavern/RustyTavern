// SPDX-License-Identifier: AGPL-3.0-or-later
// Same cases as crates/rt-client/src/tabs.rs.
import { describe, expect, it } from 'vitest';
import type { TabTarget } from './api/types';
import {
  activeTarget,
  close,
  dock,
  emptyTabs,
  focus,
  focusPane,
  focusedIndex,
  isSettingsPage,
  neighbour,
  normalize,
  open,
  openBeside,
  openMain,
  reorder,
  replace,
  retainChats,
  sideTarget,
  swap,
  undock,
} from './tabs';

const chat = (id: number): TabTarget => ({ kind: 'chat', id });
const conn: TabTarget = { kind: 'connections' };
const presets: TabTarget = { kind: 'presets' };

function split() {
  const t = emptyTabs();
  open(t, chat(1));
  open(t, chat(2));
  openBeside(t, conn);
  return t;
}

describe('tabs', () => {
  it('opening twice focuses the same tab', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    expect(open(t, chat(1))).toBe(0);
    expect(t.tabs).toHaveLength(2);
    expect(t.active).toBe(0);
  });

  it('a creator has one tab however it is spelled', () => {
    const t = emptyTabs();
    for (const name of ['Mira', ' MIRA ', 'Bo']) open(t, { kind: 'creator', name });
    expect(t.tabs).toEqual([{ kind: 'creator', name: 'Mira' }, { kind: 'creator', name: 'Bo' }]);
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

  it('steps within the focused pane', () => {
    const t = split();
    expect(neighbour(t, 1)).toBe(((t.side ?? 0) + 1) % t.tabs.length);
  });
});

describe('split view', () => {
  it('open beside docks and focuses the side pane', () => {
    const t = split();
    expect(activeTarget(t)).toEqual(chat(2));
    expect(sideTarget(t)).toEqual(conn);
    expect(t.focused).toBe('side');
    expect(focusedIndex(t)).toBe(t.side);
  });

  it('docking the front tab brings back the previous one', () => {
    const t = emptyTabs();
    open(t, chat(1));
    open(t, chat(2));
    dock(t, 1);
    expect(activeTarget(t)).toEqual(chat(1));
    expect(sideTarget(t)).toEqual(chat(2));
  });

  it('a lone tab cannot be docked', () => {
    const t = emptyTabs();
    open(t, chat(1));
    dock(t, 0);
    expect(t.active).toBe(0);
    expect(t.side).toBeNull();
  });

  it('tabs open in the focused pane', () => {
    const t = split();
    open(t, presets);
    expect(sideTarget(t)).toEqual(presets);
    expect(activeTarget(t)).toEqual(chat(2));
    expect(t.tabs).toContainEqual(conn);
    focusPane(t, 'main');
    open(t, chat(3));
    expect(activeTarget(t)).toEqual(chat(3));
    expect(sideTarget(t)).toEqual(presets);
  });

  it("focusing the other pane's tab moves the focus, not the tab", () => {
    const t = split();
    focus(t, t.active!);
    expect(t.focused).toBe('main');
    expect(sideTarget(t)).toEqual(conn);
  });

  it('closing the side tab closes the side pane', () => {
    const t = split();
    close(t, t.side!);
    expect(t.side).toBeNull();
    expect(t.focused).toBe('main');
    expect(activeTarget(t)).toEqual(chat(2));
  });

  it('closing the main tab keeps the side pane', () => {
    const t = split();
    close(t, t.active!);
    expect(activeTarget(t)).toEqual(chat(1));
    expect(sideTarget(t)).toEqual(conn);
  });

  it('closing the last main tab moves the side tab to main', () => {
    const t = emptyTabs();
    open(t, chat(1));
    openBeside(t, chat(2));
    close(t, 0);
    expect(t.tabs).toEqual([chat(2)]);
    expect(t.active).toBe(0);
    expect(t.side).toBeNull();
    expect(t.focused).toBe('main');
  });

  it('closing an earlier tab keeps both panes', () => {
    const t = split();
    focusPane(t, 'main');
    open(t, chat(3));
    close(t, 0);
    expect(activeTarget(t)).toEqual(chat(3));
    expect(sideTarget(t)).toEqual(conn);
  });

  it('swap exchanges the panes', () => {
    const t = split();
    swap(t);
    expect(activeTarget(t)).toEqual(conn);
    expect(sideTarget(t)).toEqual(chat(2));
    expect(t.focused).toBe('main');
  });

  it('undock keeps the tab open', () => {
    const t = split();
    undock(t);
    expect(t.side).toBeNull();
    expect(t.focused).toBe('main');
    expect(t.tabs).toContainEqual(conn);
    expect(activeTarget(t)).toEqual(chat(2));
  });

  it('replace reuses the side pane', () => {
    const t = split();
    const n = t.tabs.length;
    replace(t, t.side!, presets);
    expect(sideTarget(t)).toEqual(presets);
    expect(t.tabs).toHaveLength(n);
    expect(t.tabs).not.toContainEqual(conn);
    expect(t.history).not.toContain('connections');
  });

  it('replace with an open tab drops the old one', () => {
    const t = split();
    replace(t, t.side!, chat(1));
    expect(sideTarget(t)).toEqual(chat(1));
    expect(activeTarget(t)).toEqual(chat(2));
    expect(t.tabs).not.toContainEqual(conn);
  });

  it('open main leaves the side pane', () => {
    const t = emptyTabs();
    open(t, chat(1));
    openBeside(t, { kind: 'settings' });
    openMain(t, presets);
    expect(activeTarget(t)).toEqual(presets);
    expect(sideTarget(t)).toEqual({ kind: 'settings' });
    expect(t.focused).toBe('main');
  });

  it('reorder keeps both panes', () => {
    const t = split();
    reorder(t, 0, 2);
    expect(activeTarget(t)).toEqual(chat(2));
    expect(sideTarget(t)).toEqual(conn);
  });

  it('loads a tab set saved before split view', () => {
    const t = normalize(JSON.parse('{"tabs":[{"kind":"chat","id":1}],"active":0,"history":["chat:1"]}'));
    expect(t.side).toBeNull();
    expect(t.focused).toBe('main');
  });

  it('knows the settings pages', () => {
    expect(isSettingsPage({ kind: 'world_info' })).toBe(true);
    expect(isSettingsPage({ kind: 'memory' })).toBe(true);
    expect(isSettingsPage({ kind: 'settings' })).toBe(false);
    expect(isSettingsPage(chat(1))).toBe(false);
  });
});
