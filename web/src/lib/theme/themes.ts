// SPDX-License-Identifier: AGPL-3.0-or-later
// Themes (UI-04), without the DOM. The built-in dark and light values are
// CSS variables in app.css; a theme of the user's own is one `theme.<id>`
// settings key that sets some of them again over one of those two.

import type { Entry, Theme, ThemeBase } from '../api/types';

/** The chosen theme: `dark`, `light` or the settings key of a theme. */
export const THEME_KEY = 'ui.theme';
export const CSS_KEY = 'ui.custom_css';
export const KEY_PREFIX = 'theme.';

/** Every color a theme can set, named as in app.css without the dashes. */
export const COLORS = [
  'bg', 'bg-2', 'panel', 'panel-2', 'border', 'text', 'muted', 'accent', 'accent-2', 'on-accent',
  'danger', 'danger-bg', 'warn-bg', 'ok', 'quote', 'em', 'user-bg', 'star',
] as const;

/** What the page shows: a built-in theme and the colors that replace its own. */
export interface Look {
  base: ThemeBase;
  colors: Record<string, string>;
}

const isBase = (v: unknown): v is ThemeBase => v === 'dark' || v === 'light';

/** Keeps the colors app.css knows, written as plain hex, and drops the rest. */
export function asLook(v: unknown): Look | null {
  const t = v as Partial<Look> | null;
  if (typeof t !== 'object' || t === null || !isBase(t.base) || typeof t.colors !== 'object' || t.colors === null) return null;
  const colors: Look['colors'] = {};
  for (const name of COLORS) {
    const c = t.colors[name];
    if (typeof c === 'string' && /^#[0-9a-f]{6}$/i.test(c)) colors[name] = c;
  }
  return { base: t.base, colors };
}

/** The user's own themes, by name. */
export function themesOf(entries: Record<string, Entry>): { key: string; name: string }[] {
  return Object.entries(entries)
    .filter(([key, e]) => key.startsWith(KEY_PREFIX) && asLook(e.value))
    .map(([key, e]) => ({ key, name: String((e.value as Theme).name) }))
    .sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
}

/** The chosen theme's id; dark when nothing is chosen or the theme is gone. */
export function chosen(entries: Record<string, Entry>): string {
  const id = entries[THEME_KEY]?.value;
  if (isBase(id)) return id;
  return typeof id === 'string' && id.startsWith(KEY_PREFIX) && asLook(entries[id]?.value) ? id : 'dark';
}

export function lookOf(entries: Record<string, Entry>): Look {
  const id = chosen(entries);
  return isBase(id) ? { base: id, colors: {} } : asLook(entries[id]?.value)!;
}

/** The rule that puts a theme's colors over the built-in ones. */
export function lookCss(look: Look): string {
  const lines = Object.entries(look.colors).map(([name, c]) => `--${name}: ${c};`);
  return lines.length ? `:root { ${lines.join(' ')} }` : '';
}
