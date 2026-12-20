// SPDX-License-Identifier: AGPL-3.0-or-later
// Unsent input (CHAT-09). What you type is written to IndexedDB on this
// device a moment after each keystroke and when the page is hidden, so a
// half-typed message survives the browser being killed, the phone
// reclaiming the tab, or a reload. One draft per chat and per edit box.

import * as idb from '../idb';

export interface Draft {
  text: string;
  updated_at: number;
}

const DELAY_MS = 300;
const timers = new Map<string, ReturnType<typeof setTimeout>>();
const latest = new Map<string, string>();

export async function loadDraft(key: string): Promise<string> {
  const d = await idb.get<Draft>('drafts', key).catch(() => undefined);
  return d?.text ?? '';
}

/** Saves soon; repeated calls within the delay write once. */
export function saveDraft(key: string, text: string): void {
  latest.set(key, text);
  clearTimeout(timers.get(key));
  timers.set(
    key,
    setTimeout(() => void flush(key), DELAY_MS),
  );
}

async function flush(key: string): Promise<void> {
  clearTimeout(timers.get(key));
  timers.delete(key);
  const text = latest.get(key);
  latest.delete(key);
  if (text === undefined) return;
  if (text === '') await idb.del('drafts', key).catch(() => undefined);
  else await idb.put('drafts', key, { text, updated_at: Date.now() } satisfies Draft).catch(() => undefined);
}

/** Writes every pending draft now (page hidden or closing). */
export function flushAll(): void {
  for (const key of [...latest.keys()]) void flush(key);
}

export function clearDraft(key: string): void {
  latest.set(key, '');
  void flush(key);
}

if (typeof addEventListener !== 'undefined') {
  addEventListener('pagehide', flushAll);
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flushAll();
    });
  }
}
