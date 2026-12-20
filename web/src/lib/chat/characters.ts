// SPDX-License-Identifier: AGPL-3.0-or-later
// Characters to pick from when starting a group or adding a member, from
// the library index.

import { library } from '../library/library.svelte';
import { matchesText, words } from '../library/filter';

export { avatarUrl } from '../library/library.svelte';

export interface CharacterPick {
  id: number;
  name: string;
  /** Content hash of the avatar, for `/api/images/{hash}/small`. */
  image: string | null;
}

export async function listCharacters(): Promise<CharacterPick[]> {
  await library.ensure();
  return library.characters.map(({ id, name, image }) => ({ id, name, image })).sort((a, b) => a.name.localeCompare(b.name));
}

/** Every word of `q` must appear in the name, any case. */
export function matches(c: CharacterPick, q: string): boolean {
  return matchesText({ name: c.name, creator: null }, words(q));
}
