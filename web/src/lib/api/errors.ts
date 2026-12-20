// SPDX-License-Identifier: AGPL-3.0-or-later
// Turns a server error into a sentence in the reader's language: the stable
// code picks the message, `details` fills it in (docs/i18n.md, "Server
// messages"). The server's English message is the fallback for codes this
// client does not know yet and for `invalid`, whose text names the one check
// that failed.

import { tDynamic } from '../i18n/index.svelte';
import type { Params } from '../i18n/format';

const camel = (s: string) => s.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

export function errorMessage(
  code: string,
  details: Record<string, unknown> | undefined,
  serverMessage: string,
): string {
  if (code === 'invalid' && serverMessage) return serverMessage;
  const params: Params = {};
  for (const [k, v] of Object.entries(details ?? {})) {
    if (typeof v === 'string' || typeof v === 'number') params[k] = v;
  }
  const base = `errors.server.${camel(code)}`;
  const variant = typeof details?.variant === 'string' ? [`${base}.${camel(details.variant)}`] : [];
  for (const key of [...variant, `${base}.default`, base]) {
    const text = tDynamic(key, params);
    if (text !== undefined) return text;
  }
  return serverMessage;
}
