// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Shelf } from '../api/types';
import { applyPlaces, applyShelf, type ChatRow, fromIndex, groupRows, type GroupOptions, type ListRow, searchChats, sortChats } from './chatList';

const chat = (id: number, extra: Partial<ChatRow> = {}): ChatRow => ({
  id,
  kind: 'solo',
  title: `Chat ${id}`,
  rev: 1,
  updated_at: id,
  member_ids: [1],
  members: ['Ava'],
  message_count: 0,
  last_preview: null,
  place_rev: 0,
  folder_id: null,
  collection_ids: [],
  ...extra,
});
const shelf = (id: number, name: string, rev = 1): Shelf => ({ id, name, rev });
const ids = (l: ChatRow[]) => l.map((c) => c.id);
const show = (rows: ListRow[]) => rows.map((r) => (r.kind === 'group' ? `${r.label} (${r.count})` : r.chat.id));

const options = (o: Partial<GroupOptions>): GroupOptions => ({
  by: 'folder',
  folders: [],
  closed: new Set(),
  emptyFolders: true,
  labels: { groupChats: 'Groups', noCharacter: 'Nobody', noFolder: 'Loose' },
  ...o,
});

describe('chat list', () => {
  it('puts names on the members of the index', () => {
    const { members: _, ...c } = chat(1, { member_ids: [4, 9] });
    expect(fromIndex({ chats: [c], names: { 4: 'Bo' }, folders: [], collections: [] })[0]!.members).toEqual(['Bo', '']);
  });

  it('finds every word in the title or a member name', () => {
    const l = [chat(1, { title: 'Night market' }), chat(2, { title: 'Market', members: ['Night Owl'] }), chat(3)];
    expect(ids(searchChats(l, 'MARKET night'))).toEqual([1, 2]);
    expect(ids(searchChats(l, ' '))).toEqual([1, 2, 3]);
  });

  it('sorts by recent, name and length', () => {
    const l = [chat(1, { title: 'Part 10', message_count: 5 }), chat(2, { title: 'part 9', message_count: 9 }), chat(3, { title: '', message_count: 5 })];
    expect(ids(sortChats(l, 'recent'))).toEqual([3, 2, 1]);
    expect(ids(sortChats(l, 'name'))).toEqual([3, 2, 1]);
    expect(ids(sortChats(l, 'length'))).toEqual([2, 3, 1]);
  });

  it('groups by folder, by name, with loose chats last', () => {
    const l = [chat(4), chat(3, { folder_id: 1 }), chat(2, { folder_id: 99 }), chat(1, { folder_id: 1 })];
    const folders = [shelf(1, 'Sea'), shelf(2, 'air')];
    expect(show(groupRows(l, options({ folders })))).toEqual(['air (0)', 'Sea (2)', 3, 1, 'Loose (2)', 4, 2]);
    expect(show(groupRows(l, options({ folders, emptyFolders: false, closed: new Set(['folder:1']) })))).toEqual(['Sea (2)', 'Loose (2)', 4, 2]);
  });

  it('groups by character in the order of their newest chat, group chats once', () => {
    const bo = { member_ids: [2], members: ['Bo'] };
    const l = [chat(5, bo), chat(4, { kind: 'group', member_ids: [1, 2], members: ['Ava', 'Bo'] }), chat(3), chat(2, bo), chat(1, { member_ids: [], members: [] })];
    expect(show(groupRows(l, options({ by: 'character' })))).toEqual(['Bo (2)', 5, 2, 'Groups (1)', 4, 'Ava (1)', 3, 'Nobody (1)', 1]);
  });

  it('never goes back to an older place or name', () => {
    const l = [chat(1, { place_rev: 3, folder_id: 2 })];
    applyPlaces(l, [{ chat_id: 1, place_rev: 2, folder_id: 5, collection_ids: [1] }]);
    expect(l[0]!.folder_id).toBe(2);
    applyPlaces(l, [{ chat_id: 1, place_rev: 4, folder_id: null, collection_ids: [1] }, { chat_id: 9, place_rev: 1, folder_id: 1, collection_ids: [] }]);
    expect(l[0]).toMatchObject({ place_rev: 4, folder_id: null, collection_ids: [1] });
    const s = [shelf(1, 'New', 3)];
    expect(applyShelf(s, shelf(1, 'Old', 2))).toBe(s);
    expect(applyShelf(s, shelf(2, 'Alt')).map((x) => x.name)).toEqual(['Alt', 'New']);
  });
});
