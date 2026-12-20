// SPDX-License-Identifier: AGPL-3.0-or-later
// Card editing as per-field patches. The editor keeps the fields it loaded
// (`base`) and the user's copy (`draft`); saving sends only the keys that
// differ, so two devices editing different fields never overwrite each
// other. When the server moved on (409), the user's changes are replayed on
// the new version, and a field both sides changed is a conflict the user
// settles. Pure, so it is unit tested.

export type Fields = Record<string, unknown>;

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** The patch that turns `base` into `draft`: changed keys, `null` for removed ones. */
export function patch(base: Fields, draft: Fields): Fields {
  const out: Fields = {};
  for (const [k, v] of Object.entries(draft)) if (v !== undefined && !same(base[k], v)) out[k] = v;
  for (const k of Object.keys(base)) if (!(k in draft) || draft[k] === undefined) out[k] = null;
  return out;
}

export interface Rebased {
  /** The user's copy on top of the server's current fields. */
  draft: Fields;
  /** Keys both the user and someone else changed, differently. */
  conflicts: string[];
}

/** Replays the user's changes (`base` to `draft`) on the server's current `server` fields. */
export function rebase(base: Fields, draft: Fields, server: Fields): Rebased {
  const mine = patch(base, draft);
  const next: Fields = structuredClone(server);
  const conflicts: string[] = [];
  for (const [k, v] of Object.entries(mine)) {
    const theirs = server[k];
    const changedThere = !same(base[k], theirs);
    const wanted = v === null ? undefined : v;
    if (changedThere && !same(theirs, wanted)) conflicts.push(k);
    if (v === null) delete next[k];
    else next[k] = v;
  }
  return { draft: next, conflicts };
}

/**
 * The patch that undoes a save: every key the save sent goes back to its
 * value before (`null` where it was not set). Sent as a normal edit, so the
 * undo is a new version and the history keeps both.
 */
export function revert(before: Fields, saved: Fields): Fields {
  const out: Fields = {};
  for (const k of Object.keys(saved)) out[k] = k in before && before[k] !== undefined ? structuredClone(before[k]) : null;
  return out;
}

export function text(f: Fields, k: string): string {
  const v = f[k];
  return typeof v === 'string' ? v : '';
}

export function strings(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
}

/** "a, b ,,c" to ["a", "b", "c"]. */
export function splitList(s: string): string[] {
  return s
    .split(',')
    .map((x) => x.trim())
    .filter(Boolean);
}

export interface BookEntry {
  keys: string[];
  content: string;
  enabled: boolean;
  insertion_order: number;
  [k: string]: unknown;
}

export interface Book {
  entries: BookEntry[];
  [k: string]: unknown;
}

/** A blank lorebook entry with the fields every reader expects. */
export function newEntry(order: number): BookEntry {
  return { keys: [], content: '', enabled: true, insertion_order: order, extensions: {}, constant: false, position: 'before_char' };
}

export function asBook(v: unknown): Book | null {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
  const b = v as Book;
  return Array.isArray(b.entries) ? b : { ...b, entries: [] };
}

/** Labels for the version list. */
export const REASONS: Record<string, string> = {
  import: 'Imported',
  'import-st': 'Imported from SillyTavern',
  create: 'Created',
  edit: 'Edited',
  restore: 'Restored an older version',
  image: 'New image',
  update: 'Updated from source',
};
