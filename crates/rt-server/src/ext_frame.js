// SPDX-License-Identifier: AGPL-3.0-or-later
// The only script in the sandboxed extension frame (docs/extension-sandbox.md),
// inlined with a nonce. It takes one message from the app page and starts the
// extension in a worker, which has no page of its own and so no way out: a
// document could still reach the network through WebRTC or by navigating.
(() => {
  'use strict';
  let started = false;
  function onInit(e) {
    // Every sandboxed frame has the origin "null", so only the sender's
    // window tells the app apart from another extension's frame.
    if (started || e.source !== window.parent) return;
    const d = e.data;
    const port = e.ports[0];
    if (!d || d.t !== 'rt-init' || typeof d.runtime !== 'string' || typeof d.code !== 'string' || !port) return;
    started = true;
    window.removeEventListener('message', onInit);
    const loaders = [
      () => URL.createObjectURL(new Blob([d.runtime], { type: 'text/javascript' })),
      // Servo refuses blob: here.
      () => 'data:text/javascript;charset=utf-8,' + encodeURIComponent(d.runtime),
    ];
    const next = (why) => {
      const url = loaders.shift();
      if (!url) return port.postMessage({ boot: String(why) });
      let worker;
      try {
        worker = new Worker(url());
      } catch (err) {
        return next(err);
      }
      worker.onerror = (ev) => {
        worker.terminate();
        next(ev.message || 'the worker did not start');
      };
      // The port moves only to a worker that runs, so a loader that failed
      // cannot take it along.
      worker.onmessage = (ev) => {
        if (ev.data !== 'rt-up') return;
        worker.onmessage = null;
        worker.onerror = null;
        worker.postMessage({ code: d.code, info: d.info }, [port]);
      };
    };
    next();
  }
  window.addEventListener('message', onInit);
})();
