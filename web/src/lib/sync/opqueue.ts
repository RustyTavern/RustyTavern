// SPDX-License-Identifier: AGPL-3.0-or-later
// The outgoing operation queue. Same rules as crates/rt-client/src/ops.rs
// (and the same test cases in opqueue.test.ts):
// - an op keeps its op_id for every retry, so the server applies it once;
// - ops in one lane go out in order, one at a time;
// - no answer, or an error that may have run, retries with backoff;
// - a conflict or refusal leaves the queue and goes to the user.

import type { Outcome } from '../api/types';

export const BASE_BACKOFF_MS = 1_000;
export const MAX_BACKOFF_MS = 30_000;

export type Attempt =
  | { kind: 'ok' }
  | { kind: 'no_answer' }
  | { kind: 'error'; status: number; code: string; outcome: Outcome };

export type Disposition =
  | { kind: 'done' }
  | { kind: 'retry_at'; at: number }
  | { kind: 'conflict' }
  | { kind: 'auth_required' }
  | { kind: 'refused' };

export function backoff(tries: number): number {
  const shift = Math.min(Math.max(tries - 1, 0), 16);
  return Math.min(BASE_BACKOFF_MS * 2 ** shift, MAX_BACKOFF_MS);
}

export function classify(a: Attempt, tries: number, now: number): Disposition {
  switch (a.kind) {
    case 'ok':
      return { kind: 'done' };
    case 'no_answer':
      return { kind: 'retry_at', at: now + backoff(tries) };
    case 'error':
      if (a.status === 401) return { kind: 'auth_required' };
      if (a.code === 'conflict') return { kind: 'conflict' };
      if (a.outcome === 'may_have_run') return { kind: 'retry_at', at: now + backoff(tries) };
      return { kind: 'refused' };
  }
}

export interface Pending<T> {
  op_id: string;
  lane: string;
  body: T;
  tries: number;
  retry_at: number;
  in_flight: boolean;
  /** Being edited: it and what follows in its lane wait. */
  held?: boolean;
}

export class OpQueue<T> {
  items: Pending<T>[] = [];

  push(op_id: string, lane: string, body: T): Pending<T> {
    const p = { op_id, lane, body, tries: 0, retry_at: 0, in_flight: false };
    this.items.push(p);
    return p;
  }

  get length(): number {
    return this.items.length;
  }

  ready(now: number): Pending<T>[] {
    const seen = new Set<string>();
    const out: Pending<T>[] = [];
    for (const p of this.items) {
      if (seen.has(p.lane)) continue;
      seen.add(p.lane);
      if (!p.in_flight && !p.held && p.retry_at <= now) out.push(p);
    }
    return out;
  }

  start(op_id: string): void {
    const p = this.items.find((x) => x.op_id === op_id);
    if (p) {
      p.in_flight = true;
      p.tries += 1;
    }
  }

  finish(op_id: string, a: Attempt, now: number): Disposition | undefined {
    const idx = this.items.findIndex((x) => x.op_id === op_id);
    const p = this.items[idx];
    if (!p) return undefined;
    p.in_flight = false;
    const d = classify(a, p.tries, now);
    if (d.kind === 'auth_required') {
      p.retry_at = Number.MAX_SAFE_INTEGER;
    } else if (d.kind === 'retry_at') {
      p.retry_at = d.at;
    } else {
      this.items.splice(idx, 1);
    }
    return d;
  }

  wakeAll(): void {
    for (const p of this.items) p.retry_at = 0;
  }

  discard(op_id: string): T | undefined {
    const idx = this.items.findIndex((x) => x.op_id === op_id && !x.in_flight);
    if (idx < 0) return undefined;
    return this.items.splice(idx, 1)[0]?.body;
  }

  /** Takes an op out whatever its state: it was settled elsewhere. */
  remove(op_id: string): void {
    this.items = this.items.filter((x) => x.op_id !== op_id);
  }

  /** Soonest time anything becomes ready, for scheduling the next pump. */
  nextWake(): number | undefined {
    let min: number | undefined;
    const seen = new Set<string>();
    for (const p of this.items) {
      if (seen.has(p.lane)) continue;
      seen.add(p.lane);
      if (p.in_flight || p.held || p.retry_at === Number.MAX_SAFE_INTEGER) continue;
      min = min === undefined ? p.retry_at : Math.min(min, p.retry_at);
    }
    return min;
  }
}
