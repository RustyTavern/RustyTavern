// SPDX-License-Identifier: AGPL-3.0-or-later
// Changes to folders and collections, of chats and of characters, and to
// several chats at once (CHAT-11, LIB-16). Each returns whether it happened and has told the user if not;
// after a conflict the list shows the current state, so they can try again.

import { ApiError, http, newOpId } from '../api/http';
import type { ChatPlaces, CreateShelf, OrganizeChats, PlaceChange, RenameShelf, Shelf, TrashChats, TrashTarget } from '../api/types';
import { app, errText } from '../app.svelte';
import { t } from '../i18n/index.svelte';
import { askConfirm, askText } from '../ui/dialog.svelte';
import { library } from '../library/library.svelte';
import type { ChatRow } from './chatList';

export type ShelfKind = 'folder' | 'collection' | 'characters';

const KIND = {
  folder: {
    path: '/api/chat-folders',
    kind: 'chat_folder',
    name: 'shell.organize.folder.namePrompt',
    rename: 'shell.organize.folder.renamePrompt',
    trash: 'shell.organize.folder.trashConfirm',
  },
  collection: {
    path: '/api/chat-collections',
    kind: 'chat_collection',
    name: 'shell.organize.collection.namePrompt',
    rename: 'shell.organize.collection.renamePrompt',
    trash: 'shell.organize.collection.trashConfirm',
  },
  characters: {
    path: '/api/character-collections',
    kind: 'character_collection',
    name: 'collections.namePrompt',
    rename: 'collections.renamePrompt',
    trash: 'collections.trashConfirm',
  },
} as const;

interface OnConflict {
  /** Brings the page up to date before the user is told. */
  reload: () => Promise<void>;
  text?: string;
}

/** Runs a change; null, with the user told why, if it failed. */
export async function attempt<T>(run: () => Promise<T>, conflict: OnConflict = { reload: () => app.loadChats() }): Promise<T | null> {
  try {
    return await run();
  } catch (e) {
    if (e instanceof ApiError && e.code === 'conflict') {
      await conflict.reload().catch(() => undefined);
      app.toast(conflict.text ?? t('shell.organize.conflict'), 'error');
    } else {
      app.toast(errText(e), 'error');
    }
    return null;
  }
}

export async function organize(chats: ChatRow[], change: PlaceChange): Promise<boolean> {
  const body: OrganizeChats = { op_id: newOpId(), chats: chats.map((c) => ({ id: c.id, base_rev: c.place_rev })), change };
  const r = await attempt(() => http.post<ChatPlaces>('/api/chats/organize', body));
  if (r) app.placesChanged(r.places);
  return r !== null;
}

export async function trashChats(chats: ChatRow[]): Promise<boolean> {
  const count = chats.length;
  if (!(await askConfirm(t('shell.organize.trashConfirm', { count }), { confirm: t('chat.menu.trash') }))) return false;
  const body: TrashChats = { op_id: newOpId(), chats: chats.map((c) => ({ id: c.id, base_rev: c.rev })) };
  const r = await attempt(() => http.post('/api/chats/trash', body));
  if (r === null) return false;
  await app.loadChats();
  app.toast(t('shell.organize.trashed', { count }));
  return true;
}

const reload = (kind: ShelfKind) => (kind === 'characters' ? library.loadShelves() : app.loadChats());

function changed(kind: ShelfKind, s: Shelf): void {
  if (kind === 'characters') library.collectionChanged(s);
  else app.shelfChanged(kind, s);
}

/** Asks for a name and makes a folder or collection; null when cancelled. */
export async function createShelf(kind: ShelfKind): Promise<Shelf | null> {
  const name = await askText(t(KIND[kind].name));
  if (!name) return null;
  const body: CreateShelf = { op_id: newOpId(), name };
  const s = await attempt(() => http.post<Shelf>(KIND[kind].path, body), { reload: () => reload(kind) });
  if (s) changed(kind, s);
  return s;
}

export async function renameShelf(kind: ShelfKind, shelf: Shelf): Promise<void> {
  const { id, rev } = shelf;
  const name = await askText(t(KIND[kind].rename), { value: shelf.name });
  if (!name || name === shelf.name) return;
  const body: RenameShelf = { op_id: newOpId(), name, base_rev: rev };
  const s = await attempt(() => http.post<Shelf>(`${KIND[kind].path}/${id}/rename`, body), { reload: () => reload(kind) });
  if (s) changed(kind, s);
}

export async function trashShelf(kind: ShelfKind, shelf: Shelf): Promise<void> {
  const { id, rev, name } = shelf;
  if (!(await askConfirm(t(KIND[kind].trash, { name }), { confirm: t('chat.menu.trash') }))) return;
  const body: TrashTarget = { op_id: newOpId(), kind: KIND[kind].kind, id, base_rev: rev };
  const gone = await attempt(() => http.post('/api/trash/delete', body), { reload: () => reload(kind) });
  if (gone) await reload(kind).catch(() => undefined);
}
