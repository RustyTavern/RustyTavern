// SPDX-License-Identifier: AGPL-3.0-or-later
// Live changes from the server, for this page. One stream is shared by all
// tabs of the browser through a shared worker; without one, the page opens
// its own. Either way, the page keeps its own cursor and catches up through
// /api/sync, so a missed or duplicated event never changes what it shows.

import { http, qs } from '../api/http';
import type { Event, Since } from '../api/types';
import { EventConnection, STALE_MS, type PortCommand, type WireMessage } from './connection';

export type ConnState = 'connecting' | 'open' | 'closed';

export interface EventSink {
  /** Apply one event. Called in seq order, never twice for the same seq. */
  event(e: Event): void;
  /** The cache is too old to patch: reload everything. */
  reload(): void;
  status(s: ConnState): void;
}

/** How long the shared worker's stream gets to open before the page opens its own. */
const WORKER_OPEN_MS = 1500;
/** After a worker failed, pages use their own stream for this long before trying the worker again. */
const WORKER_RETRY_MS = 24 * 60 * 60 * 1000;
const WORKER_BROKEN_KEY = 'rt.events.worker-broken-at';

function workerKnownBroken(): boolean {
  try {
    const at = Number(localStorage.getItem(WORKER_BROKEN_KEY));
    return at > 0 && Date.now() - at < WORKER_RETRY_MS;
  } catch {
    return false;
  }
}

function markWorkerBroken(): void {
  try {
    localStorage.setItem(WORKER_BROKEN_KEY, String(Date.now()));
  } catch {
    // Private mode: the next load just tries again.
  }
}

export class EventClient {
  private last = 0;
  private sink: EventSink;
  private port: MessagePort | undefined;
  private local: EventConnection | undefined;
  private catchingUp = false;
  private buffered: Event[] = [];
  private heard = Date.now();
  private state: ConnState = 'closed';
  private revive: ReturnType<typeof setTimeout> | undefined;
  private onWire_: ((m: WireMessage) => void) | undefined;

  constructor(sink: EventSink) {
    this.sink = sink;
  }

  get cursor(): number {
    return this.last;
  }

  /** The newest seq right now. Read it before loading data, then start from it. */
  static async latest(): Promise<number> {
    const page = await http.get<Since>('/api/sync' + qs({ since: Number.MAX_SAFE_INTEGER, limit: 0 }));
    return page.latest;
  }

  start(since: number): void {
    this.last = since;
    const onMessage = (m: WireMessage) => this.onWire(m);
    this.onWire_ = onMessage;
    try {
      if (typeof SharedWorker === 'undefined' || workerKnownBroken()) throw new Error('no shared worker'); // i18n-ignore: internal, caught below
      const w = new SharedWorker(new URL('./events.worker.ts', import.meta.url), {
        type: 'module',
        name: 'rt-events',
      });
      this.port = w.port;
      let opened = false;
      this.port.onmessage = (m: MessageEvent<WireMessage>) => {
        if (this.local) return;
        if (m.data.type === 'status' && m.data.state === 'open') opened = true;
        onMessage(m.data);
      };
      this.port.start();
      this.send({ type: 'start', since });
      addEventListener('pagehide', () => this.send({ type: 'leave' }));
      // Some engines construct the worker and then fail to load it, or let
      // it run without network access (Chromium on loopback: the worker's
      // EventSource never connects). If its stream has not opened soon, this
      // page opens its own and later loads skip the worker for a day.
      const fallback = () => {
        if (opened || this.local) return;
        markWorkerBroken();
        this.send({ type: 'leave' });
        this.port = undefined;
        this.startLocal(onMessage);
      };
      w.onerror = fallback;
      setTimeout(fallback, WORKER_OPEN_MS);
    } catch {
      this.startLocal(onMessage);
    }
    // A phone waking up, or the network coming back: look for anything the
    // stream missed while the page slept.
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') this.resume();
    });
    // Back from the bfcache, or a frozen page thawed.
    addEventListener('pageshow', () => this.resume());
    addEventListener('resume', () => this.resume());
    addEventListener('online', () => this.resume(true));
  }

  /**
   * The page is back (unlocked, shown again, online). A stream that went
   * quiet while it slept is dropped and replaced at once, not left to the
   * browser's own retry, which a phone OS can leave stuck.
   */
  resume(force = false): void {
    const silent = Date.now() - this.heard > STALE_MS;
    if (force || this.state !== 'open' || silent) {
      this.onResume?.();
      this.reconnect();
      // A shared worker that died with the page never answers: use our own stream.
      if (this.port && !this.local) {
        const mark = this.heard;
        clearTimeout(this.revive);
        this.revive = setTimeout(() => {
          if (this.heard !== mark || this.local || !this.onWire_) return;
          this.send({ type: 'leave' });
          this.port = undefined;
          this.startLocal(this.onWire_);
        }, WORKER_OPEN_MS);
      }
    } else {
      this.send({ type: 'check' });
      this.local?.check();
    }
    void this.catchUp();
  }

  /** Called when a stale or down stream is being replaced. */
  onResume: (() => void) | undefined;

  private startLocal(onMessage: (m: WireMessage) => void): void {
    this.local = new EventConnection();
    this.local.add(onMessage);
    this.local.start(this.last);
  }

  /** After logging in again: the old stream was refused. */
  reconnect(): void {
    if (this.port) this.send({ type: 'restart', since: this.last });
    else this.local?.restart(this.last);
  }

  private send(cmd: PortCommand): void {
    this.port?.postMessage(cmd);
  }

  private onWire(m: WireMessage): void {
    this.heard = Date.now();
    switch (m.type) {
      case 'ping':
        break;
      case 'status':
        this.state = m.state;
        this.sink.status(m.state);
        if (m.state === 'open') void this.catchUp();
        break;
      case 'resync':
        this.last = m.latest;
        this.sink.reload();
        break;
      case 'event':
        if (this.catchingUp) this.buffered.push(m.event);
        else this.apply(m.event);
        break;
    }
  }

  private apply(e: Event): void {
    if (e.seq <= this.last) return;
    this.last = e.seq;
    try {
      this.sink.event(e);
    } catch (err) {
      console.error('could not apply event', e, err);
    }
  }

  /** Fetches every event after the cursor, then flushes what arrived meanwhile. */
  async catchUp(): Promise<void> {
    if (this.catchingUp) return;
    this.catchingUp = true;
    try {
      for (;;) {
        const page = await http.get<Since>('/api/sync' + qs({ since: this.last }));
        if (page.resync) {
          this.last = page.latest;
          this.buffered = [];
          this.sink.reload();
          return;
        }
        for (const e of page.events) this.apply(e);
        if (!page.more) break;
      }
    } catch {
      // Offline or logged out: the next wake-up tries again.
    } finally {
      this.catchingUp = false;
      const b = this.buffered;
      this.buffered = [];
      b.sort((a, c) => a.seq - c.seq).forEach((e) => this.apply(e));
    }
  }
}
