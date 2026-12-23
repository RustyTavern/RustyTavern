// SPDX-License-Identifier: AGPL-3.0-or-later

import type { ExtensionProblem } from '../api/types';
import { t } from '../i18n/index.svelte';

const WHAT = {
  timeout: 'extensions.server.timeout',
  memory: 'extensions.server.memory',
  crashed: 'extensions.server.crashed',
  unusable: 'extensions.server.unusable',
  bad_answer: 'extensions.server.badAnswer',
  said: 'extensions.server.said',
  interrupted: 'extensions.server.interrupted',
} as const satisfies Record<ExtensionProblem['kind'], string>;

const DURING = {
  'before-prompt': 'extensions.server.during.beforePrompt',
  'after-reply': 'extensions.server.during.afterReply',
  import: 'extensions.server.during.import',
  schedule: 'extensions.server.during.schedule',
  route: 'extensions.server.during.route',
  load: 'extensions.server.during.load',
} as const;

/** What went wrong in the server part of an extension, and during what. */
export function problemText(p: ExtensionProblem): string {
  const what = t(WHAT[p.kind], { detail: p.detail });
  return Object.hasOwn(DURING, p.event) ? t(DURING[p.event as keyof typeof DURING], { what }) : what;
}
