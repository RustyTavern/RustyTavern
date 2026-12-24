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
  'characters:create',
  'server',
  'hook:before-prompt',
  'hook:after-reply',
  'hook:import',
  'hook:schedule',
];

/** Only for SillyTavern extensions. */
const HARMLESS_IN_ISLAND = ['prompt', 'prompt:read', 'connections:read', 'tools'];

/**
 * `island`: it is a SillyTavern extension. Its sandbox is a page, and a page
 * can find ways to the network (docs/extension-sandbox.md, Islands).
 */
export function effects(needs: readonly string[], island = false): Effects {
  const e: Effects = { servers: island ? 'could' : 'no', money: 'no', chats: 'no' };
  for (const p of needs) {
    if (HARMLESS.includes(p) || (island && HARMLESS_IN_ISLAND.includes(p))) continue;
    if (p === 'generate' || (island && p === 'generate:chat')) e.money = 'yes';
    else if (p === 'chat:write' || (island && p === 'message:data')) e.chats = 'yes';
    else if (p.startsWith('net:')) e.servers = 'yes';
    // Full access, or a permission of a newer server that this page does not
    // know: assume the most.
    else return { servers: 'could', money: 'could', chats: 'could' };
  }
  return e;
}
