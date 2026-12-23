// SPDX-License-Identifier: AGPL-3.0-or-later
// Character collections and creators on the client (LIB-16). Pure, so it is
// unit tested.

import type { CharacterEntry, CharacterPlace } from '../api/types';

export type Places = ReadonlyMap<number, CharacterPlace>;

/** `places` with the newer of each; an older answer never undoes a newer one. */
export function mergePlaces(places: Places, changed: CharacterPlace[]): Places {
  const out = new Map(places);
  for (const p of changed) if (p.place_rev > (out.get(p.character_id)?.place_rev ?? 0)) out.set(p.character_id, p);
  return out;
}

/** The ids of the characters in a collection. */
export function membersOf(places: Places, collectionId: number): Set<number> {
  const out = new Set<number>();
  for (const p of places.values()) if (p.collection_ids.includes(collectionId)) out.add(p.character_id);
  return out;
}

const key = (name: string) => name.trim().toLowerCase();

/** The cards of one creator, however each card spells the name's case. */
export function byCreator(all: CharacterEntry[], name: string): CharacterEntry[] {
  const k = key(name);
  return all.filter((c) => c.creator !== null && key(c.creator) === k);
}
