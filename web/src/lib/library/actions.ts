// SPDX-License-Identifier: AGPL-3.0-or-later
// Marks a favorite, and puts characters in a collection or takes them out
// (LIB-16), telling the user when it fails. Making, renaming and deleting
// collections is in ../chat/organize.

import { http, newOpId } from '../api/http';
import type { CharacterEntry, CharacterPlaces, CollectCharacters, Shelf } from '../api/types';
import { app, errText } from '../app.svelte';
import { attempt } from '../chat/organize';
import { t } from '../i18n/index.svelte';
import { library } from './library.svelte';

/** Whether it happened; the user has been told if not. */
export async function collect(ids: number[], to: Shelf, add: boolean): Promise<boolean> {
  const characters = ids.map((id) => ({ id, base_rev: library.places.get(id)?.place_rev ?? 0 }));
  const body: CollectCharacters = { op_id: newOpId(), characters, collection_id: to.id, add };
  const r = await attempt(() => http.post<CharacterPlaces>('/api/characters/collect', body), {
    reload: () => library.loadShelves(),
    text: t('collections.conflict'),
  });
  if (r) library.placesChanged(r.places);
  return r !== null;
}

export async function star(c: CharacterEntry): Promise<void> {
  try {
    await library.setFavorite(c, !c.favorite);
  } catch (e) {
    app.toast(errText(e), 'error');
  }
}
