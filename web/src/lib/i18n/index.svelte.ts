// SPDX-License-Identifier: AGPL-3.0-or-later
// The UI string catalog (docs/i18n.md). Every piece of text the interface
// shows comes from `t()`; user content and anything sent to a model never
// does. The locale is rune state, so changing it rerenders every label.

import { en } from './en';
import { dateFormat, format, lookup, numberFormat, relativeFormat, type Params } from './format';
import { pseudoCatalog } from './pseudo';
import type { Args, DeepPartial, Key, ParamsOf, Tree } from './types';

export type { Key, PlainKey } from './types';

export const SOURCE_LOCALE = 'en';
export const PSEUDO_LOCALE = 'en-XA';

/** Locales a person can pick. Others load on demand and fall back to English. */
const loaders: Record<string, () => Promise<DeepPartial<typeof en>>> = {};

export function availableLocales(): string[] {
  return [SOURCE_LOCALE, ...Object.keys(loaders)];
}

const state = $state<{ locale: string; messages: Tree | undefined }>({ locale: SOURCE_LOCALE, messages: undefined });

export function locale(): string {
  return state.locale;
}

/**
 * Switch the locale. Unknown locales stay on English. `en-XA` is the
 * pseudo-locale for tests and layout checks.
 */
export async function setLocale(tag: string): Promise<void> {
  if (tag === PSEUDO_LOCALE) {
    state.messages = pseudoCatalog(en);
    state.locale = tag;
    return;
  }
  // The tag can come from the page address, where `__proto__` is a name too.
  const own = Object.hasOwn(loaders, tag) ? loaders[tag] : undefined;
  const load = typeof own === 'function' ? own : undefined;
  state.messages = load ? ((await load()) as Tree) : undefined;
  state.locale = load ? tag : SOURCE_LOCALE;
}

/** Pick the locale from a `?locale=` URL parameter, for e2e and layout checks. */
export async function initLocale(search: string): Promise<void> {
  const tag = new URLSearchParams(search).get('locale');
  if (tag) await setLocale(tag);
}

const warned = new Set<string>();

/** The text for a key in the current locale, falling back to English. */
export function t<K extends Key>(key: K, ...args: Args<K>): string {
  const msg = lookup(state.messages, key) ?? lookup(en, key);
  if (msg === undefined) {
    // Only reachable through a cast or a dynamic key; show the key so it gets noticed.
    if (!warned.has(key)) {
      warned.add(key);
      console.warn(`i18n: no message for ${key}`);
    }
    return key;
  }
  return format(state.locale, msg, args[0] as Params | undefined);
}

/**
 * The text for a key built at runtime, such as one named after a server error
 * code. Undefined when the catalog has no message there or `params` lacks one
 * of its placeholders, so the caller can fall back to something whole.
 */
export function tDynamic(key: string, params: Params = {}): string | undefined {
  const msg = lookup(state.messages, key) ?? lookup(en, key);
  if (msg === undefined) return undefined;
  const templates = typeof msg === 'string' ? [msg] : Object.values(msg);
  for (const tpl of templates) {
    for (const m of tpl.matchAll(/\{(\w+)\}/g)) if (params[m[1] ?? ''] === undefined) return undefined;
  }
  return format(state.locale, msg, params);
}

const SLOT = '\u0000';

/**
 * The text before and after one placeholder, so a component can put markup
 * (a <code>, a link) in the gap without the message holding any HTML.
 */
export function around<K extends Key>(key: K, slot: ParamsOf<K>, ...args: Args<K>): [string, string] {
  const params = { ...(args[0] as Params | undefined), [slot as string]: SLOT } as Params;
  const text = t(key, ...([params] as unknown as Args<K>));
  const at = text.indexOf(SLOT);
  return at === -1 ? [text, ''] : [text.slice(0, at), text.slice(at + SLOT.length)];
}

/** One piece of a message split by `slots()`: text, or the name of a placeholder to fill with markup. */
export type Piece<P> = { text: string; slot: null } | { text: ''; slot: P };

/**
 * A message cut at several placeholders, in the order the locale puts them,
 * for text with more than one piece of markup (`around()` handles one).
 */
export function slots<K extends Key>(key: K, names: readonly ParamsOf<K>[], ...args: Args<K>): Piece<ParamsOf<K>>[] {
  const params = { ...(args[0] as Params | undefined) } as Params;
  names.forEach((n, i) => (params[n as string] = `\u0001${i}\u0001`));
  const text = t(key, ...([params] as unknown as Args<K>));
  return text.split(/\u0001(\d+)\u0001/).flatMap((part, i): Piece<ParamsOf<K>>[] => {
    if (i % 2 === 1) return [{ text: '', slot: names[Number(part)] as ParamsOf<K> }];
    return part ? [{ text: part, slot: null }] : [];
  });
}

/** Numbers and dates for the current locale. Use these, never toLocale*String(). */
export const fmt = {
  number: (n: number, opts?: Intl.NumberFormatOptions) => numberFormat(state.locale, opts).format(n),
  date: (d: Date | number, opts: Intl.DateTimeFormatOptions = { dateStyle: 'medium' }) =>
    dateFormat(state.locale, opts).format(d),
  time: (d: Date | number, opts: Intl.DateTimeFormatOptions = { timeStyle: 'short' }) =>
    dateFormat(state.locale, opts).format(d),
  dateTime: (d: Date | number, opts: Intl.DateTimeFormatOptions = { dateStyle: 'medium', timeStyle: 'short' }) =>
    dateFormat(state.locale, opts).format(d),
  /** "3 minutes ago", "in 2 days": the largest whole unit. */
  relative: (d: Date | number, now: Date | number = Date.now()) => {
    const secs = Math.round((Number(d) - Number(now)) / 1000);
    const units: [Intl.RelativeTimeFormatUnit, number][] = [
      ['year', 31_536_000],
      ['month', 2_592_000],
      ['week', 604_800],
      ['day', 86_400],
      ['hour', 3_600],
      ['minute', 60],
    ];
    const rtf = relativeFormat(state.locale, { numeric: 'auto' });
    for (const [unit, size] of units) {
      if (Math.abs(secs) >= size) return rtf.format(Math.trunc(secs / size), unit);
    }
    return rtf.format(secs, 'second');
  },
};
