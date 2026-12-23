// SPDX-License-Identifier: AGPL-3.0-or-later
// The character index, loaded once and kept current by `character` and
// `tag` events. Edits go to the server as operations; the index follows the
// events, so every tab and device ends up the same.

import { SvelteMap } from 'svelte/reactivity';
import { ApiError, http, newOpId, qs } from '../api/http';
import type {
  PendingUpdate,
  AssignTag,
  CharacterCreated,
  CharacterEntry,
  CharacterEvent,
  CharacterList,
  CharacterNoteEvent,
  CharacterPlace,
  CharacterPlaces,
  CharacterShelves,
  CharacterView,
  Created,
  Event,
  NewTag,
  Rev,
  SetFavorite,
  Shelf,
  ShelfEvent,
  TagEvent,
  TagInfo,
  UpdateTag,
} from '../api/types';
import { applyShelf } from '../chat/chatList';
import { mergePlaces, type Places } from './shelves';

export class Library {
  characters = $state<CharacterEntry[]>([]);
  tags = $state<TagInfo[]>([]);
  collections = $state.raw<Shelf[]>([]);
  /** The collections each character is in; one without an entry is in none. */
  places = $state.raw<Places>(new Map());
  /** The newest revision of each private note this page has heard of. */
  readonly noteRevs = new SvelteMap<number, number>();
  /** Counts full loads, so a page can fetch again what it missed while offline. */
  loads = $state(0);
  loaded = $state(false);
  /** Characters whose source has a newer card waiting to be looked at. */
  updates = $state<Set<number>>(new Set());
  /** Counts news about each character's card review, so its editor looks again. */
  reviews = $state<Record<number, number>>({});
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
      const [r] = await Promise.all([http.get<CharacterList>('/api/characters'), this.loadShelves()]);
      this.characters = r.characters;
      this.tags = r.tags;
      this.loaded = true;
      this.loads++;
      this.error = null;
      void this.loadUpdates();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      throw e;
    }
  }

  private shelvesLoading: Promise<void> | undefined;
  private shelvesStale = false;
  /** Changes that arrive while the collections are being fetched. */
  private shelvesMissed: (() => void)[] = [];

  /** Fetches the collections and who is in them. A call during a fetch gets an answer from after the call. */
  loadShelves(): Promise<void> {
    this.shelvesStale = true;
    this.shelvesLoading ??= this.fetchShelves();
    return this.shelvesLoading;
  }

  private async fetchShelves(): Promise<void> {
    try {
      while (this.shelvesStale) {
        this.shelvesStale = false;
        this.shelvesMissed = [];
        const r = await http.get<CharacterShelves>('/api/characters/shelves');
        if (this.shelvesStale) continue;
        this.collections = r.collections;
        this.places = new Map(r.places.map((p) => [p.character_id, p]));
        // The answer may be older than these; their revisions decide.
        for (const again of this.shelvesMissed) again();
      }
    } finally {
      this.shelvesLoading = undefined;
    }
  }

  private changeShelves(apply: () => void): void {
    if (this.shelvesLoading) this.shelvesMissed.push(apply);
    apply();
  }

  /** Characters were put in or taken out of collections, here or elsewhere. */
  placesChanged(places: CharacterPlace[]): void {
    this.changeShelves(() => (this.places = mergePlaces(this.places, places)));
  }

  /** A collection was made or renamed. */
  collectionChanged(s: Shelf): void {
    this.changeShelves(() => (this.collections = applyShelf(this.collections, s)));
  }

  shelvesEvent(e: Event): void {
    if (e.kind === 'character_places') this.placesChanged((e.payload as CharacterPlaces).places);
    if (e.kind === 'character_collection') this.collectionChanged((e.payload as ShelfEvent).shelf);
    if (e.kind === 'character_note') {
      const p = e.payload as CharacterNoteEvent;
      this.noteRevs.set(p.character_id, p.rev);
    }
  }

  async loadUpdates(): Promise<void> {
    try {
      const list = await http.get<PendingUpdate[]>('/api/remote-updates');
      this.updates = new Set(list.map((u) => u.character_id));
    } catch {
      // The badges just stay as they were.
    }
  }

  byId(id: number): CharacterEntry | undefined {
    return this.characters.find((c) => c.id === id);
  }

  tag(id: number): TagInfo | undefined {
    return this.tags.find((t) => t.id === id);
  }

  applyEvent(e: CharacterEvent): void {
    if (!this.loaded) return;
    if (e.op === 'favorite') {
      const c = this.byId(e.id);
      if (c) c.favorite = e.favorite;
    } else if (e.op === 'update_available') {
      this.updates = new Set(this.updates).add(e.id);
    } else {
      this.queueRefresh(e.id);
    }
  }

  private stale = new Set<number>();
  private flushTimer: ReturnType<typeof setTimeout> | undefined;

  /**
   * Bulk work (linking a whole library, a big import) sends one event per
   * card; refetching each would be thousands of requests, so a burst
   * reloads the index once instead.
   */
  private queueRefresh(id: number): void {
    this.stale.add(id);
    this.flushTimer ??= setTimeout(() => {
      this.flushTimer = undefined;
      const ids = [...this.stale];
      this.stale.clear();
      if (ids.length > 20) void this.load().catch(() => undefined);
      else for (const i of ids) void this.refresh(i);
    }, 150);
  }

  /** Bumped when tag rules or reviews change, so an open Tags page reloads them. */
  rulesRev = $state(0);

  applyTagEvent(ev: TagEvent | TagRuleEvent): void {
    if (ev.op === 'card_tagged') {
      // The card may have brought tags that now wait for review.
      this.rulesRev++;
      if (this.loaded) this.queueRefresh(ev.character_id);
      return;
    }
    if (ev.op === 'approved') {
      this.rulesRev++;
      // In strict mode approved tags were hidden from the list until now.
      if (this.loaded) void this.load().catch(() => undefined);
      return;
    }
    if (ev.op === 'merged' || ev.op === 'deleted' || ev.op === 'rule_removed') {
      this.rulesRev++;
      // The merged tags' trash events arrive first and already dropped them
      // from the cards, so the target's new links come from a reload.
      if (ev.op === 'merged' && this.loaded) void this.load().catch(() => undefined);
      if (ev.op === 'deleted') for (const id of ev.tags) this.forgetTag(id);
      return;
    }
    const e = ev;
    if (!this.loaded) return;
    if (e.op === 'created' || e.op === 'updated') {
      const i = this.tags.findIndex((t) => t.id === e.tag.id);
      if (i >= 0) this.tags[i] = e.tag;
      else this.tags.push(e.tag);
      return;
    }
    const add = e.op === 'assigned';
    for (const id of e.characters) {
      const c = this.byId(id);
      if (!c) continue;
      const has = c.tags.includes(e.tag_id);
      if (add && !has) c.tags.push(e.tag_id);
      if (!add && has) c.tags = c.tags.filter((t) => t !== e.tag_id);
    }
  }

  /** A tag was moved to the trash: drop it from the chips and the cards. */
  forgetTag(id: number): void {
    this.tags = this.tags.filter((t) => t.id !== id);
    for (const c of this.characters) if (c.tags.includes(id)) c.tags = c.tags.filter((t) => t !== id);
  }

  /** Re-reads one character after it changed, without reloading the index. */
  async refresh(id: number): Promise<void> {
    let v: CharacterView;
    try {
      v = await http.get<CharacterView>(`/api/characters/${id}`);
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) this.characters = this.characters.filter((c) => c.id !== id);
      return;
    }
    const entry = this.byId(id);
    const name = typeof v.fields.name === 'string' ? v.fields.name : 'Unnamed';
    const creator = typeof v.fields.creator === 'string' && v.fields.creator ? v.fields.creator : null;
    if (entry) {
      Object.assign(entry, { name, creator, image: v.image, animated: v.animated, favorite: v.favorite, tags: v.tags, rev: v.rev });
      entry.updated_at = Math.floor(Date.now() / 1000);
    } else {
      const now = Math.floor(Date.now() / 1000);
      this.characters.push({
        id,
        name,
        creator,
        image: v.image,
        animated: v.animated,
        favorite: v.favorite,
        tags: v.tags,
        chats: 0,
        last_chat_at: null,
        created_at: now,
        updated_at: now,
        rev: v.rev,
      });
    }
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

  async create(name: string): Promise<number> {
    const r = await http.post<CharacterCreated>('/api/characters', { op_id: newOpId(), fields: { name } });
    await this.refresh(r.id);
    return r.id;
  }

  /** Imports one card file (PNG, JSON or CHARX). */
  async importFile(file: File): Promise<CharacterCreated> {
    const r = await http.upload<CharacterCreated>('/api/characters/import' + qs({ op_id: newOpId() }), file);
    await this.refresh(r.id);
    return r;
  }

  /** Imports a card from a Botbooru, Chub, RisuRealm or plain card link. A card you already have is not downloaded again. */
  async importUrl(url: string, allowDuplicate = false): Promise<{ id: number; existing: boolean }> {
    const r = await http.post<{ id: number; existing?: boolean }>('/api/characters/import-url', {
      op_id: newOpId(),
      url,
      allow_duplicate: allowDuplicate,
    });
    if (!r.existing) await this.refresh(r.id);
    return { id: r.id, existing: !!r.existing };
  }

  async createTag(name: string, folder = false): Promise<TagInfo> {
    const body: NewTag = { op_id: newOpId(), name, folder, color: null, color2: null };
    const t = await http.post<TagInfo>('/api/tags', body);
    if (!this.tag(t.id)) this.tags.push(t);
    return t;
  }

  async updateTag(t: TagInfo, patch: Omit<UpdateTag, 'op_id' | 'base_rev'>): Promise<void> {
    const body: UpdateTag = { op_id: newOpId(), base_rev: t.rev, ...patch };
    try {
      const next = await http.post<TagInfo>(`/api/tags/${t.id}/update`, body);
      const i = this.tags.findIndex((x) => x.id === t.id);
      if (i >= 0) this.tags[i] = next;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.load();
      throw e;
    }
  }

  async assign(tagId: number, characterIds: number[], add: boolean): Promise<void> {
    const body: AssignTag = { op_id: newOpId(), tag_id: tagId, character_ids: characterIds, add };
    await http.post('/api/tags/assign', body);
    this.applyTagEvent({ op: add ? 'assigned' : 'unassigned', tag_id: tagId, characters: characterIds });
  }
}

/** Tag merges, deletes and rule removals (TAG-03); not in the generated union. */
export type TagRuleEvent =
  | { op: 'merged'; into: number; merged: number[]; links_added: number }
  | { op: 'deleted'; tags: number[] }
  | { op: 'rule_removed'; rule_id: number }
  | { op: 'approved'; tags: number[] }
  | { op: 'card_tagged'; character_id: number };

export const library = new Library();

export function avatarUrl(hash: string | null, size: 'small' | 'list' | 'medium' | 'gallery' = 'small'): string | null {
  return hash ? `/api/images/${hash}/${size}` : null;
}
