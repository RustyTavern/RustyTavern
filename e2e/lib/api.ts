// SPDX-License-Identifier: AGPL-3.0-or-later

// A small HTTP client for the RustyTavern API, for setting up state and
// checking results around browser steps.

let opCounter = 0;

/** A fresh idempotency key. */
export function opId(label = 'e2e'): string {
  opCounter += 1;
  return `${label}-${process.pid}-${Date.now().toString(36)}-${opCounter}`;
}

export class ApiError extends Error {
  status: number;
  body: any;

  constructor(status: number, body: any, what: string) {
    super(`${what} answered ${status}: ${typeof body === 'string' ? body : JSON.stringify(body)}`);
    this.status = status;
    this.body = body;
  }
}

export class Api {
  base: string;
  private headers: Record<string, string>;

  constructor(base: string, headers: Record<string, string> = {}) {
    this.base = base;
    this.headers = headers;
  }

  /** The same server with extra headers (a session cookie, a proxy header). */
  with(headers: Record<string, string>): Api {
    return new Api(this.base, { ...this.headers, ...headers });
  }

  async raw(method: string, path: string, body?: unknown, headers: Record<string, string> = {}): Promise<Response> {
    const h: Record<string, string> = { 'x-rt-csrf': '1', ...this.headers, ...headers };
    let payload: BodyInit | undefined;
    if (body instanceof Uint8Array) {
      payload = body as unknown as BodyInit;
      h['content-type'] ??= 'application/octet-stream';
    } else if (body !== undefined) {
      payload = JSON.stringify(body);
      h['content-type'] = 'application/json';
    }
    return fetch(`${this.base}${path}`, { method, headers: h, body: payload });
  }

  async call<T = any>(method: string, path: string, body?: unknown): Promise<T> {
    const res = await this.raw(method, path, body);
    const text = await res.text();
    let parsed: any = text;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      // not JSON
    }
    if (!res.ok) throw new ApiError(res.status, parsed, `${method} ${path}`);
    return parsed as T;
  }

  get<T = any>(path: string): Promise<T> {
    return this.call<T>('GET', path);
  }

  post<T = any>(path: string, body: Record<string, unknown> = {}): Promise<T> {
    return this.call<T>('POST', path, { op_id: opId(), ...body });
  }

  /** Sets one user setting, reading its current revision first. */
  async setUserSetting(key: string, value: unknown): Promise<void> {
    const view = await this.get<{ entries: Record<string, { rev: number }> }>('/api/settings?scope=user');
    const rev = view.entries[key]?.rev ?? 0;
    await this.post('/api/settings', { changes: [{ scope: 'user', key, value, base_rev: rev }] });
  }

  /** Approves a backend's origin and adds a connection to it. */
  async addConnection(url: string, extra: Record<string, unknown> = {}): Promise<any> {
    await this.post('/api/endpoints/approve', { url });
    return this.post('/api/connections', { url, ...extra });
  }
}
