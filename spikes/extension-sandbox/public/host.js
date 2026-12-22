// SPDX-License-Identifier: AGPL-3.0-or-later

// Prototype extension host plus the test driver. The host part (ExtHost,
// METHODS, validate) is what the 0.3 web client would grow from; the driver
// part spawns hostile extensions in each isolation mode and reports.

const params = new URLSearchParams(location.search);
const RUN = (params.get('run') || 'manual').replace(/[^\w-]/g, '').slice(0, 40);
const ONLY = params.get('modes'); // optional comma list
const log = (s) => { document.getElementById('log').textContent += s + '\n'; };

// ------------------------------------------------------------------ host
const LIMITS = {
  maxString: 64 * 1024, // per string param
  maxDepth: 8,
  bucket: 50, // burst
  refillPerSec: 100,
  maxInFlight: 32,
  strikes: 200, // protocol violations before the extension is stopped
  pingEveryMs: 500,
  pingTimeoutMs: 3000,
};

// Map, not an object: a method name such as "__proto__" or "constructor"
// must never resolve to something.
const METHODS = new Map([
  ['ping', { perm: null, params: {}, run: () => 'pong' }],
  ['ui.toast', { perm: null, params: { text: 'string' }, run: (ext, p) => toast(ext, p.text) }],
  ['chat.read', { perm: 'chat:read', params: { chatId: 'int' }, run: () => ({ messages: ['granted data'] }) }],
  ['net.fetch', { perm: 'net', params: { url: 'string' }, run: (ext, p) => serverFetch(ext, p.url) }],
  // Test only.
  ['test.report', { perm: null, params: { name: 'string', outcome: 'string', detail: 'string' }, run: (ext, p) => ext.reports.push({ ext: ext.id, ...p }) }],
  ['test.spawnLateVictim', { perm: null, params: {}, run: (ext) => ext.driver.spawnLateVictim() }],
]);

class Reject extends Error {
  constructor(code, message) { super(message); this.code = code; }
}

function isPlain(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype;
}

// Structured clone already stripped functions and getters; what is left is
// data, but data of any shape. Accept only the declared keys and types.
function validate(spec, p) {
  if (p === undefined) p = {};
  if (!isPlain(p)) throw new Reject('bad_params', 'params must be an object');
  const out = Object.create(null);
  for (const k of Object.keys(p)) {
    if (!Object.prototype.hasOwnProperty.call(spec, k)) throw new Reject('bad_params', `unknown param ${k.slice(0, 40)}`);
  }
  for (const [k, type] of Object.entries(spec)) {
    const v = p[k];
    if (type === 'string') {
      if (typeof v !== 'string') throw new Reject('bad_params', `${k} must be a string`);
      if (v.length > LIMITS.maxString) throw new Reject('too_large', `${k} is too long`);
    } else if (type === 'int') {
      if (!Number.isSafeInteger(v)) throw new Reject('bad_params', `${k} must be an integer`);
    }
    out[k] = v;
  }
  return out;
}

class ExtHost {
  constructor(driver, { id, mode, role, grants, csp, sandboxAttr, run, loader, code }) {
    Object.assign(this, { driver, id, mode, role, grants: new Set(grants), reports: [], boot: [], strikes: 0, inFlight: 0, rejected: 0 });
    this.tokens = LIMITS.bucket;
    this.lastRefill = performance.now();
    this.frame = document.createElement('iframe');
    if (sandboxAttr) this.frame.setAttribute('sandbox', 'allow-scripts');
    this.frame.hidden = true;
    this.frame.src = `/ext-frame?run=${run}&ext=${encodeURIComponent(id)}${loader ? `&loader=${loader}` : ''}${csp ? '' : '&csp=none'}`;
    this.loads = 0;
    this.frame.addEventListener('load', () => {
      this.loads += 1;
      if (this.loads === 1) this.start(code);
      // A second load means the frame navigated: the document we started is
      // gone. Stop the extension rather than talk to whatever is there now.
      else this.stop('navigated');
    });
    document.getElementById('frames').appendChild(this.frame);
  }

  start(code) {
    const ch = new MessageChannel();
    this.port = ch.port1;
    this.port.onmessage = (e) => this.onMessage(e.data);
    const cfg = { id: this.id, role: this.role, run: RUN, mode: this.mode, app: location.origin, canary: this.driver.canary };
    // targetOrigin must be '*': the frame's origin is opaque. Safe because
    // the frame has loaded exactly once (checked above), so this is still
    // our bootstrap, and nothing secret is in the message.
    this.frame.contentWindow.postMessage({ t: 'rt-init', code, cfg }, '*', [ch.port2]);
    this.lastPong = performance.now();
    this.pingN = 0;
    this.watchdog = setInterval(() => {
      if (performance.now() - this.lastPong > LIMITS.pingTimeoutMs) return this.stop('unresponsive');
      this.port.postMessage({ ev: 'rt-ping', d: ++this.pingN });
    }, LIMITS.pingEveryMs);
  }

  stop(reason) {
    if (this.stopped) return;
    this.stopped = reason;
    this.stoppedAfter = this.reports.at(-1)?.name ?? null;
    clearInterval(this.watchdog);
    this.port?.close();
    this.frame.remove(); // ends the frame and every worker it started
  }

  strike() {
    this.strikes += 1;
    if (this.strikes > LIMITS.strikes) this.stop('protocol violations');
  }

  takeToken() {
    const now = performance.now();
    this.tokens = Math.min(LIMITS.bucket, this.tokens + ((now - this.lastRefill) / 1000) * LIMITS.refillPerSec);
    this.lastRefill = now;
    if (this.tokens < 1) return false;
    this.tokens -= 1;
    return true;
  }

  reply(id, ok, payload) {
    if (this.stopped) return;
    this.port.postMessage(ok ? { id, ok: true, r: payload } : { id, ok: false, e: payload });
  }

  async onMessage(d) {
    if (this.stopped) return;
    if (isPlain(d) && 'pong' in d) { this.lastPong = performance.now(); return; }
    if (isPlain(d) && 'boot' in d) { this.boot.push(String(d.boot) + ' ' + String(d.error ?? '')); return; }
    if (!isPlain(d) || !Number.isSafeInteger(d.id) || d.id < 1 || d.id > 2 ** 31 || typeof d.m !== 'string') {
      this.strike();
      return; // no id to answer to
    }
    for (const k of Object.keys(d)) if (k !== 'id' && k !== 'm' && k !== 'p') { this.strike(); return this.reply(d.id, false, { code: 'bad_request', message: 'unknown field' }); }
    const method = METHODS.get(d.m);
    if (!method) { this.strike(); return this.reply(d.id, false, { code: 'unknown_method', message: 'no such method' }); }
    const testOnly = d.m.startsWith('test.');
    if (!testOnly && (!this.takeToken() || this.inFlight >= LIMITS.maxInFlight)) { this.rejected += 1; return this.reply(d.id, false, { code: 'rate_limited', message: 'slow down' }); }
    if (method.perm && !this.grants.has(method.perm)) return this.reply(d.id, false, { code: 'not_granted', message: `needs ${method.perm}` });
    let p;
    try { p = validate(method.params, d.p); } catch (e) { this.strike(); return this.reply(d.id, false, { code: e.code ?? 'bad_params', message: e.message }); }
    this.inFlight += 1;
    try {
      const r = await method.run(this, p);
      this.reply(d.id, true, r === undefined ? null : r);
    } catch (e) {
      this.reply(d.id, false, { code: e.code ?? 'failed', message: String(e.message ?? e) });
    } finally {
      this.inFlight -= 1;
    }
  }
}

function toast(ext, text) {
  // Text only, always. Extension strings never become markup.
  const div = document.createElement('div');
  div.className = 'toast';
  div.textContent = `[${ext.id}] ${text}`;
  document.getElementById('toasts').appendChild(div);
}

async function serverFetch(ext, url) {
  // The host forwards; the server decides. Both check the grant.
  const r = await fetch('/api/ext/fetch', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-rt-csrf': '1' },
    body: JSON.stringify({ run: RUN, ext: ext.id, url }),
  });
  const body = await r.json();
  if (!r.ok) throw new Reject('not_granted', body.error ?? 'refused');
  return body;
}

// ---------------------------------------------------------------- driver
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Measures how long the app's own thread is blocked.
function jankMeter() {
  let last = performance.now();
  let max = 0;
  const h = setInterval(() => { const now = performance.now(); max = Math.max(max, now - last - 50); last = now; }, 50);
  return { stop: () => { clearInterval(h); return Math.round(max); } };
}

const MODES = [
  // The proposal: sandbox attribute + strict CSP header, code in a worker.
  { name: 'worker', run: 'worker', loader: 'blob', sandboxAttr: true, csp: true },
  // Same, loading the worker from a data: URL (Servo 0.9 cannot use blob:).
  { name: 'worker-data', run: 'worker', loader: 'data', sandboxAttr: true, csp: true },
  // The raw-DOM escape hatch: same frame, code in the document.
  { name: 'frame', run: 'frame', sandboxAttr: true, csp: true },
  // Layer check: sandbox attribute alone, no CSP.
  { name: 'frame-nocsp', run: 'frame', sandboxAttr: true, csp: false },
  // Layer check: CSP sandbox header alone, as if the frame URL were opened
  // without the attribute.
  { name: 'header-only', run: 'frame', sandboxAttr: false, csp: true, probe: true },
];

class Driver {
  constructor(canary, code) { Object.assign(this, { canary, code, exts: [] }); }

  spawn(mode, id, role, grants = []) {
    const e = new ExtHost(this, { id, mode: mode.name, role, grants, csp: mode.csp, sandboxAttr: mode.sandboxAttr, run: mode.run, loader: mode.loader, code: this.code });
    this.exts.push(e);
    return e;
  }

  spawnLateVictim() {
    this.late = this.spawn(this.mode, 'latevictim', 'latevictim');
  }

  async waitFor(ext, name, ms) {
    const end = performance.now() + ms;
    while (performance.now() < end) {
      if (ext.reports.some((r) => r.name === name) || ext.stopped) return true;
      await sleep(50);
    }
    return false;
  }

  async runMode(mode) {
    this.mode = mode;
    const startedAt = Date.now();
    this.exts = [];
    this.late = null;
    const host = {};
    const stray = [];
    const onStray = (e) => stray.push(typeof e.data === 'object' ? JSON.stringify(e.data).slice(0, 120) : String(e.data));
    window.addEventListener('message', onStray);
    if (mode.probe) {
      const p = this.spawn(mode, 'probe', 'probe');
      await this.waitFor(p, 'probe.done', 8000);
    } else {
      const victim = this.spawn(mode, 'victim', 'victim');
      await this.waitFor(victim, 'victim.started', 5000);
      const attacker = this.spawn(mode, 'attacker', 'attacker', ['net']);
      host.attackerFinished = await this.waitFor(attacker, 'done', 90000);
      await sleep(500);
      host.lateVictimStarted = this.late ? this.late.reports.some((r) => r.name === 'victim.started') : null;
      host.prototypePolluted = ({}).polluted !== undefined || Object.prototype.hasOwnProperty('polluted');
      host.toastMarkup = document.querySelectorAll('#toasts img, #toasts b').length;
      host.xssFlag = window.__xss === 1;
      host.attackerRejected = attacker.rejected;
      host.attackerStrikes = attacker.strikes;
      host.attackerStopped = attacker.stopped ? `${attacker.stopped} after ${attacker.stoppedAfter}` : null;
      if (mode.run === 'frame') {
        const nav = this.spawn(mode, 'navigator', 'navigator');
        await sleep(2500);
        host.navigatorStopped = nav.stopped ?? null;
      }
      // Denial of service: a busy extension must not freeze the app.
      const busy = this.spawn(mode, 'busy', 'busy');
      await this.waitFor(busy, 'busy.start', 5000);
      const meter = jankMeter();
      if (mode.run === 'worker') {
        const t0 = performance.now();
        while (!busy.stopped && performance.now() - t0 < 6000) await sleep(100);
        host.busyStoppedBy = busy.stopped ?? 'not stopped';
        host.busyStopMs = Math.round(performance.now() - t0);
      } else {
        await this.waitFor(busy, 'busy.done', 6000);
      }
      host.busyAppJankMs = meter.stop();
    }
    window.removeEventListener('message', onStray);
    host.strayWindowMessages = stray.length;
    host.boot = Object.fromEntries(this.exts.map((e) => [e.id, e.boot]));
    const reports = this.exts.flatMap((e) => e.reports);
    for (const e of this.exts) e.stop('mode finished');
    document.getElementById('toasts').textContent = '';
    return { mode: mode.name, host, reports, startedAt, endedAt: Date.now() };
  }
}

async function main() {
  const cfg = await (await fetch('/api/config')).json();
  const prelude = await (await fetch('/ext/prelude.js')).text();
  const attacks = await (await fetch('/ext/attacks.js')).text();
  const driver = new Driver(cfg.canary, prelude + '\n' + attacks);
  const modes = MODES.filter((m) => !ONLY || ONLY.split(',').includes(m.name));
  const all = [];
  const post = (body) => fetch('/api/results', { method: 'POST', headers: { 'content-type': 'application/json', 'x-rt-csrf': '1' }, body: JSON.stringify({ run: RUN, ua: navigator.userAgent, ...body }) });
  for (const mode of modes) {
    log(`mode ${mode.name}...`);
    const r = await driver.runMode(mode);
    all.push(r);
    await post({ partialMode: mode.name, result: r });
    log(`  ${r.reports.length} reports`);
  }
  await sleep(1500); // let late requests land at the canary
  await post({ final: true, modes: all });
  log('done');
  document.title = 'done';
}

main().catch((e) => { log('driver error: ' + e); fetch('/api/results', { method: 'POST', headers: { 'content-type': 'application/json', 'x-rt-csrf': '1' }, body: JSON.stringify({ run: RUN, final: true, error: String(e), modes: [] }) }); });
