// SPDX-License-Identifier: AGPL-3.0-or-later
// Sends queued operations and keeps them in IndexedDB until the server has
// answered, so a message typed offline, or a request cut off by the phone
// sleeping, is sent again with the same op_id after a reload.

import { ApiError, NetworkError, http } from '../api/http';
import * as idb from '../idb';
import { OpQueue, type Attempt, type Disposition } from './opqueue';

export interface OutgoingOp {
  path: string;
  /** Must contain the op_id. */
  body: { op_id: string } & Record<string, unknown>;
  /** Short text for the pending-ops list, e.g. "Send message". */
  label: string;
  queued_at: number;
}

export interface Settled {
  op_id: string;
  lane: string;
  op: OutgoingOp;
  disposition: Disposition;
  result?: unknown;
  error?: ApiError;
}

type Waiter = { resolve: (v: unknown) => void; reject: (e: unknown) => void };

export class Outbox {
  readonly queue = new OpQueue<OutgoingOp>();
  private waiters = new Map<string, Waiter>();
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
      const saved = await idb.all<{ lane: string; op: OutgoingOp }>('ops');
      saved.sort((a, b) => a[1].op.queued_at - b[1].op.queued_at);
      for (const [op_id, { lane, op }] of saved) this.queue.push(op_id, lane, op);
    } catch {
      // A broken store only loses the offline safety net.
    }
    this.changed();
    this.pump();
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

  /**
   * Queues an op and resolves with the server's answer. The promise
   * rejects with the ApiError on conflict or refusal; while retrying it
   * stays pending, and if the page closes the op is still sent later.
   */
  async send<T>(lane: string, op: Omit<OutgoingOp, 'queued_at'>): Promise<T> {
    await this.loaded;
    const full: OutgoingOp = { ...op, queued_at: this.now() };
    const op_id = full.body.op_id;
    this.queue.push(op_id, lane, full);
    await idb.put('ops', op_id, { lane, op: full }).catch(() => undefined);
    const p = new Promise<T>((resolve, reject) =>
      this.waiters.set(op_id, { resolve: resolve as (v: unknown) => void, reject }),
    );
    this.changed();
    this.pump();
    return p;
  }

  /** Call when the network or the session comes back. */
  wake(): void {
    this.queue.wakeAll();
    this.pump();
  }

  discard(op_id: string): void {
    if (this.queue.discard(op_id)) {
      void idb.del('ops', op_id);
      this.waiters.get(op_id)?.reject(new Error('discarded')); // i18n-ignore: internal, the caller never shows it
      this.waiters.delete(op_id);
      this.changed();
    }
  }

  private schedule(): void {
    clearTimeout(this.timer);
    const at = this.queue.nextWake();
    if (at === undefined) return;
    this.timer = setTimeout(() => this.pump(), Math.max(0, at - this.now()));
  }

  private pump(): void {
    for (const p of this.queue.ready(this.now())) {
      this.queue.start(p.op_id);
      void this.attempt(p.op_id, p.lane, p.body);
    }
    this.schedule();
  }

  private async attempt(op_id: string, lane: string, op: OutgoingOp): Promise<void> {
    let attempt: Attempt;
    let result: unknown;
    let error: ApiError | undefined;
    try {
      result = await http.post(op.path, op.body, { quietAuth: false });
      attempt = { kind: 'ok' };
    } catch (e) {
      if (e instanceof ApiError) {
        error = e;
        attempt = { kind: 'error', status: e.status, code: e.code, outcome: e.outcome };
      } else if (e instanceof NetworkError) {
        attempt = { kind: 'no_answer' };
      } else {
        attempt = { kind: 'no_answer' };
      }
    }
    const d = this.queue.finish(op_id, attempt, this.now());
    if (!d) return;
    if (d.kind !== 'retry_at' && d.kind !== 'auth_required') {
      void idb.del('ops', op_id);
      const w = this.waiters.get(op_id);
      this.waiters.delete(op_id);
      if (d.kind === 'done') w?.resolve(result);
      else w?.reject(error);
      this.listeners.forEach((fn) => fn({ op_id, lane, op, disposition: d, result, error }));
    }
    this.changed();
    this.pump();
  }
}

export const outbox = new Outbox();
