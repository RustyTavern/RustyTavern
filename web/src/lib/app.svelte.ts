// SPDX-License-Identifier: AGPL-3.0-or-later
// App-wide state for this page: who is logged in, the event connection, the
// chat list and the open tabs. All of it is a cache of the server; closing
// the page loses nothing.

import { t } from './i18n/index.svelte';
import { ApiError, NetworkError, http, newOpId, onAuthRequired, qs, setDevice } from './api/http';
import type {
  CharacterEvent,
  TagEvent,
  GenerationEvent,
  GenerationText,
  Generation,
  Message,
  ChatEventPayload,
  ChatIndex,
  ChatPlace,
  ChatPlaces,
  Shelf,
  ShelfEvent,
  SummaryEvent,
  ClaimPairing,
  Entry,
  Event,
  Me,
  ScopeView,
  SettingEvent,
  SetResult,
  SetSettings,
  Pane,
  TabSet,
  TabTarget,
} from './api/types';
import { allChats, chatState, chatsWithCharacter, forgetChat, knownChat } from './chat/chat.svelte';
import { fillNames } from './chat/names';
import { applyPlaces, applyShelf, type ChatRow, fromIndex } from './chat/chatList';
import { isReply, queue } from './chat/generation.svelte';
import { DraftReady, memoryDrafts, type ReadyHost, summaryDrafts } from './chat/draftReady.svelte';
import { GrammarNotice } from './chat/grammarNotice';
import { MEMORY_JOBS } from './memory/drafts.svelte';
import { unread } from './chat/unread.svelte';
import { library, type TagRuleEvent } from './library/library.svelte';
import { EventClient, type ConnState } from './sync/events';
import { messageChat, outbox } from './sync/outbox';
import { unsent } from './chat/unsent.svelte';
import { BannerTimer } from './sync/banner';
import type { OutsideMode } from './ui/modal.svelte';
import { outsideMode } from './ui/modal.svelte';
import { deviceLabel, pairCodeFromHash } from './devices/pairing';
import { SettingRequests } from './settings/heard';
import { KeyTurns } from './settings/keyTurns';
import { isPageId, pageTab, type PageId } from './settings/pages';
export interface SafeMode {
  active: boolean;
  reason: 'failed_starts' | 'requested' | null;
  failed_starts: number;
  limit: number;
}

import { changesPromptOrder } from './settings/promptParts';
import * as tabs from './tabs';
import { Guards, type LeaveChoice } from './ui/leave';

export type Phase = 'starting' | 'login' | 'ready' | 'offline';
export type TabMode = 'in_app' | 'browser';

/** The user setting that turns SillyTavern support off when false. */
export const ST_KEY = 'interop.sillytavern';
const TABS_KEY = 'rt.tabs';
/** The side pane's width in pixels, saved per device under its own key. */
const SIDE_WIDTH_KEY = 'rt.split.side_width';
/** Where Settings was left, per device like the tabs. */
const SETTINGS_AT_KEY = 'rt.settings.at';
const SETTINGS: TabTarget = { kind: 'settings' };

/** Two panes fit from about this width (ARCHITECTURE.md 13.1). */
export const WIDE_QUERY = '(min-width: 1100px)';

/** Ctrl+click or middle-click: open as a normal tab instead of beside. */
export function wantsNewTab(e: MouseEvent): boolean {
  return e.ctrlKey || e.metaKey || e.button === 1;
}

/** The pane a click happened in, from the `data-pane` the shell puts on each pane. */
export function paneOf(e: MouseEvent): Pane {
  const el = e.currentTarget instanceof Element ? e.currentTarget : e.target instanceof Element ? e.target : null;
  return (el?.closest('[data-pane]') as HTMLElement | null)?.dataset.pane === 'side' ? 'side' : 'main';
}
const DEVICE_KEY = 'rt.device';
/** The panels of a chat where drafts are reviewed, as named in its address and its state. */
type Reviewed = 'summary' | 'memories';
/** A chat's address, with its summary or memories open when that is asked for. */
const CHAT_HASH = /^#\/chat\/(\d+)(?:\/(summary|memories))?$/;

function deviceId(): string {
  let id = localStorage.getItem(DEVICE_KEY);
  if (!id) {
    const ua = navigator.userAgent;
    const kind = /Mobi|Android|iPhone|iPad/.test(ua) ? 'phone' : 'desktop';
    id = `${kind}-${newOpId().slice(0, 8)}`;
    localStorage.setItem(DEVICE_KEY, id);
  }
  return id;
}

class App {
  phase = $state<Phase>('starting');
  me = $state<Me | null>(null);
  /** Why the login screen is showing when it is not the plain case, such as a refused pairing code. */
  loginNote = $state('');
  conn = $state<ConnState>('closed');
  /** False while the first connection is still being made, so the reconnect banner does not flash on every load. */
  connSettled = $state(false);
  /** The connection banner is on screen: the stream stayed down for a moment, not a blip. */
  connBanner = $state(false);
  /** The last state that was not open, so a banner held for reading keeps its words. */
  connDown = $state<ConnState>('connecting');
  private bannerTimer = new BannerTimer((shown) => (this.connBanner = shown));
  /** Every chat, most recently active first. */
  chats = $state<ChatRow[]>([]);
  chatFolders = $state.raw<Shelf[]>([]);
  chatCollections = $state.raw<Shelf[]>([]);
  chatsLoaded = $state(false);
  tabSet = $state<TabSet>(tabs.emptyTabs());
  /** User-scope settings, kept current by events. */
  userSettings = $state<Record<string, Entry>>({});
  /** False until the first load, while `userSettings` is empty for want of an answer. */
  settingsLoaded = $state(false);
  toasts = $state<{ id: number; text: string; kind: 'info' | 'error'; action?: { label: string; run: () => void } }[]>([]);
  pendingOps = $state(0);
  /** The list of messages not on the server yet is open. */
  unsentOpen = $state(false);
  /** Set when the page shows a single chat in browser-tab mode. */
  soloTarget = $state<TabTarget | null>(null);
  /** The page in the side pane next to `soloTarget` in browser-tab mode. */
  soloSide = $state<TabTarget | null>(null);
  /** Which of the two solo panes has the focus. */
  soloFocused = $state<Pane>('main');
  /** A phone is showing the chat list instead of the open tab. */
  listShown = $state(false);
  /** The window is wide enough for two panes (set by the shell). */
  wide = $state(typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia(WIDE_QUERY).matches);
  /** Side pane width in pixels. */
  sideWidth = $state(Number(globalThis.localStorage?.getItem(SIDE_WIDTH_KEY)) || 480);
  /**
   * On a narrow screen, a page opened over another view: back returns to
   * `from`, and closes the page's tab when it was not open before.
   */
  over = $state<{ page: string; from: TabTarget; close: boolean } | null>(null);
  /**
   * What Settings shows (ARCHITECTURE.md 13.1): the open page, and whether a
   * narrow Settings shows its index instead. The page stays alive behind the
   * index, so nothing typed in it is lost.
   */
  settingsAt = $state<{ page: PageId | null; index: boolean }>({ page: null, index: true });
  /** The setting to bring into view on the open page. `n` tells two asks for the same one apart. */
  settingsMark = $state.raw<{ setting: string; n: number } | null>(null);
  /** The tab being dragged in the tab bar, so the panes can take a drop. */
  dragTab = $state<number | null>(null);
  private events: EventClient | undefined;
  private toastSeq = 0;

  get tabMode(): TabMode {
    return this.userSettings['ui.tab_mode']?.value === 'browser' ? 'browser' : 'in_app';
  }

  /** What a click outside a dialog does (ui.dialog_click_outside). */
  get dialogClickOutside(): OutsideMode {
    return outsideMode(this.userSettings['ui.dialog_click_outside']?.value);
  }

  /** SillyTavern support (OPS-13): on unless the user turned it off.
   *  Every SillyTavern control checks this. */
  get stEnabled(): boolean {
    return this.userSettings[ST_KEY]?.value !== false;
  }

  /** The focused pane's target: what tab actions act on. */
  get active(): TabTarget | undefined {
    if (this.soloTarget) return this.soloFocused === 'side' && this.soloSide && this.wide ? this.soloSide : this.soloTarget;
    return tabs.focusedTarget(this.tabSet);
  }

  /** What each pane shows on screen now; the side pane only on wide screens. */
  get shown(): { main: TabTarget | undefined; side: TabTarget | undefined } {
    if (this.soloTarget) return { main: this.soloTarget, side: this.wide ? (this.soloSide ?? undefined) : undefined };
    return { main: tabs.activeTarget(this.tabSet), side: this.wide ? tabs.sideTarget(this.tabSet) : undefined };
  }

  private listening = false;

  /** Once per page: `start` runs again after every failed try. */
  private listen(): void {
    if (this.listening) return;
    this.listening = true;
    onAuthRequired(() => {
      if (this.phase === 'ready') this.phase = 'login';
    });
    outbox.onChange(() => (this.pendingOps = outbox.length));
    outbox.onSettled((s) => {
      if (s.disposition.kind === 'done' || !s.error) return;
      if (messageChat(s.op) !== null || s.op.otherwise) {
        // The chat may not be open, or not exist any more, so the way to the kept text comes along.
        this.toast(t('chat.unsent.refusedToast'), 'error', { label: t('chat.unsent.show'), run: () => (this.unsentOpen = true) });
      } else if (s.disposition.kind === 'refused') this.toast(s.error.message, 'error');
    });
    // A toast can point the tab a chat already has at the draft to review.
    addEventListener('hashchange', () => {
      const hash = location.hash.match(CHAT_HASH);
      if (this.phase === 'ready' && hash?.[2]) this.showLinked(Number(hash[1]), hash[2] as Reviewed);
    });
    unsent.start((e) => this.toast(errText(e), 'error'));
  }

  async start(): Promise<void> {
    setDevice(deviceId());
    this.listen();
    if (await this.claimPairing()) return;
    try {
      this.me = await http.get<Me>('/api/auth/me', { quietAuth: true });
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        // The server saw a proxy it was not told about: say how to fix it,
        // because no password exists yet to log in with.
        if (e.code === 'proxy_untrusted' && !this.loginNote) this.loginNote = e.message;
        this.phase = 'login';
        return;
      }
      // A proxy in front of a stopped server answers with its own error.
      this.phase = 'offline';
      setTimeout(() => void this.start(), 3000);
      return;
    }
    // Already signed in here, so there is no login screen to show the reason on.
    if (this.loginNote) {
      this.toast(this.loginNote, 'error');
      this.loginNote = '';
    }
    await this.enter();
  }

  /**
   * Opened from a pairing link (OPS-12): trade the code for a sign-in.
   * True when this page is now signed in or waiting to retry; false to
   * carry on with the normal start, with `loginNote` saying why.
   */
  private async claimPairing(): Promise<boolean> {
    const code = pairCodeFromHash(location.hash);
    if (!code) return false;
    const dropCode = () => history.replaceState(history.state, '', location.pathname + location.search);
    try {
      const body: ClaimPairing = { code, name: deviceLabel(navigator.userAgent) };
      this.me = await http.post<Me>('/api/auth/pair', body, { quietAuth: true });
    } catch (e) {
      if (e instanceof NetworkError) {
        // The code stays in the address so the retry can use it.
        this.phase = 'offline';
        setTimeout(() => void this.start(), 3000);
        return true;
      }
      dropCode();
      this.loginNote = errText(e);
      return false;
    }
    // The code is spent; keep it out of the history and of a reload.
    dropCode();
    await this.enter();
    return true;
  }

  async login(handle: string, password: string): Promise<void> {
    this.me = await http.post<Me>('/api/auth/login', { handle, password }, { quietAuth: true });
    this.loginNote = '';
    await outbox.setUser(this.me.id);
    if (this.events) {
      this.events.reconnect();
      outbox.wake();
      this.phase = 'ready';
      void this.events.catchUp();
    } else {
      await this.enter();
    }
  }

  async logout(): Promise<void> {
    await http.post('/api/auth/logout', {}).catch(() => undefined);
    location.reload();
  }

  /** Shell first, data after (UI-13): the frame is already on screen. */
  private async enter(): Promise<void> {
    if (this.me) await outbox.setUser(this.me.id);
    // The seq is read before any data, so nothing changed between the two
    // is missed: the stream starts from it.
    const since = await EventClient.latest().catch(() => 0);
    this.restoreTabs();
    this.phase = 'ready';
    setTimeout(() => {
      this.connSettled = true;
      this.bannerTimer.set(this.conn !== 'open');
    }, 3000);
    this.events = new EventClient({
      event: (e) => this.onEvent(e),
      reload: () => void this.reloadAll(),
      status: (s) => {
        this.conn = s;
        if (s !== 'open') this.connDown = s;
        if (s === 'open') this.connSettled = true;
        if (this.connSettled) this.bannerTimer.set(s !== 'open');
        if (s === 'open') {
          outbox.wake();
          this.retryDelay = 2000;
        }
        if (s === 'closed') void this.checkSession();
      },
    });
    // A resume replaces the stream now: forget any backed-off retry.
    this.events.onResume = () => {
      this.retryDelay = 2000;
      clearTimeout(this.retryTimer);
    };
    this.events.start(since);
    await Promise.all([this.loadSettings(), this.loadChats(), this.loadQueue(), this.loadSafeMode()]);
    this.syncTimeZone();
    if (this.chatsLoaded) {
      tabs.retainChats(this.tabSet, (id) => this.chats.some((c) => c.id === id));
      unread.retain((id) => this.chats.some((c) => c.id === id));
    }
    this.saveTabs();
  }

  private retryDelay = 2000;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;

  /**
   * Safe mode (SYS-11): the server started in it after failed starts, or
   * was asked to. Code that loads extensions or custom CSS must check
   * `safeMode?.active` first and load nothing while it is set.
   */
  safeMode = $state<SafeMode | null>(null);
  /**
   * Whether this page may load custom CSS. Decided once, by the first answer
   * about safe mode: a page that loaded in safe mode stays without it, so
   * leaving safe mode cannot break the page it is left from.
   */
  customCssAllowed = $state<boolean | null>(null);

  async loadSafeMode(): Promise<void> {
    try {
      this.safeMode = await http.get<SafeMode>('/api/safe-mode');
      this.customCssAllowed ??= !this.safeMode.active;
    } catch {
      // An older server has no safe mode.
      this.safeMode = null;
    }
  }

  async leaveSafeMode(): Promise<void> {
    try {
      this.safeMode = await http.post<SafeMode>('/api/safe-mode/leave', {});
      this.toast(t('shell.banner.safeModeOff'));
    } catch (e) {
      this.toast(errText(e), 'error');
    }
  }

  private async checkSession(): Promise<void> {
    try {
      await http.get<Me>('/api/auth/me');
      // The session is fine, so the server refused the stream for another
      // reason: try again, less often each time.
      clearTimeout(this.retryTimer);
      this.retryTimer = setTimeout(() => {
        if (this.conn !== 'open') this.events?.reconnect();
      }, this.retryDelay);
      this.retryDelay = Math.min(this.retryDelay * 2, 60_000);
    } catch {
      // A 401 already moved the phase to login.
    }
  }

  private reloadListeners = new Set<() => void>();

  /** The event log had a gap: whoever keeps a copy of something loads it again. */
  onReload(fn: () => void): () => void {
    this.reloadListeners.add(fn);
    return () => this.reloadListeners.delete(fn);
  }

  private async reloadAll(): Promise<void> {
    for (const fn of this.reloadListeners) fn();
    await Promise.all([this.loadSettings(), this.loadChats(), this.loadQueue(), this.customCssAllowed === null ? this.loadSafeMode() : undefined]);
    for (const c of allChats()) {
      void c.reload();
      if (c.summary.loaded) void c.summary.load();
      if (c.memories.loaded) void c.memories.load();
      void c.fixes.load();
    }
    if (library.loaded) void library.load().catch(() => undefined);
  }

  async loadQueue(): Promise<void> {
    try {
      await queue.load();
    } catch {
      // The queue fills in from events; a failed load only hides old jobs.
    }
  }

  private chatsLoading: Promise<void> | null = null;
  private chatsNext: Promise<void> | null = null;
  /** Chat list events that arrive while the list is being fetched. */
  private chatsMissed: Event[] = [];

  /**
   * Fetches the chat list. A call during a fetch gets a list fetched after
   * the call, and many of them share that one, so trashing a hundred chats
   * does not fetch a hundred lists.
   */
  loadChats(): Promise<void> {
    if (this.chatsLoading) {
      this.chatsNext ??= this.chatsLoading.then(() => {
        this.chatsNext = null;
        return this.loadChats();
      });
      return this.chatsNext;
    }
    this.chatsMissed = [];
    this.chatsLoading = this.fetchChats().finally(() => (this.chatsLoading = null));
    return this.chatsLoading;
  }

  private async fetchChats(): Promise<void> {
    try {
      const index = await http.get<ChatIndex>('/api/chats/index');
      this.chats = fromIndex(index);
      this.chatFolders = index.folders;
      this.chatCollections = index.collections;
      this.chatsLoaded = true;
      // The answer may be older than these; ones it has already are skipped
      // by their revision.
      for (const e of this.chatsMissed) this.patchChats(e);
    } catch (e) {
      if (!(e instanceof ApiError && e.status === 401)) this.toast(errText(e), 'error');
    }
  }

  private readonly settingRequests = new SettingRequests();
  private readonly settingTurns = new KeyTurns();

  async loadSettings(): Promise<void> {
    try {
      await this.settingRequests.during(async (asked) => {
        const v = await http.get<ScopeView>('/api/settings' + qs({ scope: 'user' }));
        this.userSettings = asked.loaded('user', v.entries);
      });
      this.settingsLoaded = true;
    } catch {
      // Defaults apply until the next reload.
    }
  }

  /** {{time}} and {{date}} in prompts use this device's clock offset; the device used last wins. */
  private syncTimeZone(): void {
    const offset = -new Date().getTimezoneOffset();
    if (this.userSettings.utc_offset_minutes?.value !== offset) void this.setUserSetting('utc_offset_minutes', offset, undefined, true);
  }

  /**
   * Saves one user setting key with the revision this page saw, or with
   * `base_rev`, the one an editor started from. Waits for this page's earlier
   * saves of the key, and then starts from those. False when it was not saved.
   * `quiet` is for saves the page makes by itself: a conflict still loads the
   * current value, but nobody is told about a change they did not make.
   */
  async setUserSetting(key: string, value: unknown, base_rev = this.userSettings[key]?.rev ?? 0, quiet = false): Promise<boolean> {
    try {
      await this.settingTurns.save(key, value, base_rev, (base) =>
        this.settingRequests.during(async (asked) => {
          const body: SetSettings = { op_id: newOpId(), changes: [{ scope: 'user', key, value, base_rev: base }] };
          const r = await outbox.send<SetResult>('settings', { path: '/api/settings', body: { ...body }, label: 'Save setting' });
          const rev = r.revs[0] ?? 0;
          asked.saved('user', this.userSettings, key, value, rev);
          this.settingTurns.saved(this.userSettings, key, rev);
          return rev;
        }),
      );
      return true;
    } catch (e) {
      if (!quiet && e instanceof ApiError && e.code === 'conflict') this.toast(t('shell.settingConflict.otherTab'), 'info');
      // After any refusal: an earlier save may have shown this value already.
      await this.loadSettings();
      return false;
    }
  }

  private eventListeners = new Set<(e: Event) => void>();

  /** Every sync event, for pages that keep their own copy of something. */
  onAnyEvent(fn: (e: Event) => void): () => void {
    this.eventListeners.add(fn);
    return () => this.eventListeners.delete(fn);
  }

  private onEvent(e: Event): void {
    for (const fn of this.eventListeners) fn(e);
    if (changesPromptOrder(e)) for (const c of allChats()) if (c.summary.loaded) void c.summary.load();
    switch (e.kind) {
      case 'chat': {
        const p = e.payload as ChatEventPayload;
        knownChat(p.chat_id)?.applyEvent(p, e.rev);
        this.chatsEvent(e);
        break;
      }
      case 'chat_places':
      case 'chat_folder':
      case 'chat_collection': {
        this.chatsEvent(e);
        break;
      }
      case 'copy': {
        // Characters, chats and settings came in all at once.
        void this.loadChats();
        void this.loadSettings();
        if (library.loaded) void library.load().catch(() => undefined);
        break;
      }
      case 'setting': {
        const p = e.payload as SettingEvent;
        this.settingRequests.hear(p);
        if (p.scope === 'user') {
          if (p.value === null) delete this.userSettings[p.key];
          else this.userSettings[p.key] = { value: p.value, rev: p.rev };
          this.settingTurns.heard(this.userSettings, p.key, p.value, p.rev);
        } else if (p.scope.startsWith('chat:')) {
          knownChat(Number(p.scope.slice(5)))?.applySetting(p);
        }
        // A character's own persona counts in every chat it is in.
        if (p.key === 'persona' && p.scope.startsWith('character:')) {
          for (const c of chatsWithCharacter(Number(p.scope.slice(10)))) void c.refreshUserName();
        }
        break;
      }
      case 'persona': {
        for (const c of allChats()) void c.refreshUserName();
        void this.loadChats();
        break;
      }
      case 'summary': {
        const p = e.payload as SummaryEvent;
        knownChat(p.chat_id)?.summary.applySummary(p.summary);
        break;
      }
      case 'generation': {
        const p = e.payload as GenerationEvent;
        queue.apply(p);
        const g = p.generation;
        const chat = g.chat_id === null ? undefined : knownChat(g.chat_id);
        if (g.kind === 'summary') chat?.summary.applyJob(g);
        if (g.owner === MEMORY_JOBS) void chat?.memories.load();
        if (g.repair?.held) void chat?.fixes.load();
        if (g.character_id !== null) library.reviews[g.character_id] = (library.reviews[g.character_id] ?? 0) + 1;
        if (p.op === 'finished') {
          chat?.applyFinished(g);
          this.replyFinished(g);
        }
        this.summaryReady.apply(p);
        this.memoryReady.apply(p);
        this.grammarNotice.apply(p);
        break;
      }
      case 'character': {
        const p = e.payload as CharacterEvent;
        library.applyEvent(p);
        if (p.op === 'edited') for (const c of chatsWithCharacter(p.id)) void c.reload();
        break;
      }
      case 'character_places':
      case 'character_collection':
      case 'character_note': {
        library.shelvesEvent(e);
        break;
      }
      case 'tag': {
        library.applyTagEvent(e.payload as TagEvent | TagRuleEvent);
        break;
      }
      case 'generation_text': {
        const p = e.payload as GenerationText;
        // Text without a message is not shown in the chat.
        if (p.chat_id !== null) knownChat(p.chat_id)?.applyText(p);
        break;
      }
      case 'trash': {
        const p = e.payload as { kind: string; id: number; action: string };
        if (p.kind === 'persona') for (const c of allChats()) void c.refreshUserName();
        if (p.kind === 'tag') {
          if (p.action !== 'restored') library.forgetTag(p.id);
          else if (library.loaded) void library.load().catch(() => undefined);
        }
        if (p.kind === 'character' && library.loaded) {
          if (p.action !== 'restored') {
            library.characters = library.characters.filter((c) => c.id !== p.id);
            tabs.retain(this.tabSet, (t) => !(t.kind === 'character' && t.id === p.id));
            this.saveTabs();
          } else {
            void library.refresh(p.id);
            void library.loadShelves().catch(() => undefined);
          }
        }
        if (p.kind === 'character_collection' && library.loaded) void library.loadShelves().catch(() => undefined);
        if (p.kind === 'chat_folder' || p.kind === 'chat_collection') void this.loadChats();
        if (p.kind === 'chat') {
          void this.loadChats().then(() => {
            if (p.action === 'deleted') {
              tabs.retainChats(this.tabSet, (id) => id !== p.id);
              forgetChat(p.id);
              this.saveTabs();
            }
          });
        }
        break;
      }
    }
  }

  /** The chat is on screen in this page right now. */
  lookingAt(chatId: number): boolean {
    const { main, side } = this.shown;
    const is = (a: TabTarget | undefined) => a?.kind === 'chat' && a.id === chatId;
    return unread.pageVisible && !this.listShown && (is(main) || is(side));
  }

  /** A reply you are not looking at: mark it unread and tell you (GEN-08). */
  private replyFinished(g: Generation): void {
    // An impersonation lands in the input box of the page that asked;
    // summary and text jobs are not replies.
    if (!isReply(g) || g.kind === 'impersonate' || g.status !== 'done' || this.lookingAt(g.chat_id)) return;
    unread.mark(g.chat_id);
    const title = this.chatTitle(g.chat_id);
    const preview = g.output.trim().replace(/\s+/g, ' ').slice(0, 140);
    if (unread.pageVisible) {
      this.replyNotice(g.chat_id);
    } else if (unread.notify && typeof Notification !== 'undefined' && Notification.permission === 'granted') {
      // The tag keeps one notification per chat when several pages are open.
      const n = new Notification(t('shell.chats.replyIn', { title }), { body: preview, tag: `rt-chat-${g.chat_id}` });
      n.onclick = () => {
        window.focus();
        this.open({ kind: 'chat', id: g.chat_id });
        n.close();
      };
    }
  }

  /** The new reply notice on screen and the chats it stands for. */
  private replies: { toast: number; chats: number[] } = { toast: 0, chats: [] };

  /**
   * One notice for all new replies. A page that slept gets every reply it
   * missed at once, and a notice for each would cover the screen (#736).
   */
  private replyNotice(chatId: number): void {
    const shown = this.toasts.some((x) => x.id === this.replies.toast);
    // Chats opened since the notice appeared are no longer news.
    const before = shown ? this.replies.chats.filter((id) => id !== chatId && unread.has(id)) : [];
    const chats = [...before, chatId];
    this.dismissToast(this.replies.toast);
    const toast =
      chats.length === 1
        ? this.toast(t('shell.chats.replyIn', { title: this.chatTitle(chatId) }), 'info', { label: t('shell.phone.open'), run: () => this.open({ kind: 'chat', id: chatId }) })
        : this.toast(t('shell.chats.repliesIn', { count: chats.length }));
    this.replies = { toast, chats };
  }

  private readyHost(panel: Reviewed): ReadyHost {
    return {
      toast: (text, kind, action) => this.toast(text, kind, action),
      dismissToast: (id) => this.dismissToast(id),
      toastShown: (id) => this.toasts.some((x) => x.id === id),
      pageVisible: () => unread.pageVisible,
      reviewing: (id) => this.lookingAt(id) && knownChat(id)?.[panel].open === true,
      chatTitle: (id) => this.chatTitle(id),
      review: (id) => this.openReview(id, panel),
    };
  }

  /** The toast for summary drafts that wait for review (#820). */
  readonly summaryReady = new DraftReady(summaryDrafts, this.readyHost('summary'));
  /** The same for memories the model wrote (MEM-02). */
  readonly memoryReady = new DraftReady(memoryDrafts, this.readyHost('memories'));

  /** The toast for replies whose grammar was fixed (AST-09). */
  private readonly grammarNotice = new GrammarNotice((text, kind) => this.toast(text, kind));

  private lastMessage = new Map<number, number>();

  private chatsEvent(e: Event): void {
    if (this.chatsLoading) this.chatsMissed.push(e);
    this.patchChats(e);
  }

  private patchChats(e: Event): void {
    if (e.kind === 'chat') this.patchSummary(e.payload as ChatEventPayload, e.rev);
    if (e.kind === 'chat_places') this.placesChanged((e.payload as ChatPlaces).places);
    if (e.kind === 'chat_folder') this.shelfChanged('folder', (e.payload as ShelfEvent).shelf);
    if (e.kind === 'chat_collection') this.shelfChanged('collection', (e.payload as ShelfEvent).shelf);
  }

  /** Chats were moved to a folder or a collection, here or elsewhere. */
  placesChanged(places: ChatPlace[]): void {
    applyPlaces(this.chats, places);
  }

  shelfChanged(kind: 'folder' | 'collection', s: Shelf): void {
    if (kind === 'folder') this.chatFolders = applyShelf(this.chatFolders, s);
    else this.chatCollections = applyShelf(this.chatCollections, s);
  }

  private patchSummary(p: ChatEventPayload, rev: number | undefined): void {
    const s = this.chats.find((c) => c.id === p.chat_id);
    if (!s) {
      if (p.op === 'created') void this.loadChats();
      return;
    }
    if (rev !== undefined) {
      // The list was fetched after this happened. A reply being written
      // changes its message without a new chat revision.
      if (rev < s.rev || (rev === s.rev && p.op !== 'message_changed')) return;
      s.rev = rev;
    }
    s.updated_at = Math.floor(Date.now() / 1000);
    if (p.op === 'renamed') s.title = p.title;
    if (p.op === 'members_changed') {
      const here = p.members.filter((m) => m.left_at_message_id === null);
      s.members = here.map((m) => m.name);
      s.member_ids = here.map((m) => m.character_id);
      if (s.members.length > 1) s.kind = 'group';
    }
    const preview = (m: Message) => {
      const text = m.parts.find((x) => x.kind === 'text')?.content ?? '';
      const shown = knownChat(p.chat_id)?.fillNames(text, m);
      // Only the server knows the names of a chat this page has not opened.
      if (shown === undefined && fillNames(text, '', '') !== text) void this.loadChats();
      return (shown ?? text).slice(0, 120);
    };
    if (p.op === 'message_added') {
      s.message_count += 1;
      s.last_preview = preview(p.message);
      this.lastMessage.set(p.chat_id, p.message.id);
    }
    if (p.op === 'messages_deleted') s.message_count = Math.max(0, s.message_count - p.ids.length);
    if (p.op === 'messages_restored') s.message_count += p.ids.length;
    // A reply starts empty and fills in, so the preview follows the newest message.
    if (p.op === 'message_changed' && (this.lastMessage.get(p.chat_id) ?? knownChat(p.chat_id)?.head) === p.message.id) {
      s.last_preview = preview(p.message);
    }
    this.chats.sort((a, b) => b.updated_at - a.updated_at || b.id - a.id);
  }

  // ---- tabs ---------------------------------------------------------------

  private restoreTabs(): void {
    const hash = location.hash.match(CHAT_HASH);
    if (hash?.[2]) this.showLinked(Number(hash[1]), hash[2] as Reviewed);
    if (this.tabMode === 'browser' && hash) {
      this.soloTarget = { kind: 'chat', id: Number(hash[1]) };
      return;
    }
    try {
      const raw = localStorage.getItem(TABS_KEY);
      if (raw) this.tabSet = tabs.normalize(JSON.parse(raw) as TabSet);
    } catch {
      this.tabSet = tabs.emptyTabs();
    }
    try {
      const at = JSON.parse(localStorage.getItem(SETTINGS_AT_KEY) ?? 'null') as { page?: unknown; index?: unknown } | null;
      if (isPageId(at?.page)) this.settingsAt = { page: at.page, index: at.index === true };
    } catch {
      // Settings opens at its index.
    }
    if (hash) this.open({ kind: 'chat', id: Number(hash[1]) });
  }

  saveTabs(): void {
    if (this.soloTarget) return;
    localStorage.setItem(TABS_KEY, JSON.stringify($state.snapshot(this.tabSet)));
  }

  /** Shows a chat with its summary or memories open. */
  private openReview(id: number, panel: Reviewed): void {
    if (this.opensWindow({ kind: 'chat', id })) {
      window.open(`${location.pathname}#/chat/${id}/${panel}`, `rt-chat-${id}`);
      return;
    }
    // Its new reply is on screen too now, so that notice only covers it.
    if (this.replies.chats.every((c) => c === id)) this.dismissToast(this.replies.toast);
    this.open({ kind: 'chat', id });
    void chatState(id)[panel].show();
  }

  /** The address asked for a panel. It is asked for once, so a reload does not open it again. */
  private showLinked(id: number, panel: Reviewed): void {
    history.replaceState(history.state, '', `#/chat/${id}`);
    void chatState(id)[panel].show();
  }

  /** Browser-tab mode: each chat in its own real tab. */
  private opensWindow(target: TabTarget): boolean {
    return this.tabMode === 'browser' && target.kind === 'chat' && this.soloTarget?.kind !== 'chat';
  }

  open(target: TabTarget): void {
    if (target.kind === 'chat' && this.opensWindow(target)) {
      window.open(`${location.pathname}#/chat/${target.id}`, `rt-chat-${target.id}`);
      return;
    }
    if (this.soloTarget) {
      this.soloTarget = target;
      if (target.kind === 'chat') history.replaceState(history.state, '', `#/chat/${target.id}`);
      return;
    }
    tabs.open(this.tabSet, target);
    if (target.kind === 'chat') chatState(target.id);
    this.saveTabs();
  }

  focus(idx: number): void {
    tabs.focus(this.tabSet, idx);
    this.saveTabs();
  }

  // ---- split view (ARCHITECTURE.md 13.1) -----------------------------------

  focusPane(pane: Pane): void {
    if (this.soloTarget) {
      this.soloFocused = pane === 'side' && this.soloSide ? 'side' : 'main';
      return;
    }
    if (this.tabSet.focused === pane) return;
    tabs.focusPane(this.tabSet, pane);
    this.saveTabs();
  }

  /** Docks an open tab in the side pane. */
  dock(idx: number): void {
    tabs.dock(this.tabSet, idx);
    this.saveTabs();
  }

  openBeside(target: TabTarget): void {
    tabs.openBeside(this.tabSet, target);
    if (target.kind === 'chat') chatState(target.id);
    this.saveTabs();
  }

  undock(): void {
    if (this.soloTarget) {
      this.soloSide = null;
      this.soloFocused = 'main';
      return;
    }
    if (this.tabSet.side === null) return;
    tabs.undock(this.tabSet);
    this.saveTabs();
  }

  /** Closes the side pane's page, for layouts without a tab bar. */
  async closeSide(): Promise<void> {
    if (this.soloTarget) {
      const old = this.soloSide;
      if (old && !(await this.guards.mayLeave(tabs.tabKey(old), (w) => this.askLeave(w)))) return;
      this.soloSide = null;
      this.soloFocused = 'main';
      return;
    }
    if (this.tabSet.side !== null) await this.close(this.tabSet.side);
  }

  swap(): void {
    if (this.soloTarget) return;
    tabs.swap(this.tabSet);
    this.saveTabs();
  }

  setSideWidth(px: number): void {
    this.sideWidth = Math.round(px);
    localStorage.setItem(SIDE_WIDTH_KEY, String(this.sideWidth));
  }

  // ---- Settings (ARCHITECTURE.md 13.1) --------------------------------------

  private setSettingsAt(at: { page: PageId | null; index: boolean }): void {
    this.settingsAt = at;
    localStorage.setItem(SETTINGS_AT_KEY, JSON.stringify(at));
  }

  /** Opens Settings itself. Where there is no room beside a page, that is the index. */
  openSettings(): void {
    this.over = null;
    this.setSettingsAt({ ...this.settingsAt, index: true });
    this.open(SETTINGS);
  }

  /** Back from a page to the index, where only one of them fits. */
  showSettingsIndex(): void {
    this.over = null;
    this.setSettingsAt({ ...this.settingsAt, index: true });
  }

  /** Leaves the open page for what is in use and what was changed. */
  showSettingsOverview(): void {
    this.over = null;
    this.settingsMark = null;
    this.setSettingsAt({ page: null, index: true });
  }

  /** Changes the page inside Settings, and brings `setting` into view on it. */
  private turnSettingsTo(page: PageId, setting?: string): void {
    this.over = null;
    this.settingsMark = setting ? { setting, n: (this.settingsMark?.n ?? 0) + 1 } : null;
    this.setSettingsAt({ page, index: false });
  }

  /**
   * Opens a page inside Settings, from anywhere in the app. Ctrl+click or
   * middle-click opens the page in a tab of its own.
   */
  async openSettingsPage(page: PageId, e?: MouseEvent, setting?: string): Promise<void> {
    if (e && wantsNewTab(e)) {
      e.preventDefault();
      this.open(pageTab(page));
      return;
    }
    this.turnSettingsTo(page, setting);
    if (this.soloTarget && this.wide && this.soloTarget.kind !== 'settings') await this.openSoloSide(SETTINGS);
    else if (this.wide) this.open(SETTINGS);
    else this.openOver(SETTINGS);
  }

  /** Shows a page over the current view, for a screen with one pane. */
  private openOver(target: TabTarget): void {
    const was = this.active;
    const key = tabs.tabKey(target);
    const close = !this.tabSet.tabs.some((x) => tabs.tabKey(x) === key);
    this.open(target);
    if (was && tabs.tabKey(was) !== key) this.over = { page: key, from: was, close };
  }

  /** The pane beside the only tab of a browser-tab page. */
  private async openSoloSide(target: TabTarget): Promise<void> {
    const old = this.soloSide;
    if (old && tabs.tabKey(old) !== tabs.tabKey(target) && !(await this.guards.mayLeave(tabs.tabKey(old), (w) => this.askLeave(w)))) return;
    this.soloSide = target;
    this.soloFocused = 'side';
  }

  /**
   * Opens an extension's panel beside the view its button is in. Ctrl+click
   * or middle-click opens a normal tab. On narrow screens the panel opens
   * over the current view and back returns.
   */
  async openPanel(target: TabTarget, e: MouseEvent): Promise<void> {
    if (wantsNewTab(e)) {
      e.preventDefault();
      this.open(target);
      return;
    }
    const from = paneOf(e);
    if (!this.wide) return this.openOver(target);
    if (this.soloTarget) return this.openSoloSide(target);
    if (from === 'side') tabs.openMain(this.tabSet, target);
    else tabs.openBeside(this.tabSet, target);
    this.saveTabs();
  }

  /** Back from a page opened over another view on a narrow screen. */
  async closeOver(): Promise<void> {
    const o = this.over;
    if (!o) return;
    this.over = null;
    if (this.soloTarget) {
      if (!(await this.guards.mayLeave(o.page, (w) => this.askLeave(w)))) return;
      this.soloTarget = o.from;
      return;
    }
    const at = (key: string) => this.tabSet.tabs.findIndex((x) => tabs.tabKey(x) === key);
    if (o.close) {
      if (at(o.page) >= 0) await this.close(at(o.page));
      if (at(o.page) >= 0) return;
    }
    const back = at(tabs.tabKey(o.from));
    if (back >= 0) this.focus(back);
  }

  /** Editors with unsaved changes, by tab key. */
  readonly guards = new Guards();
  /** The open "save, discard or keep editing?" question. */
  leaving = $state<{ what: string; answer: (c: LeaveChoice) => void } | null>(null);

  private askLeave(what: string): Promise<LeaveChoice> {
    this.leaving?.answer('stay');
    return new Promise((resolve) => {
      this.leaving = {
        what,
        answer: (c) => {
          this.leaving = null;
          resolve(c);
        },
      };
    });
  }

  /** Closes a tab; an editor with unsaved changes asks first. */
  async close(idx: number): Promise<void> {
    const t = this.tabSet.tabs[idx];
    if (!t) return;
    if (!(await this.guards.mayLeave(tabs.tabKey(t), (w) => this.askLeave(w)))) return;
    // The tab may have moved while the question was open.
    const now = this.tabSet.tabs.findIndex((x) => tabs.tabKey(x) === tabs.tabKey(t));
    if (now < 0) return;
    tabs.close(this.tabSet, now);
    if (t.kind === 'settings') {
      this.settingsMark = null;
      this.setSettingsAt({ page: null, index: true });
    }
    this.saveTabs();
  }

  /** Closes every tab, front to back; stops if an editor's owner keeps one open. */
  async closeAll(): Promise<void> {
    while (this.tabSet.tabs.length) {
      const before = this.tabSet.tabs.length;
      await this.close(tabs.focusedIndex(this.tabSet) ?? 0);
      if (this.tabSet.tabs.length >= before) return;
    }
  }

  reorder(from: number, to: number): void {
    tabs.reorder(this.tabSet, from, to);
    this.saveTabs();
  }

  chatTitle(id: number): string {
    return knownChat(id)?.title || this.chats.find((c) => c.id === id)?.title || `Chat ${id}`;
  }

  toast(text: string, kind: 'info' | 'error' = 'info', action?: { label: string; run: () => void }): number {
    const id = ++this.toastSeq;
    this.toasts.push({ id, text, kind, action });
    // An action needs time to be reached, on a phone too.
    setTimeout(() => this.dismissToast(id), kind === 'error' || action ? 8000 : 4000);
    return id;
  }

  dismissToast(id: number): void {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }
}

export function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export const app = new App();
