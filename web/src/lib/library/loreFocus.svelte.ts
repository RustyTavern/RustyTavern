// SPDX-License-Identifier: AGPL-3.0-or-later
// Opening a lore entry from somewhere else (PRM-08): the reply's lore list
// and the prompt inspector say which entry to show, and the editor that
// owns it picks the request up. A tab target stays a plain page, so the
// request is passed here instead of being saved with the tabs.

import type { LoreUse } from '../api/types';
import { app } from '../app.svelte';
import { t } from '../i18n/index.svelte';

interface Wanted {
  id: number;
  entry: string;
}

export const loreFocus = $state<{ book: Wanted | null; card: Wanted | null }>({ book: null, card: null });

/** Whether the entry's book can still be opened in an editor. */
export function canOpenLore(u: LoreUse): boolean {
  return u.book_id !== undefined || u.character_id !== undefined;
}

/** Shows the entry in the lorebook editor, or in its character's card. */
export function openLoreEntry(u: LoreUse): void {
  if (u.book_id !== undefined) {
    loreFocus.book = { id: u.book_id, entry: u.entry_id };
    void app.openSettingsPage('world_info');
  } else if (u.character_id !== undefined) {
    loreFocus.card = { id: u.character_id, entry: u.entry_id };
    app.open({ kind: 'character', id: u.character_id });
  }
}

/** Why an entry was in the prompt, in words. */
export function loreReason(u: LoreUse): string {
  switch (u.why) {
    case 'constant':
      return t('chat.lore.why.constant');
    case 'recursion':
      if (u.via) return u.key ? t('chat.lore.why.viaKeyword', { via: u.via, key: u.key }) : t('chat.lore.why.via', { via: u.via });
      return u.key ? t('chat.lore.why.anotherKeyword', { key: u.key }) : t('chat.lore.why.another');
    default:
      return u.key ? t('chat.lore.why.keywordNamed', { key: u.key }) : t('chat.lore.why.keyword');
  }
}
