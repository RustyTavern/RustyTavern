// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { EventConnection, STALE_MS, type WireMessage } from './connection';

class FakeSource {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSED = 2;
  static last: FakeSource | undefined;
  readyState = FakeSource.CONNECTING;
  onopen: (() => void) | null = null;
  onmessage: ((m: MessageEvent) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(public url: string) {
    FakeSource.last = this;
  }
  listeners = new Map<string, () => void>();
  addEventListener(name: string, fn: () => void): void {
    this.listeners.set(name, fn);
  }
  ping(): void {
    this.listeners.get('ping')?.();
  }
  close(): void {
    this.readyState = FakeSource.CLOSED;
  }
  open(): void {
    this.readyState = FakeSource.OPEN;
    this.onopen?.();
  }
}

const g = globalThis as { EventSource?: unknown };
let saved: unknown;

beforeEach(() => {
  saved = g.EventSource;
  g.EventSource = FakeSource;
});

afterEach(() => {
  g.EventSource = saved;
});

function states(msgs: WireMessage[]): string[] {
  return msgs.flatMap((m) => (m.type === 'status' ? [m.state] : []));
}

describe('EventConnection', () => {
  // #358: the page took this 'closed' for a refused stream and restarted a
  // healthy one two seconds later, flashing the reconnect banner.
  it('reports no status to a listener that joins before the stream starts', () => {
    const c = new EventConnection();
    const got: WireMessage[] = [];
    c.add((m) => got.push(m));
    expect(states(got)).toEqual([]);
    c.start(1);
    FakeSource.last!.open();
    expect(states(got)).toEqual(['connecting', 'open']);
  });

  it('tells a listener that joins later where the stream is', () => {
    const c = new EventConnection();
    c.add(() => undefined);
    c.start(1);
    FakeSource.last!.open();
    const got: WireMessage[] = [];
    c.add((m) => got.push(m));
    expect(states(got)).toEqual(['open']);
  });

  it('reports a refused stream as closed', () => {
    const c = new EventConnection();
    const got: WireMessage[] = [];
    c.add((m) => got.push(m));
    c.start(1);
    const es = FakeSource.last!;
    es.readyState = FakeSource.CLOSED;
    es.onerror?.();
    expect(states(got)).toEqual(['connecting', 'closed']);
  });

  // #465: a locked phone left a half-open stream that nothing noticed.
  it('replaces an open stream that has gone silent', () => {
    vi.useFakeTimers();
    try {
      const c = new EventConnection();
      const got: WireMessage[] = [];
      c.add((m) => got.push(m));
      c.start(1);
      const first = FakeSource.last!;
      first.open();
      vi.advanceTimersByTime(STALE_MS + 10_000);
      expect(FakeSource.last).not.toBe(first);
      expect(first.readyState).toBe(FakeSource.CLOSED);
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps a stream that still gets pings', () => {
    vi.useFakeTimers();
    try {
      const c = new EventConnection();
      c.add(() => undefined);
      c.start(1);
      const first = FakeSource.last!;
      first.open();
      for (let i = 0; i < 10; i++) {
        vi.advanceTimersByTime(15_000);
        first.ping();
      }
      expect(FakeSource.last).toBe(first);
    } finally {
      vi.useRealTimers();
    }
  });

  it('replaces a stream that never opened, and a forced check always does', () => {
    vi.useFakeTimers();
    try {
      const c = new EventConnection();
      c.add(() => undefined);
      c.start(1);
      const first = FakeSource.last!;
      vi.advanceTimersByTime(30_000);
      expect(FakeSource.last).not.toBe(first);
      const second = FakeSource.last!;
      second.open();
      c.check();
      expect(FakeSource.last).toBe(second);
      c.check(true);
      expect(FakeSource.last).not.toBe(second);
    } finally {
      vi.useRealTimers();
    }
  });
});
