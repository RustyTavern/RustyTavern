// SPDX-License-Identifier: AGPL-3.0-or-later
// Color math without the DOM: contrast as WCAG 2 defines it, making a color
// readable, and finding a picture's main color.

/** WCAG AA for normal text. */
export const AA = 4.5;

type Rgb = [number, number, number];

export const isHex = (v: unknown): v is string => typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v);

const parse = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;

export function toHex(rgb: ArrayLike<number>): string {
  return '#' + [rgb[0]!, rgb[1]!, rgb[2]!].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
}

function luminance(hex: string): number {
  const [r, g, b] = parse(hex).map((c) => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** Hue in degrees, saturation and lightness from 0 to 1. */
function toHsl([r, g, b]: Rgb): [number, number, number] {
  const max = Math.max(r, g, b) / 255;
  const min = Math.min(r, g, b) / 255;
  const l = (max + min) / 2;
  const c = max - min;
  if (c === 0) return [0, 0, l];
  const [x, y, z] = [r / 255, g / 255, b / 255];
  const h = max === x ? ((y - z) / c + 6) % 6 : max === y ? (z - x) / c + 2 : (x - y) / c + 4;
  return [h * 60, c / (1 - Math.abs(2 * l - 1)), l];
}

function fromHsl(h: number, s: number, l: number): Rgb {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return 255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1)));
  };
  return [f(0), f(8), f(4)];
}

/**
 * The color itself when it reads well on every surface, else the nearest
 * lighter or darker one of the same hue that does. Surfaces so far apart
 * that nothing reads on all of them get the better of black and white.
 */
export function readable(color: string, surfaces: readonly string[]): string {
  const worst = (c: string) => Math.min(...surfaces.map((s) => contrast(c, s)));
  if (worst(color) >= AA) return color;
  const [h, s, l] = toHsl(parse(color));
  for (let step = 0.01; step <= 1; step += 0.01) {
    for (const next of [l + step, l - step]) {
      if (next < 0 || next > 1) continue;
      const c = toHex(fromHsl(h, s, next));
      if (worst(c) >= AA) return c;
    }
  }
  return worst('#ffffff') >= worst('#000000') ? '#ffffff' : '#000000';
}

const HUES = 24;
/** Less colorful than this (0 to 1) counts as gray. */
const GRAY = 0.12;
/** The part of a picture that has to be colorful for it to have a color. */
const ENOUGH = 0.01;

/**
 * The main color of a picture, from its RGBA pixels: the hue with the most
 * color in it, with vivid pixels counting for more, so hair, eyes and
 * clothes win over skin and a dull background. Null for a gray picture.
 */
export function mainColor(rgba: ArrayLike<number>): string | null {
  const bins = Array.from({ length: HUES }, () => [0, 0, 0, 0] as [number, number, number, number]);
  let opaque = 0;
  let colorful = 0;
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    if (rgba[i + 3]! < 128) continue;
    opaque++;
    const rgb: Rgb = [rgba[i]!, rgba[i + 1]!, rgba[i + 2]!];
    const chroma = (Math.max(...rgb) - Math.min(...rgb)) / 255;
    if (chroma < GRAY) continue;
    colorful++;
    const bin = bins[Math.floor((toHsl(rgb)[0] / 360) * HUES) % HUES]!;
    const weight = chroma * chroma;
    bin[0] += rgb[0] * weight;
    bin[1] += rgb[1] * weight;
    bin[2] += rgb[2] * weight;
    bin[3] += weight;
  }
  if (colorful === 0 || colorful < opaque * ENOUGH) return null;
  const top = bins.reduce((a, b) => (b[3] > a[3] ? b : a));
  return toHex([top[0] / top[3], top[1] / top[3], top[2] / top[3]]);
}
