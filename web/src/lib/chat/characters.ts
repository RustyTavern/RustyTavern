// SPDX-License-Identifier: AGPL-3.0-or-later
// Characters to pick from when starting a group or adding a member. Uses
// the library list when the server has it; until then, the characters
// already seen in loaded chats.

import { http } from '../api/http';
import { allChats } from './chat.svelte';

export interface CharacterPick {
  id: number;
  name: string;
}

export async function listCharacters(): Promise<CharacterPick[]> {
  try {
    const r = await http.get<unknown>('/api/characters');
    const items = Array.isArray(r) ? r : ((r as { items?: unknown[] }).items ?? []);
    const out = items
      .map((x) => x as { id?: unknown; name?: unknown })
      .filter((x): x is CharacterPick => typeof x.id === 'number' && typeof x.name === 'string');
    if (out.length) return out.sort(byName);
  } catch {
    // Not on this server yet.
  }
  const seen = new Map<number, string>();
  for (const c of allChats()) for (const m of c.members) seen.set(m.character_id, m.name);
  return [...seen].map(([id, name]) => ({ id, name })).sort(byName);
}

function byName(a: CharacterPick, b: CharacterPick): number {
  return a.name.localeCompare(b.name);
}
