// SPDX-License-Identifier: AGPL-3.0-or-later
// Keeps keyboard focus inside a modal dialog and gives it back to the page
// when the dialog closes, so a keyboard or screen reader user is never left
// behind the backdrop.
import type { Attachment } from 'svelte/attachments';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Where Tab goes from item `index` of `count` focusable items, or null when
 * the browser's own order is already right. An index of -1 means focus is
 * outside the list.
 */
export function wrapFocus(count: number, index: number, shift: boolean): number | null {
  if (count === 0) return null;
  if (index < 0) return shift ? count - 1 : 0;
  if (shift && index === 0) return count - 1;
  if (!shift && index === count - 1) return 0;
  return null;
}

/**
 * `{@attach trapFocus()}` on a dialog. Focuses the element marked
 * `data-autofocus` (else the first focusable one), wraps Tab at both ends
 * and restores the earlier focus on close. When that element is gone (an
 * Approve button that the dialog replaced), focus goes to `fallback`.
 */
export function trapFocus(fallback?: () => HTMLElement | null | undefined): Attachment<HTMLElement> {
  return (el) => {
    const before = document.activeElement as HTMLElement | null;
    const items = () => Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE));
    (el.querySelector<HTMLElement>('[data-autofocus]') ?? items()[0])?.focus();

    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Tab') return;
      const list = items();
      const to = wrapFocus(list.length, list.indexOf(document.activeElement as HTMLElement), e.shiftKey);
      if (to === null) return;
      e.preventDefault();
      list[to]!.focus();
    };
    el.addEventListener('keydown', onKey);
    return () => {
      el.removeEventListener('keydown', onKey);
      if (before?.isConnected && before !== document.body) before.focus();
      else fallback?.()?.focus();
    };
  };
}
