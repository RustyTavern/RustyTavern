// SPDX-License-Identifier: AGPL-3.0-or-later
// Horizontal finger swipe on an element, for stepping through alternate
// replies. Uses plain touch events and never calls preventDefault, so
// vertical scrolling and text selection keep working.

import type { Attachment } from 'svelte/attachments';

/** Fewest pixels a swipe has to travel sideways. */
export const SWIPE_MIN_PX = 60;
/** How much further sideways than up or down it has to go, so a scroll is not a swipe. */
export const SWIPE_RATIO = 1.5;
/** A slow drag is a selection or a read, not a swipe. */
export const SWIPE_MAX_MS = 700;

/** -1 for a swipe to the right (previous), 1 for a swipe to the left (next), 0 for neither. */
export function swipeDirection(dx: number, dy: number, ms: number): -1 | 0 | 1 {
  if (ms > SWIPE_MAX_MS || Math.abs(dx) < SWIPE_MIN_PX || Math.abs(dx) < Math.abs(dy) * SWIPE_RATIO) return 0;
  return dx < 0 ? 1 : -1;
}

/** Parts that scroll or take input sideways keep their own gestures. */
const OWN_GESTURE = 'a, button, input, textarea, select, pre, table, [contenteditable="true"], [data-no-swipe]';

/** `{@attach onSwipe(dir => ...)}`; `enabled` is read at the end of each gesture. */
export function onSwipe(handler: (dir: -1 | 1) => void, enabled: () => boolean = () => true): Attachment<HTMLElement> {
  return (el) => {
    let start: { x: number; y: number; at: number } | null = null;
    const down = (e: TouchEvent) => {
      const target = e.target as Element | null;
      const t = e.touches[0];
      start = t && e.touches.length === 1 && !target?.closest(OWN_GESTURE) ? { x: t.clientX, y: t.clientY, at: Date.now() } : null;
    };
    const up = (e: TouchEvent) => {
      const s = start;
      start = null;
      const t = e.changedTouches[0];
      if (!s || !t || !enabled()) return;
      if (window.getSelection()?.toString()) return;
      const dir = swipeDirection(t.clientX - s.x, t.clientY - s.y, Date.now() - s.at);
      if (dir) handler(dir);
    };
    const cancel = () => (start = null);
    el.addEventListener('touchstart', down, { passive: true });
    el.addEventListener('touchend', up, { passive: true });
    el.addEventListener('touchcancel', cancel, { passive: true });
    return () => {
      el.removeEventListener('touchstart', down);
      el.removeEventListener('touchend', up);
      el.removeEventListener('touchcancel', cancel);
    };
  };
}
