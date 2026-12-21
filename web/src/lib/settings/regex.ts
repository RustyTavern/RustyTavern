// SPDX-License-Identifier: AGPL-3.0-or-later
// Regex scripts (PRM-07). Each script is one settings key,
// `regex_script.<id>`, in the user scope (global) or a character scope.
// Saving one script sends that key alone with the revision this page saw,
// so two tabs editing different scripts never overwrite each other.

import type { Entry, RegexScript } from '../api/types';

export const KEY_PREFIX = 'regex_script.';

export interface Listed {
  key: string;
  rev: number;
  script: RegexScript;
}

function asScript(v: unknown): RegexScript | null {
  if (typeof v !== 'object' || v === null) return null;
  const s = v as Partial<RegexScript>;
  if (typeof s.pattern !== 'string') return null;
  return {
    ...s,
    name: typeof s.name === 'string' ? s.name : '',
    pattern: s.pattern,
    flags: typeof s.flags === 'string' ? s.flags : '',
    replacement: typeof s.replacement === 'string' ? s.replacement : '',
    on_input: s.on_input === true,
    on_output: s.on_output === true,
    prompt_only: s.prompt_only === true,
    enabled: s.enabled !== false,
    order: typeof s.order === 'number' ? s.order : 0,
  };
}

/** The scripts stored in one scope, in the order they run. */
export function scriptsOf(entries: Record<string, Entry>): Listed[] {
  const out: Listed[] = [];
  for (const [key, entry] of Object.entries(entries)) {
    if (!key.startsWith(KEY_PREFIX)) continue;
    const script = asScript(entry.value);
    if (script) out.push({ key, rev: entry.rev, script });
  }
  return out.sort((a, b) => a.script.order - b.script.order || a.key.localeCompare(b.key));
}

/** A key for a new script. Settings keys allow a-z, 0-9, `_`, `-` and `.`. */
export function newKey(random: () => number = Math.random): string {
  let id = '';
  for (let i = 0; i < 10; i++) id += Math.floor(random() * 36).toString(36);
  return KEY_PREFIX + id;
}

/** The order value that puts a new script after the others. */
export function nextOrder(list: Listed[]): number {
  return list.reduce((max, s) => Math.max(max, s.script.order), -1) + 1;
}

/**
 * Moving a script one place: the order values to save, each to its own
 * key. Equal values (after an import) are spread out first so the move
 * always shows.
 */
export function moved(list: Listed[], key: string, dir: -1 | 1): { key: string; order: number }[] {
  const i = list.findIndex((s) => s.key === key);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= list.length) return [];
  const keys = list.map((s) => s.key);
  [keys[i], keys[j]] = [keys[j]!, keys[i]!];
  return keys.map((k, n) => ({ key: k, order: n })).filter((c) => list.find((s) => s.key === c.key)!.script.order !== c.order);
}

/** The flags in the order a pattern shows them, `g` first. */
export const FLAGS = ['g', 'i', 'm', 's'] as const;
export type Flag = (typeof FLAGS)[number];

export function hasFlag(flags: string, f: Flag): boolean {
  return flags.includes(f);
}

export function withFlag(flags: string, f: Flag, on: boolean): string {
  const set = new Set(flags.split('').filter((c) => c !== f));
  if (on) set.add(f);
  return FLAGS.filter((x) => set.has(x)).join('') + [...set].filter((c) => !(FLAGS as readonly string[]).includes(c)).join('');
}

/** `/pattern/flags`, as SillyTavern and JavaScript write it. */
export function shown(s: RegexScript): string {
  return `/${s.pattern}/${s.flags}`;
}

/** Strings to remove from a match, one per line in the form. */
export function trimLines(text: string): string[] {
  return text.split('\n').filter((l) => l !== '');
}
