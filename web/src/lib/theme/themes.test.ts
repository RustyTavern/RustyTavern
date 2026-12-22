// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Entry } from '../api/types';
import { SIZE_KEY, familyCss, fontsCss, readFonts } from './fonts';
import { asLook, chosen, lookCss, lookOf, themesOf } from './themes';

const entries = (o: Record<string, unknown>) => Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, rev: 1 } as Entry]));
const mine = { name: 'Mine', base: 'light', colors: { bg: '#112233' } };

describe('themes', () => {
  it('falls back to dark for no choice, a broken one or a deleted theme', () => {
    for (const e of [{}, { 'ui.theme': 'sepia' }, { 'ui.theme': 'theme.gone' }, { 'ui.theme': 'theme.a', 'theme.a': { name: 'x' } }]) {
      expect(chosen(entries(e))).toBe('dark');
      expect(lookOf(entries(e))).toEqual({ base: 'dark', colors: {} });
    }
  });

  it('shows a theme over its base', () => {
    const e = entries({ 'ui.theme': 'theme.a', 'theme.a': mine });
    expect(lookOf(e)).toEqual({ base: 'light', colors: { bg: '#112233' } });
    expect(lookCss(lookOf(e))).toBe(':root { --bg: #112233; }');
    expect(lookOf(entries({ 'ui.theme': 'light' }))).toEqual({ base: 'light', colors: {} });
  });

  it('drops unknown names and anything that is not a hex color', () => {
    expect(asLook({ base: 'dark', colors: { bg: 'red; } * { display: none', text: '#ABCDEF', kb: '#123456' } })).toEqual({ base: 'dark', colors: { text: '#ABCDEF' } });
  });

  it('lists the themes by name', () => {
    const list = themesOf(entries({ 'theme.b': { ...mine, name: 'Zed' }, 'theme.a': mine, 'theme.c': 1, 'ui.theme': 'dark' }));
    expect(list.map((t) => t.name)).toEqual(['Mine', 'Zed']);
  });
});

describe('fonts', () => {
  it('reads the old chat size key and keeps sizes in range', () => {
    const store: Record<string, string> = { 'rt.chat_font_size': '18', [SIZE_KEY.code]: '400', [SIZE_KEY.interface]: 'x' };
    const f = readFonts((k) => store[k] ?? null);
    expect([f.chat.size, f.code.size, f.interface.size]).toEqual([18, 24, null]);
    expect(fontsCss(f)).toBe(':root { --chat-font-size: 18px; --code-font-size: 24px; --code-box-size: 24px; }');
  });

  it('writes nothing for the defaults', () => {
    expect(fontsCss(readFonts(() => null))).toBe('');
  });

  it('quotes a typed font name and strips what could end the rule', () => {
    expect(familyCss('chat', 'Atkinson Hyperlegible, Noto Sans')).toBe("'Atkinson Hyperlegible', 'Noto Sans', sans-serif");
    expect(familyCss('code', "x'; } body { color: red")).toBe("'x  body  color red', monospace");
    expect(familyCss('chat', ' , ')).toBe('');
    expect(familyCss('chat', 'constructor')).toBe("'constructor', sans-serif");
  });
});
