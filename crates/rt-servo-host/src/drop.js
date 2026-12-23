// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs in the page when files are dropped on the Servo window (drop.rs).
// Servo has no OS file drops yet, so this replays one with the events the
// page already handles. Also run against the real page by
// e2e/tests/servo-drop.spec.ts.
//
// `files`: [{ name, type, data }], data in base64.
// `point`: [x, y] in CSS pixels, or null when the system did not say where.
// Returns whether something on the page took the files.
(files, point) => {
  const transfer = new DataTransfer();
  for (const f of files) {
    transfer.items.add(new File([Uint8Array.fromBase64(f.data)], f.name, { type: f.type }));
  }
  // Servo has no DragEvent; handlers only read these fields.
  const fire = (target, type) => {
    const event = new Event(type, { bubbles: true, cancelable: true, composed: true });
    Object.defineProperty(event, 'dataTransfer', { value: transfer });
    return !target.dispatchEvent(event);
  };
  // As in a browser, only something that cancels `dragover` gets the drop.
  const offer = (target) => {
    if (!target || !fire(target, 'dragover')) return false;
    fire(target, 'drop');
    return true;
  };
  if (point) return offer(document.elementFromPoint(point[0], point[1]));
  // Without a position, the focused pane is the best guess, then the middle
  // of the window. A focused tab is skipped: it takes drags of other tabs.
  const active = document.activeElement;
  const focused = active?.closest('[draggable="true"]') ? null : active;
  return offer(focused) || offer(document.elementFromPoint(innerWidth / 2, innerHeight / 2));
}
