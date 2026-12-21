// SPDX-License-Identifier: AGPL-3.0-or-later
// One server-sent event stream, fanned out to listeners. Runs inside the
// shared worker (one stream for every tab of this browser), or in the page
// when shared workers are not available.

import type { Event } from '../api/types';

export type WireMessage =
  | { type: 'event'; event: Event }
  | { type: 'resync'; latest: number }
  | { type: 'ping' }
  | { type: 'status'; state: 'connecting' | 'open' | 'closed' };

/** The server pings every 15 s; this much silence means the stream is dead. */
export const STALE_MS = 40_000;
/** A stream that has not opened in this long is replaced. */
const CONNECT_MS = 20_000;
const WATCH_MS = 5_000;

export class EventConnection {
  private watch: ReturnType<typeof setInterval> | undefined;
  private heard = 0;
  private since = 0;
  private source: EventSource | undefined;
  private last = 0;
  private sinks = new Set<(m: WireMessage) => void>();
  private state: 'connecting' | 'open' | 'closed' = 'closed';

  add(sink: (m: WireMessage) => void): void {
    this.sinks.add(sink);
    // A stream that has not started yet is not a refused one. Reporting
    // 'closed' here made the page check its session and restart a stream
    // that had opened meanwhile, which showed the reconnect banner (#358).
    if (this.state !== 'closed') sink({ type: 'status', state: this.state });
  }

  remove(sink: (m: WireMessage) => void): void {
    this.sinks.delete(sink);
    if (this.sinks.size === 0) this.stop();
  }

  /** Opens the stream if it is not open. `since` only matters for the first start. */
  start(since: number): void {
    if (this.source && this.source.readyState !== EventSource.CLOSED) return;
    this.last = Math.max(this.last, since);
    this.setState('connecting');
    this.heard = Date.now();
    this.since = Date.now();
    this.arm();
    const es = new EventSource(`/api/events?since=${this.last}`, { withCredentials: true });
    this.source = es;
    es.onopen = () => {
      this.heard = Date.now();
      this.setState('open');
    };
    es.addEventListener('ping', () => {
      this.heard = Date.now();
      this.emit({ type: 'ping' });
    });
    es.onmessage = (m) => {
      this.heard = Date.now();
      let event: Event;
      try {
        event = JSON.parse(m.data) as Event;
      } catch {
        return;
      }
      if (event.seq <= this.last) return;
      this.last = event.seq;
      this.emit({ type: 'event', event });
    };
    es.addEventListener('resync', (m) => {
      this.heard = Date.now();
      const latest = Number(JSON.parse((m as MessageEvent).data).latest) || 0;
      this.last = latest;
      this.emit({ type: 'resync', latest });
    });
    es.onerror = () => {
      // The browser retries by itself (with Last-Event-ID) unless the server
      // refused the request, which closes the source: usually a lost session.
      if (es.readyState === EventSource.CLOSED) this.setState('closed');
      else this.setState('connecting');
    };
  }

  /**
   * Replaces the stream if it is dead or was never established. A phone that
   * was locked can leave the socket half-open, which the browser reports as
   * nothing at all. `force` skips the check, for a page that knows better.
   */
  check(force = false): void {
    // A refused stream (closed) is the page's to retry, with backoff.
    if (!this.source || (this.state === 'closed' && !force)) return;
    const now = Date.now();
    const quiet = this.state === 'open' ? now - this.heard > STALE_MS : now - this.since > CONNECT_MS;
    if (force || quiet) this.restart(this.last);
  }

  private arm(): void {
    if (this.watch) return;
    this.watch = setInterval(() => this.check(), WATCH_MS);
  }

  stop(): void {
    if (this.watch) clearInterval(this.watch);
    this.watch = undefined;
    this.source?.close();
    this.source = undefined;
    this.setState('closed');
  }

  restart(since: number): void {
    // Not through stop(): a 'closed' status here would make the page check
    // its session and ask for another restart, forever.
    this.source?.close();
    this.source = undefined;
    this.start(since);
  }

  private setState(s: 'connecting' | 'open' | 'closed'): void {
    if (s === this.state) return;
    this.state = s;
    this.emit({ type: 'status', state: s });
  }

  private emit(m: WireMessage): void {
    this.sinks.forEach((fn) => fn(m));
  }
}

export type PortCommand =
  | { type: 'start'; since: number }
  | { type: 'restart'; since: number }
  | { type: 'check' }
  | { type: 'leave' };
