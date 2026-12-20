// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { EventConnection, type WireMessage } from './connection';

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
  addEventListener(): void {}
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
});
