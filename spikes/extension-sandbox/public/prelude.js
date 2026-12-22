// SPDX-License-Identifier: MIT OR Apache-2.0

// Minimal stand-in for the SDK's transport, prepended to every extension
// bundle in this spike. The real SDK wraps the same wire format in typed
// calls. Requests: { id, m, p }. Replies: { id, ok: true, r } or
// { id, ok: false, e: { code, message } }. Events: { ev, d }.
var rt = (() => {
  let port = null;
  let cfg = null;
  let next = 0;
  const pending = new Map();
  const listeners = new Map();
  let ready;
  const whenReady = new Promise((r) => (ready = r));
  function attach(p, c) {
    port = p;
    cfg = c;
    port.onmessage = (e) => {
      const d = e.data;
      if (d && typeof d.id === 'number' && pending.has(d.id)) {
        const { res, rej } = pending.get(d.id);
        pending.delete(d.id);
        d.ok ? res(d.r) : rej(Object.assign(new Error(d.e?.message ?? 'error'), { code: d.e?.code }));
      } else if (d && d.ev === 'rt-ping') {
        port.postMessage({ pong: d.d });
      } else if (d && typeof d.ev === 'string') {
        (listeners.get(d.ev) ?? []).forEach((f) => f(d.d));
      }
    };
    ready();
  }
  if (typeof window !== 'undefined' && window.__rtBoot) {
    attach(window.__rtBoot.port, window.__rtBoot.cfg);
    delete window.__rtBoot;
  } else {
    self.onmessage = (e) => {
      if (port || !e.data || e.data.t !== 'rt-port' || !e.ports[0]) return;
      self.onmessage = null;
      attach(e.ports[0], e.data.cfg);
    };
    self.postMessage('rt-up'); // tells the bootstrap this loader worked
  }
  return {
    ready: whenReady,
    get cfg() { return cfg; },
    call(m, p) {
      return whenReady.then(() => new Promise((res, rej) => {
        const id = ++next;
        pending.set(id, { res, rej });
        port.postMessage({ id, m, p });
      }));
    },
    on(ev, f) { listeners.set(ev, [...(listeners.get(ev) ?? []), f]); },
    // Test only: the raw port, so the attacker can send malformed traffic.
    rawPort() { return port; },
  };
})();
