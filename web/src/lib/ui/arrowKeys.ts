// SPDX-License-Identifier: AGPL-3.0-or-later
// The keys that move focus inside a menu or a row of tabs (#752).
import type { Attachment } from 'svelte/attachments';
import { closable } from './back.svelte';

export const MENU_KEYS = { next: 'ArrowDown', previous: 'ArrowUp' };
export const TAB_KEYS = { next: 'ArrowRight', previous: 'ArrowLeft' };

/**
 * Where a key press moves focus from item `index` of `count`, or null when the
 * key is not one of ours. An index of -1 means no item has focus.
 */
export function arrowTo(e: KeyboardEvent, keys: typeof MENU_KEYS, count: number, index: number): number | null {
  if (!count || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return null;
  if (e.key === 'Home') return 0;
  if (e.key === 'End') return count - 1;
  if (e.key === keys.next) return (index + 1) % count;
  if (e.key === keys.previous) return index <= 0 ? count - 1 : index - 1;
  return null;
}

/** Moves focus for an arrow, Home or End, and returns the item it went to. */
function moveFocus(e: KeyboardEvent, keys: typeof MENU_KEYS, items: HTMLElement[]): HTMLElement | null {
  const to = arrowTo(e, keys, items.length, items.indexOf(document.activeElement as HTMLElement));
  if (to === null) return null;
  e.preventDefault();
  items[to]!.focus();
  return items[to]!;
}

/**
 * `{@attach menu(close)}` on a `role="menu"`. Focuses the first item, moves
 * with the arrows, Home and End, and closes on Esc, back and Tab. Focus goes
 * back to the button beside the menu, or to what had it before.
 */
export function menu(close: () => void): Attachment<HTMLElement> {
  return (el) => {
    const opener = el.parentElement?.querySelector<HTMLElement>(':scope > [aria-haspopup="menu"]') ?? (document.activeElement as HTMLElement | null);
    const items = () => Array.from(el.querySelectorAll<HTMLElement>('[role="menuitem"]:not(:disabled)'));
    const leave = () => {
      opener?.focus();
      close();
    };
    const stop = closable(leave)(el);
    items()[0]?.focus();

    const key = (e: KeyboardEvent) => {
      // The browser's own Tab then goes on from the opener.
      if (e.key === 'Tab') leave();
      else moveFocus(e, MENU_KEYS, items());
    };
    // Before the item's own click: a dialog or panel it opens takes focus from
    // the opener, and gives it back there.
    const choose = (e: MouseEvent) => {
      if ((e.target as Element).closest('[role="menuitem"]')) opener?.focus();
    };
    el.addEventListener('keydown', key);
    el.addEventListener('click', choose, true);
    return () => {
      el.removeEventListener('keydown', key);
      el.removeEventListener('click', choose, true);
      stop?.();
    };
  };
}

/**
 * `{@attach tabKeys()}` around a row of `role="tab"` buttons: Left, Right, Home
 * and End move focus. They also show the tab, unless `show` is false.
 */
export function tabKeys({ show = true } = {}): Attachment<HTMLElement> {
  return (el) => {
    const key = (e: KeyboardEvent) => {
      if (!(e.target as Element).matches('[role="tab"]')) return;
      const to = moveFocus(e, TAB_KEYS, Array.from(el.querySelectorAll<HTMLElement>('[role="tab"]')));
      if (show) to?.click();
    };
    el.addEventListener('keydown', key);
    return () => el.removeEventListener('keydown', key);
  };
}
