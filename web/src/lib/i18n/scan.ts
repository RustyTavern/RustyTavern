// SPDX-License-Identifier: AGPL-3.0-or-later
// Finds user-visible text written straight into components instead of going
// through the catalog. Used by hardcoded.test.ts; never shipped to the browser.

import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { parse } from 'svelte/compiler';

export interface Finding {
  file: string;
  line: number;
  text: string;
}

/** Attributes a person reads or a screen reader speaks. */
const TEXT_ATTRS = new Set(['title', 'aria-label', 'aria-description', 'aria-placeholder', 'placeholder', 'alt', 'label']);
/** Elements whose content is code or markup, not prose. */
const SKIP_ELEMENTS = new Set(['code', 'kbd', 'pre', 'samp', 'script', 'style']);
const LETTER = /\p{L}/u;
/** Calls whose first argument is shown to the person as is. */
const CALLS = /\b(?:toast|confirm|alert|prompt)\(\s*(['"`])((?:\\.|(?!\1)[\s\S])*)\1|new Error\(\s*(['"`])((?:\\.|(?!\3)[\s\S])*)\3/g;

/** A string literal inside an expression that reads like prose, not a class name or key. */
function looksLikeProse(s: string): boolean {
  return LETTER.test(s) && (/\s/.test(s.trim()) || /^\p{Lu}\p{Ll}/u.test(s));
}

function lineAt(src: string, offset: number): number {
  let line = 1;
  for (let i = 0; i < offset && i < src.length; i++) if (src.charCodeAt(i) === 10) line++;
  return line;
}

function ignored(src: string, offset: number): boolean {
  const start = src.lastIndexOf('\n', offset - 1) + 1;
  const end = src.indexOf('\n', offset);
  return src.slice(start, end === -1 ? undefined : end).includes('i18n-ignore');
}

type Node = { type?: string; start?: number; [k: string]: unknown };

/** String literals in a JS expression that read like prose. */
function proseLiterals(expr: unknown, out: { start: number; text: string }[]): void {
  if (Array.isArray(expr)) {
    for (const e of expr) proseLiterals(e, out);
    return;
  }
  if (typeof expr !== 'object' || expr === null) return;
  const n = expr as Node;
  if (n.type === 'Literal' && typeof n.value === 'string' && looksLikeProse(n.value)) {
    out.push({ start: n.start ?? 0, text: n.value });
  } else if (n.type === 'TemplateElement') {
    const v = (n.value as { cooked?: string } | undefined)?.cooked ?? '';
    if (looksLikeProse(v)) out.push({ start: n.start ?? 0, text: v });
  }
  for (const [k, v] of Object.entries(n)) {
    if (k === 'loc' || k === 'leadingComments' || k === 'trailingComments') continue;
    if (typeof v === 'object') proseLiterals(v, out);
  }
}

export function scanSvelte(file: string, src: string): Finding[] {
  const found: Finding[] = [];
  const add = (start: number, text: string) => {
    if (!ignored(src, start)) found.push({ file, line: lineAt(src, start), text: text.trim().slice(0, 80) });
  };
  const ast = parse(src, { modern: true }) as unknown as { fragment: Node };

  const visitExpression = (expr: unknown) => {
    const lits: { start: number; text: string }[] = [];
    proseLiterals(expr, lits);
    for (const l of lits) add(l.start, l.text);
  };

  const walk = (node: unknown): void => {
    if (Array.isArray(node)) {
      for (const n of node) walk(n);
      return;
    }
    if (typeof node !== 'object' || node === null) return;
    const n = node as Node;
    if (n.type === 'Text') {
      const data = String(n.data ?? '');
      if (LETTER.test(data)) add(n.start ?? 0, data);
      return;
    }
    if (n.type === 'ExpressionTag') {
      visitExpression(n.expression);
      return;
    }
    if (n.type === 'Comment') return;
    if (typeof n.name === 'string' && SKIP_ELEMENTS.has(n.name)) return;
    if (Array.isArray(n.attributes)) {
      for (const a of n.attributes as Node[]) {
        if (a.type !== 'Attribute' || !TEXT_ATTRS.has(String(a.name))) continue;
        const parts = Array.isArray(a.value) ? (a.value as Node[]) : [a.value as Node];
        for (const p of parts) {
          if (p?.type === 'Text' && LETTER.test(String(p.data ?? ''))) add(p.start ?? 0, String(p.data));
          else if (p?.type === 'ExpressionTag') visitExpression(p.expression);
        }
      }
    }
    for (const [k, v] of Object.entries(n)) {
      // Attributes are handled above; expressions in blocks (if conditions,
      // each lists) are logic, not text.
      if (k === 'attributes' || k === 'expression' || k === 'test' || k === 'context' || k === 'key') continue;
      if (typeof v === 'object') walk(v);
    }
  };
  walk(ast.fragment);
  found.push(...scanCalls(file, src));
  return found;
}

/** toast/confirm/alert/prompt/new Error with a literal, in any source file. */
export function scanCalls(file: string, src: string): Finding[] {
  const found: Finding[] = [];
  for (const m of src.matchAll(CALLS)) {
    const text = m[2] ?? m[4] ?? '';
    if (!LETTER.test(text) || ignored(src, m.index ?? 0)) continue;
    found.push({ file, line: lineAt(src, m.index ?? 0), text: text.slice(0, 80) });
  }
  return found;
}

function skipped(rel: string): boolean {
  return rel.endsWith('.test.ts') || rel.endsWith('.gen.ts') || rel.startsWith('lib/i18n/');
}

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    return e.isDirectory() ? files(p) : [p];
  });
}

/** Every finding under `root` (web/src), keyed by path relative to it, with forward slashes. */
export function scanTree(root: string): Map<string, Finding[]> {
  const out = new Map<string, Finding[]>();
  for (const path of files(root)) {
    const rel = relative(root, path).split('\\').join('/');
    if (skipped(rel)) continue;
    let found: Finding[] = [];
    if (rel.endsWith('.svelte')) found = scanSvelte(rel, readFileSync(path, 'utf8'));
    else if (rel.endsWith('.ts')) found = scanCalls(rel, readFileSync(path, 'utf8'));
    if (found.length) out.set(rel, found);
  }
  return out;
}
