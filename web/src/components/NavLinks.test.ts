// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import { S } from '../lib/ui/strings';
import NavLinks from './NavLinks.svelte';

describe('page links', () => {
  it('are icons named for screen readers and tooltips', () => {
    render(NavLinks, { queued: 0, unsent: 0, onpage: vi.fn(), onsearch: vi.fn() });
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual([S.nav.characters, S.nav.search, S.nav.settings, S.nav.trash]);
    for (const b of buttons) {
      expect(b.textContent?.trim()).toBe('');
      expect(b.querySelector('svg')).not.toBeNull();
      expect(b.getAttribute('title')).toBeTruthy();
    }
    expect(screen.getByRole('navigation', { name: S.nav.label })).toBeTruthy();
  });

  it('open their pages', async () => {
    const onpage = vi.fn();
    const onsearch = vi.fn();
    render(NavLinks, { queued: 0, unsent: 0, onpage, onsearch });
    await fireEvent.click(screen.getByRole('button', { name: S.nav.characters }));
    await fireEvent.click(screen.getByRole('button', { name: S.nav.settings }));
    await fireEvent.click(screen.getByRole('button', { name: S.nav.trash }));
    await fireEvent.click(screen.getByRole('button', { name: S.nav.search }));
    expect(onpage.mock.calls.map((c) => c[0])).toEqual(['library', 'settings', 'trash']);
    expect(onsearch).toHaveBeenCalledTimes(1);
  });

  it('show the queue with its count and the unsent count only when there is something', async () => {
    const onpage = vi.fn();
    render(NavLinks, { queued: 3, unsent: 2, onpage, onsearch: vi.fn() });
    const q = screen.getByRole('button', { name: S.nav.queue(3) });
    expect(q.textContent?.trim()).toBe('3');
    await fireEvent.click(q);
    expect(onpage).toHaveBeenCalledWith('queue');
    expect(screen.getByText(S.nav.unsent(2))).toBeTruthy();
  });
});
