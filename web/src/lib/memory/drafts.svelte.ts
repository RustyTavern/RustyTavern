// SPDX-License-Identifier: AGPL-3.0-or-later
// The memories the model writes for one chat (MEM-02, MEM-06, MEM-07). The jobs and their
// text live on the server until each is saved or discarded; this mirrors
// them and sends operations. Only the user's changes to a draft stay on
// this device until they save it.

import { http, newOpId } from '../api/http';
import type { CombineMemories, FindFacts, FullMemoryBook, Generation, GenerationText, MemoryDraft, MemoryDraftOp, MemoryMode, MessageRange, SaveMemoryDraft, SavedMemoryDraft, SettledFact, SettleFact, StartMemoryDraft, StartTopic } from '../api/types';
import type { ChatState } from '../chat/chat.svelte';
import { clearDraft, flushAll, loadDraft, saveDraft } from '../chat/drafts';
import { queue } from '../chat/generation.svelte';
import { utf8Length } from '../chat/utf8';
import { lines } from './edit.svelte';

/** The owner of the jobs that write memories. */
export const MEMORY_JOBS = 'core:memory';

export type Stage = 'waiting' | 'writing' | 'review' | 'failed';

/** Where a draft stands. A job cut off in the middle still left its text to review, and one that found nothing says so there. */
export function stage(d: MemoryDraft): Stage {
  if (d.generation.status === 'queued') return 'waiting';
  if (d.generation.status === 'running') return 'writing';
  // An answer that is no list is shown as it came.
  if (d.facts) return d.facts.readable || d.generation.output.trim() ? 'review' : 'failed';
  return d.content.trim() || d.topic?.nothing ? 'review' : 'failed';
}

/** The book a new memory goes to when none is picked, as the server picks it. */
export function ownBook(books: readonly FullMemoryBook[], chat: number): FullMemoryBook['book'] | null {
  return books.find((b) => b.book.scope === `chat:${chat}`)?.book ?? null;
}

/** The books a memory of this chat can go to. An empty value is the chat's own, which may not exist yet. */
export function bookOptions(books: readonly FullMemoryBook[], chat: number, unmade: string): { value: string; label: string }[] {
  const own = ownBook(books, chat);
  return [{ value: '', label: own?.name ?? unmade }, ...books.filter((b) => b.book.id !== own?.id).map((b) => ({ value: String(b.book.id), label: b.book.name }))];
}

export class MemoryDrafts {
  list = $state<MemoryDraft[]>([]);
  loaded = $state(false);
  /** The panel is showing. */
  open = $state(false);
  /** The newest job whose notice in the chat was dismissed. Here, so it stays gone when it is drawn again. */
  dismissed = $state(0);
  /** The newest failed job the panel already showed. Kept on this device, so a reload does not mark it again. */
  private seen = $state<number | null>(null);
  private loading: Promise<void> | null = null;
  private stale = false;
  /** The last request sent, so trying it again after a lost answer is not a second one. */
  private tried = { what: '', op_id: '' };

  // The chat builds this before its own id is set, so nothing here may read it.
  constructor(private readonly chat: ChatState) {}

  private get seenKey(): string {
    return `rt.memory.seen.${this.chat.id}`;
  }

  /** The jobs that need the user: drafts to review, and failed ones they have not looked at. */
  private get needing(): MemoryDraft[] {
    const seen = this.seen ?? Number(globalThis.localStorage?.getItem(this.seenKey));
    return this.list.filter((d) => stage(d) === 'review' || (stage(d) === 'failed' && d.generation.id > seen));
  }

  get attention(): 'draft' | 'failed' | null {
    const n = this.needing;
    if (n.some((d) => stage(d) === 'review')) return 'draft';
    return n.length ? 'failed' : null;
  }

  /** How many drafts wait for review. */
  get waiting(): number {
    return this.list.filter((d) => stage(d) === 'review').length;
  }

  /** The newest job that needs the user, 0 when none does. */
  get newest(): number {
    return Math.max(0, ...this.needing.map((d) => d.generation.id));
  }

  /** The open panel shows why a job failed, so it needs no mark any more. */
  private look(): void {
    if (!this.open) return;
    const failed = Math.max(0, ...this.needing.filter((d) => stage(d) === 'failed').map((d) => d.generation.id));
    if (!failed) return;
    this.seen = failed;
    globalThis.localStorage?.setItem(this.seenKey, String(failed));
  }

  async show(): Promise<void> {
    this.open = true;
    this.look();
    await this.load();
  }

  /** Resolves once the list shows everything stored before the call. */
  load(): Promise<void> {
    this.stale = true;
    this.loading ??= this.fetch().finally(() => (this.loading = null));
    return this.loading;
  }

  private async fetch(): Promise<void> {
    while (this.stale) {
      this.stale = false;
      try {
        this.list = await http.get<MemoryDraft[]>(`/api/chats/${this.chat.id}/memory/drafts`);
        this.loaded = true;
        this.look();
      } catch {
        // The chat works without it, and the next change asks again.
      }
    }
  }

  /** Text a running job just wrote. Pieces carry their offset; a gap means refetch. */
  applyText(x: GenerationText): void {
    const g = this.list.find((d) => d.generation.id === x.id)?.generation;
    if (!g || x.kind !== 'text') return;
    const have = utf8Length(g.output);
    if (have === x.offset) g.output += x.text;
    else if (have < x.offset + utf8Length(x.text)) void this.load();
  }

  // ---- operations ----------------------------------------------------------

  private async post<T>(path: string, body: Record<string, unknown>): Promise<T> {
    const what = JSON.stringify([path, body]);
    if (this.tried.what !== what) this.tried = { what, op_id: newOpId() };
    const answer = await http.post<T>(path, { op_id: this.tried.op_id, ...body });
    this.tried = { what: '', op_id: '' };
    await this.load();
    return answer;
  }

  /** Has the model write a memory of these messages. `book_id` null is the chat's own book. */
  start(range: MessageRange, book_id: number | null): Promise<Generation> {
    return this.post(`/api/chats/${this.chat.id}/memory/drafts`, { range, book_id } satisfies Omit<StartMemoryDraft, 'op_id'>);
  }

  /** Has the model write one memory from several of a book. */
  combine(book_id: number, memories: number[]): Promise<Generation> {
    return this.post(`/api/chats/${this.chat.id}/memory/combine`, { book_id, memories } satisfies Omit<CombineMemories, 'op_id'>);
  }

  /** Has the model write an entry about a topic from the scene memories of a book. */
  startTopic(book_id: number, topic: string, keywords: string[]): Promise<Generation> {
    return this.post(`/api/chats/${this.chat.id}/memory/topics`, { book_id, topic, keywords } satisfies Omit<StartTopic, 'op_id'>);
  }

  /** Has the model bring an entry about a topic up to date. Null when there is nothing new to read. */
  updateTopic(entry: number): Promise<Generation | null> {
    return this.post(`/api/chats/${this.chat.id}/memory/topics/${entry}/update`, {} satisfies Omit<MemoryDraftOp, 'op_id'>);
  }

  /** After a draft that found nothing: reads the memories that had no room there. */
  continueTopic(id: number): Promise<Generation> {
    return this.post(`/api/memory/drafts/${id}/continue`, {} satisfies Omit<MemoryDraftOp, 'op_id'>);
  }

  /** Has the model look for facts about a character in these messages. */
  findFacts(range: MessageRange, character_id: number | null): Promise<Generation> {
    return this.post(`/api/chats/${this.chat.id}/memory/facts`, { range, character_id } satisfies Omit<FindFacts, 'op_id'>);
  }

  /** Makes one proposed change, or sets it aside. */
  async settle(id: number, index: number, how: 'accept' | 'dismiss'): Promise<SettledFact> {
    try {
      return await this.post(`/api/memory/drafts/${id}/${how}`, { index } satisfies Omit<SettleFact, 'op_id'>);
    } catch (e) {
      // It may be about an item that changed: show how it stands now.
      await this.load();
      throw e;
    }
  }

  /** Saves a memory from a draft, or says what to settle first. */
  save(id: number, body: Omit<SaveMemoryDraft, 'op_id'>): Promise<SavedMemoryDraft> {
    return this.post(`/api/memory/drafts/${id}/save`, body);
  }

  rewrite(id: number): Promise<Generation> {
    return this.post(`/api/memory/drafts/${id}/rewrite`, {} satisfies Omit<MemoryDraftOp, 'op_id'>);
  }

  discard(id: number): Promise<Generation> {
    return this.post(`/api/memory/drafts/${id}/discard`, {} satisfies Omit<MemoryDraftOp, 'op_id'>);
  }

  async stop(d: MemoryDraft): Promise<void> {
    await queue.cancel(d.generation);
    await this.load();
  }
}

interface Fields {
  title: string;
  content: string;
  /** One per line: a `/regex/` can hold a comma. */
  keywords: string;
  mode: MemoryMode;
  /** Empty for the chat's own. */
  book: string;
}

/** What the user makes of one draft. It stays on this device until the draft is saved or discarded. */
export class DraftEdit {
  title = $state('');
  content = $state('');
  keywords = $state('');
  mode = $state<MemoryMode>('always');
  book = $state('');
  private readonly key: string;
  private readonly written: Fields;
  private ready = false;
  private closed = false;

  constructor(d: MemoryDraft) {
    this.key = `memory-draft:${d.generation.id}`;
    this.written = { title: d.title, content: d.content, keywords: d.keywords.join('\n'), mode: d.topic ? 'keyword' : 'always', book: d.book_id === null ? '' : String(d.book_id) };
    this.fill(this.written);
  }

  private fill(f: Fields): void {
    this.title = f.title;
    this.content = f.content;
    this.keywords = f.keywords;
    this.mode = f.mode;
    this.book = f.book;
  }

  private get fields(): Fields {
    return { title: this.title, content: this.content, keywords: this.keywords, mode: this.mode, book: this.book };
  }

  /** Something differs from what the model wrote. */
  get dirty(): boolean {
    return JSON.stringify(this.fields) !== JSON.stringify(this.written);
  }

  /** Brings back changes made before the page or the panel was closed. */
  async restore(): Promise<void> {
    const raw = await loadDraft(this.key);
    if (raw && !this.dirty) {
      try {
        this.fill({ ...this.written, ...(JSON.parse(raw) as Partial<Fields>) });
      } catch {
        // Not one this version can read.
      }
    }
    this.ready = true;
    this.keep();
  }

  /** Keeps the changes on this device. Call it after each one. */
  keep(): void {
    // Read first, so an effect that calls this runs again on every change.
    const text = JSON.stringify(this.fields);
    const dirty = this.dirty;
    if (!this.ready || this.closed) return;
    if (dirty) saveDraft(this.key, text);
    else clearDraft(this.key);
  }

  /** The editor goes away; the changes stay for next time. */
  close(): void {
    this.closed = true;
    flushAll();
  }

  /** The draft is done with. */
  forget(): void {
    this.closed = true;
    clearDraft(this.key);
  }

  /** `changed_ok` and `overlap_ok` say the user was told and goes ahead. `base_rev` is the revision of the entry an update was compared with. */
  body(ok: { changed: boolean; overlap: boolean }, base_rev: number | null = null): Omit<SaveMemoryDraft, 'op_id'> {
    return {
      title: this.title.trim(),
      content: this.content,
      keywords: lines(this.keywords),
      mode: this.mode,
      book_id: this.book === '' ? null : Number(this.book),
      base_rev,
      changed_ok: ok.changed,
      overlap_ok: ok.overlap,
    };
  }
}
