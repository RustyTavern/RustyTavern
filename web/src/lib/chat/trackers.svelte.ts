// SPDX-License-Identifier: AGPL-3.0-or-later
// The trackers of one chat (MEM-09, #855). What they hold lives on the
// server; this mirrors it while the panel is open and sends operations.
// Only what is typed and not saved yet stays on this device.

import { ApiError, http, newOpId } from '../api/http';
import type {
  ChatTracker,
  ChatTrackers,
  CreateTracker,
  EditTrackerState,
  Generation,
  RunTrackers,
  Tracker,
  TrackerField,
  TrackerFieldKind,
  TrackerState,
  TrackerTemplate,
  TrackerUpdate,
  TurnTracker,
  UpdateTracker,
} from '../api/types';
import type { ChatState } from './chat.svelte';
import { clearDraft, loadDraft, saveDraft } from './drafts';
import { queue } from './generation.svelte';

/** The owner of the jobs that update trackers. */
export const TRACKER_JOBS = 'core:tracker';
/** rt-core tracker::MAX_NAME. */
export const MAX_NAME = 60;

/** Where a value is: the id of its field, or for a character the field, the name and the id of the field in it. */
export type Path = [number] | [number, string, number];

/** What was typed over a value, and what the value was then. */
interface Typed {
  base: string;
  text: string;
}

const lines = (s: string) =>
  s
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);

/** A value as its box shows it. */
export function shownValue(v: unknown): string {
  if (Array.isArray(v)) return v.join('\n');
  return typeof v === 'string' || typeof v === 'number' ? String(v) : '';
}

/** What a box with `text` in it stands for; null is an empty field. A number goes as typed, and the server says when it is none. */
export function typedValue(kind: TrackerFieldKind, text: string): string | string[] | null {
  if (kind === 'list') return lines(text).length ? lines(text) : null;
  return text.trim() || null;
}

/** Whether two texts stand for the same value. */
export function sameValue(kind: TrackerFieldKind, a: string, b: string): boolean {
  if (kind === 'list') return lines(a).join('\n') === lines(b).join('\n');
  if (kind === 'number' && a.trim() && b.trim() && Number(a) === Number(b)) return true;
  return a.trim() === b.trim();
}

/** The fields as new ones, for a copy. */
export function withoutIds(fields: readonly TrackerField[]): TrackerField[] {
  return fields.map((f) => ({ ...f, id: 0, ...(f.fields ? { fields: withoutIds(f.fields) } : {}) }));
}

/** `name`, or with a number behind it when there is one of that name already. */
export function freeName(name: string, taken: readonly string[]): string {
  const used = new Set(taken.map((n) => n.toLowerCase()));
  const cut = (end: string) => [...name].slice(0, MAX_NAME - end.length).join('').trimEnd() + end;
  let out = cut('');
  for (let n = 2; used.has(out.toLowerCase()); n++) out = cut(` ${n}`);
  return out;
}

function conflictWith<T>(e: unknown): { current: T | null } | null {
  return e instanceof ApiError && e.code === 'conflict' ? { current: (e.current as T | null | undefined) ?? null } : null;
}

/** What is typed over the state of one tracker. It stays on this device until it is saved or dropped. */
export class StateEdit {
  private typed = $state<Record<string, Typed>>({});
  busy = $state(false);
  error = $state('');

  constructor(
    private readonly trackers: Trackers,
    private readonly id: number,
  ) {}

  private get key(): string {
    return `tracker:${this.trackers.chatId}:${this.id}`;
  }

  private get now(): ChatTracker | undefined {
    return this.trackers.list.find((t) => t.tracker.id === this.id);
  }

  private field(path: Path): TrackerField | undefined {
    const top = this.now?.tracker.fields.find((f) => f.id === path[0]);
    return path.length === 1 ? top : top?.fields?.find((f) => f.id === path[2]);
  }

  /** The value as it is stored. */
  stored(path: Path): string {
    const top = this.now?.state?.values[path[0]];
    if (path.length === 1) return shownValue(top);
    const who = (top as Record<string, Record<string, unknown>> | undefined)?.[path[1]];
    return shownValue(who?.[path[2]]);
  }

  /** What was typed there that says something else than what it was typed over. */
  private live(path: Path): Typed | null {
    const x = this.typed[JSON.stringify(path)];
    const f = this.field(path);
    return x && f && !sameValue(f.kind, x.text, x.base) ? x : null;
  }

  text(path: Path): string {
    const x = this.typed[JSON.stringify(path)];
    const stored = this.stored(path);
    // A blank line in a list is no change yet, but must not vanish while typing.
    return x && (this.live(path) || x.base === stored) ? x.text : stored;
  }

  type(path: Path, text: string): void {
    const key = JSON.stringify(path);
    const stored = this.stored(path);
    this.error = '';
    if (text === stored) delete this.typed[key];
    else this.typed[key] = { base: this.live(path)?.base ?? stored, text };
    this.keep();
  }

  dirty(path: Path): boolean {
    const x = this.live(path);
    return !!x && !sameValue(this.field(path)!.kind, x.text, this.stored(path));
  }

  /** It got another value after typing began. */
  conflict(path: Path): boolean {
    return this.dirty(path) && !sameValue(this.field(path)!.kind, this.live(path)!.base, this.stored(path));
  }

  private get paths(): Path[] {
    return Object.keys(this.typed).map((k) => JSON.parse(k) as Path);
  }

  get changed(): boolean {
    return this.paths.some((p) => this.dirty(p));
  }

  get conflicted(): boolean {
    return this.paths.some((p) => this.conflict(p));
  }

  /** The characters a field shows: the stored ones, and any that something is typed for. */
  characters(field: number): string[] {
    const stored = Object.keys((this.now?.state?.values[field] as object | undefined) ?? {});
    const typed = this.paths.flatMap((p) => (p.length === 3 && p[0] === field && this.dirty(p) ? [p[1]] : []));
    return [...new Set([...stored, ...typed])];
  }

  /** What is typed goes over the value that is there now. */
  keepMine(path: Path): void {
    const x = this.live(path);
    if (x) this.typed[JSON.stringify(path)] = { base: this.stored(path), text: x.text };
    this.keep();
  }

  drop(path: Path): void {
    delete this.typed[JSON.stringify(path)];
    this.keep();
  }

  dropCharacter(field: number, who: string): void {
    for (const p of this.paths) if (p.length === 3 && p[0] === field && p[1] === who) this.drop(p);
  }

  discard(): void {
    this.typed = {};
    this.error = '';
    this.keep();
  }

  private values(): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    for (const p of this.paths) {
      if (!this.dirty(p)) continue;
      const v = typedValue(this.field(p)!.kind, this.live(p)!.text);
      if (p.length === 1) out[p[0]] = v;
      else {
        const all = (out[p[0]] ??= {}) as Record<string, Record<string, unknown>>;
        (all[p[1]] ??= {})[p[2]] = v;
      }
    }
    return out;
  }

  /** Saves what is typed. False when a value it is about changed meanwhile: `conflict` then says which. */
  async save(): Promise<boolean> {
    if (this.busy) return false;
    this.busy = true;
    this.error = '';
    try {
      const sent = $state.snapshot(this.typed) as Record<string, Typed>;
      const saved = await this.trackers.change(this.id, () => (this.conflicted || !this.changed ? null : this.values()));
      if (!saved) return !this.changed;
      for (const [key, was] of Object.entries(sent)) {
        const x = this.typed[key];
        if (!x) continue;
        if (x.text === was.text) delete this.typed[key];
        // Typed on while it was saved: that goes on top of what was saved.
        else x.base = this.stored(JSON.parse(key) as Path);
      }
      this.keep();
      return true;
    } finally {
      this.busy = false;
    }
  }

  /** Brings back what was typed before the page was closed. */
  async restore(): Promise<void> {
    const raw = await loadDraft(this.key);
    if (!raw || Object.keys(this.typed).length) return;
    try {
      this.typed = JSON.parse(raw) as Record<string, Typed>;
    } catch {
      // Not one this version can read.
    }
  }

  private keep(): void {
    if (Object.keys(this.typed).length) saveDraft(this.key, JSON.stringify(this.typed));
    else clearDraft(this.key);
  }
}

export type Stage = 'waiting' | 'running' | 'failed';

export function stage(u: TrackerUpdate): Stage {
  const s = u.generation.status;
  if (s === 'queued') return 'waiting';
  return s === 'running' || s === 'waiting' ? 'running' : 'failed';
}

export class Trackers {
  /** The panel is showing. */
  open = $state(false);
  view = $state.raw<ChatTrackers | null>(null);
  error = $state('');
  private loading: Promise<void> | null = null;
  private stale = false;
  private readonly edits = new Map<number, StateEdit>();
  private templatesAsked: Promise<TrackerTemplate[]> | null = null;

  // The chat builds this before its own id is set, so nothing here may read it.
  constructor(private readonly chat: ChatState) {}

  get chatId(): number {
    return this.chat.id;
  }

  /** All of the user's trackers, as this chat has them. */
  get list(): ChatTracker[] {
    return this.view?.trackers ?? [];
  }

  get on(): ChatTracker[] {
    return this.list.filter((t) => t.on);
  }

  get failed(): boolean {
    const u = this.view?.update;
    return !!u && stage(u) === 'failed';
  }

  /** Every state is of the newest message, so an update has to read it again. */
  get upToDate(): boolean {
    return this.on.length > 0 && this.on.every((t) => t.state?.message_id === this.chat.head);
  }

  edit(id: number): StateEdit {
    let e = this.edits.get(id);
    if (!e) {
      e = new StateEdit(this, id);
      this.edits.set(id, e);
      void e.restore();
    }
    return e;
  }

  /** Resolves once the view shows everything stored before the call. */
  load(): Promise<void> {
    this.stale = true;
    this.loading ??= this.fetch().finally(() => (this.loading = null));
    return this.loading;
  }

  private async fetch(): Promise<void> {
    while (this.stale) {
      this.stale = false;
      try {
        const v = await http.get<ChatTrackers>(`/api/chats/${this.chat.id}/trackers`);
        // Something changed while it was on its way, and it may be from before that.
        if (this.stale && this.view) continue;
        this.view = v;
        this.error = '';
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      }
    }
  }

  templates(): Promise<TrackerTemplate[]> {
    this.templatesAsked ??= http.get<TrackerTemplate[]>('/api/trackers/templates').catch((e: unknown) => {
      this.templatesAsked = null;
      throw e;
    });
    return this.templatesAsked;
  }

  // ---- operations ----------------------------------------------------------

  private async post<T>(path: string, body: Record<string, unknown>): Promise<T> {
    try {
      return await http.post<T>(path, { op_id: newOpId(), ...body });
    } finally {
      // Also after a refusal: it may be about something that changed elsewhere.
      await this.load();
    }
  }

  turn(t: ChatTracker, on: boolean): Promise<ChatTracker> {
    return this.post(`/api/chats/${this.chat.id}/trackers/${t.tracker.id}/turn`, { on, base_rev: t.rev } satisfies Omit<TurnTracker, 'op_id'>);
  }

  create(name: string, fields: TrackerField[]): Promise<Tracker> {
    return this.post('/api/trackers', { name, fields } satisfies Omit<CreateTracker, 'op_id'>);
  }

  /** Makes a tracker and turns it on in this chat. */
  async add(name: string, fields: TrackerField[]): Promise<void> {
    const t = await this.create(name, fields);
    await this.post(`/api/chats/${this.chat.id}/trackers/${t.id}/turn`, { on: true, base_rev: 0 } satisfies Omit<TurnTracker, 'op_id'>);
  }

  redefine(t: Pick<Tracker, 'id' | 'rev'>, name: string, fields: TrackerField[]): Promise<Tracker> {
    return this.post(`/api/trackers/${t.id}/update`, { base_rev: t.rev, name, fields } satisfies Omit<UpdateTracker, 'op_id'>);
  }

  /** Has the model bring the trackers that are on up to date. */
  update(): Promise<Generation> {
    return this.post(`/api/chats/${this.chat.id}/trackers/update`, { again: this.upToDate } satisfies Omit<RunTrackers, 'op_id'>);
  }

  async stop(u: TrackerUpdate): Promise<void> {
    try {
      await queue.cancel(u.generation);
    } finally {
      await this.load();
    }
  }

  /** Nobody needs to see this failure any more. */
  putAway(u: TrackerUpdate): Promise<Generation> {
    return this.post(`/api/generations/${u.generation.id}/used`, {});
  }

  private put(id: number, state: TrackerState | null): void {
    if (!this.view) return;
    this.view = { ...this.view, trackers: this.list.map((t) => (t.tracker.id === id ? { ...t, state } : t)) };
  }

  /**
   * Changes values of the state on screen. `values` is asked again whenever
   * another state turned out to count, and stops it with null. Null when
   * nothing was saved.
   */
  async change(id: number, values: () => Record<string, unknown> | null): Promise<TrackerState | null> {
    for (;;) {
      const state = this.list.find((t) => t.tracker.id === id)?.state ?? null;
      const changes = values();
      if (!changes) return null;
      const seen = state && { id: state.id, rev: state.rev };
      try {
        const body: EditTrackerState = { op_id: newOpId(), seen, values: changes };
        const saved = await http.post<TrackerState>(`/api/chats/${this.chat.id}/trackers/${id}/state`, body);
        this.put(id, saved);
        void this.load();
        return saved;
      } catch (e) {
        const c = conflictWith<TrackerState>(e);
        // The same state again would go around forever.
        if (!c || (c.current?.id === seen?.id && c.current?.rev === seen?.rev)) throw e;
        this.put(id, c.current);
        void this.load();
      }
    }
  }
}

/** The definition of a tracker that was changed somewhere else, when that is why a save failed. */
export const changedElsewhere = (e: unknown): Tracker | null => conflictWith<Tracker>(e)?.current ?? null;
