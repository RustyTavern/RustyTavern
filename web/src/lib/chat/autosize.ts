// SPDX-License-Identifier: AGPL-3.0-or-later
// Height for a text box that grows with its text, up to a number of rows.

export interface Fit {
  height: number;
  scroll: boolean;
}

/**
 * The height that shows all of `scrollHeight`, capped at `maxRows` lines.
 * Null when the box is not laid out (inside a hidden tab, or a phone panel
 * that is not shown): it measures 0 there, and sizing it to that would
 * leave a collapsed box once it is shown again.
 */
export function fitHeight(scrollHeight: number, lineHeight: number, maxRows: number, laidOut: boolean): Fit | null {
  if (!laidOut || scrollHeight <= 0) return null;
  const max = lineHeight * maxRows + 16;
  return { height: Math.min(scrollHeight, max), scroll: scrollHeight > max };
}
