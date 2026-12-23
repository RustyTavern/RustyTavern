// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { AA, contrast, mainColor, readable } from './color';

const DARK = ['#15171d', '#101217'];
const LIGHT = ['#f7f8fa', '#eceef3'];

const pixels = (...runs: [string, number, number?][]) =>
  runs.flatMap(([hex, count, alpha = 255]) =>
    Array.from({ length: count }, () => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).concat(alpha)).flat(),
  );

describe('readable', () => {
  it('leaves a color that already reads well alone', () => {
    expect(readable('#e0af68', DARK)).toBe('#e0af68');
    expect(readable('#854800', LIGHT)).toBe('#854800');
  });

  it.each([
    ['dark', DARK],
    ['light', LIGHT],
  ])('brings every color up to WCAG AA on the %s theme', (_, surfaces) => {
    const steps = ['00', '40', '80', 'c0', 'ff'];
    for (const r of steps) for (const g of steps) for (const b of steps) {
      const c = readable(`#${r}${g}${b}`, surfaces);
      for (const s of surfaces) expect(contrast(c, s), `#${r}${g}${b} became ${c}`).toBeGreaterThanOrEqual(AA);
    }
  });

  it('keeps the hue: a dark blue gets lighter, not gray', () => {
    const c = readable('#000080', DARK);
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
    expect(b).toBe(255);
    expect(r).toBe(g);
    expect(r).toBeLessThan(200);
  });

  it('picks black or white when nothing reads on every surface', () => {
    expect(['#000000', '#ffffff']).toContain(readable('#ff0000', ['#000000', '#777777', '#ffffff']));
  });
});

describe('mainColor', () => {
  it('prefers a vivid part to a larger dull one', () => {
    expect(mainColor(pixels(['#806a60', 700], ['#d02040', 300]))).toBe('#d02040');
  });

  it('finds no color in a gray picture, or in one stray pixel', () => {
    expect(mainColor(pixels(['#808080', 500], ['#ffffff', 500]))).toBeNull();
    expect(mainColor(pixels(['#808080', 999], ['#ff0000', 1]))).toBeNull();
    expect(mainColor([])).toBeNull();
  });

  it('does not count what is transparent', () => {
    expect(mainColor(pixels(['#ff0000', 900, 0], ['#2060c0', 100]))).toBe('#2060c0');
  });
});
