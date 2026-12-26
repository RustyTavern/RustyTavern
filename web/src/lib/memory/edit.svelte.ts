// SPDX-License-Identifier: AGPL-3.0-or-later
// The text of one memory being edited (MEM-01). It remembers the revision
// the typing started from, so a text saved somewhere else meanwhile is a
// conflict to settle and never overwritten (core rule 3).

import { ApiError, http, newOpId } from '../api/http';
import type { CreateMemory, Memory, MemoryKind, UpdateMemory } from '../api/types';
import { clearDraft, flushAll, loadDraft, saveDraft } from '../chat/drafts';

export interface Text {
  title: string;
  content: string;
  /** One per line: a `/regex/` can hold a comma. */
  keywords: string;
}

/** What a new fact or relationship is, and about whom (MEM-08). */
export interface NewItem {
  kind: MemoryKind;
  character_id: number;
}

interface Base extends Text {
  /** 0 for a memory that is not stored yet. */
  rev: number;
}

const EMPTY: Base = { rev: 0, title: '', content: '', keywords: '' };

const baseOf = (m: Memory): Base => ({ rev: m.rev, title: m.title, content: m.content, keywords: m.keywords.join('\n') });

/** The keywords typed one per line. */
export const lines = (s: string) =>
  s
    .split('\n')
    .map((k) => k.trim())
    .filter(Boolean);

function same(a: Text, b: Text): boolean {
  return a.title.trim() === b.title.trim() && a.content === b.content && lines(a.keywords).join('\n') === lines(b.keywords).join('\n');
}

export class MemoryEdit {
  title = $state('');
  content = $state('');
  keywords = $state('');
  /** What someone else saved while this was being typed. */
  theirs = $state<Memory | null>(null);
  /** The text shown was typed earlier and not saved. */
  restored = $state(false);
  busy = $state(false);

  private base = $state<Base>(EMPTY);
  private latest: Memory | null = null;
  private ready = false;
  private closed = false;
  /** The last request sent, so trying it again after a lost answer is not a second change. */
  private tried = { body: '', op_id: '' };

  /** `book` is where a new memory goes when `memory` is null. `item` makes it a fact or relationship, and can change while it is typed. */
  constructor(
    private readonly memory: Memory | null,
    private readonly book: number,
    public item: NewItem | null = null,
  ) {
    if (memory) {
      this.latest = memory;
      this.fill(baseOf(memory));
    }
  }

  private get key(): string {
    if (this.memory) return `memory:${this.memory.id}`;
    return `${this.item ? 'memory-new-item' : 'memory-new'}:${this.book}`;
  }

  private get text(): Text {
    return { title: this.title, content: this.content, keywords: this.keywords };
  }

  get dirty(): boolean {
    return !same(this.text, this.base);
  }

  private fill(b: Base): void {
    this.base = b;
    this.title = b.title;
    this.content = b.content;
    this.keywords = b.keywords;
  }

  /** Brings back text typed before the page or the panel was closed. */
  async restore(): Promise<void> {
    const raw = await loadDraft(this.key);
    if (raw && !this.dirty) {
      try {
        const d = JSON.parse(raw) as { text: Text; base: Base };
        this.base = d.base;
        this.title = d.text.title;
        this.content = d.text.content;
        this.keywords = d.text.keywords;
        if (this.latest) this.follow(this.latest);
        this.restored = this.dirty;
      } catch {
        // Not a draft this version can read.
      }
    }
    this.ready = true;
    this.keep();
  }

  /** Keeps what is typed on this device. Call it after each change. */
  keep(): void {
    // Read first, so an effect that calls this runs again on every change.
    const draft = { text: this.text, base: $state.snapshot(this.base) };
    const dirty = this.dirty;
    if (!this.ready || this.closed) return;
    if (dirty) saveDraft(this.key, JSON.stringify(draft));
    else clearDraft(this.key);
  }

  /** The editor goes away; what is typed stays for next time. */
  close(): void {
    this.closed = true;
    flushAll();
  }

  /** The stored memory changed, here or somewhere else. */
  follow(m: Memory): void {
    if (this.latest && m.rev < this.latest.rev) return;
    this.latest = m;
    if (m.rev < this.base.rev) return;
    const now = baseOf(m);
    if (!this.dirty) {
      this.fill(now);
      this.theirs = null;
    } else if (same(now, this.base) || same(now, this.text)) {
      // Only a switch or the order changed, or it says what is typed here.
      this.base = now;
      this.theirs = null;
    } else if (this.theirs) {
      this.theirs = m;
    }
  }

  discard(): void {
    this.theirs = null;
    this.restored = false;
    this.fill(this.latest ? baseOf(this.latest) : EMPTY);
    clearDraft(this.key);
  }

  private async post(path: string, body: Omit<CreateMemory, 'op_id'> | Omit<UpdateMemory, 'op_id'>): Promise<Memory> {
    const said = JSON.stringify(body);
    if (this.tried.body !== said) this.tried = { body: said, op_id: newOpId() };
    const m = await http.post<Memory>(path, { op_id: this.tried.op_id, ...body });
    this.tried = { body: '', op_id: '' };
    return m;
  }

  /**
   * Saves the text. Null when someone else's text is in the way: `theirs`
   * then holds it, and `force` saves over that one.
   */
  async save(force = false): Promise<Memory | null> {
    const sent = this.text;
    this.busy = true;
    try {
      const saved = this.memory ? await this.update(sent, force) : await this.create(sent);
      if (!saved) return null;
      this.theirs = null;
      this.restored = false;
      if (same(this.text, sent)) this.fill(baseOf(saved));
      else this.base = baseOf(saved);
      if (this.latest) this.follow(this.latest);
      return saved;
    } finally {
      this.busy = false;
    }
  }

  private create(x: Text): Promise<Memory> {
    const item = this.item;
    if (item) return this.post(`/api/memory/books/${this.book}/memories`, { ...item, title: item.kind === 'fact' ? '' : x.title, content: x.content });
    return this.post(`/api/memory/books/${this.book}/memories`, { title: x.title, content: x.content, keywords: lines(x.keywords) });
  }

  private async update(x: Text, force: boolean): Promise<Memory | null> {
    const base = force && this.theirs ? baseOf(this.theirs) : this.base;
    // The text always goes along: saving it says it was checked.
    const body: Omit<UpdateMemory, 'op_id'> = { base_rev: base.rev, content: x.content };
    if (x.title.trim() !== base.title) body.title = x.title;
    if (lines(x.keywords).join('\n') !== base.keywords) body.keywords = lines(x.keywords);
    try {
      return await this.post(`/api/memory/entries/${this.memory!.id}/update`, body);
    } catch (e) {
      const now = e instanceof ApiError && e.code === 'conflict' ? (e.current as Memory | undefined) : undefined;
      if (!now) throw e;
      if (!this.latest || now.rev > this.latest.rev) this.latest = now;
      if (now.rev > base.rev && same(baseOf(now), base)) {
        // Only a switch or the order changed: nothing of theirs is lost.
        this.base = baseOf(now);
        this.theirs = null;
        return this.update(x, false);
      }
      this.theirs = now;
      return null;
    }
  }

  takeTheirs(): void {
    this.discard();
  }
}
