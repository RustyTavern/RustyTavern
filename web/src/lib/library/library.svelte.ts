// SPDX-License-Identifier: AGPL-3.0-or-later
// The character index, loaded once and kept current by `character` events.

import { ApiError, http, newOpId } from '../api/http';
import type { CharacterEntry, CharacterEvent, CharacterList, Created, Rev, SetFavorite, TagInfo } from '../api/types';

export class Library {
  characters = $state<CharacterEntry[]>([]);
  tags = $state<TagInfo[]>([]);
  loaded = $state(false);
  error = $state<string | null>(null);
  private loading: Promise<void> | undefined;

  /** Loads the index the first time it is needed. */
  ensure(): Promise<void> {
    if (this.loaded) return Promise.resolve();
    this.loading ??= this.load().finally(() => (this.loading = undefined));
    return this.loading;
  }

  async load(): Promise<void> {
    try {
      const r = await http.get<CharacterList>('/api/characters');
      this.characters = r.characters;
      this.tags = r.tags;
      this.loaded = true;
      this.error = null;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      throw e;
    }
  }

  byId(id: number): CharacterEntry | undefined {
    return this.characters.find((c) => c.id === id);
  }

  applyEvent(e: CharacterEvent): void {
    const c = this.byId(e.id);
    if (c && e.op === 'favorite') c.favorite = e.favorite;
  }

  async setFavorite(c: CharacterEntry, favorite: boolean): Promise<void> {
    const before = c.favorite;
    c.favorite = favorite;
    const body: SetFavorite = { op_id: newOpId(), base_rev: c.rev, favorite };
    try {
      c.rev = (await http.post<Rev>(`/api/characters/${c.id}/favorite`, body)).rev;
    } catch (e) {
      c.favorite = before;
      // Changed elsewhere: take the current list and let the user try again.
      if (e instanceof ApiError && e.code === 'conflict') await this.load();
      throw e;
    }
  }

  /** Starts a chat with a character and returns its id. */
  async startChat(c: CharacterEntry): Promise<number> {
    const r = await http.post<Created>('/api/chats', { op_id: newOpId(), character_id: c.id });
    c.chats += 1;
    c.last_chat_at = Math.floor(Date.now() / 1000);
    return r.chat_id;
  }
}

export const library = new Library();

export function avatarUrl(hash: string | null, size: 'small' | 'medium' = 'small'): string | null {
  return hash ? `/api/images/${hash}/${size}` : null;
}
