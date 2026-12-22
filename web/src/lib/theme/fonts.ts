// SPDX-License-Identifier: AGPL-3.0-or-later
// Fonts and text sizes for each part of the UI (UI-04), without the DOM.
// They are saved on the device, not the account: a phone and a desktop want
// different sizes and have different fonts installed.

export const PARTS = ['chat', 'interface', 'code'] as const;
export type Part = (typeof PARTS)[number];

export interface Font {
  /** Empty for the default, a name in GENERIC, or a font installed on the device. */
  family: string;
  /** Pixels; null for the default. */
  size: number | null;
}
export type Fonts = Record<Part, Font>;

export const SIZES: Record<Part, { min: number; max: number; normal: number }> = {
  chat: { min: 11, max: 24, normal: 15 },
  interface: { min: 12, max: 20, normal: 15 },
  code: { min: 10, max: 24, normal: 13 },
};

export const GENERIC = {
  sans: "Arial, Helvetica, 'Liberation Sans', sans-serif",
  serif: "Georgia, 'Times New Roman', serif",
  mono: "ui-monospace, 'Cascadia Code', Menlo, Consolas, monospace",
} as const;

export function isGeneric(family: string): family is keyof typeof GENERIC {
  return Object.hasOwn(GENERIC, family);
}

export const FAMILY_KEY: Record<Part, string> = {
  chat: 'rt.font.chat',
  interface: 'rt.font.interface',
  code: 'rt.font.code',
};
export const SIZE_KEY: Record<Part, string> = {
  chat: 'rt.chat_font_size',
  interface: 'rt.font_size.interface',
  code: 'rt.font_size.code',
};

export function clampSize(part: Part, v: number): number {
  return Math.min(SIZES[part].max, Math.max(SIZES[part].min, Math.round(v)));
}

export function readFonts(get: (key: string) => string | null): Fonts {
  const font = (part: Part): Font => {
    const n = Number(get(SIZE_KEY[part]));
    return { family: get(FAMILY_KEY[part]) ?? '', size: n > 0 ? clampSize(part, n) : null };
  };
  return { chat: font('chat'), interface: font('interface'), code: font('code') };
}

/** A CSS font list for a family the user picked or typed, or '' for the default. */
export function familyCss(part: Part, family: string): string {
  if (isGeneric(family)) return GENERIC[family];
  // Only what a font name is made of, so nothing typed can end the rule.
  const names = family
    .split(',')
    .map((n) => n.replace(/[^\p{L}\p{N} _.-]/gu, '').trim())
    .filter(Boolean)
    .map((n) => `'${n}'`);
  return names.length ? [...names, part === 'code' ? 'monospace' : 'sans-serif'].join(', ') : '';
}

export function fontsCss(fonts: Fonts): string {
  const lines: string[] = [];
  const add = (name: string, value: string) => value && lines.push(`${name}: ${value};`);
  const px = (part: Part) => (fonts[part].size ? `${fonts[part].size}px` : '');
  add('--font', familyCss('interface', fonts.interface.family));
  add('--chat-font', familyCss('chat', fonts.chat.family));
  add('--mono', familyCss('code', fonts.code.family));
  add('--ui-font-size', px('interface'));
  add('--chat-font-size', px('chat'));
  add('--code-font-size', px('code'));
  add('--code-box-size', px('code'));
  return lines.length ? `:root { ${lines.join(' ')} }` : '';
}
