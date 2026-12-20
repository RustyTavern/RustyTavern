// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import { S } from '../../lib/ui/strings';
import MessageActions from './MessageActions.svelte';

function setup(over: Partial<{ hasLore: boolean; loreShown: boolean; isLast: boolean }> = {}) {
  const on = { onedit: vi.fn(), oncopy: vi.fn(), onlore: vi.fn(), onbranch: vi.fn(), oncopychat: vi.fn(), ondelete: vi.fn() };
  render(MessageActions, { hasLore: true, loreShown: false, isLast: false, ...over, ...on });
  return on;
}

describe('message actions', () => {
  it('shows icons only, each with a name and a tooltip', () => {
    setup();
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual([
      S.message.edit,
      S.message.copyText,
      S.message.loreShow,
      S.message.branch,
      S.message.copyChat,
      S.message.delFrom,
    ]);
    for (const b of buttons) {
      expect(b.textContent?.trim()).toBe('');
      expect(b.querySelector('svg[aria-hidden="true"]')).not.toBeNull();
      expect(b.getAttribute('title')).toBe(b.getAttribute('aria-label'));
    }
  });

  it('runs the matching action', async () => {
    const on = setup();
    await fireEvent.click(screen.getByRole('button', { name: S.message.edit }));
    await fireEvent.click(screen.getByRole('button', { name: S.message.copyText }));
    await fireEvent.click(screen.getByRole('button', { name: S.message.loreShow }));
    await fireEvent.click(screen.getByRole('button', { name: S.message.branch }));
    await fireEvent.click(screen.getByRole('button', { name: S.message.copyChat }));
    await fireEvent.click(screen.getByRole('button', { name: S.message.delFrom }));
    for (const f of Object.values(on)) expect(f).toHaveBeenCalledTimes(1);
  });

  it('names delete by what it removes', () => {
    setup({ isLast: true });
    // Nothing comes after the newest message, so only it goes.
    expect(screen.getByRole('button', { name: S.message.del })).toBeTruthy();
    expect(screen.queryByRole('button', { name: S.message.delFrom })).toBeNull();
    expect(screen.queryByRole('button', { name: S.message.branch })).toBeNull();
  });

  it('marks the lore button while lore is shown, and hides it where there is none', () => {
    setup({ loreShown: true });
    expect(screen.getByRole('button', { name: S.message.loreHide }).getAttribute('aria-pressed')).toBe('true');
  });

  it('has no lore button on a message without lore', () => {
    setup({ hasLore: false });
    expect(screen.queryByRole('button', { name: S.message.loreShow })).toBeNull();
  });

  it('uses the word the Branches box uses', () => {
    expect(S.branches.one()).toContain(`"${S.message.branch}"`);
    expect(S.message.copyChat).not.toMatch(/branch|new chat/i);
  });
});
