// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs the SillyTavern extensions this user turned on (EXT-07), each in a
// frame of its own: an island. A frame that moves in the page starts over,
// so islands stay in one place in the document and are laid over the panel
// that shows them. Without a panel an island runs unseen.

import { app, errText } from '../app.svelte';
import { http } from '../api/http';
import type { ChatEventPayload, ExtStateEvent, Extension, GenerationEvent, StExtensions, StToolCallEvent } from '../api/types';
import { queue } from '../chat/generation.svelte';
import { t } from '../i18n/index.svelte';
import type { Init, Labels } from '../../st-host/port';
import { Connection } from './connection';
import { currentChat } from './current';
import { Island, type IslandContext } from './island';
import { ISLAND_METHODS } from './islandMethods';
import { explain } from './methods';
import { registry } from './registry.svelte';

const WHY = {
  unresponsive: 'extensions.stopped.unresponsive',
  misbehaved: 'extensions.stopped.misbehaved',
  boot: 'extensions.stopped.boot',
} as const;

interface Running {
  extension: Extension;
  frame: HTMLIFrameElement;
  context: IslandContext | null;
}

/** The app's look, under the names in the island's style. */
function theme(): Record<string, string> {
  const css = getComputedStyle(document.documentElement);
  const v = (name: string) => css.getPropertyValue(name).trim();
  return {
    '--rt-bg': v('--bg'),
    '--rt-panel': v('--panel'),
    '--rt-field': v('--bg-2'),
    '--rt-field-border': v('--field-border'),
    '--rt-border': v('--border'),
    '--rt-text': v('--text'),
    '--rt-muted': v('--muted'),
    '--rt-accent': v('--accent'),
    '--rt-scrim': v('--scrim'),
    '--rt-size': v('--ui-font-size'),
    '--rt-font': v('--font'),
    '--rt-scheme': css.colorScheme,
  };
}

const labels = (): Labels => ({
  menu: t('extensions.island.menu'),
  settings: t('extensions.island.settings'),
  messages: t('extensions.island.messages'),
  ok: t('extensions.island.ok'),
  yes: t('extensions.island.yes'),
  no: t('extensions.island.no'),
  cancel: t('common.action.cancel'),
});

class Islands {
  private running = new Map<string, Running>();
  private on = false;

  has(id: string): boolean {
    return this.running.has(id);
  }

  private each(fn: (i: Island) => unknown): void {
    for (const r of this.running.values()) if (r.context) fn(r.context.island);
  }

  /** Listens once the first island runs, so nobody else pays for it. */
  private start(): void {
    if (this.on) return;
    this.on = true;
    registry.beforeReply = async (a) => {
      await Promise.all([...this.running.values()].map((r) => r.context?.island.beforeReply(a)));
    };
    registry.sent = (m) => this.each((i) => void i.sent(m));
    queue.onFinished((g) => this.each((i) => void i.received(g)));
    app.onReload(() => this.each((i) => void i.catchUp()));
    app.onAnyEvent((e) => {
      switch (e.kind) {
        case 'chat':
          this.each((i) => i.onChat(e.payload as ChatEventPayload));
          break;
        case 'ext_state': {
          const p = e.payload as ExtStateEvent;
          void this.running.get(p.extension)?.context?.island.onStored(p);
          break;
        }
        case 'generation': {
          const { op, generation } = e.payload as GenerationEvent;
          if (op === 'finished' && generation.owner.startsWith('ext:')) this.running.get(generation.owner.slice(4))?.context?.island.jobEnded(generation);
          break;
        }
        case 'st_tool_call': {
          const p = e.payload as StToolCallEvent;
          void this.running.get(p.extension)?.context?.island.tool(p.call);
          break;
        }
        case 'connection':
          this.each(async (i) => i.live && i.may('connections:read') && this.running.get(i.extension.id)?.context?.connection.emit('connections', await i.connections()));
          break;
      }
    });
    $effect.root(() => {
      $effect(() => {
        const id = currentChat();
        this.each((i) => void i.open(id));
      });
      $effect(() => {
        const id = currentChat();
        const busy = id !== null && queue.forChat(id) !== null;
        this.each((i) => i.setBusy(busy));
      });
    });
  }

  /** Starts and stops until what runs is what the user allowed. */
  sync(allowed: Extension[]): void {
    const may = new Map(allowed.map((e) => [e.id, e]));
    for (const [id, r] of [...this.running]) {
      const now = may.get(id);
      if (now?.hash === r.extension.hash && now.needs.join() === r.extension.needs.join()) continue;
      this.stop(id);
      registry.setStatus(id, null);
    }
    for (const e of allowed) if (!this.running.has(e.id) && registry.status[e.id]?.state !== 'stopped') void this.launch(e);
  }

  private async launch(e: Extension): Promise<void> {
    this.start();
    const frame = document.createElement('iframe');
    const r: Running = { extension: e, frame, context: null };
    this.running.set(e.id, r);
    registry.setStatus(e.id, { state: 'starting' });
    const gone = () => this.running.get(e.id) !== r;
    const stopped = (why: string) => {
      if (gone()) return;
      this.stop(e.id);
      registry.setStatus(e.id, { state: 'stopped', why });
      app.toast(t('extensions.stopped.toast', { name: e.name }), 'error');
    };
    try {
      const about = (await http.get<StExtensions>('/api/st-extensions')).extensions.find((x) => x.id === e.id);
      if (!about || gone()) return;
      const channel = new MessageChannel();
      const connection: Connection<IslandContext> = new Connection<IslandContext>(channel.port1, {
        get context() {
          return context;
        },
        methods: ISLAND_METHODS,
        granted: (p) => e.needs.includes(p),
        explain,
        onstop: (why) => stopped(t(WHY[why])),
      });
      const island = new Island(
        e,
        about,
        (event, data) => connection.emit(event, data),
        (target, data) => connection.run(target, data),
        () => {
          if (gone()) return;
          this.stop(e.id);
          void this.launch(e);
        },
      );
      const context: IslandContext = { extension: e, connection, island, toasts: [], fail: stopped };
      r.context = context;
      const [, connections] = await Promise.all([island.load(), island.connections(), island.open(currentChat())]);
      if (gone()) return;

      let loads = 0;
      frame.addEventListener('load', () => {
        // It went to another page, which is not ours.
        if (++loads > 1) return stopped(t('extensions.stopped.misbehaved'));
        const init: Init = {
          id: e.id,
          name: e.name,
          key: about.key,
          folder: about.folder,
          script: about.script,
          style: about.style,
          interceptor: about.interceptor,
          readsChat: island.may('chat:read'),
          settings: island.settings.value,
          connections,
          chat: $state.snapshot(island.state) as Init['chat'],
          labels: labels(),
          theme: theme(),
        };
        // Its origin is opaque, so none can be named. It has loaded once, so
        // this is our own page.
        frame.contentWindow?.postMessage(init, '*', [channel.port2]);
        island.live = true;
        connection.watch();
      });
      frame.setAttribute('sandbox', 'allow-scripts');
      frame.dataset.island = e.id;
      frame.title = e.name;
      frame.src = `/st/${e.id}/${e.hash}/island.html?app=${encodeURIComponent(location.origin)}`;
      this.hide(frame);
      document.body.append(frame);
      registry.panels = [...registry.panels, { extension: e.id, by: e.name, id: 'main', title: e.name, view: 0, nodes: [], island: true }];
    } catch (err) {
      stopped(errText(err));
    }
  }

  stop(id: string): void {
    const r = this.running.get(id);
    if (!r) return;
    this.running.delete(id);
    r.context?.island.end();
    r.context?.connection.close();
    r.frame.remove();
    registry.clear(id);
  }

  async run(id: string, target: string, data: Record<string, unknown>): Promise<unknown> {
    return this.running.get(id)?.context?.connection.run(target, data);
  }

  // ---- where it shows --------------------------------------------------------

  private hide(f: HTMLIFrameElement): void {
    f.inert = true;
    // Not `display: none`, which slows a frame down and gives it no size.
    f.style.cssText = 'position:fixed;left:0;top:0;width:360px;height:600px;border:0;visibility:hidden;pointer-events:none';
  }

  /** Lays an island over a place in the page, or hides it with null. */
  place(id: string, at: DOMRect | null): void {
    const r = this.running.get(id);
    if (!r) return;
    if (!at || at.width === 0 || at.height === 0) {
      if (!r.frame.inert) this.hide(r.frame);
      return;
    }
    if (r.frame.inert) r.context?.connection.emit('theme', theme());
    r.frame.inert = false;
    // Over the page, under menus and dialogs, which start at 30.
    r.frame.style.cssText = `position:fixed;left:${at.left}px;top:${at.top}px;width:${at.width}px;height:${at.height}px;border:0;z-index:3`;
  }
}

export const islands = new Islands();
