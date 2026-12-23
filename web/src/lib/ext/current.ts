// SPDX-License-Identifier: AGPL-3.0-or-later
// Which chats an extension may work on: the one the user is in, and any
// other one on screen. A panel can cover the chat (it always does on a
// phone), so the chat used last still counts while its tab is open.

import { app } from '../app.svelte';
import type { TabTarget } from '../api/types';

const idOf = (target: TabTarget | null | undefined) => (target?.kind === 'chat' ? target.id : null);

export function currentChat(): number | null {
  const { main, side } = app.shown;
  const shown = idOf(app.active) ?? idOf(main) ?? idOf(side);
  if (shown !== null) return shown;
  if (app.soloTarget) return idOf(app.over?.from);
  const open = new Set(app.tabSet.tabs.map(idOf));
  for (const key of [...app.tabSet.history].reverse()) {
    const id = key.startsWith('chat:') ? Number(key.slice(5)) : null;
    if (id !== null && open.has(id)) return id;
  }
  return null;
}

export function chatsInReach(): number[] {
  const { main, side } = app.shown;
  return [currentChat(), idOf(main), idOf(side)].filter((id) => id !== null);
}
