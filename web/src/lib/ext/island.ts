// SPDX-License-Identifier: AGPL-3.0-or-later
// The app's side of one SillyTavern extension's island (EXT-07,
// docs/extension-sandbox.md): what it is told, and what is done for it. It is
// told only what its permissions cover, because an island may be able to
// send what it knows elsewhere.

import { app, errText } from '../app.svelte';
import { ApiError, http, qs } from '../api/http';
import type { Changed, Entry, Extension, ExtStateEvent, ChatEventPayload, Generation, HistoryPage, Message, StChatData, StConnection, StExtension, StPiece, StPrompt, StStored } from '../api/types';
import { knownChat, textOf } from '../chat/chat.svelte';
import { queue } from '../chat/generation.svelte';
import { t } from '../i18n/index.svelte';
import type { AppMessage, ChatState } from '../../st-host/port';
import type { Connection } from './connection';
import { change } from './methods';
import type { Ask } from './registry.svelte';
import { Stored } from './stored';
import { Refused, isPlain } from './validate';

/** The latest messages an extension gets, in pages of 200. */
const PAGES = 5;
/** How long a reply waits for an extension that adds to its prompt, in ms. */
const BEFORE_REPLY = 2000;
/** The names SillyTavern has for the kinds of reply. */
const TYPES = { new: 'normal', swipe: 'swipe', continue: 'continue', impersonate: 'impersonate' } as const;

/** Requests it waits for, by the number it gave them. */
interface Request {
  job?: number;
  /** Goes with the chat: a quiet prompt about a chat that is no longer open. */
  chat: number | null;
  cancelled: boolean;
  settle?: (g: Generation) => void;
}

type ChatStore = { metadata: Stored; prompts: Stored };

export interface IslandContext {
  readonly extension: Extension;
  readonly connection: Connection<IslandContext>;
  readonly island: Island;
  /** When its last toasts were shown. */
  toasts: number[];
  fail(why: string): void;
}

export class Island {
  /** Its script has run. */
  started = false;
  /** The page is up and has what `state` was then; from now on it is told of changes. */
  live = false;
  chatId: number | null = null;
  state: ChatState | null = null;
  readonly settings: Stored;
  private readonly offered: Stored;
  private readonly stores = new Map<number, ChatStore>();
  private readonly revs = new Map<number, number>();
  private readonly requests = new Map<number, Request>();
  /** Requests that ended before the answer that names them came. */
  private readonly ended = new Map<number, Generation>();
  private turn = 0;
  private reading = false;
  private lastRead: Promise<void> = Promise.resolve();
  private again = false;

  constructor(
    readonly extension: Extension,
    readonly about: StExtension,
    private readonly tell: (event: string, data: unknown) => void,
    private readonly run: (target: string, data: Record<string, unknown>) => Promise<unknown>,
    private readonly restart: () => void,
  ) {
    this.settings = new Stored((value, base_rev) => change(`${this.base}/state`, { key: 'settings', value, base_rev }));
    this.offered = new Stored((tools, base_rev) => change(`${this.base}/tools`, { tools, base_rev }));
  }

  get base(): string {
    return `/api/ext/${this.extension.id}`;
  }

  get key(): string {
    return this.about.key;
  }

  may(permission: string): boolean {
    return this.extension.needs.includes(permission);
  }

  private emit(event: string, data: unknown): void {
    if (this.live) this.tell(event, data);
  }

  private complain(text: string): void {
    app.toast(t('extensions.says', { name: this.extension.name, text }), 'error');
  }

  async load(): Promise<void> {
    const kept = await http.get<Record<string, Entry>>(`${this.base}/state${qs({ prefix: 'settings' })}`);
    if (kept.settings) this.settings.set(kept.settings.value, kept.settings.rev);
  }

  async connections(): Promise<{ id: number; name: string }[]> {
    if (!this.may('connections:read')) return [];
    return (await http.get<StConnection[]>(`${this.base}/connections`)).map(({ id, name }) => ({ id, name }));
  }

  // ---- the open chat ---------------------------------------------------------

  /** The user went to another chat, or to none. */
  async open(id: number | null): Promise<void> {
    if (id === this.chatId) return;
    for (const [token, r] of this.requests) if (r.chat !== null) this.cancel(token);
    this.chatId = id;
    this.revs.clear();
    await this.reread();
  }

  /** Reads the open chat again and tells the island all of it. */
  private reread(): Promise<void> {
    return (this.lastRead = this.readAgain());
  }

  /** Once the open chat is not being read any more. */
  private async settled(): Promise<void> {
    // A read that a newer one replaced ends early, so wait for that one too.
    // `reading` would not do: it stays set when the island ends in between.
    let read;
    do await (read = this.lastRead);
    while (read !== this.lastRead);
  }

  private async readAgain(): Promise<void> {
    const id = this.chatId;
    const turn = ++this.turn;
    let next: ChatState | null = null;
    this.reading = id !== null;
    try {
      do {
        this.again = false;
        next = id === null ? null : await this.read(id);
        if (turn !== this.turn) return;
        // It changed while its pages came in.
      } while (this.again);
    } catch (e) {
      if (turn !== this.turn) return;
      // A chat in the trash is no error; the user is on their way out of it.
      if (!(e instanceof ApiError && e.code === 'not_found')) this.complain(errText(e));
    } finally {
      if (turn === this.turn) this.reading = false;
    }
    this.state = next;
    this.emit('chat', next);
  }

  private async read(id: number): Promise<ChatState> {
    const reads = this.may('chat:read');
    const [data, messages, names] = await Promise.all([this.readStores(id), reads ? this.history(id) : [], reads ? this.names(id) : null]);
    return {
      id,
      group: (knownChat(id)?.kind ?? app.chats.find((c) => c.id === id)?.kind) === 'group',
      names,
      messages: messages.map((m) => this.message(m)),
      metadata: data.metadata.value,
      prompts: data.prompts.value as StPrompt[],
      busy: queue.forChat(id) !== null,
    };
  }

  private async readStores(id: number): Promise<StChatData> {
    const s = this.store(id);
    await Promise.all([s.metadata.idle(), s.prompts.idle()]);
    const d = await http.get<StChatData>(`${this.base}/chats/${id}/st`);
    s.metadata.set(d.metadata.value, d.metadata.rev);
    s.prompts.set(d.prompts.value ?? [], d.prompts.rev);
    return { metadata: d.metadata, prompts: { ...d.prompts, value: d.prompts.value ?? [] } };
  }

  private store(id: number): ChatStore {
    let s = this.stores.get(id);
    if (!s) {
      const at = `${this.base}/chats/${id}`;
      s = {
        metadata: new Stored((value, base_rev) => change(`${at}/metadata`, { value, base_rev })),
        prompts: new Stored((prompts, base_rev) => change(`${at}/prompts`, { prompts, base_rev })),
      };
      this.stores.set(id, s);
    }
    return s;
  }

  private async history(id: number): Promise<Message[]> {
    let out: Message[] = [];
    let from: number | undefined;
    for (let i = 0; i < PAGES; i++) {
      const page = await http.get<HistoryPage>(`${this.base}/chats/${id}/history${qs({ from, dir: 'before', limit: 200 })}`);
      out = [...page.messages, ...out];
      if (page.prev === null) break;
      from = page.prev;
    }
    return out;
  }

  private async names(id: number): Promise<{ user: string; char: string }> {
    const persona = await http.get<{ name: string } | null>(`/api/chats/${id}/persona`);
    const char = knownChat(id)?.activeMembers[0]?.name ?? app.chats.find((c) => c.id === id)?.members[0];
    return { user: persona?.name ?? 'User', char: char ?? '' };
  }

  /** Fills in the names an extension only knows as macros, because it may not read the chat. */
  async fill(text: string, id: number): Promise<string> {
    if (!/{{(user|char)}}/i.test(text)) return text;
    const n = await this.names(id);
    return text.replace(/{{user}}/gi, () => n.user).replace(/{{char}}/gi, () => n.char);
  }

  /** What it gets of a message. Of `extra`, only its own key. */
  private message(m: Message): AppMessage {
    this.revs.set(m.id, m.rev);
    const own = isPlain(m.extra) && Object.hasOwn(m.extra, this.key) ? m.extra[this.key] : null;
    return { id: m.id, author: m.author_kind, name: m.author_name, text: textOf(m), hidden: m.hidden, createdAt: m.created_at, data: own };
  }

  /** Takes over a new or changed message. */
  private apply(m: Message): void {
    const s = this.state;
    if (!s || !this.may('chat:read') || m.rev < (this.revs.get(m.id) ?? 0)) return;
    const i = s.messages.findIndex((x) => x.id === m.id);
    if (i < 0 && m.parent_id !== (s.messages.at(-1)?.id ?? null)) return void this.reread();
    const next = this.message(m);
    if (i < 0) s.messages.push(next);
    else s.messages[i] = next;
    this.emit('message', next);
  }

  onChat(p: ChatEventPayload): void {
    if (p.chat_id !== this.chatId) return;
    if (this.reading) return void (this.again = true);
    switch (p.op) {
      case 'message_added':
        this.apply(p.message);
        break;
      case 'message_changed':
        // One further back than it was given is not its concern.
        if (this.revs.has(p.message.id)) this.apply(p.message);
        break;
      case 'created':
      case 'renamed':
        break;
      default:
        void this.reread();
    }
  }

  setBusy(on: boolean): void {
    if (!this.state || this.state.busy === on) return;
    this.state.busy = on;
    this.emit('busy', on);
  }

  // ---- replies ---------------------------------------------------------------

  private happened(event: string, id: number | null, type?: string): void {
    this.emit('happened', { event, id, ...(type ? { type } : {}) });
  }

  /** The user wrote a message on this device. */
  async sent(m: Message): Promise<void> {
    if (m.chat_id !== this.chatId) return;
    if (this.reading) {
      // The pages it has so far may be from before this message.
      this.again = true;
      await this.settled();
      if (m.chat_id !== this.chatId) return;
    }
    this.apply(m);
    this.happened('MESSAGE_SENT', m.id);
    this.happened('USER_MESSAGE_RENDERED', m.id);
  }

  /** This device is about to ask for a reply. */
  async beforeReply(a: Ask): Promise<void> {
    if (a.chatId !== this.chatId || !this.started) return;
    if (a.kind === 'swipe') this.happened('MESSAGE_SWIPED', a.target ?? null);
    if (!this.about.interceptor || !this.may('prompt')) return;
    const work = this.settled().then(() => {
      if (a.chatId !== this.chatId) return;
      return this.run('before-reply', { before: a.kind === 'swipe' ? (a.target ?? null) : null, type: TYPES[a.kind] });
    });
    const enough = new Promise((r) => setTimeout(r, BEFORE_REPLY));
    // Without it the reply uses what the extension added last time.
    await Promise.race([work, enough]).catch((e: unknown) => console.error(`${this.extension.name}:`, e));
  }

  /** A reply this device asked for is done. */
  async received(g: Generation): Promise<void> {
    if (g.chat_id !== this.chatId || g.message_id === null || g.status !== 'done' || !(g.kind === 'new' || g.kind === 'swipe' || g.kind === 'continue')) return;
    if (this.may('chat:read')) {
      // The event with its last words may still be on its way.
      const m = await http.get<Message>(`/api/messages/${g.message_id}`).catch(() => null);
      if (!m || m.chat_id !== this.chatId) return;
      this.apply(m);
    }
    this.happened('MESSAGE_RECEIVED', g.message_id, TYPES[g.kind]);
    this.happened('CHARACTER_MESSAGE_RENDERED', g.message_id, TYPES[g.kind]);
  }

  // ---- what it saves -----------------------------------------------------------

  /** Another device or tab changed something this one keeps. */
  async onStored(e: ExtStateEvent): Promise<void> {
    if (e.key === 'settings') {
      await this.settings.idle();
      // Its controls are drawn from the old settings, so it starts over.
      if (e.rev > this.settings.rev) this.restart();
      return;
    }
    const id = this.chatId;
    if (id === null || e.key !== `chat.${id}.metadata`) return;
    const { metadata } = this.store(id);
    await metadata.idle();
    if (e.rev > metadata.rev && id === this.chatId) await this.reread();
  }

  async saveSettings(value: unknown): Promise<void> {
    try {
      await this.settings.save(value);
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'conflict')) throw this.unsaved(e);
      this.complain(t('extensions.island.settingsConflict'));
      this.restart();
    }
  }

  async saveMetadata(id: number, value: unknown): Promise<void> {
    try {
      await this.opened(id).metadata.save(value);
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'conflict')) throw this.unsaved(e);
      this.complain(t('extensions.island.chatConflict'));
      if (id === this.chatId) await this.reread();
    }
  }

  /**
   * The text it adds to the chat's prompt. It works that out from what it
   * keeps for the chat, so after a conflict it is sent again and not lost.
   */
  async savePrompts(id: number, prompts: StPrompt[]): Promise<void> {
    const s = this.opened(id);
    try {
      await s.prompts.save(prompts);
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'conflict')) throw e;
      const { prompts: now } = await http.get<StChatData>(`${this.base}/chats/${id}/st`);
      s.prompts.set(now.value ?? [], now.rev);
      await s.prompts.save(prompts);
    }
  }

  private opened(id: number): ChatStore {
    const s = this.stores.get(id);
    if (!s) throw new Refused('no_chat', 'this chat was not open');
    return s;
  }

  private unsaved(e: unknown): unknown {
    if (!(e instanceof Refused) && !(e instanceof ApiError && e.code === 'not_found')) this.complain(t('extensions.island.notSaved', { error: errText(e) }));
    return e;
  }

  /** Saves its own key of a message's `extra`. */
  async saveMessage(id: number, value: unknown): Promise<void> {
    const rev = this.revs.get(id);
    const mine = () => JSON.stringify(this.state?.messages.find((m) => m.id === id)?.data ?? null);
    if (rev === undefined) throw new Refused('no_chat', 'this message is not in the open chat');
    const save = (base_rev: number) => change<Changed>(`${this.base}/messages/${id}/data`, { value, base_rev });
    const before = mine();
    try {
      this.apply((await save(rev)).message);
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'conflict' && e.current)) throw this.unsaved(e);
      const now = e.current as Message;
      const same = JSON.stringify(this.message(now).data) === before;
      this.apply(now);
      // Something else in the message changed, such as its text.
      if (same) this.apply((await save(now.rev)).message);
      else throw this.unsaved(e);
    }
  }

  // ---- the model -----------------------------------------------------------------

  /** Asks the model; resolves to its text. With `chat`, it goes with that chat. */
  async ask(token: number, chat: number | null, body: Record<string, unknown>): Promise<string> {
    if (this.requests.has(token)) throw new Refused('bad_params', 'this token is in use');
    const r: Request = { chat, cancelled: false };
    this.requests.set(token, r);
    try {
      const g = await change<Generation>(`${this.base}/generate`, body);
      r.job = g.id;
      const done = this.ended.get(g.id) ?? (await new Promise<Generation>((settle) => {
        r.settle = settle;
        if (r.cancelled) this.stop(g.id);
      }));
      void change(`${this.base}/generations/${g.id}/used`, {}).catch(() => undefined);
      if (done.status === 'done') return done.output;
      throw new Refused(done.status, done.error ?? 'the request was cancelled');
    } finally {
      this.requests.delete(token);
    }
  }

  cancel(token: number): void {
    const r = this.requests.get(token);
    if (!r || r.cancelled) return;
    r.cancelled = true;
    if (r.settle && r.job !== undefined) this.stop(r.job);
  }

  private stop(job: number): void {
    // When it is done already, its end is on its way.
    void change(`${this.base}/generations/${job}/cancel`, {}).catch(() => undefined);
  }

  /** One of its requests ended. */
  jobEnded(g: Generation): void {
    const waiting = [...this.requests.values()].find((r) => r.job === g.id && r.settle);
    if (waiting) return waiting.settle!(g);
    this.ended.set(g.id, g);
    if (this.ended.size > 50) this.ended.delete(this.ended.keys().next().value!);
  }

  /** After a pause without events: ends and changes may have been missed. */
  async catchUp(): Promise<void> {
    if (this.chatId !== null) void this.reread();
    for (const r of this.requests.values()) {
      if (r.job === undefined || !r.settle) continue;
      const g = await http.get<Generation>(`${this.base}/generations/${r.job}`).catch(() => null);
      if (g?.finished_at != null) this.jobEnded(g);
    }
  }

  /** It stopped: nobody waits for its requests any more. */
  end(): void {
    this.live = false;
    this.turn++;
    for (const token of this.requests.keys()) this.cancel(token);
  }

  /** The chat's prompt between two messages. */
  async promptOf(id: number, from: number, to: number, connection_id?: number, max_tokens?: number): Promise<StPiece[]> {
    if (id !== this.chatId || !this.revs.has(from) || !this.revs.has(to)) throw new Refused('no_chat', 'these messages are not in the open chat');
    // From the first message on means the whole chat, with its summary.
    const start = this.state?.messages[0]?.id === from ? {} : { from };
    return http.post<StPiece[]>(`${this.base}/chats/${id}/prompt`, { ...start, to, connection_id, max_tokens });
  }

  /** The tools it offers the model. */
  async saveTools(tools: unknown[]): Promise<void> {
    await this.offered.idle();
    const now = await http.get<StStored>(`${this.base}/tools`);
    this.offered.set(now.value ?? [], now.rev);
    await this.offered.save(tools);
  }

  /** The model called one of its tools. The first window that claims the call runs it. */
  async tool(call: string): Promise<void> {
    if (!this.started) return;
    const at = `${this.base}/tool-calls/${encodeURIComponent(call)}`;
    let c: { tool: string; arguments: unknown };
    try {
      c = await http.post(`${at}/claim`, {});
    } catch {
      return;
    }
    let answer: { ok: boolean; text: string };
    try {
      answer = { ok: true, text: String(await this.run('tool', c)) };
    } catch (e) {
      answer = { ok: false, text: errText(e) };
    }
    await http.post(`${at}/result`, answer).catch((e: unknown) => console.error(`${this.extension.name}:`, e));
  }
}
