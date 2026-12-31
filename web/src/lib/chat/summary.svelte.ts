// SPDX-License-Identifier: AGPL-3.0-or-later
// One chat's summary (SUM-03): the stored text, its earlier versions and the
// summary job. Everything lives on the server, so closing the panel or the
// tab loses nothing; this only mirrors it and sends operations (core rules
// 1 and 3). Pure rules are exported so they can be tested without a DOM.

import { ApiError, http, newOpId } from '../api/http';
import type {
  AcceptSummaryDraft,
  DiscardSummaryDraft,
  EditSummaryDraft,
  Generation,
  GenerateSummary,
  GenerationText,
  Message,
  RestoreSummary,
  SaveSummary,
  StoredSummary,
  SummaryDraft,
  SummaryState as Stored,
  SummaryVersion,
} from '../api/types';
import { app } from '../app.svelte';
import { queue } from './generation.svelte';
import type { ChatState } from './chat.svelte';
import { inUse, keepNewest } from './summarySettings';

/** How much of the path a summary covers, as message counts. */
export type Reach =
  | { kind: 'count'; count: number }
  | { kind: 'earlier' }
  | { kind: 'none' };

/**
 * Where the summary ends on the messages loaded here. `hasMore` says older
 * messages exist that are not loaded: the summary may end among those.
 */
export function reach(path: readonly Pick<Message, 'id'>[], last: number, hasMore: boolean): Reach {
  const at = path.findIndex((m) => m.id === last);
  if (at >= 0) return hasMore ? { kind: 'earlier' } : { kind: 'count', count: at + 1 };
  const first = path[0];
  if (hasMore && first && first.id > last) return { kind: 'earlier' };
  return { kind: 'none' };
}

/**
 * Whether the message at `index` is inside the summary's reach. When its last
 * message is not loaded, it ends before every loaded one or is on another
 * branch, so none of them are (#813).
 */
export function covers(path: readonly Pick<Message, 'id'>[], index: number, last: number): boolean {
  return index <= path.findIndex((m) => m.id === last);
}

/** Whether the message at `index` is among the `keep` newest visible ones. */
export function isNewest(path: readonly Pick<Message, 'hidden'>[], index: number, keep: number): boolean {
  if (!path[index] || path[index].hidden) return false;
  let after = 0;
  for (let i = path.length - 1; i > index && after < keep; i--) if (!path[i]!.hidden) after++;
  return after < keep;
}

/**
 * The last message a first summary written by hand covers: the newest one
 * that is not among the `keep` to leave out. It has to cover something, so
 * the oldest loaded message is the least; null when the newest will do.
 */
export function lastToCover(path: readonly Pick<Message, 'id' | 'hidden'>[], keep: number): number | null {
  if (keep === 0) return null;
  const visible = path.filter((m) => !m.hidden);
  return visible[Math.max(0, visible.length - keep - 1)]?.id ?? null;
}

function ended(g: Generation): boolean {
  return g.status !== 'queued' && g.status !== 'running';
}

export interface Conflict {
  /** What was saved from somewhere else. */
  theirs: StoredSummary;
}

export class SummaryState {
  summary = $state<StoredSummary | null>(null);
  versions = $state<SummaryVersion[]>([]);
  job = $state<Generation | null>(null);
  loaded = $state(false);
  /** Summary is off in the prompt order the chat uses (PRM-18), so none is sent. */
  switchedOff = $state(false);
  /** Automatic updates go on while it is. */
  autoWhenOff = $state(false);
  /** Saving the text as it is clears its mark: it tells of the branch on screen. Only the server knows of deleted messages. */
  saveConfirms = $state(false);
  /** The job whose notice in the chat was dismissed. Here, so the notice stays gone when it is drawn again. */
  dismissed = $state(0);
  /** The failed job the panel already showed. Kept on this device, so a reload does not mark it again. */
  private seen = $state<number | null>(null);
  /** Counts job changes, so an answer that was on its way meanwhile is not put over them. */
  private jobChanges = 0;
  /** Counts loads, and the newest one answered: an older answer does not know a later change of the prompt order. */
  private loads = 0;
  private answered = 0;
  /** The panel is showing. */
  open = $state(false);
  /** A hand save that lost to another tab's, with what that tab saved. */
  conflict = $state<Conflict | null>(null);
  error = $state<string | null>(null);

  /** The draft edit in flight, which Accept waits for so it cannot bring the job back. */
  private editing: Promise<void> = Promise.resolve();

  // The chat builds this before its own id is set, so nothing here may read it.
  constructor(private readonly chat: ChatState) {}

  private get seenKey(): string {
    return `rt.summary.seen.${this.chat.id}`;
  }

  /** What about the summary needs the user: a draft to review, or a failed update they have not looked at. */
  get attention(): 'draft' | 'failed' | null {
    const g = this.job;
    if (!g || !ended(g)) return null;
    if (g.draft === 'open') return 'draft';
    return g.status === 'error' && g.id !== (this.seen ?? Number(globalThis.localStorage?.getItem(this.seenKey))) ? 'failed' : null;
  }

  /** The open panel shows why an update failed, so it needs no mark any more. */
  private look(): void {
    if (!this.open || this.attention !== 'failed' || !this.job) return;
    this.seen = this.job.id;
    globalThis.localStorage?.setItem(this.seenKey, String(this.seen));
  }

  /** The covered messages are left out of requests. */
  get hides(): boolean {
    return inUse(this.chat.settings, app.userSettings).summary_hide;
  }

  /** How many of the newest messages a summary leaves alone (#815). */
  get keepRecent(): number {
    return inUse(this.chat.settings, app.userSettings).summary_keep_recent;
  }

  /** How many of the newest messages stay in requests whatever covers them: this chat's number, else the one for all chats (#854). */
  get keepNewest(): number {
    return keepNewest((this.chat.settings.history_keep_newest ?? app.userSettings.history_keep_newest)?.value);
  }

  /** Whether the chat has automatic updates on. */
  get automatic(): boolean {
    const s = inUse(this.chat.settings, app.userSettings);
    return s.summary_auto_every > 0 || s.summary_auto_idle > 0;
  }

  get active(): boolean {
    return !!this.summary && !this.summary.cleared;
  }

  /** Whether the message at `index` of the chat's path is left out of requests for the summary. */
  covered(index: number): boolean {
    const s = this.summary;
    if (!s || s.cleared || this.switchedOff || !this.hides || index < 0) return false;
    return covers(this.chat.messages, index, s.last_message_id) && !isNewest(this.chat.messages, index, this.keepNewest);
  }

  get reach(): Reach | null {
    const s = this.summary;
    if (!s || s.cleared) return null;
    return reach(this.chat.messages, s.last_message_id, this.chat.hasMore);
  }

  async load(): Promise<void> {
    const before = this.summary?.rev;
    const changes = this.jobChanges;
    const mine = ++this.loads;
    try {
      const [s, d] = await Promise.all([
        http.get<Stored>(`/api/chats/${this.chat.id}/summary`),
        http.get<SummaryDraft>(`/api/chats/${this.chat.id}/summary/draft`),
      ]);
      // An event may have brought a newer one while this was on its way.
      if (this.summary?.rev === before) this.summary = s.summary;
      else if (s.summary) this.take(s.summary);
      if (this.jobChanges === changes) this.job = d.generation;
      if (mine > this.answered) {
        this.answered = mine;
        this.switchedOff = s.switched_off;
        this.autoWhenOff = s.auto_when_off;
      }
      // Only the newest: an older answer may be from before the branch changed.
      if (mine === this.loads) this.saveConfirms = s.save_confirms;
      this.look();
      this.loaded = true;
      if (this.open) await this.loadVersions();
    } catch {
      // The chat works without it; the panel shows its own error on use.
    }
  }

  /** Asks again whether saving confirms the text, after the chat or the summary changed. */
  recheck(): void {
    this.saveConfirms = false;
    void this.load();
  }

  async loadVersions(): Promise<void> {
    try {
      this.versions = await http.get<SummaryVersion[]>(`/api/chats/${this.chat.id}/summary/versions`);
    } catch {
      // The list stays as it was.
    }
  }

  async show(): Promise<void> {
    this.open = true;
    this.error = null;
    this.look();
    await this.load();
    await this.loadVersions();
  }

  // ---- sync events ---------------------------------------------------------

  applySummary(s: StoredSummary): void {
    if (this.take(s) && this.open) void this.loadVersions();
  }

  /** Keeps the newer of this and what is already here: answers and events can arrive in either order (#622). */
  private take(s: StoredSummary): boolean {
    if (this.summary && this.summary.rev > s.rev) return false;
    this.summary = s;
    return true;
  }

  applyJob(g: Generation): void {
    if (this.job && this.job.id === g.id && this.job.rev > g.rev) return;
    this.jobChanges++;
    if (g.draft === 'accepted' || g.draft === 'discarded') {
      if (this.job?.id === g.id) this.job = null;
      return;
    }
    this.job = g;
    this.look();
  }

  /** Text the running job just wrote. Pieces carry their offset; a gap means refetch. */
  applyText(t: GenerationText): void {
    const g = this.job;
    if (!g || g.id !== t.id || t.message_id !== null) return;
    const have = new TextEncoder().encode(g.output).length;
    if (have !== t.offset) {
      void this.load();
      return;
    }
    g.output += t.text;
  }

  // ---- operations ----------------------------------------------------------

  private fail(e: unknown): never {
    this.error = e instanceof Error ? e.message : String(e);
    throw e;
  }

  /**
   * Saves text by hand. `seen` is the revision the typed text started from,
   * so a newer one saved from another tab is a conflict even when this page
   * already knows about it. A conflict keeps what was typed and shows the
   * newer summary; `force` then saves over the one that was shown. Resolves
   * what this save stored, which a newer summary may already have replaced
   * here, or null when nothing was saved.
   */
  async save(content: string, seen: number, force = false): Promise<StoredSummary | null> {
    const last = this.summary?.last_message_id ?? lastToCover(this.chat.messages, this.keepRecent) ?? this.chat.head;
    if (last === null) return null;
    const base = force ? (this.conflict?.theirs.rev ?? this.summary?.rev ?? 0) : seen;
    const body: SaveSummary = { op_id: newOpId(), base_rev: base, content, last_message_id: last };
    this.error = null;
    try {
      const saved = await http.post<StoredSummary>(`/api/chats/${this.chat.id}/summary`, body);
      this.take(saved);
      this.conflict = null;
      await this.loadVersions();
      return saved;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        const theirs = (e.current as StoredSummary | undefined) ?? null;
        if (theirs) {
          this.take(theirs);
          this.conflict = { theirs: this.summary ?? theirs };
        } else await this.load();
        return null;
      }
      return this.fail(e);
    }
  }

  /** Resolves what the clear stored, which a newer summary may already have replaced here, or null when there was none. */
  async clear(): Promise<StoredSummary | null> {
    const s = this.summary;
    if (!s) return null;
    this.error = null;
    try {
      const cleared = await http.post<StoredSummary>(`/api/chats/${this.chat.id}/summary/clear`, { op_id: newOpId(), base_rev: s.rev });
      this.take(cleared);
      await this.loadVersions();
      return cleared;
    } catch (e) {
      return this.fail(e);
    }
  }

  async restore(version: number): Promise<void> {
    const body: RestoreSummary = { op_id: newOpId(), base_rev: this.summary?.rev ?? 0, version };
    this.error = null;
    try {
      this.take(await http.post<StoredSummary>(`/api/chats/${this.chat.id}/summary/restore`, body));
      this.conflict = null;
      await this.loadVersions();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.load();
      this.fail(e);
    }
  }

  /**
   * Writes the summary up to `to`, or to the newest message. A chat too long
   * for one request is caught up in chunks, each waiting behind replies.
   */
  async summarize(to?: number): Promise<void> {
    const body: GenerateSummary = { op_id: newOpId(), base_rev: this.summary?.rev ?? 0, catch_up: true };
    if (to !== undefined) body.to_message_id = to;
    this.error = null;
    try {
      const g = await http.post<Generation>(`/api/chats/${this.chat.id}/summary/generate`, body);
      // The job may already have started and told us so before this answer arrived.
      if (!this.job || this.job.id !== g.id || this.job.rev < g.rev) this.job = g;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.load();
      this.fail(e);
    }
  }

  async stop(): Promise<void> {
    const g = this.job;
    if (!g) return;
    try {
      await queue.cancel(g);
    } catch (e) {
      this.fail(e);
    }
  }

  /** Keeps edits to the draft on the server, so they survive closing the panel. */
  editDraft(content: string): Promise<void> {
    const run = this.editing.then(() => this.sendEdit(content));
    this.editing = run.catch(() => undefined);
    return run;
  }

  private async sendEdit(content: string): Promise<void> {
    const g = this.job;
    if (!g || g.draft !== 'open' || !ended(g) || content === g.output) return;
    const body: EditSummaryDraft = { op_id: newOpId(), generation_id: g.id, base_rev: g.rev, content };
    try {
      const next = await http.post<Generation>(`/api/chats/${this.chat.id}/summary/draft`, body);
      if (this.job?.id === g.id) this.job = next;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.load();
      else this.fail(e);
    }
  }

  async accept(content: string): Promise<boolean> {
    await this.editing;
    const g = this.job;
    if (!g) return false;
    const body: AcceptSummaryDraft = { op_id: newOpId(), generation_id: g.id, base_rev: this.summary?.rev ?? 0, content };
    this.error = null;
    try {
      this.take(await http.post<StoredSummary>(`/api/chats/${this.chat.id}/summary/draft/accept`, body));
      this.jobChanges++;
      this.job = null;
      await this.loadVersions();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        await this.load();
        this.error = e.message;
        return false;
      }
      return this.fail(e);
    }
  }

  async discard(): Promise<void> {
    await this.editing;
    const g = this.job;
    if (!g) return;
    const body: DiscardSummaryDraft = { op_id: newOpId(), generation_id: g.id };
    try {
      await http.post(`/api/chats/${this.chat.id}/summary/draft/discard`, body);
      this.jobChanges++;
      this.job = null;
    } catch (e) {
      this.fail(e);
    }
  }
}
