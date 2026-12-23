// SPDX-License-Identifier: AGPL-3.0-or-later

import type { Extension } from '../api/types';
import { t } from '../i18n/index.svelte';

const TEXT = {
  full: 'extensions.permission.full',
  'ui:panel': 'extensions.permission.uiPanel',
  'ui:message-action': 'extensions.permission.uiMessageAction',
  'ui:message-renderer': 'extensions.permission.uiMessageRenderer',
  'ui:slash-command': 'extensions.permission.uiSlashCommand',
  storage: 'extensions.permission.storage',
  'chat:read': 'extensions.permission.chatRead',
  'chat:write': 'extensions.permission.chatWrite',
  generate: 'extensions.permission.generate',
  'characters:create': 'extensions.permission.charactersCreate',
  server: 'extensions.permission.server',
  'hook:before-prompt': 'extensions.permission.hookBeforePrompt',
  'hook:after-reply': 'extensions.permission.hookAfterReply',
  'hook:import': 'extensions.permission.hookImport',
  'hook:schedule': 'extensions.permission.hookSchedule',
  'characters:read': 'extensions.permission.charactersRead',
  'generate:chat': 'extensions.permission.generateChat',
  prompt: 'extensions.permission.prompt',
  'prompt:read': 'extensions.permission.promptRead',
  'message:data': 'extensions.permission.messageData',
  'connections:read': 'extensions.permission.connectionsRead',
  tools: 'extensions.permission.tools',
} as const;

/** A part in the server also works on chats that are not on screen. */
const ON_SERVER: Partial<Record<string, 'extensions.permission.chatReadServer' | 'extensions.permission.chatWriteServer'>> = {
  'chat:read': 'extensions.permission.chatReadServer',
  'chat:write': 'extensions.permission.chatWriteServer',
};

const NET = 'net:';

/** What a permission allows an extension that has all of `needs`, in the user's words. A newer server's shows by its name. */
export function permissionText(name: string, needs: readonly string[]): string {
  if (name.startsWith(NET)) return t('extensions.permission.net', { host: name.slice(NET.length) });
  const wider = needs.includes('server') && Object.hasOwn(ON_SERVER, name) ? ON_SERVER[name] : undefined;
  if (wider) return t(wider);
  return Object.hasOwn(TEXT, name) ? t(TEXT[name as keyof typeof TEXT]) : t('extensions.permission.unknown', { name });
}

/** The hosts its part in the server may contact. */
export const hostsOf = (e: Pick<Extension, 'needs'>) => e.needs.filter((n) => n.startsWith(NET)).map((n) => n.slice(NET.length));

/** Whether what it reads is the user's own writing, which it could then send to a host. */
export const readsContent = (e: Pick<Extension, 'needs'>) => e.needs.includes('chat:read') || e.needs.includes('characters:read');

/** Every permission this page has a text for. */
export const KNOWN = Object.keys(TEXT);
