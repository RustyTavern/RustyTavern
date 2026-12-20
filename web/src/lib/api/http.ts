// SPDX-License-Identifier: AGPL-3.0-or-later
// Thin fetch wrapper. Every state-changing request carries the CSRF header
// and the device name; every error becomes an ApiError with the server's
// stable code, so callers switch on `code`, never on message text.

import type { ApiErrorBody, Outcome } from './types';

export const CSRF_HEADER = 'x-rt-csrf';
export const DEVICE_HEADER = 'x-rt-device';

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly outcome: Outcome;
  readonly currentRev?: number;
  readonly current?: unknown;
  readonly details?: Record<string, unknown>;

  constructor(status: number, body: ApiErrorBody) {
    super(body.message);
    this.name = 'ApiError';
    this.status = status;
    this.code = body.error;
    this.outcome = body.outcome;
    this.currentRev = body.current_rev;
    this.current = body.current;
    this.details = body.details;
  }

  /** True when the server may have applied the change: resend with the same op_id. */
  get mayHaveRun(): boolean {
    return this.outcome === 'may_have_run';
  }
}

/** The request never got an answer (offline, server down, connection dropped). */
export class NetworkError extends Error {
  constructor(cause: unknown) {
    super('Could not reach the RustyTavern server. Check the connection; your change is kept and will be sent again.');
    this.name = 'NetworkError';
    (this as { cause?: unknown }).cause = cause;
  }
}

let deviceName = 'web';
export function setDevice(name: string): void {
  deviceName = name.slice(0, 100);
}
export function device(): string {
  return deviceName;
}

/** A fresh idempotency key. Reuse it for every retry of the same change. */
export function newOpId(): string {
  if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

type Listener = (e: ApiError) => void;
const authListeners = new Set<Listener>();
/** Called on any 401, so the shell can show the login screen once. */
export function onAuthRequired(fn: Listener): () => void {
  authListeners.add(fn);
  return () => authListeners.delete(fn);
}

export interface RequestOptions {
  signal?: AbortSignal;
  /** Do not report a 401 to the auth listeners (used by the login probe). */
  quietAuth?: boolean;
}

async function request<T>(method: string, path: string, body?: unknown, opts: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { accept: 'application/json', [DEVICE_HEADER]: deviceName };
  if (method !== 'GET' && method !== 'HEAD') headers[CSRF_HEADER] = '1';
  const raw = body instanceof Blob;
  if (body !== undefined) headers['content-type'] = raw ? body.type || 'application/octet-stream' : 'application/json';
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers,
      body: body === undefined ? undefined : raw ? body : JSON.stringify(body),
      credentials: 'same-origin',
      signal: opts.signal,
    });
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') throw e;
    throw new NetworkError(e);
  }
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  let parsed: unknown = undefined;
  if (text) {
    try {
      parsed = JSON.parse(text);
    } catch {
      parsed = undefined;
    }
  }
  if (!res.ok) {
    const err = new ApiError(res.status, isErrorBody(parsed) ? parsed : fallbackError(res.status));
    if (res.status === 401 && !opts.quietAuth) authListeners.forEach((fn) => fn(err));
    throw err;
  }
  return parsed as T;
}

function isErrorBody(v: unknown): v is ApiErrorBody {
  return typeof v === 'object' && v !== null && typeof (v as ApiErrorBody).error === 'string';
}

function fallbackError(status: number): ApiErrorBody {
  // A proxy or an older server answered without the error shape. A 5xx may
  // have run; anything else did not.
  return {
    error: status === 404 ? 'not_found' : 'http_' + status,
    message:
      status >= 500
        ? 'The server had a problem. Your change may already be saved; it will be checked when sent again.'
        : `The server answered ${status}. Reload the page; if it keeps happening, check the server log.`,
    outcome: status >= 500 ? 'may_have_run' : 'not_applied',
  };
}

export const http = {
  get: <T>(path: string, opts?: RequestOptions) => request<T>('GET', path, undefined, opts),
  post: <T>(path: string, body: unknown, opts?: RequestOptions) => request<T>('POST', path, body, opts),
  /** Sends a file as the raw request body (card import, avatar upload). */
  upload: <T>(path: string, file: Blob, opts?: RequestOptions) => request<T>('POST', path, file, opts),
};

/** Builds a query string, skipping undefined values. */
export function qs(params: Record<string, string | number | boolean | undefined>): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined) p.set(k, String(v));
  const s = p.toString();
  return s ? '?' + s : '';
}
