// SPDX-License-Identifier: AGPL-3.0-or-later

// Contrast as the page shows it, as WCAG 2 defines it. Colors are measured
// with every fade on the way up, so an opacity counts.

import type { Locator } from '@playwright/test';

export const TEXT = 4.5;
export const SHAPE = 3;

export interface Seen {
  what: string;
  ratio: number;
}

/**
 * The contrast of every piece of text inside `root`, what its text boxes hold
 * included and controls that cannot be used left out, or with `border` of
 * the element's own border against its inside and against what is around it.
 */
export function contrasts(root: Locator, border = false): Promise<Seen[]> {
  return root.evaluate((top, border) => {
    type Rgba = [number, number, number, number];
    const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
    const rgba = (css: string): Rgba => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = css;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return [r!, g!, b!, a! / 255];
    };
    const over = (t: Rgba, alpha: number, u: Rgba): Rgba => [0, 1, 2].map((i) => t[i]! * alpha + u[i]! * (1 - alpha)).concat(1) as Rgba;
    /** What `el` shows where `ink` is drawn on it, or its bare surface. */
    const shown = (el: Element | null, ink: Rgba | null): Rgba => {
      if (!el) return ink ?? [255, 255, 255, 1];
      const style = getComputedStyle(el);
      const under = shown(el.parentElement, null);
      const back = rgba(style.backgroundColor);
      let c = over(back, back[3], under);
      if (ink) c = over(ink, ink[3], c);
      return over(c, Number(style.opacity), under);
    };
    /** The same, with the fades of the elements around `el` as well. */
    const seen = (el: Element, ink: Rgba | null): Rgba => {
      let c = shown(el, ink);
      for (let p = el.parentElement; p; p = p.parentElement) c = over(c, Number(getComputedStyle(p).opacity), shown(p.parentElement, null));
      return c;
    };
    const light = (c: Rgba) => {
      const [r, g, b] = c.slice(0, 3).map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
    };
    const ratio = (a: Rgba, b: Rgba) => {
      const [x, y] = [light(a), light(b)];
      return Math.round(((Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)) * 100) / 100;
    };
    if (border) {
      const line = seen(top, rgba(getComputedStyle(top).borderTopColor));
      return [
        { what: 'border on the box', ratio: ratio(line, seen(top, null)) },
        { what: 'border on what is around it', ratio: ratio(line, seen(top.parentElement!, null)) },
      ];
    }
    /** The words `el` itself shows. */
    const words = (el: Element) => {
      if (el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && !['checkbox', 'radio', 'file'].includes(el.type))) return el.value.trim();
      return [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim()) ? el.textContent!.trim() : '';
    };
    return [...top.querySelectorAll('*')]
      .filter((el) => el.checkVisibility() && !el.closest(':disabled') && words(el))
      .map((el) => ({ what: `${el.tagName.toLowerCase()} "${words(el).slice(0, 30)}"`, ratio: ratio(seen(el, rgba(getComputedStyle(el).color)), seen(el, null)) }));
  }, border);
}

export const below = (seen: Seen[], least: number) => seen.filter((s) => s.ratio < least);
