// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { createEvent, fireEvent, render, screen } from '@testing-library/svelte';
import { beforeEach, describe, expect, it } from 'vitest';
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
