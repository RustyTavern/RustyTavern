// SPDX-License-Identifier: AGPL-3.0-or-later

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
  'generate:chat': 'extensions.permission.generateChat',
  prompt: 'extensions.permission.prompt',
  'prompt:read': 'extensions.permission.promptRead',
  'message:data': 'extensions.permission.messageData',
  'connections:read': 'extensions.permission.connectionsRead',
  tools: 'extensions.permission.tools',
} as const;

/** What a permission allows, in the user's words. A newer server's shows by its name. */
export function permissionText(name: string): string {
  return Object.hasOwn(TEXT, name) ? t(TEXT[name as keyof typeof TEXT]) : t('extensions.permission.unknown', { name });
}

/** Every permission this page has a text for. */
export const KNOWN = Object.keys(TEXT);
