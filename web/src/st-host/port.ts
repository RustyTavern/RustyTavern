// SPDX-License-Identifier: AGPL-3.0-or-later
// The island's end of the message port to the app. The app checks every call
// against the extension's grants (lib/ext/islands.svelte.ts); nothing here
// is trusted.

/** What the app sends when it starts an island. */
export interface Init {
  id: string;
  name: string;
  /** The extension's key in SillyTavern's data. */
  key: string;
  folder: string;
  script: string;
  style: string;
  /** The global function that adds to the prompt before a reply. */
  interceptor: string | null;
  /** Whether it gets the chat's messages. */
  readsChat: boolean;
  settings: unknown;
  connections: { id: number; name: string }[];
  chat: ChatState | null;
  labels: Labels;
  theme: Record<string, string>;
}

export interface Labels {
  menu: string;
  settings: string;
  messages: string;
  ok: string;
  yes: string;
  no: string;
  cancel: string;
}

export interface ChatState {
  id: number;
  group: boolean;
  /** Null when it may not read the chat. */
  names: { user: string; char: string } | null;
  messages: AppMessage[];
  metadata: unknown;
  prompts: AppPrompt[];
  busy: boolean;
}

export interface AppMessage {
  id: number;
  author: 'user' | 'character' | 'system' | 'narrator';
  name: string;
  text: string;
  hidden: boolean;
  createdAt: number;
  /** The extension's own key of `extra`. */
  data: unknown;
}

export interface AppPrompt {
  text: string;
  role: 'system' | 'user' | 'assistant';
  place: { depth: number } | { after: number };
}

/**
 * An error for the extension's own code, which decides what to do with it.
 * Extensions are in English, so these are too and are not in the catalog.
 */
export const fault = (text: string): Error => new Error(text);

type Waiting = { resolve: (v: unknown) => void; reject: (e: Error) => void };

let port: MessagePort;
let lastId = 0;
const pending = new Map<number, Waiting>();
const handlers = new Map<string, (d: never) => unknown>();

export function call<T = unknown>(m: string, p: Record<string, unknown> = {}): Promise<T> {
  return new Promise<unknown>((resolve, reject) => {
    const id = ++lastId;
    pending.set(id, { resolve, reject });
    port.postMessage({ id, m, p });
  }) as Promise<T>;
}

/** Handles an event of the app. */
export function on<D>(event: string, fn: (d: D) => unknown): void {
  handlers.set(event, fn);
}

/** Handles something the app asks for: a command, a tool, the prompt before a reply. */
export function connect(p: MessagePort, run: (target: string, d: Record<string, unknown>) => Promise<unknown>): void {
  port = p;
  port.onmessage = async ({ data: d }) => {
    if (d.ev === 'rt-ping') return port.postMessage({ pong: d.d });
    if (d.ev === 'run') {
      let error: string | null = null;
      let value: unknown = null;
      try {
        value = (await run(d.d.target, d.d)) ?? null;
      } catch (e) {
        console.error(e);
        error = e instanceof Error ? e.message : String(e);
      }
      return void call('ext.done', { run: d.d.run, error, value }).catch(() => undefined);
    }
    if (d.ev) return void handlers.get(d.ev)?.(d.d as never);
    const w = pending.get(d.id);
    pending.delete(d.id);
    if (d.ok) w?.resolve(d.r);
    else w?.reject(Object.assign(new Error(d.e.message), { code: d.e.code }));
  };
}

/** Saves in the background: the app tells the user when it fails. */
export function send(m: string, p: Record<string, unknown>): void {
  call(m, p).catch((e: Error) => console.error(`${m}: ${e.message}`));
}
