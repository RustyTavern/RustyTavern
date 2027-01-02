// SPDX-License-Identifier: AGPL-3.0-or-later
// One open chat: the visible path of messages, kept current by sync events.
// Everything the user does is an operation with an op_id sent through the
// outbox, so nothing typed is lost to a dropped connection, and nothing is
// ever saved by uploading the chat (core rule 1).

import { ApiError, http, newOpId, qs } from '../api/http';
import type {
  Created,
  AddSwipe,
  Changed,
  ChatEventPayload,
  ChatView,
  DeleteMessages,
  EditMessage,
  FixGrammar,
  MessageVersion,
  RestoreMessageVersion,
  Entry,
  Member,
  MemberOp,
  Rev,
  ScopeView,
  SettingEvent,
  SetResult,
  SetSettings,
  Message,
  MoveHead,
  Part,
  SendMessage,
  GroupGreeting,
  SetGroupGreeting,
  GenerationText,
  Generation,
  SwipeOp,
  TreeNode,
} from '../api/types';
import { outbox } from '../sync/outbox';
import { SettingRequests } from '../settings/heard';
import { KeyTurns } from '../settings/keyTurns';
import { SummaryState } from './summary.svelte';
import { MemoryDrafts } from '../memory/drafts.svelte';
import { Trackers } from './trackers.svelte';
import { isReply, queue, type ReplyJob } from './generation.svelte';
import { t } from '../i18n/index.svelte';
import { tabOverrides } from '../settings/tabOverrides.svelte';
import { GrammarFixes } from './grammarFixes.svelte';
import { fillNames } from './names';
import { utf8Length } from './utf8';

/** Messages per page. The chat opens with the newest page only. */
export const PAGE = 40;

/** A message shown before the server has it: just sent, waiting for the connection, or refused. */
export interface PendingMessage {
  op_id: string;
  text: string;
  /** Hashes of attached images. */
  images?: string[];
  /** Who it is written as; the user when absent. */
  send_as?: string;
  /** The group members who hear it; everybody when absent or empty. */
  heard_by?: number[];
  /** A try failed, so it waits until the server can be reached. */
  waiting?: boolean;
  /** Why the server refused it. */
  refused?: string;
  /** In the outbox, so it goes when the outbox no longer has it. */
  queued?: boolean;
}

export interface Conflict {
  message: Message;
  mine: string;
  theirs?: Message;
}

export function textOf(m: Pick<Message, 'parts'>): string {
  return m.parts
    .filter((p) => p.kind === 'text')
    .map((p) => p.content)
    .join('');
}

export function reasoningOf(m: Pick<Message, 'parts'>): string {
  return m.parts
    .filter((p) => p.kind === 'reasoning')
    .map((p) => p.content)
    .join('');
}

export class ChatState {
  readonly id: number;
  title = $state('');
  rev = $state(0);
  head = $state<number | null>(null);
  members = $state<Member[]>([]);
  /** What `{{user}}` stands for: the persona's name. */
  userName = $state('');
  messages = $state<Message[]>([]);
  hasMore = $state(false);
  /** How many messages come before those loaded here. Null until the server has said it. */
  earlier = $state<number | null>(null);
  private countAsked = 0;
  loading = $state(false);
  loadingOlder = $state(false);
  private older: Promise<boolean> | null = null;
  error = $state<string | null>(null);
  pending = $state<PendingMessage[]>([]);
  conflict = $state<Conflict | null>(null);
  kind = $state<'solo' | 'group'>('solo');
  groupId = $state<number | null>(null);
  /** This chat's own settings (scope `chat:<id>`), such as turn order. */
  settings = $state<Record<string, Entry>>({});
  /** Why the last reply failed, until dismissed. */
  genError = $state<string | null>(null);
  /** The job that failed, so it can be tried again on another connection. */
  failedGen = $state<ReplyJob | null>(null);
  /** This chat's summary and its panel (SUM-03). */
  readonly summary = new SummaryState(this);
  /** The memories being written for this chat or waiting for review, and the panel (MEM-02). */
  readonly memories = new MemoryDrafts(this);
  /** This chat's trackers and their panel (MEM-09). */
  readonly trackers = new Trackers(this);
  /** Grammar fixes that wait for the user to accept or reject them (#988). */
  readonly fixes = new GrammarFixes(this);
  /** Asks for a reply the way the open chat does, with its instruction bar. Null while no view shows this chat. */
  askReply: (() => Promise<void>) | null = null;
  /** The reply request the last delivered message led to. */
  replyAsked: Promise<void> = Promise.resolve();
  /** Pending messages whose stored copy is already on screen. */
  private shown = new Set<string>();
  private loaded = false;
  private nameAsked = 0;
  /** The newest load, for those who wait for it. */
  private load: Promise<void> = Promise.resolve();
  /** The names last told to `namesListeners`, as one value to compare. */
  private named: string | null = null;
  private reloadTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(id: number) {
    this.id = id;
  }

  get lane(): string {
    return `chat:${this.id}`;
  }

  /** Loads the newest page the first time the chat is needed. Asked twice at once, both wait for it. */
  async ensureLoaded(): Promise<void> {
    if (this.loaded) return;
    await (this.loading ? this.load : this.reload());
  }

  reload(): Promise<void> {
    return (this.load = this.fetchNewest());
  }

  private async fetchNewest(): Promise<void> {
    this.loading = true;
    try {
      let v: ChatView;
      let before: number;
      do {
        before = this.rev;
        v = await http.get<ChatView>(`/api/chats/${this.id}` + qs({ limit: PAGE }));
        // An event overtook this answer. It is not sent again, so an older
        // copy would drop its change from view (#621). A lower revision with
        // no event in between is a server put back to a backup: take it.
      } while (v.rev < this.rev && this.rev > before);
      this.applyView(v, 'replace');
      this.loaded = true;
      this.error = null;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      // Who asked meanwhile got no names, so they are news when they come.
      this.named ??= '';
    } finally {
      this.loading = false;
    }
  }

  /** False when there was nothing to add. Asked twice at once, both wait for the same page. */
  loadOlder(): Promise<boolean> {
    return (this.older ??= this.fetchOlder().finally(() => (this.older = null)));
  }

  /** Loads older messages until the one with this number is here, counted from the chat's first message. */
  async loadFrom(number: number): Promise<void> {
    while (this.hasMore && (this.earlier === null || this.earlier >= number)) {
      if (!(await this.loadOlder())) throw new Error(t('commands.error.notLoaded'));
    }
  }

  /** The messages from one number to another, as far as the chat goes. */
  async numbered(from: number, to: number): Promise<Message[]> {
    await this.loadFrom(from);
    const before = this.earlier ?? 0;
    return this.messages.slice(Math.max(0, from - 1 - before), Math.max(0, to - before));
  }

  /** The number of the last message. */
  async count(): Promise<number> {
    // Loads nothing, unless the server could not say how many there are.
    await this.loadFrom(Infinity);
    return (this.earlier ?? 0) + this.messages.length;
  }

  private async countEarlier(): Promise<void> {
    const asked = ++this.countAsked;
    const first = this.messages[0];
    this.earlier = this.hasMore && first ? null : 0;
    if (!this.hasMore || !first) return;
    try {
      const { number } = await http.get<{ number: number }>(`/api/messages/${first.id}/number`);
      if (asked !== this.countAsked) return;
      // Older pages may have come in front of it meanwhile.
      this.earlier = number - 1 - this.messages.findIndex((m) => m.id === first.id);
    } catch {
      // The messages show no numbers, and the next load asks again.
    }
  }

  private async fetchOlder(): Promise<boolean> {
    const first = this.messages[0];
    if (!this.hasMore || !first) return false;
    this.loadingOlder = true;
    try {
      const v = await http.get<ChatView>(`/api/chats/${this.id}` + qs({ limit: PAGE, before: first.id }));
      // The path was replaced while this page was on its way; it may belong to
      // another branch now.
      if (this.messages[0]?.id !== first.id) return false;
      this.applyView(v, 'prepend');
      return v.messages.length > 0;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    } finally {
      this.loadingOlder = false;
    }
  }

  private applyView(v: ChatView, mode: 'replace' | 'prepend'): void {
    if (mode === 'prepend') {
      // Older messages only. Taking the revision too would skip an event whose
      // message this page does not hold (#623).
      const have = new Set(this.messages.map((m) => m.id));
      const added = v.messages.filter((m) => !have.has(m.id));
      this.messages = [...added, ...this.messages];
      this.hasMore = v.has_more;
      if (this.earlier !== null) this.earlier -= added.length;
      // The first message is here, whatever was counted.
      if (!v.has_more) {
        this.countAsked++;
        this.earlier = 0;
      }
      return;
    }
    this.title = v.title;
    this.rev = v.rev;
    this.head = v.head_message_id;
    this.members = v.members;
    this.userName = v.user_name;
    this.kind = v.kind === 'group' ? 'group' : 'solo';
    this.groupId = v.group_id ?? null;
    // A reload can return the stored copy of a sent message before the stream
    // event does, and the event is then dropped as stale (its rev is already
    // known). Settle pending sends here too, or the message shows twice.
    const had = new Set(this.messages.map((m) => m.id));
    for (const m of v.messages) if (!had.has(m.id)) this.settlePending(m);
    this.messages = v.messages;
    this.hasMore = v.has_more;
    void this.countEarlier();
    this.tellNames();
  }

  /** A `chat` sync event for this chat. */
  applyEvent(p: ChatEventPayload, rev: number | undefined): void {
    if (rev !== undefined) {
      // The answer to a member change sets `rev` and carries no members, so
      // the event with that same revision is still needed.
      const members = p.op === 'members_changed' && rev === this.rev;
      if (rev <= this.rev && p.op !== 'message_changed' && !members) return;
      this.rev = Math.max(this.rev, rev);
    }
    switch (p.op) {
      case 'renamed':
        this.title = p.title;
        break;
      case 'message_added':
        this.head = p.head;
        this.settlePending(p.message);
        this.addMessage(p.message);
        break;
      case 'message_changed':
        this.replaceMessage(p.message);
        break;
      case 'members_changed':
        this.members = p.members;
        // Adding someone to a solo chat makes it a group.
        if (p.members.length > 1) this.kind = 'group';
        break;
      default:
        // Deletes, restores and branch switches change the path; the
        // newest page is small, so fetch it again rather than patch.
        this.head = p.head;
        this.scheduleReload();
    }
  }

  /**
   * The stream can deliver the stored copy of a sent message before the POST
   * answer arrives. Events carry no op_id, so the oldest pending message with
   * the same text gives way; the POST answer then finds nothing left to remove.
   */
  private settlePending(m: Message): void {
    const text = textOf(m);
    const i = this.pending.findIndex(
      (p) => p.refused === undefined && p.text === text && (p.send_as ?? 'user') === m.author_kind && !this.untried(p.op_id),
    );
    if (i < 0) return;
    this.shown.add(this.pending[i]!.op_id);
    this.pending.splice(i, 1);
  }

  /** Never sent, so a stored message with the same text came from another device. */
  private untried(op_id: string): boolean {
    return outbox.queue.items.find((x) => x.op_id === op_id)?.tries === 0;
  }

  private scheduleReload(): void {
    clearTimeout(this.reloadTimer);
    this.reloadTimer = setTimeout(() => void this.reload(), 50);
  }

  private addMessage(m: Message): void {
    if (this.messages.some((x) => x.id === m.id)) return this.replaceMessage(m);
    const last = this.messages[this.messages.length - 1];
    if (m.parent_id === (last?.id ?? null)) {
      this.messages.push(m);
    } else {
      this.scheduleReload();
    }
  }

  replaceMessage(m: Message): void {
    const i = this.messages.findIndex((x) => x.id === m.id);
    const cur = this.messages[i];
    if (cur && m.rev >= cur.rev) this.messages[i] = m;
  }

  /** A message's text as people read it, names filled in. Editors use `textOf`. */
  shownText(m: Message): string {
    return this.fillNames(textOf(m), m);
  }

  fillNames(text: string, by: { author_kind: string; author_name?: string }): string {
    const own = by.author_kind === 'character' ? by.author_name : undefined;
    const char = own ?? this.activeMembers[0]?.name ?? '';
    return fillNames(text, char, this.userName);
  }

  /** A renamed persona or character changes what messages say, with no event of the chat. */
  private tellNames(): void {
    const before = this.named;
    this.named = JSON.stringify([this.userName, this.activeMembers[0]?.name]);
    if (before !== null && before !== this.named) for (const fn of namesListeners) fn(this.id);
  }

  /** The persona of this chat may have changed. */
  async refreshUserName(): Promise<void> {
    if (!this.loaded) return;
    const asked = ++this.nameAsked;
    try {
      const p = await http.get<{ name: string } | null>(`/api/chats/${this.id}/persona`);
      if (asked !== this.nameAsked) return;
      this.userName = p?.name ?? 'You';
      this.tellNames();
    } catch {
      // The next load of the chat brings it.
    }
  }

  private applyChanged(c: Changed): void {
    // A gap means another change's event is still on its way. Moving past it
    // would drop that event as stale, so let the events close the gap (#623).
    if (c.chat_rev === this.rev + 1) this.rev = c.chat_rev;
    if (this.messages.some((x) => x.id === c.message.id)) this.replaceMessage(c.message);
    else this.addMessage(c.message);
  }

  /** The reply job for this chat, queued or running. One at a time. */
  get gen(): Generation | null {
    return queue.forChat(this.id);
  }

  /** Names of whoever is writing right now (UI-11). */
  get typing(): string[] {
    const g = this.gen;
    if (!g || g.status !== 'running') return [];
    if (g.kind === 'impersonate') return ['You'];
    const m = this.messages.find((x) => x.id === g.message_id);
    return [m?.author_name ?? this.members[0]?.name ?? 'Someone'];
  }

  /** Text the server just wrote into a reply, or the thinking before it. */
  applyText(t: GenerationText): void {
    if (t.message_id === null) {
      this.summary.applyText(t);
      this.memories.applyText(t);
      return;
    }
    const m = this.messages.find((x) => x.id === t.message_id);
    if (!m || t.swipe_index !== m.active_swipe) return;
    // Pieces stored by a version before thinking was kept have no kind.
    const kind = t.kind ?? 'text';
    let part = m.parts.find((p) => p.kind === kind);
    if (!part) {
      m.parts.push({ kind, content: '' } as Part);
      part = m.parts[m.parts.length - 1]!;
    }
    if (utf8Length(part.content) !== t.offset) {
      // A piece was missed or the text changed: take the stored copy.
      void http.get<Message>(`/api/messages/${m.id}`).then((fresh) => this.replaceMessage(fresh));
      return;
    }
    part.content += t.text;
  }

  /** A job for this chat ended. The error of a summary or text job stays on
   *  the job, for whoever asked; it is not a failed reply. */
  applyFinished(g: Generation): void {
    if (g.kind === 'summary') this.summary.applyJob(g);
    if (isReply(g) && g.status === 'error' && g.error) {
      this.genError = g.error;
      this.failedGen = g;
    }
  }

  // ---- members and chat settings -------------------------------------------

  /** Members still in the chat, in turn order. */
  get activeMembers(): Member[] {
    return this.members.filter((m) => m.left_at_message_id === null).sort((a, b) => a.position - b.position);
  }

  get scope(): string {
    return `chat:${this.id}`;
  }

  private readonly settingRequests = new SettingRequests();
  private readonly settingTurns = new KeyTurns();

  async loadSettings(): Promise<void> {
    try {
      await this.settingRequests.during(async (asked) => {
        const v = await http.get<ScopeView>('/api/settings' + qs({ scope: this.scope }));
        this.settings = asked.loaded(this.scope, v.entries);
      });
    } catch {
      // Defaults apply until the next load.
    }
  }

  /** From a `setting` event for this chat's scope. */
  applySetting(e: SettingEvent): void {
    this.settingRequests.hear(e);
    if (e.value === null) delete this.settings[e.key];
    else this.settings[e.key] = { value: e.value, rev: e.rev };
    this.settingTurns.heard(this.settings, e.key, e.value, e.rev);
    if (e.key === 'persona') void this.refreshUserName();
  }

  /**
   * Saves one chat setting; `null` clears it back to the inherited value.
   * `base_rev` is the revision an edit started from, when that may be older
   * than the one known now. Waits for this page's earlier saves of the key,
   * and then starts from those.
   */
  async setSetting(key: string, value: unknown, base_rev = this.settings[key]?.rev ?? 0): Promise<void> {
    try {
      await this.settingTurns.save(key, value, base_rev, (base) =>
        this.settingRequests.during(async (asked) => {
          const body: SetSettings = { op_id: newOpId(), changes: [{ scope: this.scope, key, value, base_rev: base }] };
          const r = await outbox.send<SetResult>('settings', { path: '/api/settings', body: { ...body }, label: 'Save chat setting' });
          const rev = r.revs[0] ?? 0;
          asked.saved(this.scope, this.settings, key, value, rev);
          this.settingTurns.saved(this.settings, key, rev);
          return rev;
        }),
      );
      if (key === 'persona') void this.refreshUserName();
    } catch (e) {
      // After any refusal: an earlier save may have shown this value already.
      await this.loadSettings();
      throw e;
    }
  }

  /**
   * Adds, removes or changes a member. Uses the chat's revision, so a
   * change made elsewhere first comes back as a conflict; the members are
   * then refetched and the user can try again.
   */
  async member(action: 'add' | 'remove' | 'update', character_id: number, patch: Partial<MemberOp> = {}): Promise<void> {
    const path = `/api/chats/${this.id}/members${action === 'add' ? '' : `/${action}`}`;
    const body: MemberOp = { ...patch, op_id: newOpId(), base_rev: this.rev, character_id };
    try {
      const r = await http.post<Rev>(path, body);
      this.rev = Math.max(this.rev, r.rev);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.reload();
      throw e;
    }
  }

  /** How this group chat opens (GRP-05). */
  get greeting(): GroupGreeting {
    return (this.settings['group_greeting']?.value as GroupGreeting | undefined) ?? { mode: 'every' };
  }

  /** A group chat that holds nothing but its greetings, so it can still open another way. */
  get onlyGreetings(): boolean {
    return (
      this.loaded &&
      this.kind === 'group' &&
      !this.hasMore &&
      !this.gen &&
      this.messages.every((m) => (m.extra as { group_greeting?: boolean } | undefined)?.group_greeting === true)
    );
  }

  /** Opens the chat another way: the server replaces the greetings. */
  async setGreeting(greeting: GroupGreeting): Promise<void> {
    const body: SetGroupGreeting = { op_id: newOpId(), base_rev: this.rev, greeting };
    try {
      await http.post<Rev>(`/api/chats/${this.id}/greeting`, body);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.reload();
      throw e;
    }
    await Promise.all([this.reload(), this.loadSettings()]);
  }

  /** Pins a member to a card version; `null` follows the character's newest version. */
  async pin(character_id: number, version_id: number | null): Promise<void> {
    try {
      const r = await http.post<Rev>(`/api/chats/${this.id}/members/pin`, { op_id: newOpId(), base_rev: this.rev, character_id, version_id });
      this.rev = Math.max(this.rev, r.rev);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.reload();
      throw e;
    }
    await this.reload();
  }

  /**
   * Writes a message as one of the members (GRP-02), the narrator or a
   * system note. No reply is asked for.
   */
  sendAs(who: number | 'narrator' | 'system', text: string, images: string[] = [], heard_by: number[] = []): Promise<void> {
    const body: SendMessage = typeof who === 'number' ? { op_id: newOpId(), text, send_as: 'character', character_id: who } : { op_id: newOpId(), text, send_as: who };
    if (images.length) body.images = images;
    if (heard_by.length) body.heard_by = heard_by;
    return outbox
      .send<Changed>(this.lane, { path: `/api/chats/${this.id}/messages`, body: { ...body }, label: 'Send message', chat_title: this.title })
      .then((c) => this.applyChanged(c));
  }

  // ---- operations ---------------------------------------------------------

  /**
   * Sends a message. It shows at once as pending and is kept on this device
   * until the server has it (SYS-07). With `reply`, a reply is asked for once
   * it and everything typed after it is stored. Resolves true once stored,
   * false when it was refused or removed.
   */
  send(text: string, images: string[] = [], reply = false, heard_by: number[] = []): Promise<boolean> {
    const op_id = newOpId();
    const body: SendMessage = images.length ? { op_id, text, images } : { op_id, text };
    if (heard_by.length) body.heard_by = heard_by;
    this.pending.push({ op_id, text, images, heard_by });
    return outbox
      .send<Changed>(this.lane, { path: `/api/chats/${this.id}/messages`, body: { ...body }, label: 'Send message', reply, chat_title: this.title })
      .then((c) => {
        this.pending = this.pending.filter((p) => p.op_id !== op_id);
        this.applyChanged(c);
        return true;
      })
      .catch(() => {
        this.syncPending();
        return false;
      });
  }

  /** Makes the pending messages match the outbox, which also has those from before a reload. */
  syncPending(): void {
    const queued = outbox
      .messages()
      .filter((m) => m.chat_id === this.id && (m.refused !== undefined || !this.shown.has(m.op_id)))
      .map((m) => ({ ...m, queued: true }));
    const have = new Set(queued.map((m) => m.op_id));
    if (!queued.length && !this.pending.length) return;
    this.pending = [...queued, ...this.pending.filter((p) => !p.queued && !have.has(p.op_id))];
  }

  /** The server stored a message that was queued before this page loaded. */
  delivered(c: Changed): void {
    if (this.loaded) this.applyChanged(c);
  }

  async edit(m: Message, text: string): Promise<boolean> {
    const body: EditMessage = { op_id: newOpId(), base_rev: m.rev, text };
    try {
      const c = await outbox.send<Changed>(this.lane, {
        path: `/api/messages/${m.id}/edit`,
        body: { ...body },
        label: 'Edit message',
      });
      this.applyChanged(c);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        this.conflict = { message: m, mine: text, theirs: e.current as Message | undefined };
        return false;
      }
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    }
  }

  /** Puts an earlier version of a message back. The text it replaces becomes a version in turn. */
  async restoreVersion(m: Message, v: MessageVersion): Promise<boolean> {
    const body: RestoreMessageVersion = { op_id: newOpId(), base_rev: m.rev };
    try {
      const c = await outbox.send<Changed>(this.lane, {
        path: `/api/messages/${m.id}/versions/${v.id}/restore`,
        body: { ...body },
        label: 'Restore version',
      });
      this.applyChanged(c);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && e.current) this.replaceMessage(e.current as Message);
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    }
  }

  /** Asks for the grammar of these messages to be repaired (AST-09), with the settings in use now. */
  async fixGrammar(replies: Message[]): Promise<void> {
    const body: FixGrammar = { op_id: newOpId(), items: replies.map((m) => ({ id: m.id, base_rev: m.rev })) };
    const overrides = tabOverrides.forRequest(this.id);
    if (overrides) body.overrides = overrides;
    try {
      // The jobs reach the queue as events, like those of any other device.
      await http.post(`/api/chats/${this.id}/messages/fix-grammar`, body);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && e.current) {
        this.replaceMessage(e.current as Message);
        throw new Error(t('chat.grammar.changed'));
      }
      throw e;
    }
  }

  /** Hides a message from the model, or shows it to the model again. Hidden messages stay in the chat. */
  async setHidden(m: Message, hidden: boolean): Promise<boolean> {
    if (m.hidden === hidden) return true;
    const body: EditMessage = { op_id: newOpId(), base_rev: m.rev, hidden };
    try {
      const c = await outbox.send<Changed>(this.lane, {
        path: `/api/messages/${m.id}/edit`,
        body: { ...body },
        label: hidden ? 'Hide message' : 'Show message',
      });
      this.applyChanged(c);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && e.current) this.replaceMessage(e.current as Message);
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    }
  }

  /** Changes who hears a message of a group; an empty list is everybody. */
  async setHeardBy(m: Message, heard_by: number[]): Promise<boolean> {
    const body: EditMessage = { op_id: newOpId(), base_rev: m.rev, heard_by };
    try {
      const c = await outbox.send<Changed>(this.lane, {
        path: `/api/messages/${m.id}/edit`,
        body: { ...body },
        label: 'Change who hears a message',
      });
      this.applyChanged(c);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && e.current) this.replaceMessage(e.current as Message);
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    }
  }

  /** Conflict resolution: keep my text as a new swipe of the message. */
  async keepMineAsSwipe(): Promise<void> {
    const c = this.conflict;
    if (!c) return;
    this.conflict = null;
    const body: AddSwipe = { op_id: newOpId(), text: c.mine };
    const res = await outbox.send<Changed>(this.lane, {
      path: `/api/messages/${c.message.id}/swipes`,
      body: { ...body },
      label: 'Add swipe',
    });
    this.applyChanged(res);
  }

  async keepTheirs(): Promise<void> {
    const c = this.conflict;
    this.conflict = null;
    if (!c) return;
    const fresh = await http.get<Message>(`/api/messages/${c.message.id}`);
    this.replaceMessage(fresh);
  }

  /** Shows another swipe. Its text loads from the server only now (CHAT-18). */
  async selectSwipe(m: Message, index: number): Promise<void> {
    if (index < 0 || index >= m.swipe_count || index === m.active_swipe) return;
    const body: SwipeOp = { op_id: newOpId(), base_rev: m.rev, index };
    try {
      const c = await outbox.send<Changed>(this.lane, {
        path: `/api/messages/${m.id}/swipe`,
        body: { ...body },
        label: 'Change swipe',
      });
      this.applyChanged(c);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        const fresh = await http.get<Message>(`/api/messages/${m.id}`);
        this.replaceMessage(fresh);
        return;
      }
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  /** Deletes a message and everything after it on this path. Resolves the deleted ids, for undo. */
  async deleteFrom(m: Message): Promise<number[]> {
    const idx = this.messages.findIndex((x) => x.id === m.id);
    if (idx < 0) return [];
    return this.deleteMessages(this.messages.slice(idx).map((x) => x.id));
  }

  /**
   * Deletes these messages only; any after them stay on the path (#479).
   * Resolves the deleted ids, for undo.
   */
  async deleteMessages(ids: number[]): Promise<number[]> {
    const want = new Set(ids);
    const items = this.messages.filter((x) => want.has(x.id)).map((x) => ({ id: x.id, base_rev: x.rev }));
    if (items.length === 0) return [];
    const body: DeleteMessages = { op_id: newOpId(), items };
    try {
      await outbox.send(this.lane, {
        path: `/api/chats/${this.id}/messages/delete`,
        body: { ...body },
        label: 'Delete messages',
      });
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      await this.reload();
      return [];
    }
    await this.reload();
    return items.map((i) => i.id);
  }

  /**
   * Undoes a delete: the messages come back, on their branch. `endAt` is the
   * message that was last before the delete, when the delete moved the chat's
   * end; restoring does not move it back on its own. Null leaves the end alone.
   */
  async restoreMessages(ids: number[], endAt: number | null): Promise<void> {
    try {
      await outbox.send(this.lane, { path: `/api/chats/${this.id}/messages/restore`, body: { op_id: newOpId(), ids }, label: 'Restore messages' });
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      await this.reload();
      return;
    }
    if (endAt !== null) await this.moveHead(endAt, true);
    else await this.reload();
  }

  /** Makes `m` the end of the chat, so the next message starts a new branch there. */
  async branchFrom(m: Message): Promise<void> {
    await this.moveHead(m.id, true);
  }

  /** Opens the branch through `nodeId`, at its newest message. */
  async goTo(nodeId: number): Promise<void> {
    await this.moveHead(nodeId, false);
  }

  private async moveHead(messageId: number, exact: boolean): Promise<void> {
    const body: MoveHead = { op_id: newOpId(), message_id: messageId, exact };
    try {
      await outbox.send(this.lane, { path: `/api/chats/${this.id}/head`, body: { ...body }, label: exact ? 'Branch from here' : 'Switch branch' });
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
    await this.reload();
  }

  tree(): Promise<TreeNode[]> {
    return http.get<TreeNode[]>(`/api/chats/${this.id}/tree`);
  }

  async rename(title: string): Promise<void> {
    try {
      const r = await http.post<{ rev: number }>(`/api/chats/${this.id}/rename`, { op_id: newOpId(), title, base_rev: this.rev });
      this.title = title;
      this.rev = Math.max(this.rev, r.rev);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.reload();
      throw e;
    }
  }

  /** Copies the chat (up to `upto` when given) into a new chat and returns its id. */
  async duplicate(upto?: number): Promise<number> {
    const r = await http.post<Created>(`/api/chats/${this.id}/duplicate`, { op_id: newOpId(), upto: upto ?? null });
    return r.chat_id;
  }

  /** Branch navigation: moves the head to a sibling branch of `m`. */
  async switchBranch(m: Message, dir: -1 | 1): Promise<void> {
    const tree = await http.get<TreeNode[]>(`/api/chats/${this.id}/tree`);
    const siblings = tree.filter((n) => n.parent_id === m.parent_id && !n.deleted).sort((a, b) => a.id - b.id);
    const at = siblings.findIndex((n) => n.id === m.id);
    const target = siblings[at + dir];
    if (!target) return;
    const body: MoveHead = { op_id: newOpId(), message_id: target.id, exact: false };
    await outbox.send(this.lane, { path: `/api/chats/${this.id}/head`, body: { ...body }, label: 'Switch branch' });
    await this.reload();
  }
}

const open = new Map<number, ChatState>();

const namesListeners = new Set<(chatId: number) => void>();

/** Calls `fn` when the names shown in an open chat's messages changed. */
export function onNamesChange(fn: (chatId: number) => void): void {
  namesListeners.add(fn);
}

/** Open chats with this character as a member: a card edit changes their "newer version" notice. */
export function chatsWithCharacter(characterId: number): ChatState[] {
  return [...open.values()].filter((c) => c.members.some((m) => m.character_id === characterId));
}

// Queued messages show in every open chat they belong to, whichever page typed them.
outbox.onChange(() => {
  for (const c of open.values()) c.syncPending();
});

/** The one state object per chat in this page, shared by every view of it. */
export function chatState(id: number): ChatState {
  let s = open.get(id);
  if (!s) {
    s = new ChatState(id);
    open.set(id, s);
  }
  return s;
}

export function knownChat(id: number): ChatState | undefined {
  return open.get(id);
}

export function forgetChat(id: number): void {
  open.delete(id);
}

export function allChats(): Iterable<ChatState> {
  return open.values();
}
