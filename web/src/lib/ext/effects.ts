// SPDX-License-Identifier: AGPL-3.0-or-later
// What someone wants to know before letting an extension in: does it contact
// servers, cost money or change chats? Worked out from its permissions,
// which the server enforces, and not from what its author says.

/** `could`: nothing stops it, but it may not do it. */
export type Effect = 'no' | 'yes' | 'could';

export interface Effects {
  servers: Effect;
  money: Effect;
  chats: Effect;
}

/** Without `net:` a sandboxed extension has no network, so none of these contacts a server. */
const HARMLESS = [
  'ui:panel',
  'ui:message-action',
  'ui:message-renderer',
  'ui:slash-command',
  'storage',
  'chat:read',
  'characters:read',
  'server',
  'hook:before-prompt',
  'hook:after-reply',
  'hook:import',
  'hook:schedule',
];

export function effects(needs: readonly string[]): Effects {
  const e: Effects = { servers: 'no', money: 'no', chats: 'no' };
  for (const p of needs) {
    if (HARMLESS.includes(p)) continue;
    if (p === 'generate') e.money = 'yes';
    else if (p === 'chat:write') e.chats = 'yes';
    else if (p.startsWith('net:')) e.servers = 'yes';
    // Full access, or a permission of a newer server that this page does not
    // know: assume the most.
    else return { servers: 'could', money: 'could', chats: 'could' };
  }
  return e;
}
