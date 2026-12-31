// SPDX-License-Identifier: AGPL-3.0-or-later
// Operations on memory books and memories (MEM-01) that save at once: the
// switches, the order, the place. Each carries the revision it was based on.

import { ApiError, http, newOpId } from '../api/http';
import type { Memory, MemoryBook, MoveToCharacter, TrashTarget, UncombineMemory, UpdateMemory, UpdateMemoryBook } from '../api/types';
import { app, errText } from '../app.svelte';
import { t } from '../i18n/index.svelte';

/** Runs a change and tells the user when it did not go through. False then. */
export async function attempt(fn: () => Promise<unknown>): Promise<boolean> {
  try {
    await fn();
    return true;
  } catch (e) {
    if (e instanceof ApiError && e.code === 'conflict') app.toast(t('memory.conflict.reloaded'), 'info');
    else app.toast(errText(e), 'error');
    return false;
  }
}

export function updateMemory(m: Pick<Memory, 'id' | 'rev'>, patch: Omit<UpdateMemory, 'op_id' | 'base_rev'>): Promise<Memory> {
  return http.post<Memory>(`/api/memory/entries/${m.id}/update`, { op_id: newOpId(), base_rev: m.rev, ...patch } satisfies UpdateMemory);
}

export function updateBook(b: Pick<MemoryBook, 'id' | 'rev'>, patch: Omit<UpdateMemoryBook, 'op_id' | 'base_rev'>): Promise<MemoryBook> {
  return http.post<MemoryBook>(`/api/memory/books/${b.id}/update`, { op_id: newOpId(), base_rev: b.rev, ...patch } satisfies UpdateMemoryBook);
}

/** Turns the memories that combining turned off back on, and moves the combined one to the trash. */
export function uncombine(m: Pick<Memory, 'id' | 'rev'>, name: string): Promise<boolean> {
  return attempt(async () => {
    const on = await http.post<Memory[]>(`/api/memory/entries/${m.id}/uncombine`, { op_id: newOpId(), base_rev: m.rev } satisfies UncombineMemory);
    app.toast(t('memory.combine.undone', { name, count: on.length }), 'info');
  });
}

/** Moves a fact or relationship to its character's own book, with a way back. */
export function toCharacter(m: Memory, name: string): Promise<boolean> {
  return attempt(async () => {
    const now = await http.post<Memory>(`/api/memory/entries/${m.id}/to-character`, { op_id: newOpId(), base_rev: m.rev } satisfies MoveToCharacter);
    const back = () => void attempt(() => updateMemory(now, { book_id: m.book_id }));
    app.toast(t('memory.facts.moved', { name }), 'info', { label: t('common.action.undo'), run: back });
  });
}

/** Moves a book, a memory or a tracker to the trash, with a way back. */
export function trash(kind: 'memory' | 'memory_book' | 'tracker', x: { id: number; rev: number }, said: string): Promise<boolean> {
  return attempt(async () => {
    await http.post('/api/trash/delete', { op_id: newOpId(), kind, id: x.id, base_rev: x.rev } satisfies TrashTarget);
    const back = () => void attempt(() => http.post('/api/trash/restore', { op_id: newOpId(), kind, id: x.id } satisfies TrashTarget));
    app.toast(said, 'info', { label: t('common.action.undo'), run: back });
  });
}

/** Calls `reload` a moment after memories or books change anywhere. Returns the cleanup. */
export function onMemoryChange(reload: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const soon = () => {
    clearTimeout(timer);
    timer = setTimeout(reload, 50);
  };
  const stopEvents = app.onAnyEvent((e) => {
    // Trash events say what came or went; a character or group takes its books along.
    if (['memory', 'memory_book', 'trash', 'copy'].includes(e.kind)) soon();
  });
  const stopReload = app.onReload(soon);
  return () => {
    clearTimeout(timer);
    stopEvents();
    stopReload();
  };
}
