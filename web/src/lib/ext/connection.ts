// SPDX-License-Identifier: AGPL-3.0-or-later
// The app's end of the message port to one extension
// (docs/extension-sandbox.md, "Message protocol"). It trusts nothing that
// comes in: every message is checked, rate limited and matched against what
// the user granted. No server or interface code here, so it can be tested
// with a plain port.

import { type Check, Refused, isPlain } from './validate';

export const LIMITS = {
  /** Calls at once, then per second. */
  burst: 50,
  perSecond: 100,
  inFlight: 32,
  /** Messages that break the protocol before the extension is stopped. */
  strikes: 200,
  pingEveryMs: 500,
  /**
   * Pings in a row without an answer before it counts as stuck. Counted in
   * ticks and not in time, so a page that was asleep or in the background
   * does not blame the extension for its own pause.
   */
  missedPings: 6,
  /** The same before its first answer, while a slow phone still starts it. */
  bootPings: 20,
};

export interface Method<C> {
  /** What the user must have granted. */
  permission: string | null;
  params: Check<unknown>;
  run(context: C, params: never): unknown;
}

export function method<C, P>(permission: string | null, params: Check<P>, run: (context: C, params: P) => unknown): Method<C> {
  return { permission, params, run };
}

export interface Options<C> {
  context: C;
  /** A Map, so a name such as `__proto__` finds nothing. */
  methods: Map<string, Method<C>>;
  granted: (permission: string) => boolean;
  /** Errors thrown by a method, as the extension sees them. */
  explain: (e: unknown) => { code: string; message: string; currentRev?: number };
  /** It broke the rules or hangs. The connection is closed already. */
  onstop: (why: 'unresponsive' | 'misbehaved' | 'boot') => void;
}

type Waiting = { resolve: (value?: unknown) => void; reject: (e: Error) => void };

export class Connection<C> {
  private closed = false;
  private strikes = 0;
  private inFlight = 0;
  private tokens = LIMITS.burst;
  private refilled = performance.now();
  private pings = 0;
  private missed = 0;
  private patience = LIMITS.bootPings;
  private watchdog: ReturnType<typeof setInterval> | undefined;
  private runs = new Map<number, Waiting>();
  private lastRun = 0;

  constructor(
    private readonly port: MessagePort,
    private readonly o: Options<C>,
  ) {
    port.onmessage = (e) => void this.receive(e.data);
  }

  /** Stops the extension when it no longer answers. Only for one in a worker: in the page, the page itself would hang. */
  watch(): void {
    this.watchdog = setInterval(() => {
      if (++this.missed > this.patience) return this.stop('unresponsive');
      this.port.postMessage({ ev: 'rt-ping', d: ++this.pings });
    }, LIMITS.pingEveryMs);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.watchdog);
    this.port.close();
    // A press that waits must not wait forever.
    for (const w of this.runs.values()) w.resolve();
    this.runs.clear();
  }

  emit(event: string, data: unknown): void {
    if (!this.closed) this.port.postMessage({ ev: event, d: data });
  }

  /** Has the extension do something, such as what a button of its is for. Settles when it is done, with what it answered. */
  run(target: string, data: Record<string, unknown>): Promise<unknown> {
    if (this.closed) return Promise.resolve();
    const run = ++this.lastRun;
    return new Promise((resolve, reject) => {
      this.runs.set(run, { resolve, reject });
      this.emit('run', { ...data, target, run });
    });
  }

  /** Whether the user pressed something it has not finished yet. */
  get pressed(): boolean {
    return this.runs.size > 0;
  }

  /** Answer to `run`, from the `ext.done` method. */
  finished(run: number, error: string | null, value?: unknown): void {
    const w = this.runs.get(run);
    this.runs.delete(run);
    if (error === null) w?.resolve(value);
    else w?.reject(new Error(error));
  }

  private stop(why: 'unresponsive' | 'misbehaved' | 'boot'): void {
    if (this.closed) return;
    this.close();
    this.o.onstop(why);
  }

  private strike(): void {
    if (++this.strikes > LIMITS.strikes) this.stop('misbehaved');
  }

  private takeToken(): boolean {
    const now = performance.now();
    this.tokens = Math.min(LIMITS.burst, this.tokens + ((now - this.refilled) / 1000) * LIMITS.perSecond);
    this.refilled = now;
    if (this.tokens < 1) return false;
    this.tokens -= 1;
    return true;
  }

  private answer(id: number, body: { ok: true; r: unknown } | { ok: false; e: unknown }): void {
    if (!this.closed) this.port.postMessage({ id, ...body });
  }

  private async receive(d: unknown): Promise<void> {
    if (this.closed) return;
    if (isPlain(d) && 'pong' in d) {
      // An old answer does not count, or one could be sent ahead of time.
      if (d.pong !== this.pings) return;
      this.missed = 0;
      this.patience = LIMITS.missedPings;
      return;
    }
    if (isPlain(d) && 'boot' in d) return this.stop('boot');
    if (!isPlain(d) || !Number.isSafeInteger(d.id) || typeof d.m !== 'string' || Object.keys(d).some((k) => !['id', 'm', 'p'].includes(k))) {
      return this.strike();
    }
    const id = d.id as number;
    const refuse = (e: { code: string; message: string }) => this.answer(id, { ok: false, e });
    const m = this.o.methods.get(d.m);
    if (!m) {
      this.strike();
      return refuse({ code: 'unknown_method', message: `there is no ${d.m.slice(0, 40)}` });
    }
    if (this.inFlight >= LIMITS.inFlight || !this.takeToken()) return refuse({ code: 'rate_limited', message: 'too many calls at once; wait for some to finish' });
    if (m.permission && !this.o.granted(m.permission)) {
      return refuse({ code: 'not_granted', message: `${d.m} needs the permission ${m.permission}; add it to manifest.json` });
    }
    const explain = (e: unknown) => (e instanceof Refused ? { code: e.code, message: e.message } : this.o.explain(e));
    let params: never;
    try {
      params = m.params(d.p ?? {}, d.m) as never;
    } catch (e) {
      this.strike();
      return refuse(explain(e));
    }
    this.inFlight += 1;
    try {
      this.answer(id, { ok: true, r: (await m.run(this.o.context, params)) ?? null });
    } catch (e) {
      this.answer(id, { ok: false, e: explain(e) });
    } finally {
      this.inFlight -= 1;
    }
  }
}
