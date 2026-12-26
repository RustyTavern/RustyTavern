// SPDX-License-Identifier: AGPL-3.0-or-later
// Picking several messages at once, to delete (#479) or remember (MEM-02). Pure functions over the
// ids in path order, so the rules are tested without a DOM.

/** The ids from `a` to `b` in path order, both included. Empty when either is not on the path. */
export function rangeBetween(order: readonly number[], a: number, b: number): number[] {
  const i = order.indexOf(a);
  const j = order.indexOf(b);
  if (i < 0 || j < 0) return [];
  return order.slice(Math.min(i, j), Math.max(i, j) + 1);
}

/**
 * Toggles `id`. With `extend` (Shift+click), picks every message from the last
 * one picked to `id` instead, the way file lists do.
 */
export function toggle(picked: ReadonlySet<number>, order: readonly number[], id: number, anchor: number | null, extend: boolean): Set<number> {
  const next = new Set(picked);
  if (extend && anchor !== null && order.includes(anchor)) {
    for (const x of rangeBetween(order, anchor, id)) next.add(x);
  } else if (next.has(id)) {
    next.delete(id);
  } else {
    next.add(id);
  }
  return next;
}

/** Fills the gaps: every message from the first picked to the last. For touch, where there is no Shift. */
export function fillRange(picked: ReadonlySet<number>, order: readonly number[]): Set<number> {
  const at = order.filter((x) => picked.has(x));
  if (at.length < 2) return new Set(picked);
  return new Set([...picked, ...rangeBetween(order, at[0]!, at[at.length - 1]!)]);
}

/** The picked ids that are still on the path, in path order. */
export function ordered(picked: ReadonlySet<number>, order: readonly number[]): number[] {
  return order.filter((x) => picked.has(x));
}

/** True when filling the range would add something. */
export function hasGaps(picked: ReadonlySet<number>, order: readonly number[]): boolean {
  const at = ordered(picked, order);
  if (at.length < 2) return false;
  return order.indexOf(at[at.length - 1]!) - order.indexOf(at[0]!) + 1 > at.length;
}

/** The run of messages from the first picked to the last. Null when nothing is picked. */
export function span(picked: ReadonlySet<number>, order: readonly number[]): { ids: number[]; gaps: boolean } | null {
  const at = ordered(picked, order);
  if (at.length === 0) return null;
  const ids = rangeBetween(order, at[0]!, at[at.length - 1]!);
  return { ids, gaps: ids.length > at.length };
}
