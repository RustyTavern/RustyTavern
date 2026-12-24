// SPDX-License-Identifier: AGPL-3.0-or-later
// What the extension sees of the app: names, messages, settings and events.
// The `export let`s are live, so an extension that imported one sees each
// change, as in SillyTavern.

import { EVENTS } from './modules';
import type { AppMessage, ChatState, Init } from './port';

export interface Mes {
  /** The app's id of the message, which survives copying. */
  rt_id: number;
  name: string;
  is_user: boolean;
  is_system: boolean;
  mes: string;
  send_date: number;
  extra: Record<string, unknown>;
}

/** Texts the extension adds at a depth, by its own name for them. */
export interface Prompt {
  value: string;
  position: number;
  depth: number;
  role: number;
}

export let info: Init;
/** Without the right to read the chat, the app fills these two in. */
export let name1 = '{{user}}';
export let name2 = '{{char}}';
export let chat_metadata: Record<string, unknown> = {};
export let is_send_press = false;
export let is_group_generating = false;
export let selected_group: string | null = null;
export let chatId: string | undefined;
export let lastType = 'normal';
/** Changed in place, never replaced: extensions keep the array they got. */
export const chat: Mes[] = [];
export const extension_settings: Record<string, unknown> = {};
export const extension_prompts: Record<string, Prompt> = {};
/** Cards are not given to extensions, so this stays empty. */
export const characters: never[] = [];
export const groups: { id: string }[] = [];
export const this_chid = undefined;

/** SillyTavern makes these two before the extensions load, and Objective needs it. */
const SEEDED = ['dice', 'objective'];

// ---- events ----------------------------------------------------------------

type Listener = (...args: unknown[]) => unknown;

export const event_types = EVENTS;

class Events {
  private listeners = new Map<string, Listener[]>();
  /** Called before a late listener hears of the open chat. */
  late: () => void = () => undefined;
  /** The last arguments of events that also tell late listeners. */
  private past = new Map<string, unknown[]>();

  private add(event: string, fn: Listener, first = false): void {
    const list = this.listeners.get(event) ?? [];
    if (first) list.unshift(fn);
    else list.push(fn);
    this.listeners.set(event, list);
    // An extension that sets itself up slowly would miss the open chat.
    const past = this.past.get(event);
    if (!past) return;
    setTimeout(() => {
      this.late();
      void this.tell(fn, past);
    }, 0);
  }

  on = (event: string, fn: Listener): void => this.add(event, fn);
  makeLast = this.on;
  makeFirst = (event: string, fn: Listener): void => this.add(event, fn, true);
  once = (event: string, fn: Listener): void => {
    const run = (...args: unknown[]) => {
      this.removeListener(event, run);
      return fn(...args);
    };
    this.on(event, run);
  };
  removeListener = (event: string, fn: Listener): void => {
    this.listeners.set(event, (this.listeners.get(event) ?? []).filter((f) => f !== fn));
  };
  off = this.removeListener;

  emit = async (event: string, ...args: unknown[]): Promise<void> => {
    if (event === EVENTS.CHAT_CHANGED || event === EVENTS.APP_READY) this.past.set(event, args);
    for (const fn of [...(this.listeners.get(event) ?? [])]) await this.tell(fn, args);
  };

  private async tell(fn: Listener, args: unknown[]): Promise<void> {
    try {
      await fn(...args);
    } catch (e) {
      console.error(e);
    }
  }
}

export const eventSource = new Events();

// ---- changes from the app --------------------------------------------------

export const copy = <T>(v: T): T => structuredClone(v);

export function start(i: Init): void {
  info = i;
  for (const k of SEEDED) extension_settings[k] = {};
  if (i.settings !== null) extension_settings[i.key] = i.settings;
  setConnections(i.connections);
}

/** The user's connections, in the shape of SillyTavern's connection profiles. */
export function setConnections(list: { id: number; name: string }[]): void {
  extension_settings.connectionManager = { profiles: list.map((c) => ({ id: String(c.id), name: c.name, api: 'openai' })) };
}

/** A message in SillyTavern's shape. */
function toMes(m: AppMessage): Mes {
  return {
    rt_id: m.id,
    name: m.name,
    is_user: m.author === 'user',
    is_system: m.hidden,
    mes: m.text,
    send_date: m.createdAt,
    extra: m.data === null ? {} : { [info.key]: m.data },
  };
}

/** The message as the app has it, in a new object. */
export const fresh = (m: AppMessage): Mes => toMes(copy(m));

/** What the app has of each message, to tell what the extension changed. */
export const known = new Map<number, AppMessage>();

/** Another chat, or this one from the start. Null when none is open. */
export function setChat(c: ChatState | null): void {
  chatId = c ? String(c.id) : undefined;
  name1 = c?.names?.user ?? '{{user}}';
  name2 = c?.names?.char ?? '{{char}}';
  selected_group = c?.group ? String(c.id) : null;
  groups.splice(0, groups.length, ...(selected_group ? [{ id: selected_group }] : []));
  chat_metadata = c && c.metadata !== null ? { [info.key]: c.metadata } : {};
  for (const k of Object.keys(extension_prompts)) delete extension_prompts[k];
  known.clear();
  for (const m of c?.messages ?? []) known.set(m.id, m);
  chat.splice(0, chat.length, ...(c?.messages ?? []).map(fresh));
  setBusy(c?.busy ?? false);
}

/** One message is new or changed. Returns its place in `chat`. */
export function setMessage(m: AppMessage): number {
  known.set(m.id, m);
  const i = chat.findIndex((x) => x.rt_id === m.id);
  const next = fresh(m);
  if (i < 0) return chat.push(next) - 1;
  // The same object, because an extension may be working on it.
  Object.assign(chat[i]!, next);
  return i;
}

export function setBusy(on: boolean): void {
  is_send_press = on;
  is_group_generating = on && selected_group !== null;
}

export function setLastType(type: string): void {
  lastType = type;
}
