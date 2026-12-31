// SPDX-License-Identifier: AGPL-3.0-or-later
// Talks to `crates/rt-server/src/connect.rs`.

import { t } from '../lib/i18n/index.svelte';

export type Problem =
  | { code: 'invalid' | 'credentials' }
  | { code: 'unreachable' | 'timeout' | 'certificate' | 'no_authorities' | 'no_https' | 'not_rustytavern'; address: string }
  | { code: 'redirected'; address: string; to: string }
  | { code: 'not_saved' | 'local_failed'; reason: string };

export interface Status {
  address: string | null;
  using: 'local' | 'remote';
  problem: Problem | null;
}

export function problemText(p: Problem): string {
  switch (p.code) {
    case 'invalid': return t('connect.problem.invalid');
    case 'credentials': return t('connect.problem.credentials');
    case 'unreachable': return t('connect.problem.unreachable', { address: p.address });
    case 'timeout': return t('connect.problem.timeout', { address: p.address });
    case 'certificate': return t('connect.problem.certificate', { address: p.address });
    case 'no_authorities': return t('connect.problem.noAuthorities', { address: p.address });
    case 'no_https': return t('connect.problem.noHttps', { address: p.address });
    case 'not_rustytavern': return t('connect.problem.notRustytavern', { address: p.address });
    case 'redirected': return t('connect.problem.redirected', { address: p.address, to: p.to });
    case 'not_saved': return t('connect.problem.notSaved', { reason: p.reason });
    case 'local_failed': return t('connect.problem.localFailed', { reason: p.reason });
  }
}

/** Whether what is typed would go over the network unencrypted. Mirrors how
    the program reads an address: without a scheme, a port means http. */
export function unencrypted(typed: string): boolean {
  const text = typed.trim();
  const full = text.includes('://') ? text : /^[^/?#]*:\d+(?:[/?#]|$)/.test(text) ? `http://${text}` : `https://${text}`;
  let url: URL;
  try {
    url = new URL(full);
  } catch {
    return false;
  }
  return url.protocol === 'http:' && !/^(localhost|127(\.\d+){3}|\[::1\])$/.test(url.hostname);
}

/** The program's answer: null when it did what was asked. */
async function call(path: string, body?: unknown): Promise<Response> {
  return fetch(`/api/connect${path}`, {
    method: body === undefined ? 'GET' : 'POST',
    headers: { 'content-type': 'application/json', 'x-rt-connect-token': location.hash.slice(1) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}

export async function status(): Promise<Status> {
  const res = await call('');
  if (!res.ok) throw new Error(t('connect.problem.closed'));
  return (await res.json()) as Status;
}

/** Null once the window is about to show the choice, else what went wrong. */
export async function choose(address: string | null): Promise<string | null> {
  let res: Response;
  try {
    res = address === null ? await call('/local', {}) : await call('/server', { address });
  } catch {
    return t('connect.problem.closed');
  }
  if (res.ok) return null;
  return res.status === 422 ? problemText((await res.json()) as Problem) : t('connect.problem.closed');
}
