// SPDX-License-Identifier: AGPL-3.0-or-later
// Pure message formatting, no Svelte state, so it can be unit tested and used
// by the pseudo-locale builder.

import { PLURAL_FORMS, type Message, type Plural, type Tree } from './types';

const cache = new Map<string, Intl.PluralRules | Intl.NumberFormat | Intl.DateTimeFormat | Intl.RelativeTimeFormat>();

function cached<T extends Intl.PluralRules | Intl.NumberFormat | Intl.DateTimeFormat | Intl.RelativeTimeFormat>(
  kind: string,
  locale: string,
  opts: object | undefined,
  make: () => T,
): T {
  const id = `${kind}|${locale}|${opts ? JSON.stringify(opts) : ''}`;
  let f = cache.get(id) as T | undefined;
  if (!f) {
    f = make();
    cache.set(id, f);
  }
  return f;
}

export function pluralRules(locale: string): Intl.PluralRules {
  return cached('plural', locale, undefined, () => new Intl.PluralRules(locale));
}
export function numberFormat(locale: string, opts?: Intl.NumberFormatOptions): Intl.NumberFormat {
  return cached('number', locale, opts, () => new Intl.NumberFormat(locale, opts));
}
export function dateFormat(locale: string, opts?: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  return cached('date', locale, opts, () => new Intl.DateTimeFormat(locale, opts));
}
export function relativeFormat(locale: string, opts?: Intl.RelativeTimeFormatOptions): Intl.RelativeTimeFormat {
  return cached('relative', locale, opts, () => new Intl.RelativeTimeFormat(locale, opts));
}

export function isPlural(m: unknown): m is Plural {
  if (typeof m !== 'object' || m === null || typeof (m as Plural).other !== 'string') return false;
  return Object.entries(m).every(([k, v]) => (PLURAL_FORMS as readonly string[]).includes(k) && typeof v === 'string');
}

/** The message at a dotted key, or undefined when the catalog has none. */
export function lookup(tree: Tree | undefined, key: string): Message | undefined {
  let node: Message | Tree | undefined = tree;
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null || isPlural(node)) return undefined;
    node = (node as Tree)[part];
  }
  return typeof node === 'string' || isPlural(node) ? node : undefined;
}

export type Params = Record<string, string | number>;

/**
 * Fill a message. Numbers are formatted for the locale; a placeholder with no
 * value is left as written so the gap is visible instead of silently empty.
 */
export function format(locale: string, msg: Message, params: Params = {}): string {
  let text: string;
  if (typeof msg === 'string') {
    text = msg;
  } else {
    const count = Number(params.count ?? 0);
    const form = pluralRules(locale).select(count) as keyof Plural;
    text = (count === 0 ? msg.zero : undefined) ?? msg[form] ?? msg.other;
  }
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => {
    const v = params[name];
    if (v === undefined) return whole;
    return typeof v === 'number' ? numberFormat(locale).format(v) : v;
  });
}

/** Every dotted key in a catalog, for tests and the pseudo-locale. */
export function keysOf(tree: Tree, prefix = ''): string[] {
  const out: string[] = [];
  for (const [k, v] of Object.entries(tree)) {
    if (typeof v === 'string' || isPlural(v)) out.push(prefix + k);
    else out.push(...keysOf(v, `${prefix}${k}.`));
  }
  return out;
}
