// SPDX-License-Identifier: AGPL-3.0-or-later
// Shared worker: every tab of this browser on this server shares one event
// stream, so ten open chats do not mean ten connections (SYS-06).

import { EventConnection, type PortCommand, type WireMessage } from './connection';

declare const self: { onconnect: ((e: MessageEvent) => void) | null };

const conn = new EventConnection();

self.onconnect = (e: MessageEvent) => {
  const port = e.ports[0];
  if (!port) return;
  const sink = (m: WireMessage) => port.postMessage(m);
  conn.add(sink);
  port.onmessage = (m: MessageEvent<PortCommand>) => {
    const cmd = m.data;
    if (cmd.type === 'start') conn.start(cmd.since);
    else if (cmd.type === 'restart') conn.restart(cmd.since);
    else if (cmd.type === 'check') conn.check();
    else if (cmd.type === 'leave') conn.remove(sink);
  };
  port.start();
};
