// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs the extensions this user turned on (EXT-01, docs/extensions.md) and
// keeps to what the server says about them: one that is turned off, updated
// or removed on any device stops here too.

import { app, errText } from '../app.svelte';
import { http } from '../api/http';
import type { ChatEventPayload, ExtDocsEvent, ExtStateEvent, Extension, ExtensionCode, Generation, GenerationEvent } from '../api/types';
import { knownChat, onNamesChange } from '../chat/chat.svelte';
import { setExtraCommands } from '../chat/commands';
import { t } from '../i18n/index.svelte';
import { Connection } from './connection';
import { chatsInReach, currentChat } from './current';
import { islands } from './islands.svelte';
import { type Context, METHODS, explain, may, message, modelJob } from './methods';
import { registry } from './registry.svelte';
import { rows } from './rows.svelte';
import { startInPage, startSandboxed } from './sandbox';
import sdk from '../../../../sdk/ui/package.json';

const WHY = {
  unresponsive: 'extensions.stopped.unresponsive',
  misbehaved: 'extensions.stopped.misbehaved',
  boot: 'extensions.stopped.boot',
  lost: 'extensions.stopped.misbehaved',
} as const;

interface Running {
  extension: Extension;
  context: Context;
  end: () => void;
}

class Host {
  /** Every installed extension; null until the first load. */
  installed = $state.raw<Extension[] | null>(null);
  private running = new Map<string, Running>();
  /** Full access modules this page has loaded, by id. They stay until the page goes. */
  private inPage = new Map<string, string>();
  private loading: Promise<string | null> | null = null;
  private again = false;
  /** False in safe mode, when the settings page still shows the list. */
  private on = false;

  start(): void {
    if (this.on) return;
    this.on = true;
    registry.run = async (extension, target, data) => {
      if (islands.has(extension)) return islands.run(extension, target, data);
      const context = this.running.get(extension)?.context;
      await context?.connection.run(target, { ...data, ...(typeof data.messageId === 'number' ? { message: this.pressed(context, data.messageId) } : {}) });
    };
    registry.restart = (id) => {
      this.stop(id);
      islands.stop(id);
      registry.setStatus(id, null);
      this.sync();
    };
    rows.send = (extension, { unmount, update, mount }) => {
      const context = this.running.get(extension)?.context;
      context?.connection.emit('messages', {
        unmount,
        update: update.map((s) => ({ slot: s.id, message: message(context, s.message) })),
        mount: mount.map((s) => ({ slot: s.id, renderer: s.renderer, chatId: s.message.chat_id, message: message(context, s.message) })),
      });
    };
    setExtraCommands(() => registry.commands);
    app.onAnyEvent((e) => {
      switch (e.kind) {
        case 'extension':
          void this.load();
          break;
        case 'chat': {
          const { chat_id: chatId } = e.payload as ChatEventPayload;
          this.chatChanged(chatId);
          break;
        }
        case 'ext_state': {
          const { extension, key } = e.payload as ExtStateEvent;
          this.running.get(extension)?.context.connection.emit('storage.change', { key });
          break;
        }
        case 'ext_docs': {
          const { extension, changed } = e.payload as ExtDocsEvent;
          for (const { collection, key } of changed) this.running.get(extension)?.context.connection.emit('storage.change', { collection, key });
          break;
        }
        case 'generation': {
          const { op, generation } = e.payload as GenerationEvent;
          if (op === 'finished') this.jobEnded(generation);
          break;
        }
      }
    });
    onNamesChange((chatId) => this.chatChanged(chatId));
    app.onReload(() => {
      void this.load();
      for (const r of this.running.values()) void this.missedJobs(r);
    });
    $effect.root(() => {
      $effect(() => this.tell('chat:read', 'chat.open', { chatId: currentChat() }));
    });
    void this.load();
  }

  /**
   * Reads the list again; resolves to why it could not, or null. Calls
   * during a load share one more load after it.
   */
  load(): Promise<string | null> {
    if (this.loading) {
      this.again = true;
      return this.loading;
    }
    this.loading = this.read().finally(() => (this.loading = null));
    return this.loading;
  }

  private async read(): Promise<string | null> {
    try {
      do {
        this.again = false;
        this.installed = await http.get<Extension[]>('/api/extensions');
      } while (this.again);
    } catch (e) {
      // Offline or signed out: what runs goes on, and the next event or
      // reload asks again.
      return errText(e);
    }
    this.sync();
    return null;
  }

  /** Starts and stops until what runs here is what the user allowed. */
  private sync(): void {
    if (!this.on) return;
    const all = this.installed ?? [];
    // One with only a server part has nothing to run here.
    const may = new Map(all.filter((e) => e.allowed && e.ui && e.st_key === null).map((e) => [e.id, e]));
    const st = all.filter((e) => e.allowed && e.st_key !== null);
    islands.sync(st);
    for (const [id, r] of [...this.running]) {
      const now = may.get(id);
      if (now?.hash === r.extension.hash && now.version === r.extension.version && now.needs.join() === r.extension.needs.join()) continue;
      this.stop(id);
      registry.setStatus(id, null);
    }
    for (const id of Object.keys(registry.status)) {
      if (!may.has(id) && !st.some((e) => e.id === id)) registry.setStatus(id, null);
    }
    for (const [id, hash] of this.inPage) {
      if (may.get(id)?.hash !== hash) registry.setStatus(id, { state: 'reload' });
    }
    for (const e of may.values()) {
      const s = registry.status[e.id];
      // One that stopped waits for the user, so it cannot fail in a loop.
      if (!this.running.has(e.id) && s?.state !== 'stopped' && s?.state !== 'reload') void this.launch(e);
    }
  }

  private async launch(e: Extension): Promise<void> {
    const channel = new MessageChannel();
    const stopped = (why: string) => {
      if (this.running.get(e.id)?.context !== context) return;
      this.stop(e.id);
      registry.setStatus(e.id, { state: 'stopped', why });
      app.toast(t('extensions.stopped.toast', { name: e.name }), 'error');
    };
    const connection: Connection<Context> = new Connection<Context>(channel.port1, {
      get context() {
        return context;
      },
      methods: METHODS,
      granted: (p) => may(e, p),
      explain,
      onstop: (why) => stopped(t(WHY[why])),
    });
    const context: Context = { extension: e, connection, seen: new Map(), toasts: [], fail: stopped };
    const run: Running = { extension: e, context, end: () => undefined };
    this.running.set(e.id, run);
    registry.setStatus(e.id, { state: 'starting' });
    const info = { id: e.id, version: e.version, sdk: sdk.version };
    try {
      if (e.full_access) {
        this.inPage.set(e.id, e.hash);
        await startInPage(channel.port2, e.hash, info);
        return;
      }
      const { code, hash } = await http.get<ExtensionCode>(`/api/extensions/${e.id}/code`);
      if (this.running.get(e.id) !== run) return;
      // It was updated after the list was read; the event for that starts it.
      if (hash !== e.hash) {
        this.stop(e.id);
        registry.setStatus(e.id, null);
        void this.load();
        return;
      }
      run.end = startSandboxed(channel.port2, code, info, () => stopped(t(WHY.lost)));
      connection.watch();
    } catch (err) {
      stopped(errText(err));
    }
  }

  private stop(id: string): void {
    const r = this.running.get(id);
    if (!r) return;
    this.running.delete(id);
    r.context.connection.close();
    r.end();
    registry.clear(id);
    rows.clear(id);
  }

  /** The message whose button was pressed, for an extension that may read the chat. */
  private pressed(c: Context, id: number) {
    const m = chatsInReach().flatMap((chat) => knownChat(chat)?.messages ?? []).find((x) => x.id === id);
    if (!m) return null;
    c.seen.set(m.id, m.chat_id);
    return may(c.extension, 'chat:read') ? message(c, m) : null;
  }

  private chatChanged(chatId: number): void {
    if (chatsInReach().includes(chatId)) this.tell('chat:read', 'chat.change', { chatId });
  }

  private tell(permission: string, event: string, data: unknown): void {
    for (const r of this.running.values()) {
      if (may(r.extension, permission)) r.context.connection.emit(event, data);
    }
  }

  private jobEnded(g: Generation): void {
    const r = g.owner.startsWith('ext:') ? this.running.get(g.owner.slice(4)) : undefined;
    r?.context.connection.emit('model.end', modelJob(r.context, g));
  }

  /** The events of these may be lost, and something could still wait for them. */
  private async missedJobs(r: Running): Promise<void> {
    if (!may(r.extension, 'generate')) return;
    try {
      const jobs = await http.get<Generation[]>(`/api/ext/${r.extension.id}/generations`);
      for (const g of jobs) if (g.finished_at !== null) this.jobEnded(g);
    } catch {
      // The next reload tries again.
    }
  }
}

export const host = new Host();
