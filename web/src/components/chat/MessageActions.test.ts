// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import { t } from '../../lib/i18n/index.svelte';
import MessageActions from './MessageActions.svelte';

function setup(over: Partial<{ hasLore: boolean; loreShown: boolean; isLast: boolean; hidden: boolean }> = {}) {
  const on = { onedit: vi.fn(), oncopy: vi.fn(), onlore: vi.fn(), onhide: vi.fn(), onbranch: vi.fn(), oncopychat: vi.fn(), ondelete: vi.fn(), onselect: vi.fn(), onsummarize: vi.fn() };
  render(MessageActions, { hasLore: true, loreShown: false, isLast: false, hidden: false, ...over, ...on });
  return on;
}

describe('message actions', () => {
  it('shows icons only, each with a name and a tooltip', () => {
    setup();
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual([
      t('chat.message.edit'),
      t('chat.message.copyText'),
      t('chat.message.loreShow'),
      t('chat.message.hide'),
      t('chat.message.branch'),
      t('chat.message.copyChat'),
      t('chat.select.start'),
      t('summary.upToHere'),
      t('chat.message.delFrom'),
    ]);
    for (const b of buttons) {
      expect(b.textContent?.trim()).toBe('');
      expect(b.querySelector('svg[aria-hidden="true"]')).not.toBeNull();
      expect(b.getAttribute('title')).toBe(b.getAttribute('aria-label'));
    }
  });

  it('runs the matching action', async () => {
    const on = setup();
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.edit') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.copyText') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.loreShow') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.hide') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.branch') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.copyChat') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.select.start') }));
    await fireEvent.click(screen.getByRole('button', { name: t('summary.upToHere') }));
    await fireEvent.click(screen.getByRole('button', { name: t('chat.message.delFrom') }));
    for (const f of Object.values(on)) expect(f).toHaveBeenCalledTimes(1);
  });

  it('names delete by what it removes', () => {
    setup({ isLast: true });
    // Nothing comes after the newest message, so only it goes.
    expect(screen.getByRole('button', { name: t('chat.message.del') })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t('chat.message.delFrom') })).toBeNull();
    expect(screen.queryByRole('button', { name: t('chat.message.branch') })).toBeNull();
  });

  it('marks the lore button while lore is shown, and hides it where there is none', () => {
    setup({ loreShown: true });
    expect(screen.getByRole('button', { name: t('chat.message.loreHide') }).getAttribute('aria-pressed')).toBe('true');
  });

  it('offers to send a hidden message to the model again', () => {
    setup({ hidden: true });
    expect(screen.getByRole('button', { name: t('chat.message.unhide') })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t('chat.message.hide') })).toBeNull();
  });

  it('has no lore button on a message without lore', () => {
    setup({ hasLore: false });
    expect(screen.queryByRole('button', { name: t('chat.message.loreShow') })).toBeNull();
  });

  it('uses the word the Branches box uses', () => {
    expect(t('chat.branches.one', { action: t('chat.message.branch') })).toContain(`"${t('chat.message.branch')}"`);
    expect(t('chat.message.copyChat')).not.toMatch(/branch|new chat/i);
  });
});
