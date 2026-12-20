// SPDX-License-Identifier: AGPL-3.0-or-later
// Characters to pick from when starting a group or adding a member. The
// whole index is small (about 300 KB for 2,400 cards), so it is loaded once
// and filtered here.

import { http } from '../api/http';
import { allChats } from './chat.svelte';

export interface CharacterPick {
  id: number;
  name: string;
  /** Content hash of the avatar, for `/api/images/{hash}/small`. */
  image: string | null;
}

let cache: Promise<CharacterPick[]> | undefined;

export function listCharacters(): Promise<CharacterPick[]> {
  cache ??= load().catch((e: unknown) => {
    cache = undefined;
    throw e;
  });
  return cache;
}

/** Drop the cached index, for example after an import. */
export function forgetCharacters(): void {
  cache = undefined;
}

async function load(): Promise<CharacterPick[]> {
  try {
    const r = await http.get<{ characters: CharacterPick[] }>('/api/characters?sort=name');
    return r.characters.map(({ id, name, image }) => ({ id, name, image }));
  } catch {
    // An older server without the library: offer who is in open chats.
    const seen = new Map<number, string>();
    for (const c of allChats()) for (const m of c.members) seen.set(m.character_id, m.name);
    return [...seen].map(([id, name]) => ({ id, name, image: null })).sort((a, b) => a.name.localeCompare(b.name));
  }
}

/** Every word of `q` must appear in the name, any case. */
export function matches(c: CharacterPick, q: string): boolean {
  const name = c.name.toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => name.includes(w));
}

export function avatarUrl(hash: string | null, size: 'small' | 'medium' = 'small'): string | null {
  return hash ? `/api/images/${hash}/${size}` : null;
}
