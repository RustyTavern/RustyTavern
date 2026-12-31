// SPDX-License-Identifier: AGPL-3.0-or-later

/** Who hears a message of a group chat. An empty list is everybody. */

import type { Member } from '../api/types';
import { t } from '../i18n/index.svelte';

/** The members to choose from: those in the chat, and whoever is on the list
 *  since before they left. Not `author`, who hears what they say, unless listed. */
export function choices(members: Member[], list: number[], author: number | null = null): Member[] {
  return members.filter((m) => list.includes(m.character_id) || (m.character_id !== author && m.left_at_message_id === null)).sort((a, b) => a.position - b.position);
}

/** The list with one member added or taken off. Everyone picked is the same as nobody. */
export function toggled(list: number[], id: number, among: Member[]): number[] {
  const next = list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
  return among.every((m) => next.includes(m.character_id)) ? [] : next;
}

/** "Only Ann and Bo hear this". */
export function heardByText(members: Member[], list: number[]): string {
  const names = list.map((id) => members.find((m) => m.character_id === id)?.name ?? t('chat.heardBy.unknown'));
  return t('chat.heardBy.only', { count: names.length, names: names.join(', ') });
}
