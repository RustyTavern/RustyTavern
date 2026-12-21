// SPDX-License-Identifier: AGPL-3.0-or-later

// Moves a chat (single or group) to the trash after an in-app confirm. The
// server closes its tabs and refreshes the list through the trash event.

import { http, newOpId } from '../api/http';
import type { TrashTarget } from '../api/types';
import { app, errText } from '../app.svelte';
import { t } from '../i18n/index.svelte';
import { askConfirm } from '../ui/dialog.svelte';

export async function trashChat(id: number, rev: number, title: string): Promise<boolean> {
  const name = title || t('shell.chats.untitled', { id });
  if (!await askConfirm(t('chat.menu.trashConfirm', { name }), { confirm: t('chat.menu.trash') })) return false;
  const body: TrashTarget = { op_id: newOpId(), kind: 'chat', id, base_rev: rev };
  try {
    await http.post('/api/trash/delete', body);
    await app.loadChats();
    return true;
  } catch (e) {
    app.toast(errText(e), 'error');
    return false;
  }
}
