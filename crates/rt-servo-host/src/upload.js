// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs in every page of the Servo window before the page's own scripts.
// Servo 0.9 panics when a request body is a file from the file picker (it
// reads the stream without taking a reader), which ends the page's thread and
// freezes the window (#1126). A body already in memory works, so this reads
// the file first. Delete it when a Servo update passes
// tests/upload.rs without it. Also run by e2e/tests/servo-upload.spec.ts.
(() => {
  const send = window.fetch;
  window.fetch = async (input, init) => {
    const file = init?.body;
    if (!(file instanceof Blob)) return send.call(window, input, init);
    const headers = new Headers(init.headers ?? (input instanceof Request ? input.headers : undefined));
    // fetch takes the type from a file, but not from plain bytes.
    if (file.type && !headers.has('content-type')) headers.set('content-type', file.type);
    return send.call(window, input, { ...init, headers, body: await file.arrayBuffer() });
  };
})();
