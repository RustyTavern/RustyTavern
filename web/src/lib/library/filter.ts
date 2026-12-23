// SPDX-License-Identifier: AGPL-3.0-or-later
// Filtering and sorting the character index on the client. The whole index
// is loaded once (about 300 KB for 2,400 cards), so typing never waits on
// the network. Pure, so it is unit tested.

import type { CharacterEntry } from '../api/types';

export type SortKey = 'name' | 'created' | 'last_chat' | 'chats';

export interface Filter {
  q: string;
  /** Every one of these tags must be on the character. */
  tags: number[];
  /** None of these tags may be on the character. */
  notTags: number[];
  favorites: boolean;
  /** Only characters in this collection. */
  collection: number | null;
  sort: SortKey;
}

export const emptyFilter = (): Filter => ({ q: '', tags: [], notTags: [], favorites: false, collection: null, sort: 'name' });

export function words(q: string): string[] {
  return q.toLowerCase().split(/\s+/).filter(Boolean);
}

/** Every word must appear in the name or the creator, any case (as the server does). */
export function matchesText(c: Pick<CharacterEntry, 'name' | 'creator'>, ws: string[]): boolean {
  if (ws.length === 0) return true;
  const hay = `${c.name}\n${c.creator ?? ''}`.toLowerCase();
  return ws.every((w) => hay.includes(w));
}

const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true });

function compare(sort: SortKey): (a: CharacterEntry, b: CharacterEntry) => number {
  const byName = (a: CharacterEntry, b: CharacterEntry) => collator.compare(a.name, b.name) || a.id - b.id;
  switch (sort) {
    case 'name':
      return byName;
    case 'created':
      return (a, b) => b.created_at - a.created_at || b.id - a.id;
    case 'last_chat':
      return (a, b) => (b.last_chat_at ?? 0) - (a.last_chat_at ?? 0) || byName(a, b);
    case 'chats':
      return (a, b) => b.chats - a.chats || byName(a, b);
  }
}

/**
 * Favorites first, then the chosen order. `members` are the characters of
 * `f.collection`; without them that part of the filter is off, as when the
 * collection is gone.
 */
export function apply(all: CharacterEntry[], f: Filter, members?: ReadonlySet<number>): CharacterEntry[] {
  const ws = words(f.q);
  const out = all.filter(
    (c) =>
      (!f.favorites || c.favorite) &&
      (!members || members.has(c.id)) &&
      f.tags.every((t) => c.tags.includes(t)) &&
      !(f.notTags ?? []).some((t) => c.tags.includes(t)) &&
      matchesText(c, ws),
  );
  const cmp = compare(f.sort);
  return out.sort((a, b) => Number(b.favorite) - Number(a.favorite) || cmp(a, b));
}

/** How many characters carry each tag, for ordering the tag chips. */
export function tagCounts(all: CharacterEntry[]): Map<number, number> {
  const m = new Map<number, number>();
  for (const c of all) for (const t of c.tags) m.set(t, (m.get(t) ?? 0) + 1);
  return m;
}

export function chunk<T>(items: T[], size: number): T[][] {
  const n = Math.max(1, size);
  const rows: T[][] = [];
  for (let i = 0; i < items.length; i += n) rows.push(items.slice(i, i + n));
  return rows;
}
