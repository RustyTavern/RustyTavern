// SPDX-License-Identifier: AGPL-3.0-or-later
// Starts an extension's code: in a sandboxed frame's worker, or for a full
// access one in this page. Both get the same runtime (sdk/ui/runtime.js) and
// talk over a message port.

import runtimeSource from '../../../../sdk/ui/runtime.js?raw';

export interface Info {
  id: string;
  version: string;
  sdk: string;
}

/** The sandbox's worker: the runtime, then the extension's module once the frame sends it. */
const WORKER = `${runtimeSource.replace(/^export /m, '')}
onmessage = ({ data, ports }) => {
  onmessage = null;
  const urls = [
    () => URL.createObjectURL(new Blob([data.code], { type: 'text/javascript' })),
    () => 'data:text/javascript;charset=utf-8,' + encodeURIComponent(data.code),
  ];
  // Servo cannot load a module from blob: here. A module that loads but
  // fails gives the same error both ways, so the last one is reported.
  const load = async () => {
    try {
      return await import(urls[0]());
    } catch {
      return import(urls[1]());
    }
  };
  start(ports[0], data.info, load);
};
postMessage('rt-up');
`;

/**
 * Starts `code` in a frame of its own. `onlost` is called when the frame
 * went to another page, which stops it. Returns what ends it.
 */
export function startSandboxed(port: MessagePort, code: string, info: Info, onlost: () => void): () => void {
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.hidden = true;
  frame.dataset.extension = info.id;
  frame.src = `/api/ext-frame?app=${encodeURIComponent(location.origin)}`;
  let loads = 0;
  frame.addEventListener('load', () => {
    if (++loads > 1) return onlost();
    // The frame's origin is opaque, so no target origin can be named. It has
    // loaded once, so this is our own document, and nothing here is secret.
    frame.contentWindow?.postMessage({ t: 'rt-init', runtime: WORKER, code, info }, '*', [port]);
  });
  document.body.append(frame);
  return () => frame.remove();
}

/** Starts a full access extension in this page, where it stays until the page is loaded again. */
export async function startInPage(port: MessagePort, hash: string, info: Info): Promise<void> {
  const { start } = await import('../../../../sdk/ui/runtime.js');
  start(port, info, () => import(/* @vite-ignore */ `/api/extensions/${info.id}/module.js?hash=${hash}`));
}
