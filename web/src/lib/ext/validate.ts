// SPDX-License-Identifier: AGPL-3.0-or-later
// Checks what an extension sends. Structured clone already left out
// functions and getters, so what arrives is data, but data of any shape:
// every check copies the parts it knows into fresh objects and refuses the
// rest, so nothing unchecked travels further.

import type { IconName } from '../../components/ui/Icon.svelte';

/** Refuses a call. `message` goes to the extension's author, in English. */
export class Refused extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

export type Check<T> = (v: unknown, at: string) => T;
export type Checked<C> = C extends Check<infer T> ? T : never;

const bad = (at: string, want: string): never => {
  throw new Refused('bad_params', `${at} must be ${want}`);
};

export function isPlain(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && Object.getPrototypeOf(v) === Object.prototype;
}

export const bool: Check<boolean> = (v, at) => (typeof v === 'boolean' ? v : bad(at, 'true or false'));

export const num: Check<number> = (v, at) => (typeof v === 'number' && Number.isFinite(v) ? v : bad(at, 'a number'));

export const int =
  (min = 0, max = Number.MAX_SAFE_INTEGER): Check<number> =>
  (v, at) =>
    Number.isSafeInteger(v) && (v as number) >= min && (v as number) <= max ? (v as number) : bad(at, `a whole number from ${min} to ${max}`);

export const str =
  (max: number, pattern?: RegExp): Check<string> =>
  (v, at) => {
    if (typeof v !== 'string') return bad(at, 'text');
    if (v.length > max) throw new Refused('too_large', `${at} can be at most ${max} characters`);
    return pattern && !pattern.test(v) ? bad(at, `text that matches ${pattern.source}`) : v;
  };

export const oneOf =
  <const T extends string>(...options: T[]): Check<T> =>
  (v, at) =>
    options.includes(v as T) ? (v as T) : bad(at, options.join(', '));

export const orNull =
  <T>(check: Check<T>): Check<T | null> =>
  (v, at) =>
    v === null ? null : check(v, at);

export const list =
  <T>(check: Check<T>, max: number): Check<T[]> =>
  (v, at) => {
    if (!Array.isArray(v)) return bad(at, 'a list');
    if (v.length > max) throw new Refused('too_large', `${at} can have at most ${max} entries`);
    return v.map((x, i) => check(x, `${at}[${i}]`));
  };

type Shape = Record<string, Check<unknown>>;
type Out<R extends Shape, O extends Shape> = { [K in keyof R]: Checked<R[K]> } & { [K in keyof O]?: Checked<O[K]> };

/** An object with exactly these fields. */
export const obj =
  <R extends Shape, O extends Shape = Record<never, never>>(required: R, optional?: O): Check<Out<R, O>> =>
  (v, at) => {
    if (!isPlain(v)) return bad(at, 'an object');
    const out: Record<string, unknown> = {};
    for (const [k, value] of Object.entries(v)) {
      const isRequired = Object.hasOwn(required, k);
      if (!isRequired && !(optional && Object.hasOwn(optional, k))) throw new Refused('bad_params', `${at} has no field ${k.slice(0, 40)}`);
      // Left out and `undefined` are the same thing to an author.
      if (value !== undefined) out[k] = (isRequired ? required : optional!)[k]!(value, `${at}.${k}`);
    }
    for (const k of Object.keys(required)) if (!(k in out)) throw new Refused('bad_params', `${at}.${k} is missing`);
    return out as Out<R, O>;
  };

/** Any JSON value of at most `max` characters. The server has the exact limit. */
export const json =
  (max: number): Check<unknown> =>
  (v, at) => {
    let text: string | undefined;
    try {
      text = JSON.stringify(v);
    } catch {
      // A loop, a BigInt, or nested too deep to walk.
    }
    if (text === undefined) return bad(at, 'a JSON value');
    if (text.length > max) throw new Refused('too_large', `${at} is larger than ${max} characters`);
    return JSON.parse(text) as unknown;
  };

// ---- what a panel shows ----------------------------------------------------

type Tone = 'normal' | 'muted' | 'error' | 'warn' | 'primary' | 'danger';
interface Control {
  id: string;
  label: string;
  disabled?: boolean;
}

/** A view node as the app draws it: the SDK's `ViewNode` with an id in place of each function. */
export type Node =
  | { type: 'heading'; text: string }
  | { type: 'text' | 'badge'; text: string; tone?: Tone }
  | { type: 'section'; title?: string; children: Node[] }
  | { type: 'row'; children: Node[] }
  | { type: 'list'; items: { title: string; text?: string; children?: Node[] }[] }
  | ({ type: 'button'; tone?: Tone } & Control)
  | ({ type: 'toggle'; value: boolean } & Control)
  | ({ type: 'slider'; value: number; min: number; max: number; step?: number } & Control)
  | ({ type: 'input'; value: string; placeholder?: string; multiline?: boolean; rows?: number; live?: boolean } & Control)
  | ({ type: 'select'; value: string; options: { value: string; label: string }[] } & Control);

const MAX_NODES = 2000;
/** For one message; there are many on screen. */
const MAX_MESSAGE_NODES = 200;
const MAX_DEPTH = 8;
const LONG = 20_000;
/** What a person typed goes back into its box whole. */
const TYPED = 200_000;
const SHORT = 200;

/** A whole view of at most `max` nodes, so drawing it cannot hang the page. */
const viewOf = (max: number): Check<Node[]> => (v, at) => {
  let left = max;
  const count: Check<unknown> = (x) => {
    if (--left < 0) throw new Refused('too_large', `${at} can show at most ${max} things`);
    return x;
  };
  const nodes =
    (depth: number): Check<Node[]> =>
    (x, path) => {
      if (depth > MAX_DEPTH) throw new Refused('too_large', `${path} is nested more than ${MAX_DEPTH} deep`);
      return list((n, p) => node(count(n, p), p, depth), max)(x, path);
    };
  const text = str(LONG);
  const label = str(SHORT);
  const control = { id: str(1000), label };
  const off = { disabled: bool };

  function node(x: unknown, path: string, depth: number): Node {
    const type = isPlain(x) ? x.type : undefined;
    const as = <T extends string>(name: T) => ({ type: oneOf(name) });
    switch (type) {
      case 'heading':
        return obj({ ...as('heading'), text: label })(x, path);
      case 'text':
        return obj({ ...as('text'), text }, { tone: oneOf('normal', 'muted', 'error') })(x, path);
      case 'badge':
        return obj({ ...as('badge'), text: label }, { tone: oneOf('normal', 'warn', 'error') })(x, path);
      case 'section':
        return obj({ ...as('section'), children: nodes(depth + 1) }, { title: label })(x, path);
      case 'row':
        return obj({ ...as('row'), children: nodes(depth + 1) })(x, path);
      case 'list': {
        const item = obj({ title: label }, { text, children: nodes(depth + 1) });
        return obj({ ...as('list'), items: list((i, p) => item(count(i, p), p), max) })(x, path);
      }
      case 'button':
        return obj({ ...as('button'), ...control }, { ...off, tone: oneOf('normal', 'primary', 'danger') })(x, path);
      case 'toggle':
        return obj({ ...as('toggle'), ...control, value: bool }, off)(x, path);
      case 'slider':
        return obj({ ...as('slider'), ...control, value: num, min: num, max: num }, { ...off, step: num })(x, path);
      case 'input':
        return obj({ ...as('input'), ...control, value: str(TYPED) }, { ...off, placeholder: label, multiline: bool, rows: int(2, 30), live: bool })(x, path);
      case 'select':
        return obj({ ...as('select'), ...control, value: label, options: list(obj({ value: label, label }), 500) }, off)(x, path);
      default:
        throw new Refused('bad_params', `${path}.type is not something the app can draw`);
    }
  }
  return nodes(1)(v, at);
};

export const view = viewOf(MAX_NODES);
export const messageView = viewOf(MAX_MESSAGE_NODES);

/** Left for a later check, so one bad entry of a list does not refuse the rest. */
export const unchecked: Check<unknown> = (v) => v;

export const icon: Check<IconName> = oneOf('extension', 'edit', 'copy', 'lore', 'reroll', 'show', 'summary', 'tags', 'search', 'image', 'info');
