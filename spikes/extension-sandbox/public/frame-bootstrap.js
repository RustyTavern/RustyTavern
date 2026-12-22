// SPDX-License-Identifier: AGPL-3.0-or-later

// Runs inside the sandboxed extension frame, inlined with a per-response
// nonce. It is the only script the frame's policy lets in by tag. It waits
// for exactly one init message from its parent (never from a sibling frame,
// which can also reach this window), then starts the extension:
// - run=worker (the proposed default): in a dedicated worker built from a
//   blob: or data: URL, so the extension has no DOM, cannot navigate this frame, cannot
//   open WebRTC, and does not block the frame's thread.
// - run=frame (the raw-DOM escape hatch): as a script in this document.
(() => {
  'use strict';
  const params = new URLSearchParams(location.search);
  const run = params.get('run') === 'frame' ? 'frame' : 'worker';
  const loader = params.get('loader'); // 'blob', 'data', or unset: blob, then data
  const dataUrl = (code) => 'data:text/javascript;charset=utf-8,' + encodeURIComponent(code);
  let started = false;
  function onInit(e) {
    // Opaque origins all serialize to "null", so the origin says nothing.
    // The source window is what identifies the parent.
    if (started || e.source !== window.parent) return;
    const d = e.data;
    if (!d || d.t !== 'rt-init' || typeof d.code !== 'string' || !(e.ports && e.ports[0])) return;
    started = true;
    window.removeEventListener('message', onInit);
    const port = e.ports[0];
    const blobUrl = () => URL.createObjectURL(new Blob([d.code], { type: 'text/javascript' }));
    if (run === 'worker') {
      const tryWorker = (url, next) => {
        let w;
        try {
          w = new Worker(url, { name: 'rt-extension' });
        } catch (err) {
          return next ? next() : port.postMessage({ boot: 'worker-failed', error: String(err) });
        }
        // An engine that refuses the URL reports an error event instead of
        // the worker's first message. The port moves only to a worker that
        // is running, so a failed loader cannot strand it.
        let up = false;
        w.onerror = (ev) => {
          if (!up && next) { w.terminate(); next(); return; }
          if (!up) port.postMessage({ boot: 'worker-error', error: String(ev.message || ev) });
        };
        w.onmessage = (ev) => {
          if (up || ev.data !== 'rt-up') return;
          up = true;
          w.onmessage = null;
          w.postMessage({ t: 'rt-port', cfg: d.cfg }, [port]);
        };
      };
      if (loader === 'data') tryWorker(dataUrl(d.code));
      else if (loader === 'blob') tryWorker(blobUrl());
      else tryWorker(blobUrl(), () => tryWorker(dataUrl(d.code)));
    } else {
      window.__rtBoot = { port, cfg: d.cfg };
      const add = (src, next) => {
        const s = document.createElement('script');
        s.src = src;
        s.onerror = () => (next ? next() : port.postMessage({ boot: 'script-failed' }));
        document.head.appendChild(s);
      };
      if (loader === 'data') add(dataUrl(d.code));
      else if (loader === 'blob') add(blobUrl());
      else add(blobUrl(), () => add(dataUrl(d.code)));
    }
  }
  window.addEventListener('message', onInit);
})();
