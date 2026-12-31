// SPDX-License-Identifier: AGPL-3.0-or-later
// Sends queued operations and keeps them in IndexedDB until the server has
// answered, so a message typed offline, or a request cut off by the phone
// sleeping, is sent again with the same op_id after a reload.
//
// Messages get more care than other changes (SYS-07): one that is waiting can
// be edited or removed, and one the server refuses is kept with the reason.
// The IndexedDB entry is the truth for them, because every tab of this browser
// loads the same queue: a tab looks there before it sends, and whichever tab
// removes the entry after the answer is the one that delivered the message.

import { ApiError, http, newOpId } from '../api/http';
import type { Changed, EditMessage } from '../api/types';
import { t } from '../i18n/index.svelte';
import * as idb from '../idb';
import { OpQueue, type Attempt, type Disposition, type Pending } from './opqueue';

export interface OutgoingOp {
  path: string;
  /** Must contain the op_id. */
  body: { op_id: string } & Record<string, unknown>;
  /** Short text for the pending-ops list, e.g. "Send message". */
  label: string;
  queued_at: number;
  /** A message that wants a reply once it is stored. */
  reply?: boolean;
  /** Names the chat of a message while the server cannot. */
  chat_title?: string;
  /** Every text a try has carried: the server may hold any of them. */
  sent?: string[];
  /** Why the server refused this message. It is kept and not sent again until asked. */
  refused?: string;
  /** The message to keep, refused, if this op fails. */
  otherwise?: OutgoingOp;
}

export interface Settled {
  op_id: string;
  lane: string;
  op: OutgoingOp;
  disposition: Disposition;
  result?: unknown;
  error?: ApiError;
  /** This tab delivered it, not another tab with the same queue. */
  mine: boolean;
}

/** A message on this device that the server does not have yet. */
export interface UnsentMessage {
  op_id: string;
  chat_id: number;
  chat_title: string;
  text: string;
  images: string[];
  send_as: string;
  /** The group members who hear it; empty for everybody. */
  heard_by: number[];
  /** A try of it or of one before it failed, so it waits for the connection. */
  waiting: boolean;
  /** Why the server refused it. */
  refused?: string;
}

/** The answer to a send. `replayed`: an earlier try had already stored it. */
type SendResult = Changed & { replayed?: boolean };

interface Stored {
  lane: string;
  op: OutgoingOp;
  /** Whose message it is; another account on this browser never sends or sees it. */
  user?: number;
  /** When it was removed by hand. Tells another tab that still has it queued. */
  removed_at?: number;
}

type Waiter = { resolve: (v: unknown) => void; reject: (e: unknown) => void };

/** A request with no answer after this long is given up and tried again. */
export const ATTEMPT_MS = 30_000;
const REMOVED_KEEP_MS = 7 * 24 * 60 * 60 * 1000;
const USER_KEY = 'user';

/** The chat a message op writes to, or null for any other op. */
export function messageChat(op: OutgoingOp): number | null {
  const m = /^\/api\/chats\/(\d+)\/messages$/.exec(op.path);
  return m ? Number(m[1]) : null;
}

/** What to tell the user about a refused message. */
function reason(op: OutgoingOp, e: ApiError | undefined): string {
  // Only the server's own 404 names what is missing; a proxy's does not.
  if (e?.code === 'not_found' && e.details?.what !== undefined && op.body.send_as !== 'character') return t('chat.unsent.chatGone');
  return e?.message ?? '';
}

const textOf = (op: OutgoingOp) => String(op.body.text ?? '');

export class Outbox {
  readonly queue = new OpQueue<OutgoingOp>();
  /** Messages the server refused, oldest first. */
  private refused: { op_id: string; lane: string; op: OutgoingOp }[] = [];
  private waiters = new Map<string, Waiter>();
  private flights = new Map<string, { abort: () => void; done: Promise<void> }>();
  /** Ops known to be in IndexedDB. Only for these does a missing entry mean anything. */
  private stored = new Set<string>();
  private user: number | undefined;
  private lastQueued = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private listeners = new Set<(s: Settled) => void>();
  private changeListeners = new Set<() => void>();
  private loaded: Promise<void>;
  private now: () => number;

  constructor(opts: { now?: () => number; persist?: boolean } = {}) {
    this.now = opts.now ?? Date.now;
    this.loaded = opts.persist === false ? Promise.resolve() : this.restore();
  }

  private async restore(): Promise<void> {
    try {
      this.user ??= await idb.get<number>('meta', USER_KEY);
      const saved = await idb.all<Stored>('ops');
      saved.sort((a, b) => a[1].op.queued_at - b[1].op.queued_at);
      for (const [op_id, s] of saved) {
        if (s.removed_at !== undefined) {
          if (this.now() - s.removed_at > REMOVED_KEEP_MS) void idb.del('ops', op_id);
          continue;
        }
        if (s.user !== undefined && this.user !== undefined && s.user !== this.user) continue;
        if (this.stored.has(op_id)) continue;
        this.stored.add(op_id);
        this.lastQueued = Math.max(this.lastQueued, s.op.queued_at);
        if (s.op.refused !== undefined) this.refused.push({ op_id, lane: s.lane, op: s.op });
        else this.queue.push(op_id, s.lane, s.op);
      }
    } catch {
      // A broken store only loses the offline safety net.
    }
    this.changed();
    this.pump();
  }

  /** Who is signed in. Ops another account left on this browser stay stored, unsent. */
  async setUser(id: number): Promise<void> {
    await this.loaded;
    if (this.user === id) return;
    const switched = this.user !== undefined;
    this.user = id;
    await idb.put('meta', USER_KEY, id).catch(() => undefined);
    if (!switched) return;
    this.queue.items = [];
    this.refused = [];
    this.stored.clear();
    this.loaded = this.restore();
    await this.loaded;
  }

  /** Every settled op (done, conflict, refused), for toasts and state. */
  onSettled(fn: (s: Settled) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  onChange(fn: () => void): () => void {
    this.changeListeners.add(fn);
    return () => this.changeListeners.delete(fn);
  }

  private changed(): void {
    this.changeListeners.forEach((fn) => fn());
  }

  /** Everything not on the server yet, refused messages included. */
  get length(): number {
    return this.queue.length + this.refused.length;
  }

  /** Messages not on the server yet: refused ones first, then waiting ones in the order they go out. */
  messages(): UnsentMessage[] {
    const view = (op_id: string, op: OutgoingOp, waiting: boolean): UnsentMessage | null => {
      const chat_id = messageChat(op);
      if (chat_id === null) return null;
      const { images, heard_by } = op.body;
      return {
        op_id,
        chat_id,
        chat_title: op.chat_title ?? '',
        text: textOf(op),
        images: Array.isArray(images) ? images.map(String) : [],
        send_as: String(op.body.send_as ?? 'user'),
        heard_by: Array.isArray(heard_by) ? heard_by.map(Number) : [],
        waiting,
        refused: op.refused,
      };
    };
    // A lane goes out in order, so what is behind a waiting op waits too.
    const stuck = new Set<string>();
    for (const p of this.queue.items) if (p.tries > (p.in_flight ? 1 : 0)) stuck.add(p.lane);
    return [
      ...this.refused.map((r) => view(r.op_id, r.op, false)),
      ...this.queue.items.map((p) => view(p.op_id, p.body, stuck.has(p.lane))),
    ].filter((m) => m !== null);
  }

  /**
   * Queues an op and resolves with the server's answer. The promise
   * rejects with the ApiError on conflict or refusal; while retrying it
   * stays pending, and if the page closes the op is still sent later.
   */
  async send<T>(lane: string, op: Omit<OutgoingOp, 'queued_at'>): Promise<T> {
    await this.loaded;
    const op_id = op.body.op_id;
    const p = new Promise<T>((resolve, reject) =>
      this.waiters.set(op_id, { resolve: resolve as (v: unknown) => void, reject }),
    );
    await this.enqueue(lane, op);
    return p;
  }

  private async enqueue(lane: string, op: Omit<OutgoingOp, 'queued_at'>): Promise<void> {
    const op_id = op.body.op_id;
    const full = { ...op, queued_at: this.stamp() };
    // Held until it is stored, so nothing is sent that a closed page would forget.
    const p = this.queue.push(op_id, lane, full);
    p.held = true;
    this.changed();
    await this.save(op_id, lane, full);
    p.held = false;
    this.changed();
    this.pump();
  }

  /** Order is by this stamp after a reload, so two ops never share one, even if the clock is set back. */
  private stamp(): number {
    this.lastQueued = Math.max(this.now(), this.lastQueued + 1);
    return this.lastQueued;
  }

  private async save(op_id: string, lane: string, op: OutgoingOp): Promise<void> {
    try {
      await idb.put('ops', op_id, { lane, op, user: this.user } satisfies Stored);
      this.stored.add(op_id);
    } catch {
      // Storage is full or gone: the op still goes out from memory.
      this.stored.delete(op_id);
    }
  }

  /** Call when the network or the session comes back. */
  wake(): void {
    this.queue.wakeAll();
    this.pump();
  }

  // ---- changing a message that is not sent yet -----------------------------

  /**
   * Stops a message from being sent while it is edited or removed; `release`
   * lets it go. False when the server already has it.
   */
  async hold(op_id: string): Promise<boolean> {
    await this.loaded;
    const p = this.queue.items.find((x) => x.op_id === op_id);
    if (p) {
      p.held = true;
      const flight = this.flights.get(op_id);
      flight?.abort();
      await flight?.done;
    }
    return this.queue.items.some((x) => x.op_id === op_id) || this.refused.some((x) => x.op_id === op_id);
  }

  release(op_id: string): void {
    const p = this.queue.items.find((x) => x.op_id === op_id);
    if (!p) return;
    p.held = false;
    p.retry_at = 0;
    this.pump();
  }

  /** Changes the text of an unsent message and sends it. False when it was sent or removed meanwhile. */
  async revise(op_id: string, text: string): Promise<boolean> {
    if (!(await this.hold(op_id))) return false;
    if (!(await this.change(op_id, (op) => ({ ...op, body: { ...op.body, text } })))) return false;
    await this.retry(op_id);
    return true;
  }

  /** Sends a refused message again, after anything already waiting. A waiting one is tried now. */
  async retry(op_id: string): Promise<void> {
    const r = this.refused.find((x) => x.op_id === op_id);
    if (!r) return this.release(op_id);
    const queued_at = this.stamp();
    if (!(await this.change(op_id, ({ refused: _, ...op }) => ({ ...op, queued_at })))) return;
    this.refused = this.refused.filter((x) => x !== r);
    this.queue.push(op_id, r.lane, r.op);
    this.changed();
    this.pump();
  }

  /** Applies `fn` to the stored op and this tab's copy. False, and forgotten here, when another tab settled it. */
  private async change(op_id: string, fn: (op: OutgoingOp) => OutgoingOp): Promise<boolean> {
    const live = (s: Stored | undefined): s is Stored => s !== undefined && s.removed_at === undefined;
    if (this.stored.has(op_id)) {
      const before = await idb.update<Stored>('ops', op_id, (s) => (live(s) ? { ...s, op: fn(s.op) } : s)).catch(() => null);
      if (before !== null && !live(before)) {
        this.forget(op_id);
        return false;
      }
    }
    const p = this.queue.items.find((x) => x.op_id === op_id);
    if (p) p.body = fn(p.body);
    const r = this.refused.find((x) => x.op_id === op_id);
    if (r) r.op = fn(r.op);
    this.changed();
    return true;
  }

  /** Removes an unsent message for good. False when the server already has it. */
  async discard(op_id: string): Promise<boolean> {
    if (!(await this.hold(op_id))) return false;
    if (this.stored.has(op_id)) {
      let gone = false;
      await idb
        .update<Stored>('ops', op_id, (s) => {
          gone = s === undefined;
          return s && { ...s, removed_at: this.now() };
        })
        .catch(() => undefined);
      this.forget(op_id);
      return !gone;
    }
    this.forget(op_id);
    return true;
  }

  private forget(op_id: string): void {
    this.queue.remove(op_id);
    this.refused = this.refused.filter((x) => x.op_id !== op_id);
    this.stored.delete(op_id);
    this.waiters.get(op_id)?.reject(new Error('discarded')); // i18n-ignore: internal, the caller never shows it
    this.waiters.delete(op_id);
    this.changed();
    this.pump();
  }

  // ---- sending -------------------------------------------------------------

  private schedule(): void {
    clearTimeout(this.timer);
    const at = this.queue.nextWake();
    if (at === undefined) return;
    this.timer = setTimeout(() => this.pump(), Math.max(0, at - this.now()));
  }

  private pump(): void {
    for (const p of this.queue.ready(this.now())) {
      this.queue.start(p.op_id);
      const c = new AbortController();
      // A phone that slept can leave a request that never ends, and it would block its lane.
      const timer = setTimeout(() => c.abort(), ATTEMPT_MS);
      const done = this.attempt(p, c.signal).finally(() => {
        clearTimeout(timer);
        this.flights.delete(p.op_id);
        this.changed();
        this.pump();
      });
      this.flights.set(p.op_id, { abort: () => c.abort(), done });
    }
    this.schedule();
  }

  /**
   * Looks a message up before it is sent: another tab may have changed,
   * removed or delivered it. False when there is nothing left to send.
   */
  private async claim(p: Pending<OutgoingOp>): Promise<boolean> {
    let found: Stored | undefined;
    try {
      await idb.update<Stored>('ops', p.op_id, (s) => {
        if (s && s.removed_at === undefined) {
          const text = textOf(s.op);
          const sent = s.op.sent ?? [];
          s = { ...s, op: { ...s.op, sent: sent.includes(text) ? sent : [...sent, text] } };
        }
        return (found = s);
      });
    } catch {
      return true;
    }
    if (found && found.removed_at === undefined && found.op.refused === undefined) {
      p.body = found.op;
      return true;
    }
    // Delivered by another tab. Whoever waits here still needs the answer,
    // and asking again with the same op_id returns it.
    return found === undefined && this.waiters.has(p.op_id);
  }

  private async attempt(p: Pending<OutgoingOp>, signal: AbortSignal): Promise<void> {
    const { op_id, lane } = p;
    const message = messageChat(p.body) !== null;
    if (message && this.stored.has(op_id) && !(await this.claim(p))) return this.forget(op_id);
    const op = p.body;
    let attempt: Attempt;
    let result: unknown;
    let error: ApiError | undefined;
    try {
      result = await http.post(op.path, op.body, { quietAuth: false, signal });
      // A sign-in page of a public network also answers 200.
      const answered = !message || typeof (result as Partial<SendResult> | undefined)?.message?.id === 'number';
      attempt = answered ? { kind: 'ok' } : { kind: 'no_answer' };
    } catch (e) {
      if (e instanceof ApiError) {
        error = e;
        attempt = { kind: 'error', status: e.status, code: e.code, outcome: e.outcome };
      } else {
        attempt = { kind: 'no_answer' };
      }
    }
    const d = this.queue.finish(op_id, attempt, this.now());
    if (!d || d.kind === 'retry_at' || d.kind === 'auth_required') return;
    const mine = await this.settle(op_id, lane, op, d, result as SendResult, error);
    const w = this.waiters.get(op_id);
    this.waiters.delete(op_id);
    if (d.kind === 'done') w?.resolve(result);
    else w?.reject(error);
    this.listeners.forEach((fn) => fn({ op_id, lane, op, disposition: d, result, error, mine }));
  }

  /** Takes a settled op out of storage, or keeps it there as refused. Resolves whether this tab was the one to do it. */
  private async settle(op_id: string, lane: string, op: OutgoingOp, d: Disposition, result: SendResult, error?: ApiError): Promise<boolean> {
    const message = messageChat(op) !== null;
    if (message && d.kind !== 'done') {
      const refused = { ...op, refused: reason(op, error) };
      this.refused.push({ op_id, lane, op: refused });
      if (!this.stored.has(op_id)) return true;
      return this.change(op_id, (cur) => ({ ...cur, refused: refused.refused })).catch(() => true);
    }
    let last: Stored | undefined;
    const known = this.stored.delete(op_id);
    if (known) last = await idb.update<Stored>('ops', op_id, (s) => (s?.removed_at === undefined ? undefined : s)).catch(() => undefined);
    if (last?.removed_at !== undefined) return false;
    if (d.kind !== 'done' && op.otherwise) {
      const kept = { ...op.otherwise, refused: reason(op.otherwise, error) };
      this.refused.push({ op_id: kept.body.op_id, lane, op: kept });
      await this.save(kept.body.op_id, lane, kept);
    }
    const mine = !known || last !== undefined;
    if (message && mine) await this.catchUpText(lane, op, last?.op ?? op, result);
    return mine;
  }

  /**
   * The server keeps the text of the first try that reached it. When the
   * message was edited after that try, the stored one is edited to match.
   */
  private async catchUpText(lane: string, sent: OutgoingOp, latest: OutgoingOp, result: SendResult): Promise<void> {
    const want = textOf(latest);
    const stored = result.message.parts.filter((x) => x.kind === 'text').map((x) => x.content).join('');
    const older = result.replayed === true && (latest.sent ?? []).some((x) => x !== want) && stored !== want;
    if (want === textOf(sent) && !older) return;
    const body: EditMessage = { op_id: newOpId(), base_rev: result.message.rev, text: want };
    const { sent: _, ...again } = latest;
    await this.enqueue(lane, {
      path: `/api/messages/${result.message.id}/edit`,
      body: { ...body },
      label: 'Edit message',
      otherwise: { ...again, body: { ...latest.body, op_id: newOpId() } },
    });
  }
}

export const outbox = new Outbox();
