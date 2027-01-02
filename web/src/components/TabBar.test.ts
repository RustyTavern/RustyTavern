// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { createEvent, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { app } from '../lib/app.svelte';
import { emptyTabs } from '../lib/tabs';
import TabBar from './TabBar.svelte';

const order = () => app.tabSet.tabs.map((t) => (t.kind === 'creator' ? t.name : t.kind));

beforeEach(() => {
  app.dragTab = null;
  app.tabSet = emptyTabs();
  app.tabSet.tabs = [
    { kind: 'creator', name: 'a' },
    { kind: 'creator', name: 'b' },
    { kind: 'creator', name: 'c' },
  ] as typeof app.tabSet.tabs;
  app.tabSet.active = 0;
});

afterEach(() => vi.restoreAllMocks());

describe('dropping on a tab (#584)', () => {
  it('reorders only while a tab is being dragged', async () => {
    render(TabBar);
    const tabs = screen.getAllByRole('tab');
    await fireEvent.dragStart(tabs[0]!);
    const over = createEvent.dragOver(tabs[2]!);
    await fireEvent(tabs[2]!, over);
    expect(over.defaultPrevented).toBe(true);
    await fireEvent.drop(tabs[2]!);
    expect(order()).toEqual(['b', 'c', 'a']);
  });

  it('ignores a file dropped on a tab, even after an earlier tab drag', async () => {
    render(TabBar);
    let tabs = screen.getAllByRole('tab');
    await fireEvent.dragStart(tabs[0]!);
    await fireEvent.drop(tabs[1]!);
    await fireEvent.dragEnd(tabs[0]!);
    const before = order();
    tabs = screen.getAllByRole('tab');
    const over = createEvent.dragOver(tabs[2]!);
    await fireEvent(tabs[2]!, over);
    expect(over.defaultPrevented).toBe(false);
    await fireEvent.drop(tabs[2]!);
    expect(order()).toEqual(before);
  });
});

describe('closing from the keyboard (#752)', () => {
  const stops = () => screen.getAllByRole('tab').map((el) => el.tabIndex);

  it('keeps the tab and its focus when unsaved changes hold it open', async () => {
    vi.spyOn(app, 'close').mockResolvedValue();
    render(TabBar);
    const tab = screen.getAllByRole('tab')[1]!;
    tab.focus();
    await fireEvent.keyDown(tab, { key: 'Delete' });
    await new Promise((r) => setTimeout(r));
    expect(order()).toEqual(['a', 'b', 'c']);
    expect(document.activeElement).toBe(tab);
  });

  it('leaves one Tab stop when the focused tab is closed elsewhere', async () => {
    render(TabBar);
    screen.getAllByRole('tab')[2]!.focus();
    await tick();
    expect(stops()).toEqual([-1, -1, 0]);
    app.tabSet.tabs.splice(2, 1);
    await tick();
    expect(stops()).toEqual([0, -1]);
  });

  it('moves focus to a neighbor when the tab menu closes a tab', async () => {
    render(TabBar);
    await fireEvent.contextMenu(screen.getAllByRole('tab')[1]!);
    await fireEvent.click(screen.getByRole('menuitem', { name: 'Close tab' }));
    await new Promise((r) => setTimeout(r));
    expect(order()).toEqual(['a', 'c']);
    expect(document.activeElement).toBe(screen.getAllByRole('tab')[1]);
  });
});
