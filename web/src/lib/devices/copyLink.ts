// SPDX-License-Identifier: AGPL-3.0-or-later
// Copying to another server (OPS-14): the link, and what a copy holds in words.

import type { CopyReport, CopySize, CopyStatus } from '../api/types';
import { t } from '../i18n/index.svelte';

/** The link the other server opens. The code is in the fragment, so it stays out of logs. */
export function copyLink(origin: string, code: string): string {
  return `${new URL(origin.trim()).origin}/#/copy/${code}`;
}

/** Whether `text` is an http(s) address. Localhost is fine: two servers can run on one computer. */
export function isOrigin(text: string): boolean {
  try {
    return /^https?:$/.test(new URL(text.trim()).protocol);
  } catch {
    return false;
  }
}

const PARTS = [
  ['characters', 'copy.count.characters'],
  ['versions', 'copy.count.versions'],
  ['chats', 'copy.count.chats'],
  ['messages', 'copy.count.messages'],
  ['images', 'copy.count.images'],
  ['card_files', 'copy.count.cardFiles'],
  ['lorebooks', 'copy.count.lorebooks'],
  ['personas', 'copy.count.personas'],
  ['presets', 'copy.count.presets'],
  ['memory_books', 'copy.count.memoryBooks'],
  ['memories', 'copy.count.memories'],
  ['tags', 'copy.count.tags'],
] as const;

/** "2 characters, 1 chat, 12 messages"; empty when there is nothing. */
export function contents(what: CopySize | CopyReport): string {
  const counts = what as Partial<Record<(typeof PARTS)[number][0], number>>;
  return PARTS.filter(([k]) => counts[k])
    .map(([k, message]) => t(message, { count: counts[k] ?? 0 }))
    .join(', ');
}

export function isRunning(s: CopyStatus | null): boolean {
  return s !== null && (s.phase === 'downloading' || s.phase === 'reading' || s.phase === 'saving');
}
