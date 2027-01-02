// SPDX-License-Identifier: AGPL-3.0-or-later
// Everything an extension can ask for, by name (sdk/ui/index.d.ts is the
// author's side of it). Each entry says which permission it needs and what
// its parameters look like; the server checks the permission again.

import { app } from '../app.svelte';
import { ApiError, NetworkError, http, newOpId, qs } from '../api/http';
import type { CardFields, Entry, ExtDoc, ExtDocPage, ExtHit, Extension, Generation, HistoryPage, Message } from '../api/types';
import { chatState, knownChat, textOf } from '../chat/chat.svelte';
import { findCommand } from '../chat/commands';
import { t } from '../i18n/index.svelte';
import { type Connection, type Method, method } from './connection';
import { chatsInReach, currentChat } from './current';
import { type Action, type Command, type Panel, type Handed, registry } from './registry.svelte';
import { rows } from './rows.svelte';
import { type Check, Refused, bool, icon, int, json, list, messageView, num, obj, oneOf, orNull, str, unchecked, view } from './validate';

export interface Context {
  readonly extension: Extension;
  readonly connection: Connection<Context>;
  /** Chat of each message the extension was given, for edits. */
  readonly seen: Map<number, number>;
  /** When its last toasts were shown. */
  toasts: number[];
  /** Stops it; the user sees why. */
  fail(why: string): void;
}

const MAX_PANELS = 8;
const MAX_ACTIONS = 8;
const MAX_RENDERERS = 4;
const MAX_COMMANDS = 20;
/** At most this many toasts in `TOAST_WINDOW` ms. */
const MAX_TOASTS = 3;
const TOAST_WINDOW = 5000;
/** The server's limits are smaller; this only stops something absurd before it is sent. */
const MAX_JSON = 4_000_000;
const MAX_TEXT = 1_000_000;

const id = str(64, /^[a-z0-9][a-z0-9_-]*$/);
const label = str(80, /\S/);
const name = str(200);

const none = obj({});

const cardText = str(MAX_TEXT);
const cardFields: Check<CardFields> = (v, at) => {
  const lists = { alternate_greetings: list(cardText, 100), tags: list(name, 200) };
  const texts = { description: cardText, personality: cardText, scenario: cardText, first_mes: cardText, mes_example: cardText, creator_notes: cardText, system_prompt: cardText, post_history_instructions: cardText, creator: name, character_version: name };
  return obj({ name: str(200, /\S/) }, { ...texts, ...lists })(v, at);
};

/** The error an extension gets for something that failed outside it. */
export function explain(e: unknown): { code: string; message: string; currentRev?: number } {
  // The words of its own server part, without its name in front.
  if (e instanceof ApiError && e.code === 'extension_failed' && e.details?.variant === 'said') return { code: e.code, message: String(e.details.reason) };
  if (e instanceof ApiError) return { code: e.code, message: e.serverMessage, ...(e.currentRev === undefined ? {} : { currentRev: e.currentRev }) };
  if (e instanceof NetworkError) return { code: 'offline', message: 'the server could not be reached' };
  return { code: 'failed', message: 'the app could not do this' };
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Sends a change, again with the same op_id when it is unclear whether it arrived. */
export async function change<T>(path: string, body: Record<string, unknown>): Promise<T> {
  const sent = { op_id: newOpId(), ...body };
  for (const pause of [500, 3000]) {
    try {
      return await http.post<T>(path, sent);
    } catch (e) {
      if (!(e instanceof NetworkError || (e instanceof ApiError && e.mayHaveRun))) throw e;
      await wait(pause);
    }
  }
  return http.post<T>(path, sent);
}

/** Whether the user agreed to it. */
export const may = (e: Extension, permission: string) => e.full_access || e.needs.includes(permission);

const base = (c: Context) => `/api/ext/${c.extension.id}`;

/** Adds an entry or replaces the one with the same id. */
function put<T extends { extension: string; id: string }>(all: T[], entry: T, max: number, what: string): T[] {
  const i = all.findIndex((x) => x.extension === entry.extension && x.id === entry.id);
  if (i >= 0) return all.map((x, at) => (at === i ? entry : x));
  if (all.filter((x) => x.extension === entry.extension).length >= max) throw new Refused('too_large', `an extension can add at most ${max} ${what}`);
  return [...all, entry];
}

function chatFor(chatId: number | undefined): number {
  const chat = chatId ?? currentChat();
  if (chat === null) throw new Refused('no_chat', 'no chat is open');
  if (!chatsInReach().includes(chat)) throw new Refused('no_chat', 'this chat is not on screen');
  return chat;
}

/** A message in the SDK's words. */
export function message(c: Context, m: Message) {
  c.seen.set(m.id, m.chat_id);
  const chat = knownChat(m.chat_id);
  const text = textOf(m);
  return {
    id: m.id,
    rev: m.rev,
    author: m.author_kind,
    name: m.author_name,
    text,
    // A chat that could not be loaded has no names, and would leave holes.
    shown: chat?.userName ? chat.shownText(m) : text,
    hidden: m.hidden,
    writing: m.status === 'queued' || m.status === 'streaming',
  };
}

/** A job in the SDK's words. */
export function modelJob(c: Pick<Context, 'extension'>, g: Generation) {
  const mine = `${c.extension.name}: `;
  return {
    id: g.id,
    chatId: g.chat_id,
    status: g.status,
    text: g.output,
    error: g.error,
    label: g.label.startsWith(mine) ? g.label.slice(mine.length) : '',
  };
}

/** Shows a short note with the extension's name, a few at a time. */
export function toast(c: Pick<Context, 'extension' | 'toasts'>, text: string, kind: 'info' | 'error' = 'info'): void {
  const now = Date.now();
  c.toasts = c.toasts.filter((at) => now - at < TOAST_WINDOW);
  if (c.toasts.length >= MAX_TOASTS) throw new Refused('rate_limited', 'too many toasts');
  c.toasts.push(now);
  app.toast(t('extensions.says', { name: c.extension.name, text }), kind);
}

const doc = ({ key, text, meta, rev, vector }: ExtDoc) => ({ key, text, meta, rev, ...(vector === undefined ? {} : { vector }) });

export const METHODS = new Map<string, Method<Context>>([
  // ---- its own life ----
  ['ext.started', method(null, none, (c: Context) => registry.setStatus(c.extension.id, { state: 'running' }))],
  ['ext.failed', method(null, obj({ message: str(10_000) }), (c: Context, p) => c.fail(p.message.slice(0, 500)))],
  ['ext.done', method(null, obj({ run: int(1), error: orNull(str(10_000)) }), (c: Context, p) => c.connection.finished(p.run, p.error && p.error.slice(0, 500)))],

  // ---- interface ----
  [
    'ui.toast',
    method(null, obj({ text: str(300) }), (c: Context, p) => toast(c, p.text)),
  ],
  [
    'ui.panel',
    method('ui:panel', obj({ id, title: label, view: int(1), nodes: view }, { library: bool }), (c: Context, p) => {
      const panel: Panel = { ...p, extension: c.extension.id, by: c.extension.name };
      registry.panels = put(registry.panels, panel, MAX_PANELS, 'panels');
    }),
  ],
  [
    'ui.messageRenderer',
    method('ui:message-renderer', obj({ id }), (c: Context, p) => {
      if (!may(c.extension, 'chat:read')) throw new Refused('not_granted', 'a message renderer also needs the permission chat:read; add it to manifest.json');
      registry.renderers = put(registry.renderers, { id: p.id, extension: c.extension.id, by: c.extension.name }, MAX_RENDERERS, 'message renderers');
    }),
  ],
  [
    'ui.messageViews',
    method('ui:message-renderer', obj({ views: list(obj({ slot: int(1), view: int(1), nodes: unchecked }), 50) }), (c: Context, p) => {
      const refused: { slot: number; code: string; message: string }[] = [];
      for (const v of p.views) {
        try {
          rows.draw(c.extension.id, v.slot, { view: v.view, nodes: messageView(v.nodes, 'view') });
        } catch (e) {
          if (!(e instanceof Refused)) throw e;
          refused.push({ slot: v.slot, code: e.code, message: e.message });
        }
      }
      return refused;
    }),
  ],
  [
    'ui.messageAction',
    method('ui:message-action', obj({ id, label }, { icon }), (c: Context, p) => {
      const action: Action = { id: p.id, label: p.label, icon: p.icon ?? 'extension', extension: c.extension.id, by: c.extension.name };
      registry.actions = put(registry.actions, action, MAX_ACTIONS, 'message actions');
    }),
  ],
  [
    'ui.slashCommand',
    method(
      'ui:slash-command',
      obj({ name: str(32, /^[a-z][a-z0-9-]*$/), help: str(200, /\S/) }, { arg: oneOf('none', 'optional', 'required'), argName: str(40, /\S/) }),
      (c: Context, p) => {
        const other = findCommand(p.name);
        if (other && (other as Partial<Command>).extension !== c.extension.id) throw new Refused('name_taken', `there is already a command /${p.name}`);
        const arg = p.arg ?? 'none';
        const what = p.argName ?? 'text';
        const usage = `/${p.name}${arg === 'none' ? '' : arg === 'required' ? ` <${what}>` : ` [${what}]`}`;
        const command = { name: p.name, id: p.name, aliases: [], arg, usage, help: p.help, extension: c.extension.id, by: c.extension.name };
        registry.commands = put(registry.commands as (typeof command)[], command, MAX_COMMANDS, 'commands');
      },
    ),
  ],

  // ---- storage (docs/extension-storage.md) ----
  ['storage.list', method('storage', obj({ prefix: name }), (c: Context, p) => http.get<Record<string, Entry>>(`${base(c)}/state${qs({ prefix: p.prefix })}`))],
  [
    'storage.set',
    method('storage', obj({ key: name, value: json(MAX_JSON), rev: int() }, { expiresInSeconds: int(1) }), (c: Context, p) =>
      change<{ rev: number }>(`${base(c)}/state`, { key: p.key, value: p.value, base_rev: p.rev, ...(p.expiresInSeconds === undefined ? {} : { ttl_secs: p.expiresInSeconds }) }),
    ),
  ],
  [
    'docs.get',
    method('storage', obj({ collection: name, key: name }), async (c: Context, p) => {
      try {
        return doc(await http.get<ExtDoc>(`${base(c)}/docs/${encodeURIComponent(p.collection)}/${encodeURIComponent(p.key)}`));
      } catch (e) {
        if (e instanceof ApiError && e.code === 'not_found') return null;
        throw e;
      }
    }),
  ],
  [
    'docs.page',
    method('storage', obj({ collection: name }, { after: name, limit: int(1, 200) }), async (c: Context, p) => {
      const page = await http.get<ExtDocPage>(`${base(c)}/docs/${encodeURIComponent(p.collection)}${qs({ after: p.after, limit: p.limit })}`);
      return { docs: page.docs.map(doc), next: page.next };
    }),
  ],
  [
    'docs.put',
    method(
      'storage',
      obj({ collection: name, key: name, rev: int(), doc: orNull(obj({}, { text: str(MAX_TEXT), vector: list(num, 10_000), meta: json(MAX_JSON) })) }),
      async (c: Context, p) => {
        const r = await change<{ revs: number[] }>(`${base(c)}/docs`, { changes: [{ collection: p.collection, key: p.key, base_rev: p.rev, doc: p.doc }] });
        return { rev: r.revs[0] ?? 0 };
      },
    ),
  ],
  [
    'docs.search',
    method('storage', obj({ collection: name }, { text: str(10_000), vector: list(num, 10_000), limit: int(1, 200) }), async (c: Context, p) => {
      const { collection, ...query } = p;
      const hits = await http.post<ExtHit[]>(`${base(c)}/search/${encodeURIComponent(collection)}`, query);
      return hits.map(({ key, meta, snippet, score }) => ({ key, meta, snippet, score }));
    }),
  ],

  // ---- the chat ----
  [
    'chat.current',
    method('chat:read', none, () => {
      const chat = currentChat();
      if (chat === null) return null;
      const members = knownChat(chat)?.activeMembers.map((m) => m.name) ?? app.chats.find((x) => x.id === chat)?.members ?? [];
      return { id: chat, title: app.chatTitle(chat), characters: [...members] };
    }),
  ],
  [
    'chat.history',
    method('chat:read', obj({}, { chatId: int(1), from: int(1), dir: oneOf('before', 'after'), limit: int(1, 200) }), async (c: Context, p) => {
      const chat = chatFor(p.chatId);
      const page = await http.get<HistoryPage>(`${base(c)}/chats/${chat}/history${qs({ from: p.from, dir: p.dir, limit: p.limit })}`);
      // An extension can start before the page has the names.
      await chatState(chat).ensureLoaded();
      return { messages: page.messages.map((m) => message(c, m)), prev: page.prev, next: page.next };
    }),
  ],
  [
    'chat.send',
    method('chat:write', obj({ text: str(MAX_TEXT, /\S/) }, { chatId: int(1), as: oneOf('user', 'narrator', 'system') }), async (c: Context, p) => {
      await change(`${base(c)}/chats/${chatFor(p.chatId)}/messages`, { text: p.text, send_as: p.as ?? 'user' });
    }),
  ],
  [
    'chat.edit',
    method('chat:write', obj({ id: int(1), rev: int(), text: str(MAX_TEXT) }), async (c: Context, p) => {
      const chat = c.seen.get(p.id) ?? chatsInReach().find((x) => knownChat(x)?.messages.some((m) => m.id === p.id));
      if (chat === undefined) throw new Refused('no_chat', 'this message is not in a chat on screen');
      chatFor(chat);
      await change(`${base(c)}/messages/${p.id}/edit`, { base_rev: p.rev, text: p.text });
    }),
  ],

  // ---- its server part ----
  [
    'server.call',
    method('server', obj({ name: str(64, /^[a-z0-9][a-z0-9-]*$/), input: json(MAX_JSON) }, { chatId: int(1) }), (c: Context, p) => {
      // The open chat goes along on its own only for one that could ask for it.
      const reads = c.extension.needs.includes('chat:read');
      const chat = p.chatId === undefined && (!reads || currentChat() === null) ? {} : { chat_id: chatFor(p.chatId) };
      return change<unknown>(`${base(c)}/server/${p.name}`, { input: p.input, ...chat });
    }),
  ],

  // ---- characters ----
  [
    'characters.save',
    method('characters:create', obj({ card: cardFields }, { key: str(200, /./) }), (c: Context, p) => {
      // The dialog covers the app, so it only answers something the user did.
      if (!c.connection.pressed) throw new Refused('not_pressed', 'a card can only be handed over when the user pressed something of the extension');
      if (registry.handover) throw new Refused('rate_limited', 'another card is waiting for the user');
      return new Promise<Handed>((done) => {
        registry.handover = { extension: c.extension.id, by: c.extension.name, card: p.card, key: p.key, done };
      });
    }),
  ],

  // ---- the model ----
  [
    'model.ask',
    method(
      'generate',
      obj(
        { messages: list(obj({ role: oneOf('system', 'user', 'assistant'), content: str(MAX_TEXT) }), 1000) },
        { chatId: int(1), context: oneOf('none', 'chat'), maxTokens: int(1, 1_000_000), label: str(80), background: bool },
      ),
      async (c: Context, p) => {
        const chat = p.chatId === undefined ? {} : { chat_id: chatFor(p.chatId) };
        const g = await change<Generation>(`${base(c)}/generate`, {
          ...chat,
          messages: p.messages,
          context: p.context ?? 'none',
          label: p.label ?? '',
          background: p.background ?? false,
          ...(p.maxTokens === undefined ? {} : { max_tokens: p.maxTokens }),
        });
        return modelJob(c, g);
      },
    ),
  ],
  ['model.get', method('generate', obj({ id: int(1) }), async (c: Context, p) => modelJob(c, await http.get<Generation>(`${base(c)}/generations/${p.id}`)))],
  ['model.list', method('generate', none, async (c: Context) => (await http.get<Generation[]>(`${base(c)}/generations`)).map((g) => modelJob(c, g)))],
  ['model.cancel', method('generate', obj({ id: int(1) }), async (c: Context, p) => void (await change(`${base(c)}/generations/${p.id}/cancel`, {})))],
  ['model.used', method('generate', obj({ id: int(1) }), async (c: Context, p) => void (await change(`${base(c)}/generations/${p.id}/used`, {})))],
]);
