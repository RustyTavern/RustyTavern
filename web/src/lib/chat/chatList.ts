// SPDX-License-Identifier: AGPL-3.0-or-later
// The chat list on the client (CHAT-11): the whole index is loaded once, then
// searched, sorted and grouped here. Pure, so it is unit tested.

import type { ChatIndex, ChatPlace, IndexChat, Shelf } from '../api/types';
import { words } from '../library/filter';

/** A chat with its members' names, in the order of `member_ids`. */
export type ChatRow = IndexChat & { members: string[] };

export type ChatSort = 'recent' | 'name' | 'length';
export type GroupBy = 'none' | 'character' | 'folder';

export interface GroupHead {
  kind: 'group';
  /** Stable across renames, so a closed group stays closed. */
  key: string;
  label: string;
  count: number;
  open: boolean;
}

export type ListRow = GroupHead | { kind: 'chat'; key: string; chat: ChatRow };

export function fromIndex(index: ChatIndex): ChatRow[] {
  return index.chats.map((c) => ({ ...c, members: c.member_ids.map((id) => index.names[id] ?? '') }));
}

/** The title, else who is in the chat; empty when it has neither. */
export function chatName(c: Pick<ChatRow, 'title' | 'members'>): string {
  return c.title || c.members.join(', ');
}

/** Every word must appear in the title or a member's name, any case. */
export function searchChats(chats: ChatRow[], q: string): ChatRow[] {
  const ws = words(q);
  if (!ws.length) return chats;
  return chats.filter((c) => {
    const hay = `${c.title}\n${c.members.join('\n')}`.toLowerCase();
    return ws.every((w) => hay.includes(w));
  });
}

const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true });

export function sortChats(chats: ChatRow[], by: ChatSort): ChatRow[] {
  const recent = (a: ChatRow, b: ChatRow) => b.updated_at - a.updated_at || b.id - a.id;
  const order = {
    recent,
    name: (a: ChatRow, b: ChatRow) => collator.compare(chatName(a), chatName(b)) || recent(a, b),
    length: (a: ChatRow, b: ChatRow) => b.message_count - a.message_count || recent(a, b),
  }[by];
  return [...chats].sort(order);
}

export interface GroupOptions {
  by: GroupBy;
  folders: Shelf[];
  /** Keys of the groups the user closed. */
  closed: ReadonlySet<string>;
  /** Show folders that hold none of these chats. */
  emptyFolders: boolean;
  labels: { groupChats: string; noCharacter: string; noFolder: string };
}

/**
 * The rows to draw: chats keep the order they come in, under group headers.
 * Characters follow their newest chat; folders go by name, and chats in no
 * folder come last. A chat with several characters is listed once, under
 * group chats.
 */
export function groupRows(chats: ChatRow[], o: GroupOptions): ListRow[] {
  const row = (chat: ChatRow): ListRow => ({ kind: 'chat', key: `chat:${chat.id}`, chat });
  if (o.by === 'none') return chats.map(row);

  const groups = new Map<string, { label: string; chats: ChatRow[] }>();
  const put = (key: string, label: string, chat?: ChatRow) => {
    const g = groups.get(key) ?? { label, chats: [] };
    if (chat) g.chats.push(chat);
    groups.set(key, g);
  };
  if (o.by === 'folder') {
    const known = new Map(o.folders.map((f) => [f.id, f]));
    for (const f of [...o.folders].sort((a, b) => collator.compare(a.name, b.name) || a.id - b.id)) put(`folder:${f.id}`, f.name);
    const loose: ChatRow[] = [];
    for (const c of chats) {
      const f = c.folder_id === null ? undefined : known.get(c.folder_id);
      if (f) put(`folder:${f.id}`, f.name, c);
      else loose.push(c);
    }
    if (!o.emptyFolders) for (const [key, g] of groups) if (!g.chats.length) groups.delete(key);
    for (const c of loose) put('folder:none', o.labels.noFolder, c);
  } else {
    for (const c of chats) {
      if (c.kind === 'group') put('groups', o.labels.groupChats, c);
      else if (c.member_ids.length) put(`character:${c.member_ids[0]}`, c.members[0] || o.labels.noCharacter, c);
      else put('character:none', o.labels.noCharacter, c);
    }
  }
  const out: ListRow[] = [];
  for (const [key, g] of groups) {
    const open = !o.closed.has(key);
    out.push({ kind: 'group', key, label: g.label, count: g.chats.length, open });
    if (open) out.push(...g.chats.map(row));
  }
  return out;
}

/** Applies where chats are kept now; an older answer never undoes a newer one. */
export function applyPlaces(chats: ChatRow[], places: ChatPlace[]): void {
  const byId = new Map(chats.map((c) => [c.id, c]));
  for (const p of places) {
    const c = byId.get(p.chat_id);
    if (!c || p.place_rev <= c.place_rev) continue;
    c.place_rev = p.place_rev;
    c.folder_id = p.folder_id;
    c.collection_ids = p.collection_ids;
  }
}

/** Adds or renames a folder or collection, unless a newer name is shown. */
export function applyShelf(shelves: Shelf[], s: Shelf): Shelf[] {
  const have = shelves.find((x) => x.id === s.id);
  if (have && have.rev >= s.rev) return shelves;
  return [...shelves.filter((x) => x.id !== s.id), s].sort((a, b) => collator.compare(a.name, b.name) || a.id - b.id);
}
