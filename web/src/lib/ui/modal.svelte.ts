// SPDX-License-Identifier: AGPL-3.0-or-later
// The one place that decides what a click on the dim area behind a modal does
// (ui.dialog_click_outside). Esc, back and the Cancel button always work.

import type { Attachment } from 'svelte/attachments';
import { app } from '../app.svelte';
import { closable } from './back.svelte';
import { trapFocus } from './focusTrap';

export type OutsideMode = 'smart' | 'always' | 'never';

export function outsideMode(v: unknown): OutsideMode {
  return v === 'always' || v === 'never' ? v : 'smart';
}

const NON_TEXT = ['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color', 'file', 'image'];

/** True when the dialog has a field a person can type into. */
export function holdsTypedInput(root: Element): boolean {
  for (const el of root.querySelectorAll('input, textarea, select, [contenteditable]')) {
    if (el instanceof HTMLInputElement && (NON_TEXT.includes(el.type) || el.disabled || el.readOnly)) continue;
    if (el instanceof HTMLTextAreaElement && (el.disabled || el.readOnly)) continue;
    if (el instanceof HTMLElement && el.hasAttribute('contenteditable') && el.contentEditable === 'false') continue;
    return true;
  }
  return false;
}

/** Whether an outside click closes this dialog now. Smart never closes one with a typing field. */
export function closesOnOutside(mode: OutsideMode, root: Element): boolean {
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return !holdsTypedInput(root);
}

/**
 * `{@attach modal(close)}` on a modal's full-screen overlay: Esc and back close it,
 * and so does a click on the overlay itself when the setting allows. A press
 * that starts inside the dialog (a text selection drag) and ends outside never counts.
 * It also moves focus into the dialog, keeps Tab inside and gives focus back
 * to the opener on close (`fallback` when the opener is gone).
 */
export function modal(close: () => void, fallback?: () => HTMLElement | null | undefined): Attachment<HTMLElement> {
  return (el) => {
    const stop = closable(close)(el);
    const release = trapFocus(fallback)(el);
    let pressedOutside = false;
    const down = (e: PointerEvent) => {
      pressedOutside = e.target === el;
    };
    const click = (e: MouseEvent) => {
      const ok = pressedOutside && e.target === el;
      pressedOutside = false;
      if (ok && closesOnOutside(app.dialogClickOutside, el)) close();
    };
    el.addEventListener('pointerdown', down);
    el.addEventListener('click', click);
    return () => {
      el.removeEventListener('pointerdown', down);
      el.removeEventListener('click', click);
      stop?.();
      release?.();
    };
  };
}
