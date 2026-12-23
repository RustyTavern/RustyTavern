// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import { t } from '../lib/i18n/index.svelte';
import NavLinks from './NavLinks.svelte';

describe('page links', () => {
  it('are icons named for screen readers and tooltips', () => {
    render(NavLinks, { queued: 0, unsent: 0, onunsent: vi.fn(), onpage: vi.fn(), onsearch: vi.fn() });
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual([t('shell.nav.characters'), t('shell.nav.tags'), t('shell.nav.search'), t('shell.nav.settings'), t('shell.nav.trash')]);
    for (const b of buttons) {
      expect(b.textContent?.trim()).toBe('');
      expect(b.querySelector('svg')).not.toBeNull();
      expect(b.getAttribute('title')).toBeTruthy();
    }
    expect(screen.getByRole('navigation', { name: t('shell.nav.label') })).toBeTruthy();
  });

  it('open their pages', async () => {
    const onpage = vi.fn();
    const onsearch = vi.fn();
    render(NavLinks, { queued: 0, unsent: 0, onunsent: vi.fn(), onpage, onsearch });
    await fireEvent.click(screen.getByRole('button', { name: t('shell.nav.characters') }));
    await fireEvent.click(screen.getByRole('button', { name: t('shell.nav.tags') }));
    await fireEvent.click(screen.getByRole('button', { name: t('shell.nav.settings') }));
    await fireEvent.click(screen.getByRole('button', { name: t('shell.nav.trash') }));
    await fireEvent.click(screen.getByRole('button', { name: t('shell.nav.search') }));
    expect(onpage.mock.calls.map((c) => c[0])).toEqual(['library', 'tags', 'settings', 'trash']);
    expect(onsearch).toHaveBeenCalledTimes(1);
  });

  it('show the queue with its count and the unsent count only when there is something', async () => {
    const onpage = vi.fn();
    render(NavLinks, { queued: 3, unsent: 2, onunsent: vi.fn(), onpage, onsearch: vi.fn() });
    const q = screen.getByRole('button', { name: t('shell.nav.queue', { count: 3 }) });
    expect(q.textContent?.trim()).toBe('3');
    await fireEvent.click(q);
    expect(onpage).toHaveBeenCalledWith('queue');
    expect(screen.getByText(t('shell.nav.unsent', { count: 2 }))).toBeTruthy();
  });
});
