// SPDX-License-Identifier: AGPL-3.0-or-later
// The part of the Handlebars template language that extension templates
// use: {{value}}, {{{value}}}, {{#each}}, {{#if}} and {{else}}.

import { fault } from './port';

type Scope = { self: unknown; index?: number };

const TAG = /{{{\s*([^{}]+?)\s*}}}|{{\s*([^{}]+?)\s*}}/g;
const ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

function look(path: string, scope: Scope): unknown {
  if (path === '@index') return scope.index;
  let v: unknown = scope.self;
  for (const key of path.split('.')) {
    if (key === 'this') continue;
    v = v !== null && typeof v === 'object' && Object.hasOwn(v, key) ? (v as Record<string, unknown>)[key] : undefined;
  }
  return v;
}

const isTrue = (v: unknown) => (Array.isArray(v) ? v.length > 0 : Boolean(v));

export function fill(text: string, data: unknown): string {
  // Text and tags in turn: every third part is text, then a raw or an
  // escaped tag.
  const parts = text.split(TAG);
  let at = 0;

  /** Reads up to the tag that ends this block; says which one it was. */
  function block(scope: Scope, on: boolean): [string, string] {
    let out = '';
    for (;;) {
      if (on) out += parts[at] ?? '';
      const [raw, tag] = [parts[at + 1], parts[at + 2]];
      at += 3;
      if (raw === undefined && tag === undefined) return [out, ''];
      if (raw !== undefined) {
        if (on) out += String(look(raw, scope) ?? '');
      } else if (tag === 'else' || tag!.startsWith('/')) {
        return [out, tag!];
      } else if (tag!.startsWith('#')) {
        const made = section(tag!.slice(1).split(/\s+/), scope, on);
        if (on) out += made;
      } else if (on) {
        out += String(look(tag!, scope) ?? '').replace(/[&<>"']/g, (c) => ESCAPES[c]!);
      }
    }
  }

  function section([kind, path]: string[], scope: Scope, on: boolean): string {
    if ((kind !== 'if' && kind !== 'each') || path === undefined) throw fault(`templates can use {{#if}} and {{#each}}, not {{#${kind}}}`);
    const value = look(path, scope);
    const start = at;
    let out = '';
    let end = '';
    if (kind === 'each' && on && Array.isArray(value) && value.length > 0) {
      for (const [index, self] of value.entries()) {
        at = start;
        const [made, tag] = block({ self, index }, true);
        out += made;
        end = tag;
      }
    } else {
      [out, end] = block(scope, on && kind === 'if' && isTrue(value));
    }
    if (end === 'else') {
      const [other] = block(scope, on && !isTrue(value));
      out += other;
    }
    return out;
  }

  return block({ self: data }, true)[0];
}
