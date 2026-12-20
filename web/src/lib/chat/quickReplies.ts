// SPDX-License-Identifier: AGPL-3.0-or-later
// Quick-reply buttons (UI-07). Each button is one settings key,
// `quick_reply.<id>`, in the user scope (everywhere), a character or group
// scope, or a chat scope. Saving one button sends that key alone with the
// revision this page saw, so two tabs editing different buttons never
// overwrite each other (core rule 12).

import type { Entry, QuickReply } from '../api/types';
import { checkQuickReply, type Runnable } from './commands';

export const KEY_PREFIX = 'quick_reply.';

export type Level = 'global' | 'character' | 'chat';

export interface Button {
  key: string;
  rev: number;
  level: Level;
  /** The settings scope the key lives in. */
  scope: string;
  reply: QuickReply;
  state: Runnable;
}

function asReply(v: unknown): QuickReply | null {
  if (typeof v !== 'object' || v === null) return null;
  const r = v as Partial<QuickReply>;
  if (typeof r.text !== 'string') return null;
  const label = typeof r.label === 'string' && r.label.trim() ? r.label : r.text.split('\n', 1)[0]!.slice(0, 40);
  return { ...r, label, text: r.text, order: typeof r.order === 'number' ? r.order : 0, send: r.send !== false };
}

/** The buttons stored in one scope, in their order. */
export function buttonsOf(entries: Record<string, Entry>, level: Level, scope: string): Button[] {
  const out: Button[] = [];
  for (const [key, entry] of Object.entries(entries)) {
    if (!key.startsWith(KEY_PREFIX)) continue;
    const reply = asReply(entry.value);
    if (reply) out.push({ key, rev: entry.rev, level, scope, reply, state: checkQuickReply(reply.text) });
  }
  return out.sort((a, b) => a.reply.order - b.reply.order || a.key.localeCompare(b.key));
}

/**
 * The buttons the message box offers: not hidden, and able to run. A
 * control that cannot work is never displayed; its entry stays stored and
 * is listed in the editor, where it can be changed into one that runs.
 */
export function offered(buttons: Button[]): Button[] {
  return buttons.filter((b) => !b.reply.hidden && b.state.runnable);
}

/** A key for a new button. Settings keys allow a-z, 0-9, `_`, `-` and `.`. */
export function newKey(random: () => number = Math.random): string {
  let id = '';
  for (let i = 0; i < 10; i++) id += Math.floor(random() * 36).toString(36);
  return KEY_PREFIX + id;
}

/** The order value that puts a new button after the others. */
export function nextOrder(buttons: Button[]): number {
  return buttons.reduce((max, b) => Math.max(max, b.reply.order), -1) + 1;
}

/**
 * Moving a button one place: the two values to save, each to its own key.
 * Equal order values (after an import, or edits on two devices) are spread
 * out first so the move always shows.
 */
export function moved(buttons: Button[], key: string, dir: -1 | 1): { key: string; order: number }[] {
  const i = buttons.findIndex((b) => b.key === key);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= buttons.length) return [];
  const order = buttons.map((b) => b.key);
  [order[i], order[j]] = [order[j]!, order[i]!];
  return order.map((k, n) => ({ key: k, order: n })).filter((c) => buttons.find((b) => b.key === c.key)!.reply.order !== c.order);
}
